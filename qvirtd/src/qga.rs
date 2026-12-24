// SPDX-License-Identifier: GPL-3.0-only

//! A client of the QEMU guest agent that runs in the guest, over the machine's
//! `org.qemu.guest_agent.0` channel. The channel's socket takes one client at a time and the
//! agent may not be running at all, so every request opens a connection of its own, first syncs
//! with the agent and gives up after a timeout.

use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use qvirt_lib::GuestExecStatus;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

/// How long the agent gets to answer the sync: a running one answers at once, a guest without
/// one never does.
const SYNC_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a command gets once the agent answered the sync.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the agent gets to refuse a command it does not answer when it takes it.
const REFUSAL_TIMEOUT: Duration = Duration::from_secs(1);
/// The longest answer taken: the guest writes it, and the daemon's memory is not the guest's.
pub const MAX_LINE: u64 = 1 << 20;
/// The longest answer to `guest-exec-status`: the agent keeps 16 MiB of each of the two outputs,
/// which base64 makes a third larger.
const STATUS_MAX_LINE: u64 = 48 << 20;
/// How long a command that carries data gets: a file's piece, a program's input or output.
pub const DATA_TIMEOUT: Duration = Duration::from_secs(10);
/// How many ended programs of one process id are passed over: a guest that never runs out of them
/// must not hold the daemon.
const MAX_FORGOTTEN: usize = 100;
/// What the agent writes before its answer to `guest-sync-delimited`.
const DELIMITER: u8 = 0xFF;

/// A connection to an agent that answered.
pub struct Agent {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
}

impl Agent {
    /// Connects to the channel and syncs with the agent.
    ///
    /// # Errors
    ///
    /// The channel is not there, or no agent answers in time.
    pub async fn connect(path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(path)
            .await
            .map_err(|error| format!("cannot connect to {}: {error}", path.display()))?;
        let (reader, writer) = stream.into_split();
        let mut agent = Self { reader: BufReader::new(reader), writer };
        let id = sync_id();
        tokio::time::timeout(SYNC_TIMEOUT, agent.sync(id))
            .await
            .map_err(|_| "the guest agent does not answer".to_owned())??;
        Ok(agent)
    }

    /// Sends the sync and reads up to its answer. What an earlier client left unread - answers
    /// to requests the agent saw late - comes before the delimiter or carries another id, and
    /// is skipped.
    async fn sync(&mut self, id: u64) -> Result<(), String> {
        self.send(&json!({ "execute": "guest-sync-delimited", "arguments": { "id": id } })).await?;
        loop {
            let mut byte = [0];
            self.reader.read_exact(&mut byte).await.map_err(|error| format!("guest agent: {error}"))?;
            if byte[0] != DELIMITER {
                continue;
            }
            let line = self.read_line().await?;
            if synced(&line, id) {
                return Ok(());
            }
        }
    }

    /// Runs a command and returns its `return`.
    ///
    /// # Errors
    ///
    /// The agent refused the command, or did not answer in time.
    pub async fn execute(&mut self, command: &str, arguments: Option<Value>) -> Result<Value, String> {
        self.request(command, arguments, MAX_LINE, COMMAND_TIMEOUT).await
    }

    /// Runs a command whose answer may be up to `max_line` long, sending it and waiting for the
    /// answer `timeout` at most.
    ///
    /// # Errors
    ///
    /// As [`Agent::execute`], or the answer is longer.
    pub async fn request(&mut self, command: &str, arguments: Option<Value>, max_line: u64, timeout: Duration) -> Result<Value, String> {
        let exchanged = async {
            self.send(&request(command, arguments)).await?;
            self.read_line_of(max_line).await
        };
        let line = tokio::time::timeout(timeout, exchanged)
            .await
            .map_err(|_| format!("the guest agent did not answer {command}"))??;
        answer(&line)
    }

