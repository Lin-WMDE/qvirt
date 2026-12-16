// SPDX-License-Identifier: GPL-3.0-only

//! How a machine is networked: the `[network]` table of `machine.toml`, what `MachineNetwork`
//! returns, and the checks every front end and the daemon make on the values. Everything here
//! needs no root on the host: QEMU's own NAT (slirp), an internal network the daemon switches,
//! a UDP tunnel, or no network at all.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};
use zbus::Type;

/// The NAT network slirp gives a guest when it is told nothing.
pub const DEFAULT_NAT_NET: &str = "10.0.2.0/24";
/// Where in the NAT network slirp's DHCP starts, and so the guest's address.
const GUEST_OFFSET: u32 = 15;
/// The longest name an internal network takes: it is part of a socket path.
pub const NAME_MAX: usize = 32;

/// What the machine's network card is plugged into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    /// QEMU's own NAT: the guest reaches out, the host reaches in only through forwards.
    #[default]
    #[serde(rename = "nat")]
    Nat,
    /// The machines of one named network see each other and nothing else.
    #[serde(rename = "internal")]
    Internal,
    /// Ethernet frames in UDP datagrams to one remote end, another QEMU somewhere.
    #[serde(rename = "tunnel")]
    Tunnel,
    /// No network card at all.
    #[serde(rename = "none")]
    None,
}

impl Mode {
    /// Every mode, in the order a front end lists them.
    pub const ALL: &[Self] = &[Self::Nat, Self::Internal, Self::Tunnel, Self::None];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nat => "nat",
            Self::Internal => "internal",
            Self::Tunnel => "tunnel",
            Self::None => "none",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|mode| mode.as_str() == text)
    }
}

/// A port of the host forwarded to a port of a NAT guest: `(ssqq)` on the bus, a
/// `[[network.forwards]]` table in `machine.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct Forward {
    /// `tcp` or `udp`.
    pub protocol: String,
    /// The host address it listens on: `127.0.0.1` for the host alone, `0.0.0.0` for every
    /// interface.
    pub host_addr: String,
    pub host_port: u16,
    pub guest_port: u16,
}

impl Forward {
    /// From the command line's `[tcp|udp:][ADDR:]HOST:GUEST`; the protocol is TCP and the
    /// address `127.0.0.1` when left out.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split(':').collect();
        let protocol = match parts.first().copied() {
            Some(protocol @ ("tcp" | "udp")) => {
                parts.remove(0);
                protocol
            }
            _ => "tcp",
        };
        let (host_addr, host_port, guest_port) = match parts.as_slice() {
            [host, guest] => ("127.0.0.1", *host, *guest),
            [addr, host, guest] => (*addr, *host, *guest),
            _ => return None,
        };
        let forward = Self {
            protocol: protocol.to_owned(),
            host_addr: host_addr.to_owned(),
            host_port: host_port.parse().ok()?,
            guest_port: guest_port.parse().ok()?,
        };
        forward.is_valid().then_some(forward)
    }

    /// A known protocol, an IPv4 host address and ports other than 0.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        matches!(self.protocol.as_str(), "tcp" | "udp")
            && self.host_addr.parse::<Ipv4Addr>().is_ok()
            && self.host_port != 0
            && self.guest_port != 0
    }

    /// What QEMU's `hostfwd` option and its `hostfwd_add` command take:
    /// `tcp:127.0.0.1:2222-:22`, the guest's address left to slirp's DHCP.
    #[must_use]
    pub fn hostfwd(&self) -> String {
        format!("{}:{}:{}-:{}", self.protocol, self.host_addr, self.host_port, self.guest_port)
    }

    /// What `hostfwd_remove` takes to name the rule: `tcp:127.0.0.1:2222`.
    #[must_use]
    pub fn host_side(&self) -> String {
        format!("{}:{}:{}", self.protocol, self.host_addr, self.host_port)
    }

    /// Two rules on the same host port and protocol cannot both be there.
    #[must_use]
    pub fn clashes(&self, other: &Self) -> bool {
        self.protocol == other.protocol && self.host_port == other.host_port
    }
}

/// The `[network]` table of `machine.toml`. A machine made before it has none and reads as NAT
/// on slirp's own network, cable in, nothing recorded. The forwards come last: TOML writes plain
/// values before an array of tables, and a value after it fails to serialize.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub mode: Mode,
    /// The NAT network as `A.B.C.D/N`; empty for [`DEFAULT_NAT_NET`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nat_net: String,
    /// The internal network's name, see [`valid_name`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub internal: String,
    /// The tunnel's own UDP port on the host.
    #[serde(skip_serializing_if = "is_zero")]
    pub tunnel_port: u16,
    /// The tunnel's remote end, `HOST:PORT`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tunnel_remote: String,
    /// The card's MAC address; empty for the one [`default_mac`] gives the machine.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mac: String,
    /// The cable is in: the guest sees a link.
    #[serde(skip_serializing_if = "is_true")]
    pub link: bool,
    /// The card's traffic goes to `network.pcap` in the machine's directory.
    #[serde(skip_serializing_if = "is_false")]
    pub capture: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            mode: Mode::Nat,
            nat_net: String::new(),
            internal: String::new(),
            tunnel_port: 0,
            tunnel_remote: String::new(),
            mac: String::new(),
            link: true,
            capture: false,
            forwards: Vec::new(),
        }
    }
}

