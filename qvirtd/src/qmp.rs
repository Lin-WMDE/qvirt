// SPDX-License-Identifier: GPL-3.0-only

//! A QMP client: one JSON object per line over QEMU's monitor socket. Commands carry an `id`
//! and their answers are matched by it; events are logged. QMP takes one client at a time, and
//! the daemon is that client for every machine.

use std::collections::HashMap;
use std::io::IoSlice;
use std::mem::MaybeUninit;
use std::os::fd::BorrowedFd;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{oneshot, watch};

type Answer = Result<Value, String>;

pub struct Qmp {
    writer: tokio::sync::Mutex<OwnedWriteHalf>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>,
    next_id: AtomicU64,
    closed: watch::Receiver<bool>,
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
        reader
            .read_line(&mut greeting)
            .await
            .map_err(|error| format!("no QMP greeting: {error}"))?;
        if !greeting.contains("\"QMP\"") {
            return Err(format!("not a QMP greeting: {}", greeting.trim()));
        }
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (closing, closed) = watch::channel(false);
        tokio::spawn(read(reader, pending.clone(), closing));
        let qmp = Arc::new(Self {
            writer: tokio::sync::Mutex::new(writer),
            pending,
            next_id: AtomicU64::new(1),
            closed,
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
        let (id, line, answer) = self.prepare(command, arguments);
        let written = self.writer.lock().await.write_all(line.as_bytes()).await;
        self.finish(id, written, answer).await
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
        let writer = self.writer.lock().await;
        let stream: &UnixStream = AsRef::<UnixStream>::as_ref(&*writer);
        let written = send_with_fd(stream, line.as_bytes(), fd).await;
        drop(writer);
        self.finish(id, written, answer).await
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
        if let Some(event) = message.get("event") {
            tracing::debug!("QMP event {event}");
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
