// SPDX-License-Identifier: GPL-3.0-only

//! The users of this computer, who need no password: whoever connects to the server's socket is
//! named by the kernel. A session of theirs offers itself there, and so does what answers the agents
//! with their keys; `qvirt-web open` asks there for the page's address.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use qvirt_web_link::account;
use qvirt_web_link::{AGENTS, Answer, OFFER, OPEN};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;

use crate::serve::Server;
use crate::sessions::Session;

/// How long one may take to say what it wants.
const PATIENCE: Duration = Duration::from_secs(5);
/// How many may do so at once: a user of this computer is not to use up what browsers need.
const AT_ONCE: usize = 64;

/// The socket at `path`, for everybody on this computer.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    // One of a server that did not end by itself; nobody else writes in the directory.
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// Answers on `listener` for as long as the program runs; `address` is the page's.
pub async fn run(server: Arc<Server>, listener: UnixListener, address: String) {
    let room = Arc::new(Semaphore::new(AT_ONCE));
    loop {
        let Ok(place) = Arc::clone(&room).acquire_owned().await else { return };
        match listener.accept().await {
            Ok((stream, _)) => {
                let (server, address) = (Arc::clone(&server), address.clone());
                tokio::spawn(async move {
                    match tokio::time::timeout(PATIENCE, answer(&server, stream, &address)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => eprintln!("<4>a user of this computer got no answer: {error}"),
                        Err(_) => eprintln!("<4>a user of this computer said nothing"),
                    }
                    drop(place);
                });
            }
            Err(error) => {
                eprintln!("<4>a user of this computer was not answered: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// Whether the user `uid` may sign in.
pub fn is_allowed(uid: u32, group: &str) -> io::Result<bool> {
    match account::find_uid(uid)? {
        Some(account) => account.may_sign_in(group),
        None => Ok(false),
    }
}

/// Whether the agents of the user `uid`, who might sign in before, are answered still. The accounts
/// may be another computer's: one that does not answer changes nothing. A group that is gone has
/// nobody in it.
pub fn keeps_agents(uid: u32, group: &str) -> bool {
    is_allowed(uid, group).unwrap_or_else(|error| {
        eprintln!("<4>whether the user {uid} may sign in: {error}");
        !account::is_no_group(&error)
    })
}

async fn answer(server: &Server, mut stream: UnixStream, address: &str) -> io::Result<()> {
    let uid = stream.peer_cred()?.uid();
    let wish = stream.read_u8().await?;
    if !is_allowed(uid, &server.config.group)? {
        return stream.write_u8(Answer::NotAllowed.byte()).await;
    }
    match wish {
        OFFER | AGENTS => {
            stream.write_u8(Answer::Welcome.byte()).await?;
            let session = Session::new(uid, stream.into_std()?)?;
            if wish == AGENTS { server.sessions.offer_agents(session) } else { server.sessions.offer(session) }
            Ok(())
        }
        OPEN => match server.sessions.ticket(uid)? {
            Some(ticket) => {
                stream.write_u8(Answer::Welcome.byte()).await?;
                stream.write_all(format!("{address}/open/{ticket}").as_bytes()).await
            }
            None => stream.write_u8(Answer::Failed.byte()).await,
        },
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "an unknown wish")),
    }
}

#[cfg(test)]
mod tests {
    use super::keeps_agents;

    #[test]
    fn a_group_that_is_gone_ends_the_agents() {
        // `nobody` is an account of every system.
        assert!(keeps_agents(65534, "") && !keeps_agents(65534, "no-such-group-here"));
    }
}
