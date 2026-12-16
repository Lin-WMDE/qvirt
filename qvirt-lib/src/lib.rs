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

pub mod framebuffer;
pub mod group;
pub mod hardware;
pub mod icons;
pub mod iso;
pub mod keymap;
pub mod network;
pub mod stats;
pub mod template;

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

/// What `UpdateMachine` changes: `a{sv}`. A missing key leaves its value as it is; a key the
/// daemon does not know is refused. What may change depends on the machine's state: a stopped
/// machine takes everything, a running or paused one `name`, `group`, `icon`, `iso`, `forwards`,
/// `link` and `capture`, a saved one the same but `iso`. The system stays what the machine was
/// made as.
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
    /// The disk's new size; it only grows.
    pub disk_gib: Option<u32>,
    /// An absolute path of an image; empty takes the image out.
    pub iso: Option<String>,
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
    /// [`hardware::Clock`].
    pub clock: Option<String>,
    /// The Hyper-V enlightenments, see [`hardware::Hardware::hyperv`].
    pub hyperv: Option<bool>,
    /// [`network::Mode`].
    pub network: Option<String>,
    /// The NAT network, `A.B.C.D/N`; empty for slirp's own.
    pub nat_net: Option<String>,
    /// Every port forward of the NAT, replacing the ones there were; taken while the machine
    /// runs too.
    pub forwards: Option<Vec<network::Forward>>,
    /// The internal network's name.
    pub internal: Option<String>,
    pub tunnel_port: Option<u16>,
    /// The tunnel's remote end, `HOST:PORT`.
    pub tunnel_remote: Option<String>,
    /// The card's MAC address; empty for the machine's own default.
    pub mac: Option<String>,
    /// The cable is in; taken while the machine runs too.
    pub link: Option<bool>,
    /// The card's traffic is recorded; taken while the machine runs too.
    pub capture: Option<bool>,
}

impl MachineChanges {
    /// Something a QEMU that runs cannot take: the memory, the processors, the disk or the
    /// hardware.
    #[must_use]
    pub fn needs_stopped(&self) -> bool {
        self.memory_mib.is_some()
            || self.cpus.is_some()
            || self.disk_gib.is_some()
            || self.firmware.is_some()
            || self.disk_bus.is_some()
            || self.nic.is_some()
            || self.video.is_some()
            || self.usb.is_some()
            || self.tpm.is_some()
            || self.drivers.is_some()
            || self.clock.is_some()
            || self.hyperv.is_some()
            || self.network.is_some()
            || self.nat_net.is_some()
            || self.internal.is_some()
            || self.tunnel_port.is_some()
            || self.tunnel_remote.is_some()
            || self.mac.is_some()
    }
}

/// What `MachineDetails` returns: `(suuttssssssssssbbsb)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineDetails {
    pub group: String,
    pub cpus: u32,
    pub memory_mib: u32,
    /// The disk's size as the guest sees it, in bytes; 0 if it could not be read.
    pub disk_bytes: u64,
    /// What the disk takes on the host, in bytes; 0 if it could not be read.
    pub disk_used_bytes: u64,
    /// The ISO's path, or empty.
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
    /// The machine has the virtio-win drivers drive.
    pub drivers: bool,
    /// [`hardware::Clock`].
    pub clock: String,
    /// The Hyper-V enlightenments a Windows guest gets under KVM.
    pub hyperv: bool,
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

    /// How the machine is networked, see [`network::NetworkInfo`].
    fn machine_network(&self, uuid: &str) -> zbus::Result<network::NetworkInfo>;

    /// The requests each drive of a running or paused machine served, see
    /// [`stats::DriveActivity`]: the disk, the CD drive and the drivers drive if it has one.
    fn drive_activity(&self, uuid: &str) -> zbus::Result<Vec<stats::DriveActivity>>;

    /// Creates a machine for the template `os` (see [`template`]) and returns its uuid; the
    /// options override the template.
    fn create_machine(&self, name: &str, os: &str, options: CreateOptions) -> zbus::Result<String>;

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

    /// Lets a paused guest go on.
    fn resume(&self, uuid: &str) -> zbus::Result<()>;

    /// Writes a running or paused guest's memory to a file and ends QEMU; the machine is
    /// then saved.
    fn save_state(&self, uuid: &str) -> zbus::Result<()>;

    /// Throws away a saved machine's memory: the next start boots the guest.
    fn discard_state(&self, uuid: &str) -> zbus::Result<()>;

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

    /// Where the virtio-win image stands, see [`DriversStatus`].
    fn drivers_status(&self) -> zbus::Result<DriversStatus>;

    /// Starts downloading the virtio-win image, unless it is there or on its way.
    fn download_drivers(&self) -> zbus::Result<()>;

    /// A machine started, paused, went on, was saved or stopped; `state` is a
    /// [`State::as_str`].
    #[zbus(signal)]
    fn state_changed(&self, uuid: &str, state: &str) -> zbus::Result<()>;

    /// A machine was created, deleted or moved to another group.
    #[zbus(signal)]
    fn machines_changed(&self) -> zbus::Result<()>;

    /// The virtio-win image's state or download progress changed; at most once a second.
    #[zbus(signal)]
    fn drivers_changed(&self) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::{BUS_NAME, DriversState, INTERFACE, ManagerProxy, OBJECT_PATH, OUTDATED, State, describe};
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
