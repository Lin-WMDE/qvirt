// SPDX-License-Identifier: GPL-3.0-only

//! What the QVirt daemon and its front ends written in Rust share: where the daemon sits on
//! the session bus, the proxy of its interface and the types that cross it. Taking them from
//! one place makes a change to the interface that one side misses fail to compile. A front end
//! in another language reads the same interface from the daemon's introspection data.
//!
//! Also here, for every front end: machine groups and the order a list shows them in
//! ([`group`]); for every front end that draws a machine's screen: the key table ([`keymap`]),
//! the screen buffer ([`framebuffer`]) and, with the `display` feature, the client of QEMU's
//! D-Bus display ([`display`]).

pub mod agent;
pub mod boot;
pub mod bridge;
pub mod folder;
pub mod framebuffer;
pub mod group;
pub mod hardware;
pub mod icons;
pub mod input;
pub mod iso;
pub mod keymap;
pub mod network;
pub mod ova;
pub mod ovf;
pub mod snapshot;
pub mod stats;
pub mod storage;
pub mod swap;
pub mod template;
pub mod usb;
pub mod vbox;
pub mod windows;

#[cfg(feature = "display")]
pub mod display;

use serde::{Deserialize, Serialize};
use zbus::{DeserializeDict, SerializeDict, Type};

/// The daemon's well-known name on the session bus.
pub const BUS_NAME: &str = "fun.wmde.QVirtd";
/// The object that carries the manager interface.
pub const OBJECT_PATH: &str = "/fun/wmde/QVirtd";
/// The manager interface. The number is its version: an incompatible change gets a new one.
pub const INTERFACE: &str = "fun.wmde.QVirt.Manager1";


/// What a machine is doing. On the bus it is the string of [`State::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No QEMU and nothing saved: the next start boots the guest.
    Stopped,
    Running,
    /// QEMU holds the guest and its memory, but the guest does not run.
    Paused,
    /// No QEMU; the guest's memory is in a file, and the next start goes on from it.
    Saved,
}

impl State {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Saved => "saved",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "stopped" => Some(Self::Stopped),
            "running" => Some(Self::Running),
            "paused" => Some(Self::Paused),
            "saved" => Some(Self::Saved),
            _ => None,
        }
    }

    /// A QEMU process holds the machine: it has a screen, a load and a monitor.
    #[must_use]
    pub fn alive(self) -> bool {
        matches!(self, Self::Running | Self::Paused)
    }
}

/// One machine as `ListMachines` returns it: `(ssssss)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineInfo {
    pub uuid: String,
    pub name: String,
    /// [`State::as_str`]
    pub state: String,
    /// The group's name, see [`group`]; empty for no group.
    pub group: String,
    /// The template's id, see [`template`]; empty for a machine made before templates.
    pub os: String,
    /// The icon the machine wears, one of [`icons::ICONS`].
    pub icon: String,
}

/// What `CreateMachine` takes besides the name and the template: `a{sv}`. What is missing comes
/// from the template; a key the daemon does not know is refused, so a typo is no silent default.
/// The hardware keys carry the strings of [`hardware`].
#[derive(Clone, Debug, Default, PartialEq, Eq, SerializeDict, DeserializeDict, Type)]
#[zbus(signature = "a{sv}", deny_unknown_fields)]
pub struct CreateOptions {
    /// A group name as [`group::normalize`] takes it; missing or empty for no group.
    pub group: Option<String>,
    /// An absolute path of an installation image.
    pub iso: Option<String>,
    /// An absolute path of a system ready to boot, a disk image as `.img` or `.img.xz`: the
    /// machine's first disk is made of it instead of empty, as large as `disk_gib` at least. A
    /// board's machine is made of one alone.
    pub image: Option<String>,
    pub disk_gib: Option<u32>,
    pub memory_mib: Option<u32>,
    pub cpus: Option<u32>,
    /// [`hardware::Firmware`]
    pub firmware: Option<String>,
    /// [`hardware::DiskBus`]
    pub disk_bus: Option<String>,
    /// [`hardware::Nic`]
    pub nic: Option<String>,
    /// [`hardware::Video`]
    pub video: Option<String>,
    /// [`hardware::Usb`]
    pub usb: Option<String>,
    pub tpm: Option<bool>,
    /// The virtio-win drivers drive, see [`hardware::Hardware::drivers`].
    pub drivers: Option<bool>,
}

