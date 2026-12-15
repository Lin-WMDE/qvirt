// SPDX-License-Identifier: GPL-3.0-only

//! What the QVirt daemon and its front ends written in Rust share: where the daemon sits on
//! the session bus, the proxy of its interface and the types that cross it. Taking them from
//! one place makes a change to the interface that one side misses fail to compile. A front end
//! in another language reads the same interface from the daemon's introspection data.
//!
//! Also here, for every front end that draws a machine's screen: the key table
//! ([`keymap`]), the screen buffer ([`framebuffer`]) and, with the `display` feature, the
//! client of QEMU's D-Bus display ([`display`]).

pub mod framebuffer;
pub mod keymap;

#[cfg(feature = "display")]
pub mod display;

use serde::{Deserialize, Serialize};
use zbus::Type;

/// The daemon's well-known name on the session bus.
pub const BUS_NAME: &str = "fun.wmde.QVirtd";
/// The object that carries the manager interface.
pub const OBJECT_PATH: &str = "/fun/wmde/QVirtd";
/// The manager interface. The number is its version: an incompatible change gets a new one.
pub const INTERFACE: &str = "fun.wmde.QVirt.Manager1";

/// What a new machine gets when the front end does not say.
pub const DEFAULT_DISK_GIB: u32 = 20;
pub const DEFAULT_MEMORY_MIB: u32 = 2048;
pub const DEFAULT_CPUS: u32 = 2;

/// Whether a machine runs. On the bus it is the string of [`State::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Running,
}

impl State {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Running => "running",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "stopped" => Some(Self::Stopped),
            "running" => Some(Self::Running),
            _ => None,
        }
    }
}

/// One machine as `ListMachines` returns it: `(sss)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineInfo {
    pub uuid: String,
    pub name: String,
    /// [`State::as_str`]
    pub state: String,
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
        zbus::Error::MethodError(_, Some(detail), _) => detail.clone(),
        // zbus turns the standard org.freedesktop.DBus.Error.* replies into this.
        zbus::Error::FDO(error) => zbus::DBusError::description(error.as_ref())
            .map_or_else(|| error.to_string(), str::to_owned),
        other => other.to_string(),
    }
}

// The macro takes literals only, so the three values above are spelled out again here; the
// test below keeps the two copies in step.
#[zbus::proxy(
    interface = "fun.wmde.QVirt.Manager1",
    default_service = "fun.wmde.QVirtd",
    default_path = "/fun/wmde/QVirtd"
)]
pub trait Manager {
    /// The daemon's version, the version of its package.
    fn version(&self) -> zbus::Result<String>;

    /// Every machine of the user, sorted by name.
    fn list_machines(&self) -> zbus::Result<Vec<MachineInfo>>;

    /// Creates a machine and returns its uuid. `iso` is an absolute path or empty.
    fn create_machine(
        &self,
        name: &str,
        iso: &str,
        disk_gib: u32,
        memory_mib: u32,
        cpus: u32,
    ) -> zbus::Result<String>;

    /// Deletes a stopped machine with its disk.
    fn delete_machine(&self, uuid: &str) -> zbus::Result<()>;

    fn start(&self, uuid: &str) -> zbus::Result<()>;

    /// Asks the guest to power off, as the power button does.
    fn shutdown(&self, uuid: &str) -> zbus::Result<()>;

    /// Stops the machine at once, as pulling the plug does.
    fn power_off(&self, uuid: &str) -> zbus::Result<()>;

    /// A socket for QEMU's D-Bus display of a running machine, see [`display`].
    fn open_display(&self, uuid: &str) -> zbus::Result<zbus::OwnedFd>;

    /// A machine started or stopped; `state` is a [`State::as_str`].
    #[zbus(signal)]
    fn state_changed(&self, uuid: &str, state: &str) -> zbus::Result<()>;

    /// A machine was created or deleted.
    #[zbus(signal)]
    fn machines_changed(&self) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::{BUS_NAME, INTERFACE, ManagerProxy, OBJECT_PATH, State};
    use zbus::proxy::Defaults;

    #[test]
    fn the_proxy_addresses_the_daemon() {
        assert_eq!(ManagerProxy::INTERFACE.as_ref().map(|n| n.as_str()), Some(INTERFACE));
        assert_eq!(ManagerProxy::DESTINATION.as_ref().map(|n| n.as_str()), Some(BUS_NAME));
        assert_eq!(ManagerProxy::PATH.as_ref().map(|p| p.as_str()), Some(OBJECT_PATH));
    }

    #[test]
    fn states_cross_the_bus_as_their_names() {
        for state in [State::Stopped, State::Running] {
            assert_eq!(State::parse(state.as_str()), Some(state));
        }
        assert_eq!(State::parse("paused"), None);
    }
}
