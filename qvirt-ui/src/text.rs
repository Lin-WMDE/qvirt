// SPDX-License-Identifier: GPL-3.0-only

//! The text the windows show of machines, devices, disks, networks and the drivers image: the
//! lines of the Overview and the Hardware list, a machine's summary under its name, the names
//! and the hints of the Add menu, and the icon names of devices, which every icon theme of
//! freedesktop has.

use std::path::Path;

use qvirt_lib::folder::{self, FolderInfo, FolderState};
use qvirt_lib::hardware::{DiskBus, Nic};
use qvirt_lib::network::Mode;
use qvirt_lib::storage::DiskInfo;
use qvirt_lib::template;
use qvirt_lib::windows::{GuestFolders, GuestFoldersState};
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

/// What a device is called in the Hardware list; the ones there are several of are numbered.
pub fn device_name(device: Device, settings: &SettingsForm) -> String {
    let number = |index: usize| (index + 1).to_string();
    match device {
        Device::Disk(index) if settings.disks.len() > 1 => fl!("device-disk-n", number = number(index)),
        Device::Cd(index) if settings.cds.len() > 1 => fl!("device-cd-n", number = number(index)),
        Device::Network(card) if settings.networks.len() > 1 => fl!("device-network-n", number = number(card)),
        Device::Folder(index) if settings.folders.len() > 1 => fl!("device-folder-n", number = number(index)),
        Device::Memory => fl!("device-memory"),
        Device::Cpus => fl!("device-cpus"),
        Device::Disk(_) => fl!("device-disk"),
        Device::Cd(_) => fl!("device-cd"),
        Device::Network(_) => fl!("device-network"),
        Device::Folder(_) => fl!("device-folder"),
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
        NewDevice::Folder => fl!("device-folder"),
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
        NewDevice::Folder => fl!("device-folder-hint"),
        NewDevice::Tpm => fl!("device-tpm-hint"),
    }
}

#[must_use]
pub fn new_device_icon(device: NewDevice) -> &'static str {
    match device {
        NewDevice::Disk | NewDevice::Image => device_icon(Device::Disk(0)),
        NewDevice::Cd => device_icon(Device::Cd(0)),
        NewDevice::Network => device_icon(Device::Network(0)),
        NewDevice::Folder => device_icon(Device::Folder(0)),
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
        Device::Folder(_) => "folder-publicshare-symbolic",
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

/// The Overview's line of a shared folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLine {
    pub label: String,
    /// The folder's name in the guest, its directory and whether it is read-only.
    pub value: String,
    /// What is wrong with it, in the colour of a warning after the value.
    pub problem: Option<String>,
}

/// The Overview's lines of the shared folders, among the disks and the drives.
#[must_use]
pub fn folder_lines(folders: &[FolderInfo]) -> Vec<FolderLine> {
    folders
        .iter()
        .enumerate()
        .map(|(index, info)| {
            let label = if folders.len() > 1 { fl!("device-folder-n", number = (index + 1).to_string()) } else { fl!("device-folder") };
            let mut value = format!("{}, {}", info.tag, info.path);
            if info.read_only {
                value = format!("{value}, {}", fl!("read-only-mark"));
            }
            FolderLine { label, value, problem: folder_problem(info.state()) }
        })
        .collect()
}

/// The word for a folder the guest does not have or will not get; none while all is well.
#[must_use]
pub fn folder_problem(state: Option<FolderState>) -> Option<String> {
    match state {
        Some(FolderState::Missing) => Some(fl!("folder-missing")),
        Some(FolderState::Lost) => Some(fl!("folder-lost")),
        Some(FolderState::Ready | FolderState::Shared) | None => None,
    }
}

/// How a folder stands and what to do about it, for its page; `None` is a folder that is not the
/// machine's yet.
#[must_use]
pub fn folder_state(state: Option<FolderState>) -> String {
    match state {
        Some(FolderState::Ready) => fl!("folder-ready"),
        Some(FolderState::Shared) => fl!("folder-shared"),
        Some(FolderState::Missing) => fl!("folder-missing-why"),
        Some(FolderState::Lost) => fl!("folder-lost-why"),
        None => fl!("folder-new"),
    }
}

/// Who in a guest with [`folder_commands`] writes the folder, or reads a read-only one: the users
/// are a Linux guest's.
#[must_use]
pub fn folder_access(read_only: bool) -> String {
    if read_only { fl!("folder-readers") } else { fl!("folder-writers") }
}

/// What a guest of the template `os` does to get the folder `tag`: a label and the text to copy
/// into it, the command first. Nothing for a Windows guest, which has no such command, and for a
/// name that is not one yet.
#[must_use]
pub fn folder_commands(os: &str, tag: &str) -> Vec<(String, String)> {
    let windows = template::find(os).is_some_and(|template| template.family == template::Family::Windows);
    let tag = tag.trim();
    if windows || !folder::valid_tag(tag) {
        return Vec::new();
    }
    vec![(fl!("folder-command"), folder::mount_command(tag)), (fl!("folder-fstab"), folder::fstab_line(tag))]
}

/// What a folder's page says under `group-folder-windows` for a guest that is Windows
/// ([`qvirt_lib::windows::is_windows`]), in place of [`folder_commands`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsFolder {
    /// The folder's drive there, or why it has none and what to do.
    pub line: String,
    /// The line is about something the user is to put right.
    pub problem: bool,
    /// The button `folders-connect` does something: `ConnectFolders`.
    pub connect: bool,
}

