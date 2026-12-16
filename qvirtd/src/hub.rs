// SPDX-License-Identifier: GPL-3.0-only

//! The switch of an internal network: a datagram socket in the runtime directory. Every machine
//! of the network sends its Ethernet frames to it from a socket of its own (QEMU's `dgram`
//! backend), and the switch sends each frame on to every other machine it has heard from. It
//! forwards everything to everyone, as a hub does: a few machines on one host need no learning.
//! No root and no host interface: the network stays inside the user's session.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tokio::net::UnixDatagram;

/// The largest frame QEMU hands a backend, its `NET_BUFSIZE`.
const FRAME_MAX: usize = 4096 + 65_536;

/// Starts the switch at `path`, which must not run yet; a socket file left there by a daemon
/// before is taken away first.
pub fn start(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let socket = UnixDatagram::bind(path)?;
    tokio::spawn(run(socket, path.to_path_buf()));
    Ok(())
}

async fn run(socket: UnixDatagram, path: PathBuf) {
    let mut members: HashSet<PathBuf> = HashSet::new();
    let mut frame = vec![0; FRAME_MAX];
    loop {
        let (length, from) = match socket.recv_from(&mut frame).await {
            Ok(received) => received,
            Err(error) => {
                tracing::error!("the switch {} stopped: {error}", path.display());
                return;
            }
        };
        // QEMU sends from the socket it bound; a sender without a name cannot be answered.
        let Some(from) = from.as_pathname().map(Path::to_path_buf) else {
            continue;
        };
        members.insert(from.clone());
        members.retain(|member| *member == from || pass(&socket, &frame[..length], member));
    }
}

/// Sends the frame to one member; `false` drops the member. A member whose queue is full loses
/// the frame and stays, as a switch port drops under load; one whose socket is gone, a machine
/// that stopped, leaves.
fn pass(socket: &UnixDatagram, frame: &[u8], member: &Path) -> bool {
    match socket.try_send_to(frame, member) {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::WouldBlock => true,
        Err(error) => {
            tracing::debug!("{} left the switch: {error}", member.display());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use tokio::net::UnixDatagram;

    async fn receive(socket: &UnixDatagram) -> Option<Vec<u8>> {
        let mut buffer = vec![0; 64];
        let length = tokio::time::timeout(Duration::from_millis(300), socket.recv(&mut buffer))
            .await
            .ok()?
            .ok()?;
        buffer.truncate(length);
        Some(buffer)
    }

    #[tokio::test]
    async fn a_frame_goes_to_every_other_member_and_a_gone_one_leaves() {
        let dir = std::env::temp_dir().join(format!("qvirt-hub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub: PathBuf = dir.join("lab.sock");
        super::start(&hub).unwrap();
        let machine = |name: &str| {
            let path = dir.join(name);
            let _ = std::fs::remove_file(&path);
            let socket = UnixDatagram::bind(&path).unwrap();
            socket.connect(&hub).unwrap();
            (socket, path)
        };
        let (a, _) = machine("a.sock");
        let (b, _) = machine("b.sock");
        let (c, c_path) = machine("c.sock");

        // Members join by speaking; a frame goes to everyone heard before, never back.
        a.send(b"from a").await.unwrap();
        b.send(b"from b").await.unwrap();
        assert_eq!(receive(&a).await.as_deref(), Some(&b"from b"[..]));
        assert_eq!(receive(&b).await, None);
        c.send(b"from c").await.unwrap();
        assert_eq!(receive(&a).await.as_deref(), Some(&b"from c"[..]));
        assert_eq!(receive(&b).await.as_deref(), Some(&b"from c"[..]));
        assert_eq!(receive(&c).await, None);

        // A machine that stopped takes its socket away; the others go on.
        drop(c);
        std::fs::remove_file(&c_path).unwrap();
        a.send(b"again").await.unwrap();
        assert_eq!(receive(&b).await.as_deref(), Some(&b"again"[..]));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