// reason: serde's skip_serializing_if hands the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(port: &u16) -> bool {
    *port == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_true(value: &bool) -> bool {
    *value
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl Network {
    /// Nothing differs from a machine without a `[network]` table.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The NAT network in effect.
    #[must_use]
    pub fn nat_net(&self) -> &str {
        if self.nat_net.is_empty() { DEFAULT_NAT_NET } else { &self.nat_net }
    }

    /// The MAC address in effect for the machine `uuid`.
    #[must_use]
    pub fn mac(&self, uuid: &str) -> String {
        if self.mac.is_empty() { default_mac(uuid) } else { self.mac.clone() }
    }

    /// Checks the values the mode uses and every value given at all.
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the daemon's refusal.
    pub fn check(&self) -> Result<(), String> {
        if !self.nat_net.is_empty() && parse_net(&self.nat_net).is_none() {
            return Err(format!(
                "{} is not a NAT network: give A.B.C.D/N with N from 8 to 27 and the host bits zero",
                self.nat_net
            ));
        }
        if !self.mac.is_empty() && parse_mac(&self.mac).is_none() {
            return Err(format!("{} is not a MAC address of one card", self.mac));
        }
        if let Some(bad) = self.forwards.iter().find(|forward| !forward.is_valid()) {
            return Err(format!("{} is not a forward", bad.hostfwd()));
        }
        for (index, forward) in self.forwards.iter().enumerate() {
            if self.forwards[..index].iter().any(|earlier| earlier.clashes(forward)) {
                return Err(format!("port {} is forwarded twice", forward.host_side()));
            }
        }
        match self.mode {
            Mode::Internal if !valid_name(&self.internal) => Err(format!(
                "'{}' is not a network name: 1 to {NAME_MAX} letters, digits, '-', '_' or '.'",
                self.internal
            )),
            Mode::Tunnel if self.tunnel_port == 0 => Err("the tunnel has no port of its own".to_owned()),
            Mode::Tunnel if parse_remote(&self.tunnel_remote).is_none() => {
                Err(format!("'{}' is not a remote end: give HOST:PORT", self.tunnel_remote))
            }
            _ => Ok(()),
        }
    }
}

/// `A.B.C.D/N` with N from 8 to 27 and the host bits zero: from 27 on slirp's sixteen DHCP
/// addresses after `.15` no longer fit.
#[must_use]
pub fn parse_net(text: &str) -> Option<(Ipv4Addr, u8)> {
    let (address, prefix) = text.split_once('/')?;
    let address: Ipv4Addr = address.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if !(8..=27).contains(&prefix) {
        return None;
    }
    let mask = u32::MAX << (32 - prefix);
    (u32::from(address) & !mask == 0).then_some((address, prefix))
}

/// The address slirp's DHCP gives the guest of `net`, the first one after its fixed ones.
#[must_use]
pub fn guest_address(net: &str) -> Option<Ipv4Addr> {
    let (address, _) = parse_net(net)?;
    Some(Ipv4Addr::from(u32::from(address) + GUEST_OFFSET))
}

/// A MAC address of one card in lower case: six hex pairs with colons, the group bit clear.
#[must_use]
pub fn parse_mac(text: &str) -> Option<String> {
    let octets: Vec<u8> = text
        .split(':')
        .map(|pair| (pair.len() == 2).then(|| u8::from_str_radix(pair, 16).ok()).flatten())
        .collect::<Option<_>>()?;
    (octets.len() == 6 && octets[0] & 1 == 0).then(|| text.to_ascii_lowercase())
}

/// The MAC address a machine has unless it was given one: QEMU's own prefix `52:54:00` and three
/// bytes of the machine's uuid, so it stays the same for the machine and differs between them.
#[must_use]
pub fn default_mac(uuid: &str) -> String {
    // FNV-1a: stable across builds, unlike the standard library's hasher.
    let hash = uuid.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    let [_, a, b, c] = hash.to_be_bytes();
    format!("52:54:00:{a:02x}:{b:02x}:{c:02x}")
}

/// An internal network's name: 1 to [`NAME_MAX`] ASCII letters, digits, `-`, `_` and `.`, not
/// starting with a dot.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && !name.starts_with('.')
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// A tunnel's remote end, `HOST:PORT`: a host name or IPv4 address without the characters
/// QEMU's options give a meaning to, and a port other than 0.
#[must_use]
pub fn parse_remote(text: &str) -> Option<(&str, u16)> {
    let (host, port) = text.rsplit_once(':')?;
    let port: u16 = port.parse().ok().filter(|port| *port != 0)?;
    let plain = !host.is_empty() && host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-.".contains(&byte));
    plain.then_some((host, port))
}

/// What `MachineNetwork` returns: `(ssa(ssqq)sqssbbs)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NetworkInfo {
    /// [`Mode::as_str`].
    pub mode: String,
    /// The NAT network in effect, `A.B.C.D/N`.
    pub nat_net: String,
    pub forwards: Vec<Forward>,
    /// The internal network's name; empty unless one was given.
    pub internal: String,
    pub tunnel_port: u16,
    pub tunnel_remote: String,
    /// The MAC address in effect.
    pub mac: String,
    pub link: bool,
    pub capture: bool,
    /// Where the traffic goes while `capture` is on.
    pub capture_file: String,
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{Forward, Mode, Network, default_mac, guest_address, parse_mac, parse_net, parse_remote, valid_name};

    #[test]
    fn modes_cross_the_bus_as_their_names() {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.as_str()), Some(*mode));
        }
        assert_eq!(Mode::parse("bridge"), None);
    }

    #[test]
    fn forwards_read_as_the_command_line_writes_them() {
        let ssh = Forward::parse("2222:22").unwrap();
        assert_eq!(ssh.hostfwd(), "tcp:127.0.0.1:2222-:22");
        assert_eq!(ssh.host_side(), "tcp:127.0.0.1:2222");
        let dns = Forward::parse("udp:0.0.0.0:5353:53").unwrap();
        assert_eq!(dns.hostfwd(), "udp:0.0.0.0:5353-:53");
        assert!(Forward::parse("tcp:2222").is_none());
        assert!(Forward::parse("sctp:1:2").is_none());
        assert!(Forward::parse("0:22").is_none());
        assert!(Forward::parse("host:2222:22").is_none());
        assert!(ssh.clashes(&Forward::parse("tcp:0.0.0.0:2222:80").unwrap()));
        assert!(!ssh.clashes(&Forward::parse("udp:2222:22").unwrap()));
    }

    #[test]
    fn a_nat_network_leaves_room_for_the_dhcp_addresses() {
        assert_eq!(parse_net("10.0.2.0/24"), Some((Ipv4Addr::new(10, 0, 2, 0), 24)));
        assert_eq!(parse_net("192.168.77.32/27"), Some((Ipv4Addr::new(192, 168, 77, 32), 27)));
        assert!(parse_net("10.0.2.0/28").is_none());
        assert!(parse_net("10.0.2.1/24").is_none());
        assert!(parse_net("10.0.2.0").is_none());
        assert_eq!(guest_address("10.0.3.0/24"), Some(Ipv4Addr::new(10, 0, 3, 15)));
    }

    #[test]
    fn a_mac_address_is_of_one_card_and_stays_with_the_machine() {
        assert_eq!(parse_mac("52:54:00:AB:cd:01"), Some("52:54:00:ab:cd:01".to_owned()));
        assert!(parse_mac("01:00:5e:00:00:01").is_none());
        assert!(parse_mac("52:54:00:ab:cd").is_none());
        assert!(parse_mac("52-54-00-ab-cd-01").is_none());
        let mac = default_mac("3efd2718-b2ad-4ca2-b80e-43dd5b7deb2d");
        assert_eq!(mac, default_mac("3efd2718-b2ad-4ca2-b80e-43dd5b7deb2d"));
        assert_ne!(mac, default_mac("a7e9d35a-e679-4935-9bd6-6b36c52f7dc1"));
        assert!(mac.starts_with("52:54:00:") && parse_mac(&mac).is_some());
    }

    #[test]
    fn names_and_remote_ends_keep_out_of_qemus_option_syntax() {
        assert!(valid_name("lab-1.test_net"));
        assert!(!valid_name(""));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("a/b"));
        assert!(!valid_name(&"x".repeat(33)));
        assert_eq!(parse_remote("192.168.1.5:5000"), Some(("192.168.1.5", 5000)));
        assert_eq!(parse_remote("peer.lan:5000"), Some(("peer.lan", 5000)));
        assert!(parse_remote("peer,x=1:5000").is_none());
        assert!(parse_remote("peer:0").is_none());
        assert!(parse_remote("peer").is_none());
    }

    #[test]
    fn a_machine_without_a_network_table_is_nat_with_the_cable_in() {
        let network = Network::default();
        assert_eq!(network.mode, Mode::Nat);
        assert!(network.link && !network.capture);
        assert_eq!(network.nat_net(), "10.0.2.0/24");
        assert!(network.check().is_ok());
        let twice = Network {
            forwards: vec![Forward::parse("2222:22").unwrap(), Forward::parse("0.0.0.0:2222:80").unwrap()],
            ..Network::default()
        };
        assert!(twice.check().is_err());
        let internal = Network { mode: Mode::Internal, ..Network::default() };
        assert!(internal.check().is_err());
        let tunnel = Network {
            mode: Mode::Tunnel,
            tunnel_port: 5000,
            tunnel_remote: "10.1.1.1:5001".to_owned(),
            ..Network::default()
        };
        assert!(tunnel.check().is_ok());
    }
}