/// What `ImportMachine` takes besides the settings file: `a{sv}`, every key optional; a key the
/// daemon does not know is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, SerializeDict, DeserializeDict, Type)]
#[zbus(signature = "a{sv}", deny_unknown_fields)]
pub struct ImportOptions {
    /// The machine's name; VirtualBox's when missing, made free with a number when taken.
    pub name: Option<String>,
    /// A group name as [`group::normalize`] takes it; VirtualBox's first group when missing.
    pub group: Option<String>,
    /// The machine runs on VirtualBox's own disks, with no copy: QVirt and VirtualBox share them
    /// and must not run the machine both. Without it every disk is copied into qcow2.
    pub link: Option<bool>,
    /// The files of the host the caller allows the import to read and the directories it may share
    /// with the guest, absolute: the import is refused when it would take another
    /// (`ImportPlan::sources`), as when the settings file changed since it was inspected.
    pub sources: Option<Vec<String>>,
    /// The host address every port forward of the machine listens on, in place of
    /// VirtualBox's (an empty one there is every address); checked as a forward's address is.
    pub forward_addr: Option<String>,
    /// False: every card VirtualBox bridges comes on NAT, its cable as it was, instead of joining
    /// a bridge of the host (`vbox::NOTE_BRIDGE_OFF`). Missing is true.
    pub bridges: Option<bool>,
    /// False: VirtualBox's shared folders stay behind (`vbox::NOTE_SHARED_FOLDERS`). Missing is
    /// true; an appliance's always stay.
    pub folders: Option<bool>,
}

/// What `UpdateMachine` changes: `a{sv}`. A missing key leaves its value as it is; a key the
/// daemon does not know is refused. What may change depends on the machine's state: a stopped
/// machine takes everything, a running or paused one `name`, `group`, `icon`, of `cds` the image
/// in each drive and of `networks` the forwards, the cable and the recording of each card, and
/// what the guest agent does (`sync_time`, `agent_shutdown`), a saved one the same but the
/// images. The system stays what the machine was made as.
#[derive(Clone, Debug, Default, PartialEq, Eq, SerializeDict, DeserializeDict, Type)]
#[zbus(signature = "a{sv}", deny_unknown_fields)]
pub struct MachineChanges {
    pub name: Option<String>,
    /// A group name as [`group::normalize`] takes it; empty takes the machine out of any group.
    pub group: Option<String>,
    /// One of [`icons::ICONS`].
    pub icon: Option<String>,
    pub memory_mib: Option<u32>,
    pub cpus: Option<u32>,
    /// [`hardware::Firmware`]
    pub firmware: Option<String>,
    /// [`hardware::DiskBus`]: the machine's bus, the first disk's. `disks` names it too: its
    /// first disk's bus is the one that counts.
    pub disk_bus: Option<String>,
    /// [`hardware::Nic`]
    pub nic: Option<String>,
    /// [`hardware::Video`]
    pub video: Option<String>,
    /// [`hardware::Usb`]
    pub usb: Option<String>,
    pub tpm: Option<bool>,
    /// [`hardware::Clock`].
    pub clock: Option<String>,
    /// The Hyper-V enlightenments, see [`hardware::Hardware::hyperv`].
    pub hyperv: Option<bool>,
    /// The guest agent sets the guest's clock after a restore and a pause, see
    /// [`agent::AgentUse::sync_time`].
    pub sync_time: Option<bool>,
    /// `Shutdown` asks the guest agent first, see [`agent::AgentUse::shutdown`].
    pub agent_shutdown: Option<bool>,
    /// The guest's screen follows the size of its window, where the video adapter can; any
    /// state takes it.
    pub fit_screen: Option<bool>,
    /// Every disk as it is to be, in order, replacing the ones there are, see
    /// [`storage::DiskInfo`]. A disk left out stays on the host: one QVirt made stays in the
    /// machine's directory until the machine goes.
    pub disks: Option<Vec<storage::DiskInfo>>,
    /// Every CD drive as it is to be, in order, replacing the ones there are, see
    /// [`storage::CdInfo`].
    pub cds: Option<Vec<storage::CdInfo>>,
    /// Every network card as it is to be, in order, replacing the ones there are; an empty list
    /// leaves the machine without a network. See [`network::NetworkInfo::to_card`].
    pub networks: Option<Vec<network::NetworkInfo>>,
    /// Every shared folder as it is to be, in order, replacing the ones there are, see
    /// [`folder::FolderInfo`]; what is in a directory left out stays as it is.
    pub folders: Option<Vec<folder::FolderInfo>>,
}

