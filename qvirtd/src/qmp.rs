// SPDX-License-Identifier: GPL-3.0-only

//! A QMP client: one JSON object per line over QEMU's monitor socket. Commands carry an `id`
//! and their answers are matched by it; events go to a channel by name. QMP takes one client at
//! a time, and the daemon is that client for every machine.

use std::collections::HashMap;
use std::io::IoSlice;
use std::mem::MaybeUninit;
use std::os::fd::BorrowedFd;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, oneshot, watch};

type Answer = Result<Value, String>;

/// How long QEMU gets to greet a new client: a QEMU stuck in its start (an image on a network
/// share that does not answer) greets never.
const GREETING_TIMEOUT: Duration = Duration::from_secs(5);
/// How long QEMU gets to answer a command. Every command the daemon sends returns at once,
/// migrations included (they go on in the background), but for those with a patience of their
/// own ([`Qmp::execute_within`]): a QEMU that says nothing for this long
/// hangs, and the request waiting for it gives up instead of hanging with it.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

pub struct Qmp {
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>,
    next_id: AtomicU64,
    closed: watch::Receiver<bool>,
    /// The names of QEMU's events, from the connection on, until someone takes them.
    events: Mutex<Option<mpsc::UnboundedReceiver<String>>>,
}

impl Qmp {
    /// Connects, reads the greeting and leaves negotiation mode.
    ///
    /// # Errors
    ///
    /// The socket does not answer as QMP does.
    pub async fn connect(path: &Path) -> Result<Arc<Self>, String> {
        let stream = UnixStream::connect(path)
            .await
            .map_err(|error| format!("cannot connect to {}: {error}", path.display()))?;
        let (reader, writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut greeting = String::new();
        tokio::time::timeout(GREETING_TIMEOUT, reader.read_line(&mut greeting))
            .await
            .map_err(|_| "QEMU does not greet on its monitor".to_owned())?
            .map_err(|error| format!("no QMP greeting: {error}"))?;
        if !greeting.contains("\"QMP\"") {
            return Err(format!("not a QMP greeting: {}", greeting.trim()));
        }
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (closing, closed) = watch::channel(false);
        let (events, received) = mpsc::unbounded_channel();
        tokio::spawn(read(reader, pending.clone(), events, closing));
        let qmp = Arc::new(Self {
            writer: tokio::sync::Mutex::new(writer),
            pending,
            next_id: AtomicU64::new(1),
            closed,
            events: Mutex::new(Some(received)),
        });
        qmp.execute("qmp_capabilities", None).await?;
        Ok(qmp)
    }

    /// Runs a command and returns its `return` value.
    ///
    /// # Errors
    ///
    /// QEMU answered with an error, or the connection is gone.
    pub async fn execute(&self, command: &str, arguments: Option<Value>) -> Answer {
        self.execute_within(command, arguments, COMMAND_TIMEOUT).await
    }

    /// Runs a command QEMU answers when it is done rather than at once, `patience` being how
    /// long it gets.
    ///
    /// # Errors
    ///
    /// As [`Qmp::execute`].
    pub async fn execute_within(&self, command: &str, arguments: Option<Value>, patience: Duration) -> Answer {
        let (id, line, answer) = self.prepare(command, arguments);
        let exchanged = async {
            let written = self.writer.lock().await.write_all(line.as_bytes()).await;
            self.finish(id, written, answer).await
        };
        self.within(id, command, patience, exchanged).await
    }

    /// Tells QEMU to quit. It may close the monitor before it answers, which is an error here as of
    /// any command; `None` is a QEMU that says nothing at all: its main loop is stuck, and the
    /// command waits in it.
    pub async fn quit(&self) -> Option<Answer> {
        let (id, line, answer) = self.prepare("quit", None);
        let exchanged = async {
            let written = self.writer.lock().await.write_all(line.as_bytes()).await;
            self.finish(id, written, answer).await
        };
        let answer = tokio::time::timeout(COMMAND_TIMEOUT, exchanged).await.ok();
        if answer.is_none() {
            lock(&self.pending).remove(&id);
        }
        answer
    }

    /// Runs a command with a file descriptor passed alongside, as `getfd` wants it.
    ///
    /// # Errors
    ///
    /// As [`Qmp::execute`].
    pub async fn execute_with_fd(
        &self,
        command: &str,
        arguments: Option<Value>,
        fd: BorrowedFd<'_>,
    ) -> Answer {
        let (id, line, answer) = self.prepare(command, arguments);
        let exchanged = async {
            let writer = self.writer.lock().await;
            let stream: &UnixStream = AsRef::<UnixStream>::as_ref(&*writer);
            let written = send_with_fd(stream, line.as_bytes(), fd).await;
            drop(writer);
            self.finish(id, written, answer).await
        };
        self.within(id, command, COMMAND_TIMEOUT, exchanged).await
    }

    /// The command's exchange, given up after `patience`. An answer that comes later finds nobody
    /// waiting and is dropped.
    async fn within(&self, id: u64, command: &str, patience: Duration, exchanged: impl Future<Output = Answer>) -> Answer {
        tokio::time::timeout(patience, exchanged).await.unwrap_or_else(|_| {
            lock(&self.pending).remove(&id);
            Err(format!("QEMU did not answer {command} in {} s", patience.as_secs()))
        })
    }

    /// The names of QEMU's events (`STOP`, `RESUME`, ...), every one since the connection was
    /// made; the channel ends with the connection. There is one taker: later calls get `None`.
    pub fn events(&self) -> Option<mpsc::UnboundedReceiver<String>> {
        lock(&self.events).take()
    }

    /// Resolves when QEMU closes the connection: the machine is gone.
    pub async fn closed(&self) {
        let mut closed = self.closed.clone();
        // An error means the reader is gone, which is the same thing.
        let _ = closed.wait_for(|closed| *closed).await;
    }

    fn prepare(
        &self,
        command: &str,
        arguments: Option<Value>,
    ) -> (u64, String, oneshot::Receiver<Answer>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "execute": command, "id": id });
        if let Some(arguments) = arguments {
            message["arguments"] = arguments;
        }
        let (sender, answer) = oneshot::channel();
        lock(&self.pending).insert(id, sender);
        (id, format!("{message}\n"), answer)
    }

    async fn finish(
        &self,
        id: u64,
        written: std::io::Result<()>,
        answer: oneshot::Receiver<Answer>,
    ) -> Answer {
        if let Err(error) = written {
            lock(&self.pending).remove(&id);
            return Err(format!("cannot write to QMP: {error}"));
        }
        answer
            .await
            .unwrap_or_else(|_| Err("QEMU closed the monitor".to_owned()))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn read(
    mut reader: BufReader<OwnedReadHalf>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>,
    events: mpsc::UnboundedSender<String>,
    closing: watch::Sender<bool>,
) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => {}
            // How QEMU leaves on `quit`: the end of the connection, not a failure.
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                tracing::debug!("QMP closed by a reset");
                break;
            }
            Err(error) => {
                tracing::warn!("QMP read failed: {error}");
                break;
            }
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            tracing::warn!("not JSON from QMP: {}", line.trim());
            continue;
        };
        if let Some(event) = message.get("event").and_then(Value::as_str) {
            tracing::debug!("QMP event {event}");
            // Nobody listening is fine: the events then only go to the debug log.
            let _ = events.send(event.to_owned());
            continue;
        }
        let Some(id) = message.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let answer = match (message.get("return"), message.get("error")) {
            (Some(value), _) => Ok(value.clone()),
            (_, Some(error)) => Err(error
                .get("desc")
                .and_then(Value::as_str)
                .unwrap_or("QMP error")
                .to_owned()),
            _ => Err(format!("unexpected QMP answer: {}", line.trim())),
        };
        if let Some(sender) = lock(&pending).remove(&id) {
            let _ = sender.send(answer);
        }
    }
    // Dropping the senders fails every command still waiting.
    lock(&pending).clear();
    let _ = closing.send(true);
}

