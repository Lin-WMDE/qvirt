// SPDX-License-Identifier: GPL-3.0-only

//! The text the windows show of machines, devices, disks, networks and the drivers image: the
//! lines of the Overview and the Hardware list, a machine's summary under its name, the names
//! and the hints of the Add menu, and the icon names of devices, which every icon theme of
//! freedesktop has.

use std::path::Path;

use qvirt_lib::hardware::{DiskBus, Nic};
use qvirt_lib::network::Mode;
use qvirt_lib::storage::DiskInfo;
use qvirt_lib::template;
use qvirt_lib::{DriversStatus, MachineInfo, State};

use crate::settings::{Device, NewDevice, SettingsForm};
use crate::{fl, names, units};

/// The name of a state as the window shows it; a state this window does not know yet is
/// `unknown`.
pub fn state_name(state: Option<State>) -> String {
    match state {
        Some(State::Running) => fl!("state-running"),
        Some(State::Paused) => fl!("state-paused"),
        Some(State::Saved) => fl!("state-saved"),
        Some(State::Stopped) => fl!("state-stopped"),
        None => fl!("unknown"),
    }
}

#[must_use]
pub fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// What a device is called in the Hardware list and its Add menu; network cards are numbered
/// while there are `cards` > 1 of them.
pub fn device_name(device: Device, settings: &SettingsForm) -> String {
    let number = |index: usize| (index + 1).to_string();
    match device {
        Device::Disk(index) if settings.disks.len() > 1 => fl!("device-disk-n", number = number(index)),
        Device::Cd(index) if settings.cds.len() > 1 => fl!("device-cd-n", number = number(index)),
        Device::Network(card) if settings.networks.len() > 1 => fl!("device-network-n", number = number(card)),
        Device::Memory => fl!("device-memory"),
        Device::Cpus => fl!("device-cpus"),
        Device::Disk(_) => fl!("device-disk"),
        Device::Cd(_) => fl!("device-cd"),
        Device::Network(_) => fl!("device-network"),
        Device::Video => fl!("device-video"),
        Device::Usb => fl!("device-usb"),
        Device::Tpm => "TPM 2.0".to_owned(),
    }
}

/// What the Add menu calls a device it puts in.
pub fn new_device_name(device: NewDevice) -> String {
    match device {
        NewDevice::Disk => fl!("device-new-disk"),
        NewDevice::Image => fl!("device-image"),
        NewDevice::Cd => fl!("device-cd"),
        NewDevice::Network => fl!("device-network"),
        NewDevice::Tpm => "TPM 2.0".to_owned(),
    }
}

/// The line under a device in the Add menu.
pub fn new_device_hint(device: NewDevice) -> String {
    match device {
        NewDevice::Disk => fl!("device-new-disk-hint"),
        NewDevice::Image => fl!("device-image-hint"),
        NewDevice::Cd => fl!("device-cd-hint"),
        NewDevice::Network => fl!("device-network-hint"),
        NewDevice::Tpm => fl!("device-tpm-hint"),
    }
}

#[must_use]
pub fn new_device_icon(device: NewDevice) -> &'static str {
    match device {
        NewDevice::Disk | NewDevice::Image => device_icon(Device::Disk(0)),
        NewDevice::Cd => device_icon(Device::Cd(0)),
        NewDevice::Network => device_icon(Device::Network(0)),
        NewDevice::Tpm => device_icon(Device::Tpm),
    }
}

/// A device's symbolic icon from the theme.
#[must_use]
pub fn device_icon(device: Device) -> &'static str {
    match device {
        Device::Memory => "media-memory-symbolic",
        Device::Cpus => "computer-chip-symbolic",
        Device::Disk(_) => "drive-harddisk-symbolic",
        Device::Cd(_) => "media-optical-symbolic",
        Device::Network(_) => "network-wired-symbolic",
        Device::Video => "video-display-symbolic",
        Device::Usb => "drive-removable-media-usb-symbolic",
        Device::Tpm => "security-high-symbolic",
    }
}

/// The Overview's line of a disk: its size and what it takes on the host, its bus, the image's
/// name for one the machine was given, and whether it is read-only.
pub fn disk_line(disk: &DiskInfo) -> String {
    let mut parts = vec![if disk.size == 0 {
        fl!("unknown")
    } else {
        fl!("disk-usage", size = units::size(disk.size), used = units::size(disk.used))
    }];
    parts.push(DiskBus::parse(&disk.bus).map_or_else(|| disk.bus.clone(), |bus| names::disk_bus(bus).to_owned()));
    if !disk.own {
        parts.push(file_name(&disk.file));
    }
    if disk.read_only {
        parts.push(fl!("read-only-mark"));
    }
    parts.join(", ")
}