impl MachineChanges {
    /// Something a QEMU that runs cannot take: the memory, the processors, the disks, the
    /// hardware or the shared folders. The CD drives and the network cards say it by what changes in them.
    #[must_use]
    pub fn needs_stopped(&self) -> bool {
        self.memory_mib.is_some()
            || self.cpus.is_some()
            || self.disks.is_some()
            || self.firmware.is_some()
            || self.disk_bus.is_some()
            || self.nic.is_some()
            || self.video.is_some()
            || self.usb.is_some()
            || self.tpm.is_some()
            || self.clock.is_some()
            || self.hyperv.is_some()
            || self.folders.is_some()
    }
}

/// What `MachineDetails` returns: `(suuttssssssssssbbsbbbb)`.
// reason: a structure of the bus, flat by design: its switches go as booleans.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineDetails {
    pub group: String,
    pub cpus: u32,
    pub memory_mib: u32,
    /// The first disk's size as the guest sees it, in bytes; 0 if it could not be read or the
    /// machine has no disk. Every disk: `MachineStorage`.
    pub disk_bytes: u64,
    /// What the first disk takes on the host, in bytes; 0 if it could not be read.
    pub disk_used_bytes: u64,
    /// The image in the first CD drive, or empty.
    pub iso: String,
    /// The versioned machine type, `pc-q35-11.1`.
    pub machine_type: String,
    /// The UEFI code file; empty for a BIOS machine.
    pub firmware: String,
    pub arch: String,
    /// The template's id, see [`template`]; empty for a machine made before templates.
    pub os: String,
    /// The strings of [`hardware`]: firmware, disk bus, network card, video, USB.
    pub boot: String,
    pub disk_bus: String,
    pub nic: String,
    pub video: String,
    pub usb: String,
    pub tpm: bool,
    /// The machine has a drivers drive, see [`storage::Cd::drivers`].
    pub drivers: bool,
    /// [`hardware::Clock`].
    pub clock: String,
    /// The Hyper-V enlightenments a Windows guest gets under KVM.
    pub hyperv: bool,
    /// What the guest agent does for the machine, see [`agent::AgentUse`].
    pub sync_time: bool,
    pub agent_shutdown: bool,
    /// The guest's screen follows the size of its window; on unless switched off.
    pub fit_screen: bool,
}

/// What the guest agent of a running machine said: `(bsas)`. A guest without an agent, or with
/// one that does not answer, has `agent` false and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct GuestInfo {
    pub agent: bool,
    /// The guest's host name.
    pub hostname: String,
    /// The guest's addresses, IPv4 before IPv6, without loopback and link-local ones.
    pub addresses: Vec<String>,
}

