// SPDX-License-Identifier: GPL-3.0-only

//! The Settings section: the selected machine's name, group, icon, image, memory, processors,
//! disk, hardware and network as fields, and what of them changed, for `UpdateMachine`.

use std::path::PathBuf;

use qvirt_lib::hardware::{Conflict, Hardware, Nic};
use qvirt_lib::network::{self, Forward, Mode, Network, NetworkInfo};
use qvirt_lib::{MachineChanges, MachineDetails};

use crate::names;

const GIB: u64 = 1024 * 1024 * 1024;

/// What the machine has, to compare the fields with and to go back to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Machine {
    name: String,
    group: String,
    icon: String,
    iso: Option<PathBuf>,
    memory_mib: u32,
    cpus: u32,
    disk_gib: u32,
    hardware: Hardware,
    networks: Vec<NetworkFields>,
}

/// A port forward as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForwardRow {
    pub udp: bool,
    pub host_addr: String,
    pub host_port: String,
    pub guest_port: String,
}

impl ForwardRow {
    fn of(forward: &Forward) -> Self {
        Self {
            udp: forward.protocol == "udp",
            host_addr: forward.host_addr.clone(),
            host_port: forward.host_port.to_string(),
            guest_port: forward.guest_port.to_string(),
        }
    }

    /// The rule, or `None` while a field does not make one.
    fn forward(&self) -> Option<Forward> {
        let forward = Forward {
            protocol: if self.udp { "udp" } else { "tcp" }.to_owned(),
            host_addr: self.host_addr.trim().to_owned(),
            host_port: self.host_port.trim().parse().ok()?,
            guest_port: self.guest_port.trim().parse().ok()?,
        };
        forward.is_valid().then_some(forward)
    }
}

/// One network card as fields: the values `MachineNetworks` gives, the numbers as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFields {
    pub mode: Mode,
    pub nic: Nic,
    pub nat_net: String,
    pub forwards: Vec<ForwardRow>,
    pub internal: String,
    pub tunnel_port: String,
    pub tunnel_remote: String,
    /// Empty for the machine's own default address.
    pub mac: String,
    pub link: bool,
    pub capture: bool,
}

impl NetworkFields {
    fn of(info: &NetworkInfo) -> Self {
        Self {
            mode: Mode::parse(&info.mode).unwrap_or_default(),
            nic: Nic::parse(&info.nic).unwrap_or_default(),
            nat_net: info.nat_net.clone(),
            forwards: info.forwards.iter().map(ForwardRow::of).collect(),
            internal: info.internal.clone(),
            tunnel_port: if info.tunnel_port == 0 { String::new() } else { info.tunnel_port.to_string() },
            tunnel_remote: info.tunnel_remote.clone(),
            mac: info.mac.clone(),
            link: info.link,
            capture: info.capture,
        }
    }

    /// The card as `UpdateMachine` takes it, or `None` while a port or a forward is not a value.
    fn info(&self) -> Option<NetworkInfo> {
        let tunnel_port = match self.tunnel_port.trim() {
            "" => 0,
            port => port.parse().ok()?,
        };
        Some(NetworkInfo {
            mode: self.mode.as_str().to_owned(),
            nic: self.nic.as_str().to_owned(),
            nat_net: self.nat_net.trim().to_owned(),
            forwards: self.forwards.iter().map(ForwardRow::forward).collect::<Option<_>>()?,
            internal: self.internal.trim().to_owned(),
            tunnel_port,
            tunnel_remote: self.tunnel_remote.trim().to_owned(),
            mac: self.mac.trim().to_owned(),
            link: self.link,
            capture: self.capture,
            capture_file: String::new(),
        })
    }
}

/// One change to a card's fields.
#[derive(Clone, Debug)]
pub enum NetworkEdit {
    /// A position in `Mode::ALL`.
    Mode(usize),
    /// A position in `Nic::ALL`.
    Nic(usize),
    NatNet(String),
    Internal(String),
    TunnelPort(String),
    TunnelRemote(String),
    Mac(String),
    Link(bool),
    Capture(bool),
    AddForward,
    RemoveForward(usize),
    /// The rule's protocol: 0 is TCP, 1 UDP.
    ForwardProtocol(usize, usize),
    ForwardAddr(usize, String),
    ForwardHostPort(usize, String),
    ForwardGuestPort(usize, String),
}