/// The lines of the Overview's devices that tell one network card under `label`: its model and
/// how it is plugged in, its forwards, its MAC address and where its traffic goes.
pub fn network_lines(info: &qvirt_lib::network::NetworkInfo, label: String, board: bool) -> Vec<(String, String)> {
    let mode = Mode::parse(&info.mode).unwrap_or_default();
    let mut summary = match mode {
        Mode::Nat => fl!("network-summary-nat", net = info.nat_net.clone()),
        Mode::Internal => fl!("network-summary-internal", name = info.internal.clone()),
        Mode::Bridge => fl!("network-summary-bridge", name = info.bridge.clone()),
        Mode::Tunnel => fl!("network-summary-tunnel", port = info.tunnel_port, remote = info.tunnel_remote.clone()),
        Mode::None => names::network_mode(mode),
    };
    if !info.link {
        summary = format!("{summary}, {}", fl!("network-unplugged"));
    }
    let nic = if board {
        names::BOARD_NIC.to_owned()
    } else {
        Nic::parse(&info.nic).map_or_else(|| info.nic.clone(), |nic| names::nic(nic).to_owned())
    };
    let mut lines = vec![(label, format!("{nic}, {summary}"))];
    if mode == Mode::Nat && !info.forwards.is_empty() {
        let forwards: Vec<String> = info
            .forwards
            .iter()
            .map(|forward| {
                format!(
                    "{} {}:{} -> {}",
                    forward.protocol.to_ascii_uppercase(),
                    forward.host_addr,
                    forward.host_port,
                    forward.guest_port
                )
            })
            .collect();
        lines.push((fl!("field-forwards"), forwards.join(", ")));
    }
    lines.push((fl!("field-mac"), info.mac.clone()));
    if info.capture {
        lines.push((fl!("field-capture-file"), info.capture_file.clone()));
    }
    lines
}

/// The line under a machine's name: its state and its system; the state alone when the system
/// is not one of the templates.
pub fn summary(machine: &MachineInfo) -> String {
    let state = state_name(machine.state());
    match template::find(&machine.os) {
        Some(template) => fl!("machine-summary", state = state, os = names::template(template)),
        None => state,
    }
}

/// Where the virtio-win image stands, in words.
pub fn drivers_text(status: Option<&qvirt_lib::DriversStatus>) -> String {
    use qvirt_lib::DriversState;
    let Some(status) = status else {
        return fl!("drivers-absent");
    };
    match status.state() {
        Some(DriversState::Ready) if !status.label.is_empty() => status.label.clone(),
        Some(DriversState::Ready) => "virtio-win".to_owned(),
        Some(DriversState::Downloading) if status.total > 0 => fl!(
            "drivers-downloading",
            done = units::size(status.done),
            total = units::size(status.total)
        ),
        Some(DriversState::Downloading) => fl!("drivers-downloading-unknown", done = units::size(status.done)),
        Some(DriversState::Failed) => fl!("drivers-failed"),
        Some(DriversState::Absent) | None => fl!("drivers-absent"),
    }
}

/// The name of the system a template id stands for.
pub fn os_name(os: &str) -> String {
    template::find(os).map_or_else(|| fl!("unknown"), names::template)
}

/// The line under a device's name in the Hardware list, from the fields; `drivers` is where the
/// virtio-win image stands, for the drivers drive.
pub fn device_detail(settings: &SettingsForm, device: Device, drivers: Option<&DriversStatus>) -> String {
    const MIB: u64 = 1024 * 1024;
    let number = |text: &str| text.trim().parse::<u64>().ok();
    match device {
        Device::Memory => number(&settings.memory_mib)
            .and_then(|mib| mib.checked_mul(MIB))
            .map_or_else(|| settings.memory_mib.clone(), units::size),
        Device::Cpus => settings.cpus.trim().to_owned(),
        Device::Disk(index) => {
            let Some(disk) = settings.disks.get(index) else {
                return String::new();
            };
            let mut parts = Vec::new();
            if disk.sized() {
                parts.push(number(&disk.size_gib).and_then(|gib| gib.checked_mul(1024 * MIB)).map_or_else(|| disk.size_gib.clone(), units::size));
            } else if disk.size > 0 {
                parts.push(units::size(disk.size));
            }
            parts.push(names::disk_bus(disk.bus).to_owned());
            if !disk.own {
                parts.extend(disk.file_name());
            }
            if disk.read_only {
                parts.push(fl!("read-only-mark"));
            }
            parts.join(", ")
        }
        Device::Cd(index) => match settings.cds.get(index) {
            Some(cd) if cd.drivers => drivers_text(drivers),
            Some(cd) => cd.iso.as_ref().map_or_else(
                || fl!("no-iso"),
                |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
            ),
            None => String::new(),
        },
        Device::Network(card) => {
            let Some(fields) = settings.networks.get(card) else {
                return String::new();
            };
            let mode = match fields.mode {
                Mode::Internal => fl!("network-summary-internal", name = fields.internal.trim().to_owned()),
                Mode::Bridge => fl!("network-summary-bridge", name = fields.bridge.clone()),
                mode => names::network_mode(mode),
            };
            format!("{}, {mode}", names::nic(fields.nic))
        }
        Device::Video => names::video(settings.hardware.video).to_owned(),
        Device::Usb => names::usb(settings.hardware.usb).to_owned(),
        Device::Tpm => "swtpm".to_owned(),
    }
}