/// How a program the guest agent started stands (`GuestExecStatus`): `(bxxayaybb)`. Until it
/// exits, `exited` is false and nothing else is filled in; the agent forgets the program once it
/// has said that it exited.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct GuestExecStatus {
    pub exited: bool,
    /// The exit code of a program that exited by itself; 0 otherwise.
    pub exit_code: i64,
    /// The signal that ended it; 0 when none did.
    pub signal: i64,
    /// What it wrote to its standard output and standard error, as far as the agent kept it.
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// The agent kept only the beginning of the output.
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Where the virtio-win image stands. On the bus it is the string of [`DriversState::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriversState {
    /// Not downloaded, and no download under way.
    Absent,
    Downloading,
    Ready,
    /// The last download failed; [`DriversStatus::error`] says why.
    Failed,
}

impl DriversState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Downloading => "downloading",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "absent" => Some(Self::Absent),
            "downloading" => Some(Self::Downloading),
            "ready" => Some(Self::Ready),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// What `DriversStatus` returns: `(sttss)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DriversStatus {
    /// [`DriversState::as_str`]
    pub state: String,
    /// Bytes downloaded so far, while downloading.
    pub done: u64,
    /// The image's size, once the server said it; 0 before.
    pub total: u64,
    /// The image's volume label once it is there, `virtio-win-0.1.285`.
    pub label: String,
    /// Why the last download failed.
    pub error: String,
}

impl DriversStatus {
    #[must_use]
    pub fn state(&self) -> Option<DriversState> {
        DriversState::parse(&self.state)
    }
}

impl MachineInfo {
    #[must_use]
    pub fn state(&self) -> Option<State> {
        State::parse(&self.state)
    }
}

/// What went wrong, for a person: the daemon's own message when it refused a call.
#[must_use]
pub fn describe(error: &zbus::Error) -> String {
    match error {
        // An answer of another shape or a method the other side lacks: the two sides were built
        // apart, and a front end says so in its own words.
        zbus::Error::SignatureMismatch(..) => OUTDATED.to_owned(),
        zbus::Error::FDO(error) if matches!(**error, zbus::fdo::Error::UnknownMethod(_)) => OUTDATED.to_owned(),
        zbus::Error::MethodError(_, Some(detail), _) => detail.clone(),
        // zbus turns the standard org.freedesktop.DBus.Error.* replies into this.
        zbus::Error::FDO(error) => zbus::DBusError::description(error.as_ref())
            .map_or_else(|| error.to_string(), str::to_owned),
        other => other.to_string(),
    }
}

/// Whether a call failed by the user's own doing, as [`ManagerProxy::attach_usb`] does when its
/// password window is closed or the machine is turned off under it: a window says nothing of what
/// the user has just done.
#[must_use]
pub fn is_by_user(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::FDO(error) if matches!(**error, zbus::fdo::Error::AccessDenied(_)))
}

/// The build of the daemon and the front ends: the package's version, which `PKGBUILD` hands the
/// build in `QVIRT_BUILD`, else the crate's own. The daemon answers `Version` with it; a front end
/// of another build may not speak the same interface.
pub const BUILD: &str = match option_env!("QVIRT_BUILD") {
    Some(build) => build,
    None => env!("CARGO_PKG_VERSION"),
};

/// What [`describe`] gives for an answer of another shape or a method the other side lacks: a
/// front end and a daemon of different builds.
pub const OUTDATED: &str = "QVirt and its daemon are of different builds";

// The macro takes literals only, so the three values above are spelled out again here; the
// test below keeps the two copies in step.
#[zbus::proxy(
    interface = "fun.wmde.QVirt.Manager1",
    default_service = "fun.wmde.QVirtd",
    default_path = "/fun/wmde/QVirtd"
)]
pub trait Manager {
    /// The daemon's build, see [`BUILD`].
    fn version(&self) -> zbus::Result<String>;

    /// Every machine of the user, sorted by name.
    fn list_machines(&self) -> zbus::Result<Vec<MachineInfo>>;

    /// What the overview of a machine shows.
    fn machine_details(&self, uuid: &str) -> zbus::Result<MachineDetails>;

    /// A reading of a running machine's load, see [`stats`].
    fn machine_stats(&self, uuid: &str) -> zbus::Result<stats::MachineStats>;