impl NetworkEdit {
    pub fn apply(self, fields: &mut NetworkFields) {
        match self {
            Self::Mode(index) => {
                if let Some(mode) = Mode::ALL.get(index) {
                    fields.mode = *mode;
                }
            }
            Self::Nic(index) => {
                if let Some(nic) = Nic::ALL.get(index) {
                    fields.nic = *nic;
                }
            }
            Self::NatNet(text) => fields.nat_net = text,
            Self::Internal(text) => fields.internal = text,
            Self::TunnelPort(text) => fields.tunnel_port = text,
            Self::TunnelRemote(text) => fields.tunnel_remote = text,
            Self::Mac(text) => fields.mac = text,
            Self::Link(on) => fields.link = on,
            Self::Capture(on) => fields.capture = on,
            // A new rule listens on the host alone; the ports are for the user to give.
            Self::AddForward => fields.forwards.push(ForwardRow {
                host_addr: "127.0.0.1".to_owned(),
                ..ForwardRow::default()
            }),
            Self::RemoveForward(index) => {
                if index < fields.forwards.len() {
                    fields.forwards.remove(index);
                }
            }
            Self::ForwardProtocol(index, protocol) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.udp = protocol == 1;
                }
            }
            Self::ForwardAddr(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.host_addr = text;
                }
            }
            Self::ForwardHostPort(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.host_port = text;
                }
            }
            Self::ForwardGuestPort(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.guest_port = text;
                }
            }
        }
    }
}

/// A device of the Hardware section's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Memory,
    Cpus,
    Disk,
    Cd,
    /// The virtio-win drivers drive.
    Drivers,
    /// The network card of this position, from 0.
    Network(usize),
    Video,
    Usb,
    Tpm,
}

impl Device {
    /// A device the machine may have or not: the network cards, the drivers drive, the TPM; it
    /// always has the others.
    pub fn optional(self) -> bool {
        matches!(self, Device::Network(_) | Device::Drivers | Device::Tpm)
    }
}

pub struct SettingsForm {
    /// The machine the fields are of.
    pub uuid: String,
    pub name: String,
    /// As typed; `qvirt_lib::group::normalize` decides what it means.
    pub group: String,
    /// One of `qvirt_lib::icons::ICONS`.
    pub icon: String,
    pub iso: Option<PathBuf>,
    pub memory_mib: String,
    pub cpus: String,
    pub disk_gib: String,
    pub hardware: Hardware,
    /// The network cards in order.
    pub networks: Vec<NetworkFields>,
    /// Where each card of the machine records its traffic.
    pub capture_files: Vec<String>,
    /// `UpdateMachine` is under way.
    pub busy: bool,
    /// The icon popup is open.
    pub icon_picker: bool,
    /// The Hardware section's Add menu is open.
    pub device_menu: bool,
    machine: Machine,
}

/// Why the fields cannot be applied as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// A number field is not a positive whole number.
    Number,
    /// The disk would shrink.
    Shrink,
    /// The group has a control character or is too long.
    Group,
    Conflict(Conflict),
    /// A field of the network makes no value, or the values do not hold together
    /// (`Network::check`).
    Network,
}

impl SettingsForm {
    /// The fields of a machine; `name` and `icon` come from the list, the cards from
    /// `MachineNetworks`, the rest from its details.
    pub fn new(uuid: String, name: String, icon: String, details: &MachineDetails, networks: &[NetworkInfo]) -> Self {
        let machine = Machine {
            name,
            group: details.group.clone(),
            icon,
            iso: (!details.iso.is_empty()).then(|| PathBuf::from(&details.iso)),
            memory_mib: details.memory_mib,
            cpus: details.cpus,
            disk_gib: u32::try_from(details.disk_bytes.div_ceil(GIB)).unwrap_or(u32::MAX),
            hardware: names::details_hardware(details),
            networks: networks.iter().map(NetworkFields::of).collect(),
        };
        let mut settings = Self {
            uuid,
            name: String::new(),
            group: String::new(),
            icon: String::new(),
            iso: None,
            memory_mib: String::new(),
            cpus: String::new(),
            disk_gib: String::new(),
            hardware: Hardware::default(),
            networks: machine.networks.clone(),
            capture_files: networks.iter().map(|info| info.capture_file.clone()).collect(),
            busy: false,
            icon_picker: false,
            device_menu: false,
            machine,
        };
        settings.reset();
        settings
    }