/// How the folder `tag` stands in a Windows guest, by the answer to `GuestFolders` or its error in
/// words; `None` is an answer that has not come yet. A machine that does not run or is paused need
/// not be asked: its state is [`GuestFoldersState::Off`].
#[must_use]
pub fn windows_folder(answer: Option<&Result<GuestFolders, String>>, tag: &str) -> WindowsFolder {
    let guest = match answer {
        None => None,
        Some(Ok(guest)) => Some(guest),
        Some(Err(error)) => return WindowsFolder { line: error.clone(), problem: true, connect: true },
    };
    let state = guest.and_then(GuestFolders::state);
    let drive = guest.and_then(|guest| guest.drive(tag.trim()));
    let (line, problem) = match state {
        None => (fl!("folder-windows-asking"), false),
        Some(GuestFoldersState::Off | GuestFoldersState::Other) => (fl!("folder-windows-off"), false),
        Some(GuestFoldersState::Silent) => (fl!("folder-windows-silent"), true),
        Some(GuestFoldersState::NoTools) => (fl!("folder-windows-no-tools"), true),
        Some(GuestFoldersState::Connecting) => (fl!("folder-windows-connecting"), false),
        Some(GuestFoldersState::Restart) => (fl!("folder-windows-restart"), true),
        Some(GuestFoldersState::Unconnected | GuestFoldersState::Connected) => match drive {
            Some(drive) if drive.connected => (fl!("folder-windows-drive", drive = drive.drive.clone()), false),
            _ => (fl!("folder-windows-none"), true),
        },
    };
    WindowsFolder { line, problem, connect: state.is_some_and(GuestFoldersState::takes_connect) }
}

/// The text of the dialog on `FoldersChanged`, under the title `folder-lost-title`: which folders
/// of the machine `name` are lost and what to do. None while none is.
#[must_use]
pub fn folders_lost(name: &str, folders: &[FolderInfo]) -> Option<String> {
    let lost: Vec<&str> = folders.iter().filter(|info| info.state() == Some(FolderState::Lost)).map(|info| info.tag.as_str()).collect();
    (!lost.is_empty()).then(|| fl!("folder-lost-body", name = name.to_owned(), count = lost.len(), folders = lost.join(", ")))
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
        Device::Folder(index) => {
            let Some(folder) = settings.folders.get(index) else {
                return String::new();
            };
            let mut parts = vec![folder.tag.trim().to_owned()];
            if folder.read_only {
                parts.push(fl!("read-only-mark"));
            }
            parts.extend(folder_problem(settings.folder_state(index)));
            parts.join(", ")
        }
        Device::Video => names::video(settings.hardware.video).to_owned(),
        Device::Usb => names::usb(settings.hardware.usb).to_owned(),
        Device::Tpm => "swtpm".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::folder::{FolderInfo, FolderState};

    use qvirt_lib::windows::{FolderDrive, GuestFolders, GuestFoldersState};

    use super::{folder_commands, folder_lines, folders_lost, windows_folder};

    #[test]
    fn a_shared_folder_tells_what_is_wrong_and_what_to_do() {
        let folder = |tag: &str, read_only, state: FolderState| FolderInfo { path: format!("/srv/{tag}"), tag: tag.into(), read_only, state: state.as_str().into() };
        let one = folder_lines(&[folder("docs", false, FolderState::Shared)]);
        assert_eq!((one[0].value.as_str(), &one[0].problem), ("docs, /srv/docs", &None));
        let folders = [folder("docs", true, FolderState::Missing), folder("music", false, FolderState::Lost)];
        let two = folder_lines(&folders);
        assert!(two[0].value.starts_with("docs, /srv/docs, ") && two[0].label != two[1].label);
        assert!(two.iter().all(|line| line.problem.is_some()));
        // What to type into a Linux guest; a Windows one has no such command, a bad name none yet.
        let commands = folder_commands("linux", " docs ");
        assert_eq!(commands[0].1, qvirt_lib::folder::mount_command("docs"));
        assert_eq!(commands[1].1, qvirt_lib::folder::fstab_line("docs"));
        assert!(folder_commands("windows11", "docs").is_empty() && folder_commands("linux", "my docs").is_empty());
        // The page of a Windows guest: only one that can do it offers to connect.
        let drives = vec![FolderDrive { tag: "docs".into(), drive: "Z:".into(), connected: true }, FolderDrive { tag: "music".into(), drive: "Y:".into(), connected: false }];
        let guest = |state| Ok(GuestFolders::of(state, drives.clone()));
        let unconnected = guest(GuestFoldersState::Unconnected);
        let docs = windows_folder(Some(&unconnected), " docs ");
        assert!(docs.line.contains("Z:") && !docs.problem && docs.connect);
        let music = windows_folder(Some(&unconnected), "music");
        assert!(music.problem && music.connect && music == windows_folder(Some(&unconnected), "new"));
        assert!(!windows_folder(None, "docs").connect);
        let broken = windows_folder(Some(&Err("Windows did not list its drives".into())), "docs");
        assert!(broken.problem && broken.connect && broken.line.contains("drives"));
        for state in GuestFoldersState::ALL {
            let page = windows_folder(Some(&guest(*state)), "docs");
            assert_eq!(page.connect, state.takes_connect(), "{state:?}");
        }
        // The dialog names the lost folder alone.
        let text = folders_lost("alpine", &folders).unwrap();
        assert!(text.contains("alpine") && text.contains("music") && !text.contains("docs"), "{text}");
        assert_eq!(folders_lost("alpine", &folders[..1]), None);
    }
}
