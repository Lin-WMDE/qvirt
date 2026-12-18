// SPDX-License-Identifier: GPL-3.0-only

//! How a machine is networked: the `[network]` table of `machine.toml`, what `MachineNetwork`
//! returns, and the checks every front end and the daemon make on the values. Everything here
//! needs no root on the host: QEMU's own NAT (slirp), an internal network the daemon switches,
//! a UDP tunnel, or no network at all.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::hardware::Nic;

/// The NAT network slirp gives a guest when it is told nothing.
pub const DEFAULT_NAT_NET: &str = "10.0.2.0/24";
/// Where in the NAT network slirp's DHCP starts, and so the guest's address.
const GUEST_OFFSET: u32 = 15;
/// The longest name an internal network takes: it is part of a socket path.
pub const NAME_MAX: usize = 32;
/// The most network cards a machine has.
pub const MAX_CARDS: usize = 8;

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
    /// The card is a port of a bridge of the host: the machine sits in the host's network, as
    /// another computer there, through QEMU's `qemu-bridge-helper` (see [`crate::bridge`]).
    #[serde(rename = "bridge")]
    Bridge,
}

impl Mode {
    /// Every mode. The bridge came last, so the places of the others stayed; a front end lists
    /// the modes with a card in its own order.
    pub const ALL: &[Self] = &[Self::Nat, Self::Internal, Self::Tunnel, Self::None, Self::Bridge];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nat => "nat",
            Self::Internal => "internal",
            Self::Tunnel => "tunnel",
            Self::None => "none",
            Self::Bridge => "bridge",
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

/// One network card: the `[network]` table of `machine.toml`, or one of its `[[network]]` tables
/// when the machine has several. A machine made before it has one and reads as NAT on slirp's own
/// network, cable in, nothing recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub mode: Mode,
    /// The card's model; none for the `nic` of the machine's `[hardware]`, which a card made
    /// before cards had their own model reads as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nic: Option<Nic>,
    /// The NAT network as `A.B.C.D/N`; empty for [`DEFAULT_NAT_NET`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nat_net: String,
    /// The internal network's name, see [`valid_name`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub internal: String,
    /// The host's bridge the card joins, `br0`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bridge: String,
    /// The tunnel's own UDP port on the host.
    #[serde(skip_serializing_if = "is_zero")]
    pub tunnel_port: u16,
    /// The tunnel's remote end, `HOST:PORT`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tunnel_remote: String,
    /// The card's MAC address; empty for the one [`default_mac_for`] gives the card.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mac: String,
    /// The cable is in: the guest sees a link.
    #[serde(skip_serializing_if = "is_true")]
    pub link: bool,
    /// The card's traffic goes to `network.pcap` in the machine's directory.
    #[serde(skip_serializing_if = "is_false")]
    pub capture: bool,
    /// The card's boot place, see [`crate::boot`]; 0 for none. A card with one boots over the
    /// network with QEMU's option ROM.
    #[serde(skip_serializing_if = "is_zero_place")]
    pub boot: u8,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            mode: Mode::Nat,
            nic: None,
            nat_net: String::new(),
            internal: String::new(),
            bridge: String::new(),
            tunnel_port: 0,
            tunnel_remote: String::new(),
            mac: String::new(),
            link: true,
            capture: false,
            boot: 0,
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
fn is_zero_place(place: &u8) -> bool {
    *place == 0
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

    /// The MAC address in effect for the machine `uuid`'s first card.
    #[must_use]
    pub fn mac(&self, uuid: &str) -> String {
        self.mac_for(uuid, 0)
    }

    /// The MAC address in effect for card `index` of the machine `uuid`.
    #[must_use]
    pub fn mac_for(&self, uuid: &str, index: usize) -> String {
        if self.mac.is_empty() { default_mac_for(uuid, index) } else { self.mac.clone() }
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
            Mode::Bridge if !crate::bridge::valid_name(&self.bridge) => {
                Err(format!("'{}' is not a bridge's name: 1 to 15 characters, no '/'", self.bridge))
            }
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
        // from_str_radix takes a leading '+', which QEMU does not.
        .map(|pair| (pair.len() == 2 && pair.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| u8::from_str_radix(pair, 16).ok()).flatten())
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

/// The MAC address card `index` has unless it was given one: the first card's is
/// [`default_mac`], the others' are of the uuid and the card's number, as stable and as apart.
#[must_use]
pub fn default_mac_for(uuid: &str, index: usize) -> String {
    if index == 0 { default_mac(uuid) } else { default_mac(&format!("{uuid}#{index}")) }
}

/// A MAC address for a card added at `index`: the first [`default_mac_for`] from `index` on
/// that none of `taken` is. A card keeps its address when cards before it go, so the plain
/// default of its new place may be taken.
#[must_use]
pub fn free_mac(uuid: &str, index: usize, taken: &[String]) -> String {
    // Of MAX_CARDS + 1 candidates at most MAX_CARDS are taken.
    (index..=index + MAX_CARDS)
        .map(|each| default_mac_for(uuid, each))
        .find(|mac| !taken.iter().any(|other| other.eq_ignore_ascii_case(mac)))
        .unwrap_or_default()
}

/// Checks a machine's cards together: their count, and what two of them cannot share - a forwarded
/// host port, a tunnel port, a MAC address. Each card's own values are [`Network::check`]'s.
///
/// # Errors
///
/// What is wrong, in words for the daemon's refusal.
pub fn check_cards(cards: &[Network], uuid: &str) -> Result<(), String> {
    if cards.len() > MAX_CARDS {
        return Err(format!("a machine has at most {MAX_CARDS} network cards"));
    }
    for (index, card) in cards.iter().enumerate() {
        if card.mode == Mode::None {
            return Err(format!("card {} has no mode: remove the card instead", index + 1));
        }
        card.check().map_err(|error| format!("card {}: {error}", index + 1))?;
    }
    let forwards: Vec<&Forward> = cards.iter().filter(|card| card.mode == Mode::Nat).flat_map(|card| &card.forwards).collect();
    for (index, forward) in forwards.iter().enumerate() {
        if forwards[..index].iter().any(|earlier| earlier.clashes(forward)) {
            return Err(format!("port {} is forwarded by two cards", forward.host_side()));
        }
    }
    let tunnels: Vec<u16> = cards.iter().filter(|card| card.mode == Mode::Tunnel).map(|card| card.tunnel_port).collect();
    if tunnels.iter().enumerate().any(|(index, port)| tunnels[..index].contains(port)) {
        return Err("two tunnels on one port".to_owned());
    }
    let macs: Vec<String> = cards.iter().enumerate().map(|(index, card)| card.mac_for(uuid, index)).collect();
    if macs.iter().enumerate().any(|(index, mac)| macs[..index].contains(mac)) {
        return Err("two cards with one MAC address".to_owned());
    }
    Ok(())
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

/// One network card on the bus: `(sssa(ssqq)sqssbbsy)`. `MachineNetworks` returns one a card with
/// the values in effect; `UpdateMachine`'s `networks` takes the cards as they are to be, the
/// effective values or empty ones for the defaults, and does not read `capture_file`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NetworkInfo {
    /// [`Mode::as_str`]: `nat`, `internal` or `tunnel`.
    pub mode: String,
    /// The card's model, [`Nic::as_str`]; empty in a change for the machine's `[hardware]` one.
    pub nic: String,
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
    /// The boot place, see [`crate::boot`].
    pub boot: u8,
    /// The host's bridge of a bridged card; empty for the other modes.
    pub bridge: String,
}

impl NetworkInfo {
    /// Card `index` of the machine `uuid` with the values in effect: `default_nic` is the machine's
    /// `[hardware]` model.
    #[must_use]
    pub fn of(card: &Network, uuid: &str, index: usize, default_nic: Nic, capture_file: String) -> Self {
        Self {
            mode: card.mode.as_str().to_owned(),
            nic: card.nic.unwrap_or(default_nic).as_str().to_owned(),
            nat_net: card.nat_net().to_owned(),
            forwards: card.forwards.clone(),
            internal: card.internal.clone(),
            tunnel_port: card.tunnel_port,
            tunnel_remote: card.tunnel_remote.clone(),
            mac: card.mac_for(uuid, index),
            link: card.link,
            capture: card.capture,
            capture_file,
            boot: card.boot,
            bridge: card.bridge.clone(),
        }
    }

    /// The card as `machine.toml` keeps it: a default value - slirp's network, the card's own
    /// default MAC address - kept empty, so it stays a default. Checked by [`Network::check`].
    ///
    /// # Errors
    ///
    /// What is wrong, in words for the daemon's refusal.
    pub fn to_card(&self, uuid: &str, index: usize) -> Result<Network, String> {
        let mode = Mode::parse(&self.mode).ok_or_else(|| format!("there is no network mode {}", self.mode))?;
        let nic = match self.nic.as_str() {
            "" => None,
            nic => Some(Nic::parse(nic).ok_or_else(|| format!("unknown network card '{nic}'"))?),
        };
        let nat_net = self.nat_net.trim();
        let mac = self.mac.trim();
        let mac = if mac.is_empty() {
            String::new()
        } else {
            let mac = parse_mac(mac).ok_or_else(|| format!("{mac} is not a MAC address of one card"))?;
            if mac == default_mac_for(uuid, index) { String::new() } else { mac }
        };
        let card = Network {
            mode,
            nic,
            nat_net: if nat_net == DEFAULT_NAT_NET { String::new() } else { nat_net.to_owned() },
            internal: self.internal.trim().to_owned(),
            bridge: if mode == Mode::Bridge { self.bridge.trim().to_owned() } else { String::new() },
            tunnel_port: self.tunnel_port,
            tunnel_remote: self.tunnel_remote.trim().to_owned(),
            mac,
            link: self.link,
            capture: self.capture,
            boot: self.boot,
            forwards: self.forwards.clone(),
        };
        card.check()?;
        Ok(card)
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{Forward, Mode, Network, NetworkInfo, check_cards, default_mac, default_mac_for, free_mac, guest_address, parse_mac, parse_net, parse_remote, valid_name};
    use crate::hardware::Nic;

    #[test]
    fn modes_cross_the_bus_as_their_names() {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.as_str()), Some(*mode));
        }
        assert_eq!(Mode::parse("bridge"), Some(Mode::Bridge));
        assert_eq!(Mode::parse("macvtap"), None);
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
        assert!(parse_mac("+2:54:00:ab:cd:01").is_none());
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

    #[test]
    fn cards_are_checked_together_and_cross_the_bus_both_ways() {
        let uuid = "3efd2718-b2ad-4ca2-b80e-43dd5b7deb2d";
        assert_eq!(default_mac_for(uuid, 0), default_mac(uuid));
        assert_ne!(default_mac_for(uuid, 1), default_mac_for(uuid, 2));
        // The second card went first: the one left has the address of place 1.
        assert_eq!(free_mac(uuid, 1, &[default_mac_for(uuid, 1).to_uppercase()]), default_mac_for(uuid, 2));
        assert_eq!(free_mac(uuid, 1, &[default_mac(uuid)]), default_mac_for(uuid, 1));
        let nat = |forward: &str| Network { forwards: vec![Forward::parse(forward).unwrap()], ..Network::default() };
        assert!(check_cards(&[nat("2222:22"), nat("udp:2222:53")], uuid).is_ok());
        assert!(check_cards(&[nat("2222:22"), nat("0.0.0.0:2222:80")], uuid).is_err());
        let own_mac = Network { mac: default_mac_for(uuid, 2), ..Network::default() };
        assert!(check_cards(&[Network::default(), own_mac], uuid).is_ok());
        let clash = Network { mac: default_mac(uuid), ..Network::default() };
        assert!(check_cards(&[Network::default(), clash], uuid).is_err());
        assert!(check_cards(&vec![Network::default(); 9], uuid).is_err());
        assert!(check_cards(&[Network { mode: Mode::None, ..Network::default() }], uuid).is_err());

        // The values in effect go out; their defaults come back empty.
        let card = Network { nic: Some(Nic::Pcnet), ..nat("2222:22") };
        let info = NetworkInfo::of(&card, uuid, 1, Nic::E1000e, "/x.pcap".into());
        assert_eq!((info.nic.as_str(), info.nat_net.as_str()), ("pcnet", "10.0.2.0/24"));
        assert_eq!(info.mac, default_mac_for(uuid, 1));
        assert_eq!(info.to_card(uuid, 1), Ok(card));
        let first = NetworkInfo::of(&Network::default(), uuid, 0, Nic::E1000e, String::new());
        assert_eq!(first.nic, "e1000e");
        assert_eq!(NetworkInfo { nic: String::new(), ..first }.to_card(uuid, 0), Ok(Network::default()));
        assert!(NetworkInfo { mode: "macvtap".into(), ..NetworkInfo::default() }.to_card(uuid, 0).is_err());
        // A bridged card needs its bridge, and keeps it only in that mode.
        assert!(NetworkInfo { mode: "bridge".into(), ..NetworkInfo::default() }.to_card(uuid, 0).is_err());
        let bridged = NetworkInfo { mode: "bridge".into(), bridge: " br0 ".into(), ..NetworkInfo::default() };
        assert_eq!(bridged.to_card(uuid, 0).map(|card| card.bridge), Ok("br0".to_owned()));
        let nat = NetworkInfo { mode: "nat".into(), bridge: "br0".into(), ..NetworkInfo::default() };
        assert_eq!(nat.to_card(uuid, 0).map(|card| card.bridge), Ok(String::new()));
    }
}