    /// The fields back to what the machine has.
    pub fn reset(&mut self) {
        let machine = &self.machine;
        self.name.clone_from(&machine.name);
        self.group.clone_from(&machine.group);
        self.icon.clone_from(&machine.icon);
        self.iso.clone_from(&machine.iso);
        self.memory_mib = machine.memory_mib.to_string();
        self.cpus = machine.cpus.to_string();
        self.disk_gib = machine.disk_gib.to_string();
        self.hardware = machine.hardware;
        self.networks.clone_from(&machine.networks);
    }

    /// What differs from the machine, or why the fields cannot go as they are. Nothing that
    /// differs is an empty set of changes.
    pub fn changes(&self) -> Result<MachineChanges, Invalid> {
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or(Invalid::Number);
        let machine = &self.machine;
        let memory_mib = number(&self.memory_mib)?;
        let cpus = number(&self.cpus)?;
        let disk_gib = number(&self.disk_gib)?;
        if disk_gib < machine.disk_gib {
            return Err(Invalid::Shrink);
        }
        if let Some(conflict) = self.hardware.conflict() {
            return Err(Invalid::Conflict(conflict));
        }
        let group = qvirt_lib::group::normalize(&self.group).map_err(|_| Invalid::Group)?;
        let mut changes = MachineChanges::default();
        let name = self.name.trim();
        if name != machine.name {
            changes.name = Some(name.to_owned());
        }
        if group != machine.group {
            changes.group = Some(group);
        }
        if self.icon != machine.icon {
            changes.icon = Some(self.icon.clone());
        }
        if self.iso != machine.iso {
            changes.iso = Some(self.iso.as_ref().map(|iso| iso.to_string_lossy().into_owned()).unwrap_or_default());
        }
        changes.memory_mib = (memory_mib != machine.memory_mib).then_some(memory_mib);
        changes.cpus = (cpus != machine.cpus).then_some(cpus);
        changes.disk_gib = (disk_gib != machine.disk_gib).then_some(disk_gib);
        let (new, old) = (self.hardware, machine.hardware);
        changes.firmware = (new.firmware != old.firmware).then(|| new.firmware.as_str().to_owned());
        changes.disk_bus = (new.disk_bus != old.disk_bus).then(|| new.disk_bus.as_str().to_owned());
        changes.nic = (new.nic != old.nic).then(|| new.nic.as_str().to_owned());
        changes.video = (new.video != old.video).then(|| new.video.as_str().to_owned());
        changes.usb = (new.usb != old.usb).then(|| new.usb.as_str().to_owned());
        changes.tpm = (new.tpm != old.tpm).then_some(new.tpm);
        changes.drivers = (new.drivers != old.drivers).then_some(new.drivers);
        changes.clock = (new.clock != old.clock).then(|| new.clock.as_str().to_owned());
        changes.hyperv = (new.hyperv != old.hyperv).then_some(new.hyperv);
        self.network_changes(&mut changes)?;
        Ok(changes)
    }

    /// The network's part of `changes`: every card, when one of them differs. The cards are
    /// checked as the daemon checks them; a MAC address left empty is the card's own default.
    fn network_changes(&self, changes: &mut MachineChanges) -> Result<(), Invalid> {
        let infos: Vec<NetworkInfo> = self.networks.iter().map(NetworkFields::info).collect::<Option<_>>().ok_or(Invalid::Network)?;
        let cards: Vec<Network> = infos
            .iter()
            .enumerate()
            .map(|(index, info)| info.to_card(&self.uuid, index))
            .collect::<Result<_, _>>()
            .map_err(|_| Invalid::Network)?;
        network::check_cards(&cards, &self.uuid).map_err(|_| Invalid::Network)?;
        let before: Vec<NetworkInfo> = self.machine.networks.iter().filter_map(NetworkFields::info).collect();
        if infos != before {
            changes.networks = Some(infos);
        }
        Ok(())
    }

    /// The machine's devices as the fields have them, in the list's order: a device added or
    /// removed in the fields shows before it is applied.
    pub fn devices(&self) -> Vec<Device> {
        [
            Device::Memory,
            Device::Cpus,
            Device::Disk,
            Device::Cd,
            Device::Drivers,
        ]
        .into_iter()
        .chain((0..self.networks.len()).map(Device::Network))
        .chain([Device::Video, Device::Usb, Device::Tpm])
        .filter(|device| self.has(*device))
        .collect()
    }