/// The answer to `query-status` says the guest does not run: paused, or not started yet.
pub fn paused(status: &Value) -> bool {
    !status.get("running").and_then(Value::as_bool).unwrap_or(true)
}

/// The answer to `query-migrate` says a migration is under way; one of a QEMU that never had one
/// has no status.
pub fn migrating(answer: &Value) -> bool {
    answer.get("status").is_some_and(|status| status != "none") && migration(answer) == Migration::Active
}

/// The descriptor sets given to QEMU for CD drive `drive`, from the answer to `query-fdsets`:
/// `add-fd` names the drive with each.
pub fn fdsets(answer: &Value, drive: &str) -> Vec<u64> {
    let of_drive = |set: &&Value| {
        let mut fds = set.get("fds").and_then(Value::as_array).into_iter().flatten();
        fds.any(|fd| fd.get("opaque").and_then(Value::as_str) == Some(drive))
    };
    let sets = answer.as_array().into_iter().flatten();
    sets.filter(of_drive).filter_map(|set| set.get("fdset-id").and_then(Value::as_u64)).collect()
}

/// How a migration stands, from the answer to `query-migrate`.
#[derive(Debug, PartialEq, Eq)]
pub enum Migration {
    /// Not over yet, whatever the step.
    Active,
    Completed,
    /// Failed or cancelled, with QEMU's reason.
    Failed(String),
}