    /// The machine's network cards in order, see [`network::NetworkInfo`]; none for a machine
    /// without a network.
    fn machine_networks(&self, uuid: &str) -> zbus::Result<Vec<network::NetworkInfo>>;

    /// The machine's disks and CD drives in order, see [`storage::Storage`].
    fn machine_storage(&self, uuid: &str) -> zbus::Result<storage::Storage>;

    /// The machine's shared folders in order, and how each stands, see [`folder::FolderInfo`].
    fn machine_folders(&self, uuid: &str) -> zbus::Result<Vec<folder::FolderInfo>>;

    /// How the shared folders of a machine stand in its guest, if that is Windows, see
    /// [`windows::GuestFolders`]. It asks the guest, which takes a second or a few.
    fn guest_folders(&self, uuid: &str) -> zbus::Result<windows::GuestFolders>;

    /// Gives every shared folder of a running machine a drive in its Windows guest, by the guest
    /// agent: installs `WinFsp` there unless it is installed and makes the services the drives come
    /// from, those of folders the machine no longer has going. It ends when the drives are there,
    /// which with `WinFsp` to download and install takes a minute or a few. Done over, it goes on
    /// where it was broken off; the folders of a machine that change are connected by it anew.
    fn connect_folders(&self, uuid: &str) -> zbus::Result<windows::GuestFolders>;

    /// What the devices of a running or paused machine did, see [`stats::DeviceActivity`]: its
    /// disks together, its CD drives together, its drivers drive if it has one and its network
    /// cards together if it has any.
    fn device_activity(&self, uuid: &str) -> zbus::Result<Vec<stats::DeviceActivity>>;

    /// Creates a machine for the template `os` (see [`template`]) and returns its uuid; the
    /// options override the template.
    fn create_machine(&self, name: &str, os: &str, options: CreateOptions) -> zbus::Result<String>;

    /// What importing the VirtualBox machine of the settings file `path` (`.vbox`) makes, and
    /// what does not come along; see [`vbox`].
    fn inspect_import(&self, path: &str) -> zbus::Result<vbox::ImportPlan>;

    /// Imports the VirtualBox machine of the settings file `path` and returns the new machine's
    /// uuid; see [`ImportOptions`].
    fn import_machine(&self, path: &str, options: ImportOptions) -> zbus::Result<String>;

    /// Changes a machine, see [`MachineChanges`].
    fn update_machine(&self, uuid: &str, changes: MachineChanges) -> zbus::Result<()>;

    /// Moves a machine to another group; the empty name takes it out of any.
    fn set_group(&self, uuid: &str, group: &str) -> zbus::Result<()>;

    /// The last `lines` lines of the journal of the machine's QEMU unit.
    fn log(&self, uuid: &str, lines: u32) -> zbus::Result<Vec<String>>;

    /// Deletes a stopped or saved machine with its disk.
    fn delete_machine(&self, uuid: &str) -> zbus::Result<()>;

    /// Boots a stopped machine, or brings a saved one back where it was.
    fn start(&self, uuid: &str) -> zbus::Result<()>;

    /// Freezes a running guest; QEMU keeps it in memory.
    fn pause(&self, uuid: &str) -> zbus::Result<()>;

    /// Resets a running or paused machine, as its reset button would.
    fn reset(&self, uuid: &str) -> zbus::Result<()>;

    /// Lets a paused guest go on.
    fn resume(&self, uuid: &str) -> zbus::Result<()>;

    /// Writes a running or paused guest's memory to a file and ends QEMU; the machine is
    /// then saved.
    fn save_state(&self, uuid: &str) -> zbus::Result<()>;

    /// Throws away a saved machine's memory: the next start boots the guest.
    fn discard_state(&self, uuid: &str) -> zbus::Result<()>;

    /// The machine's snapshots, see [`snapshot::Snapshots`].
    fn machine_snapshots(&self, uuid: &str) -> zbus::Result<snapshot::Snapshots>;