    pub fn has(&self, device: Device) -> bool {
        match device {
            Device::Drivers => self.hardware.drivers,
            Device::Network(index) => index < self.networks.len(),
            Device::Tpm => self.hardware.tpm,
            _ => true,
        }
    }

    /// What the Add menu offers, in its order: another network card while there are fewer than
    /// `MAX_CARDS`, the drivers drive and the TPM while there are none.
    pub fn addable(&self) -> Vec<Device> {
        let mut addable = Vec::new();
        if self.networks.len() < network::MAX_CARDS {
            addable.push(Device::Network(self.networks.len()));
        }
        addable.extend([Device::Drivers, Device::Tpm].into_iter().filter(|device| !self.has(*device)));
        addable
    }

    /// Puts an optional device in: a network card after the others, on NAT with the machine's
    /// model and a MAC address of its own that no other card has, so it keeps it when cards
    /// before it go; the drivers drive; a TPM.
    pub fn add(&mut self, device: Device) {
        match device {
            Device::Drivers => self.hardware.drivers = true,
            Device::Network(_) if self.networks.len() < network::MAX_CARDS => {
                let taken: Vec<String> = self.networks.iter().map(|card| card.mac.to_ascii_lowercase()).collect();
                // Of MAX_CARDS + 1 candidates at most MAX_CARDS are taken.
                let first = self.networks.len();
                let mac = (first..=first + network::MAX_CARDS)
                    .map(|index| network::default_mac_for(&self.uuid, index))
                    .find(|mac| !taken.contains(mac))
                    .unwrap_or_default();
                self.networks.push(NetworkFields {
                    mode: Mode::Nat,
                    nic: self.hardware.nic,
                    nat_net: network::DEFAULT_NAT_NET.to_owned(),
                    forwards: Vec::new(),
                    internal: String::new(),
                    tunnel_port: String::new(),
                    tunnel_remote: String::new(),
                    mac,
                    link: true,
                    capture: false,
                });
            }
            Device::Tpm => self.hardware.tpm = true,
            _ => {}
        }
    }

    /// Takes an optional device out; the cards after a removed one move up a place.
    pub fn remove(&mut self, device: Device) {
        match device {
            Device::Drivers => self.hardware.drivers = false,
            Device::Network(index) if index < self.networks.len() => {
                self.networks.remove(index);
            }
            Device::Tpm => self.hardware.tpm = false,
            _ => {}
        }
    }

