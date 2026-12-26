// SPDX-License-Identifier: GPL-3.0-only

//! `qvirt-web open`: the page in the browser of the user of this computer, without a password.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::Duration;

use qvirt_web_link::{Answer, LOCAL_SOCKET, OPEN};

/// The user's own session, a unit of their systemd.
const UNIT: &str = "qvirt-web-session.service";
/// How often and how many times the server is asked while the session starts.
const STEP: Duration = Duration::from_millis(100);
const STEPS: u32 = 100;

/// Prints the page's address and opens it when there is a desktop to open it on.
pub fn run() -> io::Result<()> {
    let mut started = false;
    for _ in 0..STEPS {
        let mut stream = UnixStream::connect(LOCAL_SOCKET)
            .map_err(|error| io::Error::new(error.kind(), format!("the server does not run ({error}): systemctl status qvirt-web")))?;
        stream.write_all(&[OPEN])?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer)?;
        match answer.split_first().and_then(|(answer, address)| Some((Answer::of(*answer)?, address))) {
            Some((Answer::Welcome, address)) => {
                show(&String::from_utf8_lossy(address));
                return Ok(());
            }
            Some((Answer::Failed, _)) => {}
            Some((Answer::NotAllowed, _)) => return Err(io::Error::other("this account may not sign in: see `group` in /etc/qvirt/web.toml")),
            _ => return Err(io::Error::other("the server did not answer: journalctl -u qvirt-web")),
        }
        if !started {
            let status = Command::new("systemctl").args(["--user", "start", UNIT]).status()?;
            if !status.success() {
                return Err(io::Error::other(format!("{UNIT} did not start: {status}")));
            }
            started = true;
        }
        std::thread::sleep(STEP);
    }
    Err(io::Error::other(format!("{UNIT} did not come up: journalctl --user -u {UNIT}")))
}

fn show(address: &str) {
    println!("{address}");
    if ["WAYLAND_DISPLAY", "DISPLAY"].iter().all(|name| std::env::var_os(name).is_none()) {
        return;
    }
    // The address is on the terminal as well, for whoever has no xdg-open.
    if let Err(error) = Command::new("xdg-open").arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        eprintln!("xdg-open: {error}");
    }
}