    /// The cards, the shared folders, the disks and the CD drives the machine has again once it
    /// goes back to the snapshot `id`, see [`snapshot::SnapshotSettings`].
    fn snapshot_settings(&self, uuid: &str, id: &str) -> zbus::Result<snapshot::SnapshotSettings>;

    /// Takes a snapshot of a machine, in the state it is in, and returns the snapshot's id. `name`
    /// is no other snapshot's of the machine. A guest that runs stands meanwhile, which takes as
    /// long as writing its memory does. [`snapshot::obstacle`] says which machine has none.
    fn create_snapshot(&self, uuid: &str, name: &str) -> zbus::Result<String>;

    /// Goes back to the snapshot `id`: the machine's disks, settings and memory are what they were
    /// then, and what they are now is lost. The machine keeps its name, group and icon. One
    /// that runs is turned off for it and goes on running from a snapshot with memory; otherwise
    /// it is stopped or saved then, as the snapshot was taken.
    fn restore_snapshot(&self, uuid: &str, id: &str) -> zbus::Result<()>;

    /// Deletes the snapshot `id`; the ones taken after it go on from its parent. The machine's
    /// present state and the other snapshots stay as they are.
    fn delete_snapshot(&self, uuid: &str, id: &str) -> zbus::Result<()>;

    /// The USB devices plugged into the host, in the order of their ports, see
    /// [`usb::HostDevice`].
    fn host_usb(&self) -> zbus::Result<Vec<usb::HostDevice>>;

    /// The USB devices the machine is given whenever they are plugged in, and how each stands, see
    /// [`usb::MachineDevice`].
    fn machine_usb(&self, uuid: &str) -> zbus::Result<Vec<usb::MachineDevice>>;

    /// Gives the machine the device in the host's `port` now, if it has a QEMU, and from now on
    /// whenever it is plugged in. The user may be asked for a password: the call returns once the
    /// guest has the device. A file system of it that the user has mounted is unmounted. A failure
    /// by the user's own doing is told by [`is_by_user`].
    fn attach_usb(&self, uuid: &str, port: &str) -> zbus::Result<()>;

    /// Takes the device away from the machine, for good. `port` and `id` are those of its
    /// [`usb::MachineDevice`].
    fn detach_usb(&self, uuid: &str, port: &str, id: &str) -> zbus::Result<()>;

    /// Asks the guest to power off, as the power button does.
    fn shutdown(&self, uuid: &str) -> zbus::Result<()>;

    /// Stops a running or paused machine at once, as pulling the plug does.
    fn power_off(&self, uuid: &str) -> zbus::Result<()>;

    /// A socket for QEMU's D-Bus display of a running or paused machine, see [`display`].
    fn open_display(&self, uuid: &str) -> zbus::Result<zbus::OwnedFd>;

    /// The screen of a saved machine as it was saved, in PNG; empty when there is none.
    fn machine_screenshot(&self, uuid: &str) -> zbus::Result<Vec<u8>>;

    /// What the guest agent of a running or paused machine says, see [`GuestInfo`].
    fn guest_info(&self, uuid: &str) -> zbus::Result<GuestInfo>;

    /// The screen of a machine with a QEMU as it is now, in PNG.
    fn capture_screen(&self, uuid: &str) -> zbus::Result<Vec<u8>>;

    /// Presses chords on a running machine's keyboard, one after another: the keys of each in
    /// order, let go in reverse. Keys are named as [`keymap::key`] takes them. A key that is held
    /// ([`ManagerProxy::hold`]) stays down through a chord it is in.
    fn send_keys(&self, uuid: &str, chords: &[Vec<String>]) -> zbus::Result<()>;

    /// Clicks `button` (`left`, `middle`, `right`) `count` times (1 to 3) at a point of a running
    /// machine's screen, in its pixels as [`ManagerProxy::capture_screen`] shows them.
    fn click(&self, uuid: &str, x: u32, y: u32, button: &str, count: u32) -> zbus::Result<()>;