    /// Some field differs from the machine.
    pub fn dirty(&self) -> bool {
        self.changes().map_or(true, |changes| changes != MachineChanges::default())
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::DiskBus;
    use qvirt_lib::network::{Forward, NetworkInfo, default_mac};
    use qvirt_lib::{MachineChanges, MachineDetails};

    use super::{Device, Invalid, NetworkEdit, SettingsForm};

    fn network() -> NetworkInfo {
        NetworkInfo {
            mode: "nat".into(),
            nic: "virtio".into(),
            nat_net: "10.0.2.0/24".into(),
            forwards: vec![Forward::parse("2222:22").unwrap()],
            mac: default_mac("u"),
            link: true,
            ..NetworkInfo::default()
        }
    }

    fn details() -> MachineDetails {
        MachineDetails {
            group: String::new(),
            cpus: 2,
            memory_mib: 2048,
            disk_bytes: 20 * 1024 * 1024 * 1024,
            disk_used_bytes: 0,
            iso: "/home/u/alpine.iso".into(),
            machine_type: "pc-q35-11.1".into(),
            firmware: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
            arch: "x86_64".into(),
            os: "alpine".into(),
            boot: "uefi".into(),
            disk_bus: "virtio".into(),
            nic: "virtio".into(),
            video: "virtio".into(),
            usb: "xhci".into(),
            tpm: false,
            drivers: false,
            clock: "utc".into(),
            hyperv: false,
        }
    }

    #[test]
    fn only_what_differs_is_sent() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "distributor-logo".into(), &details(), &[network()]);
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        assert!(!settings.dirty());
        settings.memory_mib = "4096".into();
        settings.iso = None;
        settings.name = " beta ".into();
        settings.icon = "windows".into();
        settings.group = " Servers ".into();
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                name: Some("beta".into()),
                group: Some("Servers".into()),
                icon: Some("windows".into()),
                memory_mib: Some(4096),
                iso: Some(String::new()),
                ..MachineChanges::default()
            })
        );
        settings.reset();
        assert!(!settings.dirty());
    }

    #[test]
    fn a_disk_does_not_shrink_and_uefi_needs_no_ide() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &[network()]);
        settings.disk_gib = "10".into();
        assert_eq!(settings.changes(), Err(Invalid::Shrink));
        settings.disk_gib = "20".into();
        settings.hardware.disk_bus = DiskBus::Ide;
        assert!(matches!(settings.changes(), Err(Invalid::Conflict(_))));
        settings.disk_gib = "lots".into();
        assert_eq!(settings.changes(), Err(Invalid::Number));
    }

    #[test]
    fn the_network_sends_what_differs_and_checks_it() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &[network()]);
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        let card = |settings: &mut SettingsForm, edit: NetworkEdit| edit.apply(&mut settings.networks[0]);
        card(&mut settings, NetworkEdit::AddForward);
        // A new rule waits for its ports.
        assert_eq!(settings.changes(), Err(Invalid::Network));
        card(&mut settings, NetworkEdit::ForwardHostPort(1, "3389".into()));
        card(&mut settings, NetworkEdit::ForwardGuestPort(1, "3389".into()));
        card(&mut settings, NetworkEdit::ForwardProtocol(1, 1));
        card(&mut settings, NetworkEdit::Link(false));
        let sent = settings.changes().unwrap().networks.unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].forwards, [Forward::parse("2222:22").unwrap(), Forward::parse("udp:3389:3389").unwrap()]);
        assert!(!sent[0].link);
        // A second rule on the same port is refused, as the daemon refuses it.
        card(&mut settings, NetworkEdit::ForwardProtocol(1, 0));
        card(&mut settings, NetworkEdit::ForwardHostPort(1, "2222".into()));
        assert_eq!(settings.changes(), Err(Invalid::Network));
        settings.reset();

        // The internal network needs a name; the model and the MAC address go as typed.
        card(&mut settings, NetworkEdit::Mode(1));
        assert_eq!(settings.changes(), Err(Invalid::Network));
        card(&mut settings, NetworkEdit::Internal(" lab ".into()));
        card(&mut settings, NetworkEdit::Nic(4));
        card(&mut settings, NetworkEdit::Mac("52:54:00:AA:BB:CC".into()));
        let sent = settings.changes().unwrap().networks.unwrap();
        assert_eq!((sent[0].mode.as_str(), sent[0].internal.as_str(), sent[0].nic.as_str()), ("internal", "lab", "pcnet"));
        assert_eq!(sent[0].mac, "52:54:00:AA:BB:CC");
        assert_eq!(settings.changes().map(|changes| changes.tpm), Ok(None));
    }

    #[test]
    fn optional_devices_come_and_go_in_the_fields() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &[network()]);
        assert_eq!(
            settings.devices(),
            [Device::Memory, Device::Cpus, Device::Disk, Device::Cd, Device::Network(0), Device::Video, Device::Usb]
        );
        assert_eq!(settings.addable(), [Device::Network(1), Device::Drivers, Device::Tpm]);
        settings.add(Device::Tpm);
        settings.add(Device::Drivers);
        settings.add(Device::Network(1));
        // The new card is NAT with the machine's model and a MAC address the first does not have.
        let second = &settings.networks[1];
        assert_eq!((second.mode, second.nic), (qvirt_lib::network::Mode::Nat, qvirt_lib::hardware::Nic::Virtio));
        assert_ne!(second.mac, settings.networks[0].mac);
        assert_eq!(settings.addable(), [Device::Network(2)]);
        let changes = settings.changes().unwrap();
        assert_eq!((changes.tpm, changes.drivers), (Some(true), Some(true)));
        assert_eq!(changes.networks.map(|cards| cards.len()), Some(2));
        // The first card goes; the second moves up and keeps its MAC address.
        let mac = settings.networks[1].mac.clone();
        settings.remove(Device::Network(0));
        assert_eq!(settings.networks.len(), 1);
        assert_eq!(settings.networks[0].mac, mac);
        settings.remove(Device::Network(0));
        assert_eq!(settings.changes().unwrap().networks, Some(Vec::new()));
        // A device every machine has cannot go.
        settings.remove(Device::Disk);
        assert!(settings.devices().contains(&Device::Disk));
    }
}