pub fn migration(answer: &Value) -> Migration {
    match answer.get("status").and_then(Value::as_str) {
        Some("completed") => Migration::Completed,
        Some("failed" | "cancelled") => Migration::Failed(
            answer
                .get("error-desc")
                .and_then(Value::as_str)
                .unwrap_or("the migration failed")
                .to_owned(),
        ),
        _ => Migration::Active,
    }
}

/// Writes `bytes` with `fd` attached as `SCM_RIGHTS` to the first chunk.
async fn send_with_fd(stream: &UnixStream, bytes: &[u8], fd: BorrowedFd<'_>) -> std::io::Result<()> {
    let mut sent = 0;
    let mut fd_sent = false;
    while sent < bytes.len() {
        stream.writable().await?;
        let result = stream.try_io(tokio::io::Interest::WRITABLE, || {
            let fds = [fd];
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut control = SendAncillaryBuffer::new(&mut space);
            if !fd_sent {
                let pushed = control.push(SendAncillaryMessage::ScmRights(&fds));
                debug_assert!(pushed, "the buffer is sized for one descriptor");
            }
            rustix::net::sendmsg(
                stream,
                &[IoSlice::new(&bytes[sent..])],
                &mut control,
                SendFlags::NOSIGNAL,
            )
            .map_err(std::io::Error::from)
        });
        match result {
            Ok(count) => {
                sent += count;
                fd_sent = true;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::{Migration, Qmp, fdsets, migrating, migration, paused};

    /// A QEMU that greets and, told to quit, answers, closes the monitor or does nothing.
    async fn quit(then: &'static str) -> Option<Result<serde_json::Value, String>> {
        let path = std::env::temp_dir().join(format!("qvirtd-qmp-{}-{then}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let qemu = tokio::spawn(async move {
            let (reader, mut writer) = listener.accept().await.unwrap().0.into_split();
            let mut lines = BufReader::new(reader).lines();
            writer.write_all(b"{\"QMP\": {}}\n").await.unwrap();
            while let Some(line) = lines.next_line().await.unwrap() {
                let command: serde_json::Value = serde_json::from_str(&line).unwrap();
                match (command["execute"].as_str().unwrap(), then) {
                    ("quit", "closes") => return,
                    ("quit", "hangs") => {}
                    _ => writer.write_all(format!("{}\n", json!({ "return": {}, "id": command["id"] })).as_bytes()).await.unwrap(),
                }
            }
        });
        let qmp = Qmp::connect(&path).await.unwrap();
        let _ = std::fs::remove_file(&path);
        tokio::time::pause();
        let answer = qmp.quit().await;
        qemu.abort();
        answer
    }

    #[tokio::test]
    async fn a_qemu_that_quits_is_told_from_one_that_hangs() {
        assert!(matches!(quit("answers").await, Some(Ok(_))));
        tokio::time::resume();
        assert!(matches!(quit("closes").await, Some(Err(_))));
        tokio::time::resume();
        assert!(quit("hangs").await.is_none());
    }

    #[test]
    fn the_status_says_whether_the_guest_runs() {
        assert!(!paused(&json!({"running": true, "status": "running"})));
        assert!(paused(&json!({"running": false, "status": "paused"})));
        assert!(paused(&json!({"running": false, "status": "inmigrate"})));
        // An answer without the flag is no reason to call the guest paused.
        assert!(!paused(&json!({})));
    }

    #[test]
    fn a_drives_descriptors_are_told_from_another_drives() {
        let answer = json!([
            {"fdset-id": 0, "fds": [{"fd": 21, "opaque": "cdrom"}]},
            {"fdset-id": 1, "fds": [{"fd": 22, "opaque": "cdrom1"}]},
            {"fdset-id": 2, "fds": [{"fd": 23}]},
            {"fdset-id": 4, "fds": [{"fd": 24, "opaque": "cdrom"}]},
        ]);
        assert_eq!(fdsets(&answer, "cdrom"), [0, 4]);
        assert_eq!(fdsets(&answer, "cdrom2"), Vec::<u64>::new());
        assert_eq!(fdsets(&json!([]), "cdrom"), Vec::<u64>::new());
    }

    #[test]
    fn a_migration_is_over_when_completed_or_failed() {
        assert_eq!(migration(&json!({"status": "completed"})), Migration::Completed);
        assert_eq!(migration(&json!({"status": "active"})), Migration::Active);
        assert_eq!(migration(&json!({})), Migration::Active);
        assert!(migrating(&json!({"status": "active"})));
        assert!(!migrating(&json!({"status": "completed"})) && !migrating(&json!({"status": "none"})) && !migrating(&json!({})));
        assert_eq!(
            migration(&json!({"status": "failed", "error-desc": "No space left on device"})),
            Migration::Failed("No space left on device".to_owned())
        );
        assert_eq!(
            migration(&json!({"status": "cancelled"})),
            Migration::Failed("the migration failed".to_owned())
        );
    }
}
