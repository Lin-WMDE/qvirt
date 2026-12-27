// SPDX-License-Identifier: GPL-3.0-only

//! Whose browser is at the other end of a connection within this computer, by the kernel's list
//! of them. An address with a ticket in it may be seen by others, in the arguments of the
//! browser for one; the ticket is good only for its own user.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// The user at the `far` end of a connection to the server's `near` one; `None` when it comes
/// from another computer.
pub fn owner(far: SocketAddr, near: SocketAddr) -> Option<u32> {
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().find_map(|table| find(&std::fs::read_to_string(table).ok()?, far, near))
}

/// The user of the socket in `table` whose own address is `far` and which is connected to `near`.
fn find(table: &str, far: SocketAddr, near: SocketAddr) -> Option<u32> {
    let canonical = |address: SocketAddr| SocketAddr::new(address.ip().to_canonical(), address.port());
    let (far, near) = (canonical(far), canonical(near));
    table.lines().skip(1).find_map(|line| {
        // sl local_address rem_address st tx_queue:rx_queue tr:tm->when retrnsmt uid ...
        let mut fields = line.split_ascii_whitespace().skip(1);
        let (local, remote) = (address(fields.next()?)?, address(fields.next()?)?);
        if canonical(local) != far || canonical(remote) != near {
            return None;
        }
        fields.nth(4)?.parse().ok()
    })
}

/// `0100007F:20E4`: words of the address in the computer's own byte order, then the port.
fn address(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |at: usize| u32::from_str_radix(address.get(at..at + 8)?, 16).ok().map(u32::to_ne_bytes);
    let ip = match address.len() {
        8 => IpAddr::V4(Ipv4Addr::from(word(0)?)),
        32 => {
            let mut bytes = [0; 16];
            for (index, part) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *part = word(index * 8)?;
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::owner;

    #[test]
    fn the_kernel_knows_whose_connection_it_is() {
        let me = rustix::process::getuid().as_raw();
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let Ok(listener) = TcpListener::bind(address) else { continue };
            let near = listener.local_addr().expect("an address");
            let browser = TcpStream::connect(near).expect("connected");
            let far = browser.local_addr().expect("an address");
            assert_eq!(owner(far, near), Some(me), "{address}");
            assert_eq!(owner(far, "192.0.2.1:1".parse().expect("an address")), None);
        }
    }
}