    /// Leads the pointer to a point of a running machine's screen, in the pixels of
    /// [`ManagerProxy::capture_screen`], and leaves it there. With a mouse button held
    /// ([`ManagerProxy::hold`]) it goes there as in [`ManagerProxy::drag`], for half a second.
    fn move_pointer(&self, uuid: &str, x: u32, y: u32) -> zbus::Result<()>;

    /// Drags from one point of a running machine's screen to another with `button` (one of
    /// [`input::BUTTONS`]): presses it at `from`, leads the pointer to `to` for `duration`
    /// milliseconds (100 to 10000, [`input::DRAG_MS`] as a rule) and lets go there.
    fn drag(&self, uuid: &str, from: (u32, u32), to: (u32, u32), button: &str, duration: u32) -> zbus::Result<()>;

    /// Turns the mouse wheel `count` clicks (1 to 100) `up` or `down` at a point of a running
    /// machine's screen.
    fn scroll(&self, uuid: &str, x: u32, y: u32, direction: &str, count: u32) -> zbus::Result<()>;

    /// Presses keys, then mouse buttons where the pointer is, and leaves them down for the input
    /// that follows, whichever client gives it. One that is held already stays as it is. They are
    /// let go of by [`ManagerProxy::release`] and [`ManagerProxy::release_all`]; by the daemon
    /// after [`input::HELD_FOR`] without a sign of a client, before the machine is paused, reset,
    /// saved, shut down or has a snapshot taken and, with `tied`, once the client that pressed
    /// them has left the bus.
    fn hold(&self, uuid: &str, keys: &[String], buttons: &[String], tied: bool) -> zbus::Result<()>;

    /// Lets go of what [`ManagerProxy::hold`] holds; what is not held is a refusal.
    fn release(&self, uuid: &str, keys: &[String], buttons: &[String]) -> zbus::Result<()>;

    /// Lets go of everything [`ManagerProxy::hold`] holds, if anything.
    fn release_all(&self, uuid: &str) -> zbus::Result<()>;

    /// What is held down in a machine with a QEMU now, and what the silence let go of since the
    /// last such question, see [`input::HeldInput`]. For a client that works the machine, not for
    /// one that watches it: the question keeps what is held down for [`input::HELD_FOR`] more.
    fn held_input(&self, uuid: &str) -> zbus::Result<input::HeldInput>;

    /// Starts a program in the guest by its agent, with `input` on its standard input, and
    /// returns its process id there; [`ManagerProxy::guest_exec_status`] follows it.
    fn guest_exec(&self, uuid: &str, path: &str, args: &[String], input: &[u8]) -> zbus::Result<i64>;

    /// How the program `pid` started by [`ManagerProxy::guest_exec`] stands, see [`GuestExecStatus`].
    fn guest_exec_status(&self, uuid: &str, pid: i64) -> zbus::Result<GuestExecStatus>;

    /// At most `length` bytes (16 MiB) of a file in the guest from `offset` on, and whether they
    /// reach its end.
    fn guest_read_file(&self, uuid: &str, path: &str, offset: u64, length: u32) -> zbus::Result<(Vec<u8>, bool)>;

    /// Writes `data` (16 MiB at most) to a file in the guest, made anew or, with `append`, added
    /// to its end.
    fn guest_write_file(&self, uuid: &str, path: &str, data: &[u8], append: bool) -> zbus::Result<()>;

    /// Where the virtio-win image stands, see [`DriversStatus`].
    fn drivers_status(&self) -> zbus::Result<DriversStatus>;

    /// The host's bridges a card can join, QEMU's helper and what its ACL file allows.
    fn host_bridges(&self) -> zbus::Result<bridge::Bridges>;

    /// Starts downloading the virtio-win image, unless it is there or on its way.
    fn download_drivers(&self) -> zbus::Result<()>;

    /// A machine started, paused, went on, was saved or stopped; `state` is a
    /// [`State::as_str`].
    #[zbus(signal)]
    fn state_changed(&self, uuid: &str, state: &str) -> zbus::Result<()>;

    /// A machine was created, deleted or moved to another group.
    #[zbus(signal)]
    fn machines_changed(&self) -> zbus::Result<()>;

