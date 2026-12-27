// SPDX-License-Identifier: GPL-3.0-only

//! `qvirt-web open`: the page in the browser of the user of this computer, without a password.

use std::io::{self, Read, Write};
use std::net::SocketAddr;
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
                let address = std::str::from_utf8(address).ok().filter(|address| is_page(address));
                show(address.ok_or_else(|| io::Error::other("the server answered with what is no address of the page"))?);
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

/// Whether `address` is one of the page, with a ticket. It goes to the terminal and to a program of
/// the user's, and what answers may be somebody else's by now.
fn is_page(address: &str) -> bool {
    let parts = address.strip_prefix("http://").and_then(|rest| rest.split_once("/open/"));
    parts.is_some_and(|(server, ticket)| server.parse::<SocketAddr>().is_ok() && ticket.len() == 64 && ticket.bytes().all(|letter| letter.is_ascii_hexdigit()))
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

#[cfg(test)]
mod tests {
    use super::is_page;

    #[test]
    fn only_the_page_is_opened() {
        let ticket = "0f".repeat(32);
        assert!(is_page(&format!("http://127.0.0.1:8420/open/{ticket}")) && is_page(&format!("http://[::1]:80/open/{ticket}")));
        for other in ["file:///run/qvirt-web/x".to_owned(), format!("file://127.0.0.1:1/open/{ticket}"), format!("http://127.0.0.1:1/open/{ticket}/x"), format!("http://127.0.0.1:1/open/\u{1b}{}", &ticket[1..]), format!("http://\u{1b}[2J/open/{ticket}"), String::new()] {
            assert!(!is_page(&other), "{other:?}");
        }
    }
}