    /// How the program `pid` stands in the guest, each answer of the agent waited for `timeout` at
    /// most.
    ///
    /// The agent keeps an ended program until it is asked about it. One nobody asked about any
    /// more is still there when the guest gives its process id to another, and the agent answers
    /// with the first it finds, the oldest, and forgets it. So an ended program is the one meant
    /// only when the agent knows no other of this id.
    ///
    /// # Errors
    ///
    /// The agent knows no such program, or did not answer in time.
    pub async fn program(&mut self, pid: i64, timeout: Duration) -> Result<GuestExecStatus, String> {
        let arguments = json!({ "pid": pid });
        let mut status = exec_status(&self.request("guest-exec-status", Some(arguments.clone()), STATUS_MAX_LINE, timeout).await?)?;
        for _ in 0..MAX_FORGOTTEN {
            if !status.exited {
                break;
            }
            // No answer is no reason to lose the one there is: the program may have turned the
            // guest off.
            let Ok(answer) = self.request("guest-exec-status", Some(arguments.clone()), STATUS_MAX_LINE, timeout).await else {
                break;
            };
            tracing::debug!("the guest agent had an older program {pid}");
            status = exec_status(&answer)?;
        }
        Ok(status)
    }

    /// Sends a command the agent does not answer when it succeeds: `guest-shutdown`. An agent
    /// that refuses it - a guest that keeps the command from it - says so at once; silence, or the
    /// channel closing as the guest goes down, is the command taken.
    ///
    /// # Errors
    ///
    /// The channel is gone, or the agent refused the command.
    pub async fn send_only(&mut self, command: &str, arguments: Option<Value>) -> Result<(), String> {
        self.send(&request(command, arguments)).await?;
        match tokio::time::timeout(REFUSAL_TIMEOUT, self.read_line()).await {
            Ok(Ok(line)) => answer(&line).map(drop),
            Ok(Err(_)) | Err(_) => Ok(()),
        }
    }

    async fn send(&mut self, request: &Value) -> Result<(), String> {
        let mut line = request.to_string();
        line.push('\n');
        self.writer
            .write_all(line.as_bytes())
            .await
            .map_err(|error| format!("guest agent: {error}"))
    }

    async fn read_line(&mut self) -> Result<String, String> {
        self.read_line_of(MAX_LINE).await
    }

    async fn read_line_of(&mut self, max_line: u64) -> Result<String, String> {
        let mut line = String::new();
        match (&mut self.reader).take(max_line).read_line(&mut line).await {
            Ok(0) => Err("the guest agent's channel closed".to_owned()),
            Ok(_) if !line.ends_with('\n') => Err("the guest agent's answer is too long".to_owned()),
            Ok(_) => Ok(line),
            Err(error) => Err(format!("guest agent: {error}")),
        }
    }
}

fn request(command: &str, arguments: Option<Value>) -> Value {
    match arguments {
        Some(arguments) => json!({ "execute": command, "arguments": arguments }),
        None => json!({ "execute": command }),
    }
}

/// A sync id unlikely to repeat: the clock, kept within what JSON numbers carry exactly.
fn sync_id() -> u64 {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |since| since.as_nanos());
    // reason: the low 53 bits of the clock are all that is wanted.
    #[allow(clippy::cast_possible_truncation)]
    let id = (nanos as u64) & ((1 << 53) - 1);
    id.max(1)
}

/// The agent's answer to the sync `id`.
fn synced(line: &str, id: u64) -> bool {
    serde_json::from_str::<Value>(line).ok().and_then(|answer| answer.get("return")?.as_u64()) == Some(id)
}

/// The `return` of an answer, or the agent's error.
fn answer(line: &str) -> Result<Value, String> {
    let mut answer: Value =
        serde_json::from_str(line).map_err(|error| format!("the guest agent's answer is not JSON: {error}"))?;
    if let Some(value) = answer.get_mut("return") {
        return Ok(value.take());
    }
    let description = answer
        .get("error")
        .and_then(|error| error.get("desc"))
        .and_then(Value::as_str)
        .unwrap_or("no answer");
    Err(format!("guest agent: {description}"))
}