    /// A shared folder of a running machine was lost, see [`folder::FolderState::Lost`]; the
    /// folders' other states follow from the machine's.
    #[zbus(signal)]
    fn folders_changed(&self, uuid: &str) -> zbus::Result<()>;

    /// [`ManagerProxy::connect_folders`] of the machine began or ended, whoever asked for it.
    #[zbus(signal)]
    fn guest_folders_changed(&self, uuid: &str) -> zbus::Result<()>;

    /// A snapshot of the machine was taken or deleted, or the machine went back to one.
    #[zbus(signal)]
    fn snapshots_changed(&self, uuid: &str) -> zbus::Result<()>;

    /// A USB device was plugged into the host or unplugged, or how one stands with a machine
    /// changed: `HostUsb` and `MachineUsb` say how.
    #[zbus(signal)]
    fn usb_changed(&self) -> zbus::Result<()>;

    /// The virtio-win image's state or download progress changed; at most once a second.
    #[zbus(signal)]
    fn drivers_changed(&self) -> zbus::Result<()>;

    /// How far `ImportMachine` of the settings file `path` has copied the disks: `done` bytes of
    /// `total`; 0 first and `total` last, a few times a second, none with `link`.
    #[zbus(signal)]
    fn import_progress(&self, path: &str, done: u64, total: u64) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_guest_program_s_status_crosses_the_bus_as_documented() {
        use zbus::zvariant::Type;
        assert_eq!(super::GuestExecStatus::SIGNATURE.to_string(), "(bxxayaybb)");
    }

    use super::{BUS_NAME, DriversState, INTERFACE, ManagerProxy, OBJECT_PATH, OUTDATED, State, describe, is_by_user};
    use zbus::proxy::Defaults;

    #[test]
    fn the_proxy_addresses_the_daemon() {
        assert_eq!(ManagerProxy::INTERFACE.as_ref().map(zbus::names::InterfaceName::as_str), Some(INTERFACE));
        assert_eq!(ManagerProxy::DESTINATION.as_ref().map(zbus::names::BusName::as_str), Some(BUS_NAME));
        assert_eq!(ManagerProxy::PATH.as_ref().map(zbus::ObjectPath::as_str), Some(OBJECT_PATH));
    }

    #[test]
    fn a_daemon_of_another_build_reads_as_outdated() {
        let unknown = zbus::Error::FDO(Box::new(zbus::fdo::Error::UnknownMethod("MachineNetwork".into())));
        assert_eq!(describe(&unknown), OUTDATED);
        let mismatch = zbus::Error::SignatureMismatch(zbus::Signature::try_from("(su)").unwrap(), "(sub)".into());
        assert_eq!(describe(&mismatch), OUTDATED);
        let refused = zbus::Error::FDO(Box::new(zbus::fdo::Error::Failed("the machine is running".into())));
        assert_eq!(describe(&refused), "the machine is running");
        assert!(!is_by_user(&refused));
        let closed = zbus::Error::FDO(Box::new(zbus::fdo::Error::AccessDenied("no password was given".into())));
        assert!(is_by_user(&closed));
        assert_eq!(describe(&closed), "no password was given");
    }

    #[test]
    fn states_cross_the_bus_as_their_names() {
        for state in [State::Stopped, State::Running, State::Paused, State::Saved] {
            assert_eq!(State::parse(state.as_str()), Some(state));
        }
        assert_eq!(State::parse("suspended"), None);
    }

    #[test]
    fn drivers_states_cross_the_bus_as_their_names() {
        for state in [DriversState::Absent, DriversState::Downloading, DriversState::Ready, DriversState::Failed] {
            assert_eq!(DriversState::parse(state.as_str()), Some(state));
        }
        assert_eq!(DriversState::parse("paused"), None);
    }

    #[test]
    fn only_running_and_paused_machines_have_a_qemu() {
        assert!(State::Running.alive() && State::Paused.alive());
        assert!(!State::Stopped.alive() && !State::Saved.alive());
    }
}
