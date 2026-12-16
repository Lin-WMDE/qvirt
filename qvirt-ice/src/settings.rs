// SPDX-License-Identifier: GPL-3.0-only

//! The Settings section: the selected machine's name, group, icon, image, memory, processors,
//! disk, hardware and network as fields, and what of them changed, for `UpdateMachine`.

use std::path::PathBuf;

use qvirt_lib::hardware::{Conflict, Hardware};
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
    network: NetworkFields,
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

/// The network as fields: the values `MachineNetwork` gives, the numbers as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFields {
    pub mode: Mode,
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
}

/// One change to the network fields.
#[derive(Clone, Debug)]
pub enum NetworkEdit {
    /// A position in `Mode::ALL`.
    Mode(usize),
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
    Network,
    Video,
    Usb,
    Tpm,
}

impl Device {
    /// The devices a machine may have or not, in the order the Add menu lists them; it always
    /// has the others.
    pub const OPTIONAL: [Device; 3] = [Device::Network, Device::Drivers, Device::Tpm];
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
    pub network: NetworkFields,
    /// Where the traffic goes while it is recorded.
    pub capture_file: String,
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
    /// The fields of a machine; `name` and `icon` come from the list, the network from
    /// `MachineNetwork`, the rest from its details.
    pub fn new(uuid: String, name: String, icon: String, details: &MachineDetails, network: &NetworkInfo) -> Self {
        let machine = Machine {
            name,
            group: details.group.clone(),
            icon,
            iso: (!details.iso.is_empty()).then(|| PathBuf::from(&details.iso)),
            memory_mib: details.memory_mib,
            cpus: details.cpus,
            disk_gib: u32::try_from(details.disk_bytes.div_ceil(GIB)).unwrap_or(u32::MAX),
            hardware: names::details_hardware(details),
            network: NetworkFields::of(network),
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
            network: machine.network.clone(),
            capture_file: network.capture_file.clone(),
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
        self.network = machine.network.clone();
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

    /// The network's part of `changes`. The fields are checked as the daemon checks them; a MAC
    /// address left empty is the machine's own default.
    fn network_changes(&self, changes: &mut MachineChanges) -> Result<(), Invalid> {
        let (new, old) = (&self.network, &self.machine.network);
        let forwards: Vec<Forward> = new.forwards.iter().map(ForwardRow::forward).collect::<Option<_>>().ok_or(Invalid::Network)?;
        let tunnel_port = match new.tunnel_port.trim() {
            "" => 0,
            port => port.parse().map_err(|_| Invalid::Network)?,
        };
        let mac = new.mac.trim();
        let mac = if mac.is_empty() {
            network::default_mac(&self.uuid)
        } else {
            network::parse_mac(mac).ok_or(Invalid::Network)?
        };
        let checked = Network {
            mode: new.mode,
            nat_net: new.nat_net.trim().to_owned(),
            forwards: forwards.clone(),
            internal: new.internal.trim().to_owned(),
            tunnel_port,
            tunnel_remote: new.tunnel_remote.trim().to_owned(),
            mac: mac.clone(),
            link: new.link,
            capture: new.capture,
        };
        checked.check().map_err(|_| Invalid::Network)?;
        let old_forwards: Vec<Forward> = old.forwards.iter().filter_map(ForwardRow::forward).collect();
        changes.network = (new.mode != old.mode).then(|| new.mode.as_str().to_owned());
        changes.nat_net = (checked.nat_net != old.nat_net).then(|| checked.nat_net.clone());
        changes.forwards = (forwards != old_forwards).then_some(forwards);
        changes.internal = (checked.internal != old.internal).then(|| checked.internal.clone());
        changes.tunnel_port = (new.tunnel_port.trim() != old.tunnel_port).then_some(tunnel_port);
        changes.tunnel_remote = (checked.tunnel_remote != old.tunnel_remote).then(|| checked.tunnel_remote.clone());
        changes.mac = (mac != old.mac).then(|| if mac == network::default_mac(&self.uuid) { String::new() } else { mac });
        changes.link = (new.link != old.link).then_some(new.link);
        changes.capture = (new.capture != old.capture).then_some(new.capture);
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
            Device::Network,
            Device::Video,
            Device::Usb,
            Device::Tpm,
        ]
        .into_iter()
        .filter(|device| self.has(*device))
        .collect()
    }

    pub fn has(&self, device: Device) -> bool {
        match device {
            Device::Drivers => self.hardware.drivers,
            Device::Network => self.network.mode != Mode::None,
            Device::Tpm => self.hardware.tpm,
            _ => true,
        }
    }

    /// Puts an optional device in: a network card on NAT, the drivers drive, a TPM.
    pub fn add(&mut self, device: Device) {
        match device {
            Device::Drivers => self.hardware.drivers = true,
            Device::Network if self.network.mode == Mode::None => self.network.mode = Mode::Nat,
            Device::Tpm => self.hardware.tpm = true,
            _ => {}
        }
    }

    /// Takes an optional device out; the network card's other values stay for when it comes back.
    pub fn remove(&mut self, device: Device) {
        match device {
            Device::Drivers => self.hardware.drivers = false,
            Device::Network => self.network.mode = Mode::None,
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
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "distributor-logo".into(), &details(), &network());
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
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &network());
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
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &network());
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        NetworkEdit::AddForward.apply(&mut settings.network);
        // A new rule waits for its ports.
        assert_eq!(settings.changes(), Err(Invalid::Network));
        NetworkEdit::ForwardHostPort(1, "3389".into()).apply(&mut settings.network);
        NetworkEdit::ForwardGuestPort(1, "3389".into()).apply(&mut settings.network);
        NetworkEdit::ForwardProtocol(1, 1).apply(&mut settings.network);
        NetworkEdit::Link(false).apply(&mut settings.network);
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                forwards: Some(vec![Forward::parse("2222:22").unwrap(), Forward::parse("udp:3389:3389").unwrap()]),
                link: Some(false),
                ..MachineChanges::default()
            })
        );
        // A second rule on the same port is refused, as the daemon refuses it.
        NetworkEdit::ForwardProtocol(1, 0).apply(&mut settings.network);
        NetworkEdit::ForwardHostPort(1, "2222".into()).apply(&mut settings.network);
        assert_eq!(settings.changes(), Err(Invalid::Network));
        settings.reset();

        // The internal network needs a name; the MAC address emptied is the machine's own again.
        NetworkEdit::Mode(1).apply(&mut settings.network);
        assert_eq!(settings.changes(), Err(Invalid::Network));
        NetworkEdit::Internal(" lab ".into()).apply(&mut settings.network);
        NetworkEdit::Mac(String::new()).apply(&mut settings.network);
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                network: Some("internal".into()),
                internal: Some("lab".into()),
                ..MachineChanges::default()
            })
        );
        NetworkEdit::Mac("52:54:00:AA:BB:CC".into()).apply(&mut settings.network);
        assert_eq!(settings.changes().map(|changes| changes.mac), Ok(Some("52:54:00:aa:bb:cc".into())));
        NetworkEdit::RemoveForward(0).apply(&mut settings.network);
        assert_eq!(settings.changes().map(|changes| changes.forwards), Ok(Some(Vec::new())));
    }

    #[test]
    fn optional_devices_come_and_go_in_the_fields() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &network());
        let all = settings.devices();
        assert!(!all.contains(&Device::Drivers) && !all.contains(&Device::Tpm) && all.contains(&Device::Network));
        settings.add(Device::Tpm);
        settings.add(Device::Drivers);
        settings.remove(Device::Network);
        assert_eq!(
            settings.devices(),
            [Device::Memory, Device::Cpus, Device::Disk, Device::Cd, Device::Drivers, Device::Video, Device::Usb, Device::Tpm]
        );
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                tpm: Some(true),
                drivers: Some(true),
                network: Some("none".into()),
                ..MachineChanges::default()
            })
        );
        // The card comes back on NAT, its forwards kept.
        settings.add(Device::Network);
        assert_eq!(settings.changes().map(|changes| (changes.network, changes.forwards)), Ok((None, None)));
        // A device every machine has cannot go.
        settings.remove(Device::Disk);
        assert!(settings.devices().contains(&Device::Disk));
    }
}