/// What the agent says of a program it started, from its answer to `guest-exec-status`.
///
/// # Errors
///
/// The answer has no `exited`, or an output that is not base64.
fn exec_status(answer: &Value) -> Result<GuestExecStatus, String> {
    let exited = answer.get("exited").and_then(Value::as_bool).ok_or("the guest agent did not say whether the program exited")?;
    let number = |key: &str| answer.get(key).and_then(Value::as_i64).unwrap_or(0);
    let flag = |key: &str| answer.get(key).and_then(Value::as_bool).unwrap_or(false);
    let output = |key: &str| match answer.get(key).and_then(Value::as_str) {
        Some(text) => BASE64.decode(text).map_err(|error| format!("the guest agent's {key} is not base64: {error}")),
        None => Ok(Vec::new()),
    };
    Ok(GuestExecStatus {
        exited,
        exit_code: number("exitcode"),
        signal: number("signal"),
        stdout: output("out-data")?,
        stderr: output("err-data")?,
        stdout_truncated: flag("out-truncated"),
        stderr_truncated: flag("err-truncated"),
    })
}

/// Bytes the agent carries in base64, as `guest-file-read` gives them in `buf-b64`.
///
/// # Errors
///
/// The text is not base64.
pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    BASE64.decode(text).map_err(|error| format!("the guest agent sent no base64: {error}"))
}

/// Bytes in base64, as the agent takes them.
pub fn encode(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

/// Text the guest wrote, fit to show: no control characters, which a terminal would act on, and
/// no more than `max` characters.
pub fn printable(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// The guest's addresses from `guest-network-get-interfaces`: IPv4 first, then IPv6, each once,
/// without loopback and link-local ones, which say nothing about where the guest is.
pub fn addresses(interfaces: &Value) -> Vec<String> {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let all = interfaces
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|interface| interface.get("ip-addresses")?.as_array())
        .flatten()
        .filter_map(|address| address.get("ip-address")?.as_str());
    for text in all {
        let (list, keep) = match text.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => (&mut v4, !ip.is_loopback() && !ip.is_link_local()),
            Ok(IpAddr::V6(ip)) => (&mut v6, !ip.is_loopback() && !ip.is_unicast_link_local()),
            Err(_) => continue,
        };
        if keep && !list.iter().any(|known| known == text) {
            list.push(text.to_owned());
        }
    }
    v4.extend(v6);
    v4
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::{Agent, addresses, answer, exec_status, printable, synced};

    /// What `Agent::program` says of the program 7, the agent giving `answers` about it one after
    /// the other and then knowing none, or, with `silent`, closing the channel.
    async fn program(name: &str, answers: Vec<Value>, silent: bool) -> Result<(bool, String), String> {
        let path = std::env::temp_dir().join(format!("qvirt-qga-{name}-{}", std::process::id()));
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (reader, mut writer) = listener.accept().await.unwrap().0.into_split();
            let mut lines = BufReader::new(reader).lines();
            let mut answers = answers.into_iter();
            while let Ok(Some(line)) = lines.next_line().await {
                let asked: Value = serde_json::from_str(&line).unwrap();
                let answer = if asked["execute"] == "guest-sync-delimited" {
                    writer.write_all(&[super::DELIMITER]).await.unwrap();
                    json!({ "return": asked["arguments"]["id"] })
                } else {
                    assert_eq!(asked, json!({ "execute": "guest-exec-status", "arguments": { "pid": 7 } }));
                    match answers.next() {
                        Some(answer) => json!({ "return": answer }),
                        None if silent => return,
                        None => json!({ "error": { "class": "GenericError", "desc": "PID 7 does not exist" } }),
                    }
                };
                writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
            }
        });
        let agent = Agent::connect(&path).await;
        std::fs::remove_file(&path).unwrap();
        let status = agent.unwrap().program(7, Duration::from_secs(5)).await?;
        Ok((status.exited, String::from_utf8(status.stdout).unwrap()))
    }

    #[tokio::test]
    async fn a_program_is_not_taken_for_a_forgotten_one_of_its_process_id() {
        let ended = |output: &str| json!({ "exited": true, "exitcode": 0, "out-data": super::encode(output.as_bytes()) });
        let runs = json!({ "exited": false });
        assert_eq!(program("own", vec![ended("own")], false).await, Ok((true, "own".into())));
        assert_eq!(program("two", vec![ended("old"), ended("older"), ended("own")], false).await, Ok((true, "own".into())));
        assert_eq!(program("runs", vec![ended("old"), runs], false).await, Ok((false, String::new())));
        assert_eq!(program("none", vec![], false).await, Err("guest agent: PID 7 does not exist".into()));
        // The guest went down with the program: it said how it ended before that.
        assert_eq!(program("off", vec![ended("own")], true).await, Ok((true, "own".into())));
        // One that has an ended program for every question does not hold the daemon.
        assert!(program("endless", vec![ended("again"); 1000], false).await.is_ok());
    }

    #[test]
    fn a_program_s_status_comes_out_of_base64() {
        let running = exec_status(&json!({ "exited": false })).unwrap();
        assert!(!running.exited);
        assert_eq!(running.stdout, Vec::<u8>::new());
        let done = exec_status(&json!({
            "exited": true,
            "exitcode": 3,
            "out-data": "aGVsbG8K",
            "err-data": "",
            "out-truncated": true,
        }))
        .unwrap();
        assert_eq!((done.exited, done.exit_code, done.signal), (true, 3, 0));
        assert_eq!(done.stdout, b"hello\n");
        assert!(done.stdout_truncated && !done.stderr_truncated);
        let killed = exec_status(&json!({ "exited": true, "signal": 9 })).unwrap();
        assert_eq!((killed.exit_code, killed.signal), (0, 9));
        assert!(exec_status(&json!({ "exitcode": 0 })).is_err());
        assert!(exec_status(&json!({ "exited": true, "out-data": "not base64!" })).is_err());
    }

    #[test]
    fn what_the_guest_wrote_loses_its_control_characters() {
        assert_eq!(printable("alp\u{1b}]0;owned\u{7}ine\n", 255), "alp]0;ownedine");
        assert_eq!(printable("abcdef", 3), "abc");
    }

    #[test]
    fn only_the_answer_to_this_sync_counts() {
        assert!(synced("{\"return\": 42}\n", 42));
        assert!(!synced("{\"return\": 41}\n", 42));
        assert!(!synced("{\"return\": {}}\n", 42));
        assert!(!synced("garbage", 42));
    }

    #[test]
    fn answers_and_errors() {
        assert_eq!(answer("{\"return\": {\"host-name\": \"alp\"}}"), Ok(json!({ "host-name": "alp" })));
        assert_eq!(
            answer("{\"error\": {\"class\": \"GenericError\", \"desc\": \"not allowed\"}}"),
            Err("guest agent: not allowed".to_owned())
        );
    }

    #[test]
    fn addresses_skip_loopback_and_link_local_and_put_ipv4_first() {
        let interfaces = json!([
            {
                "name": "lo",
                "ip-addresses": [
                    { "ip-address-type": "ipv4", "ip-address": "127.0.0.1", "prefix": 8 },
                    { "ip-address-type": "ipv6", "ip-address": "::1", "prefix": 128 },
                ],
            },
            {
                "name": "eth0",
                "hardware-address": "52:54:00:12:34:56",
                "ip-addresses": [
                    { "ip-address-type": "ipv6", "ip-address": "fec0::5054:ff:fe12:3456", "prefix": 64 },
                    { "ip-address-type": "ipv6", "ip-address": "fe80::5054:ff:fe12:3456", "prefix": 64 },
                    { "ip-address-type": "ipv4", "ip-address": "10.0.2.15", "prefix": 24 },
                    { "ip-address-type": "ipv4", "ip-address": "169.254.3.4", "prefix": 16 },
                ],
            },
            { "name": "eth1" },
        ]);
        assert_eq!(addresses(&interfaces), ["10.0.2.15", "fec0::5054:ff:fe12:3456"]);
        assert_eq!(addresses(&json!({})), [] as [&str; 0]);
    }
}
