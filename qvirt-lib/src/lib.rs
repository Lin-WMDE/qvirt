// SPDX-License-Identifier: GPL-3.0-only

//! What the QVirt daemon and its front ends written in Rust share: where the daemon sits on
//! the session bus and the proxy of its interface. Taking both from one place makes a change
//! to the interface that one side misses fail to compile. The Qt front end reads the same
//! interface from the daemon's introspection data instead.

/// The daemon's well-known name on the session bus.
pub const BUS_NAME: &str = "fun.wmde.QVirtd";
/// The object that carries the manager interface.
pub const OBJECT_PATH: &str = "/fun/wmde/QVirtd";
/// The manager interface. The number is its version: an incompatible change gets a new one.
pub const INTERFACE: &str = "fun.wmde.QVirt.Manager1";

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
}

#[cfg(test)]
mod tests {
    use super::{BUS_NAME, INTERFACE, ManagerProxy, OBJECT_PATH};
    use zbus::proxy::Defaults;

    #[test]
    fn the_proxy_addresses_the_daemon() {
        assert_eq!(ManagerProxy::INTERFACE.as_ref().map(|n| n.as_str()), Some(INTERFACE));
        assert_eq!(ManagerProxy::DESTINATION.as_ref().map(|n| n.as_str()), Some(BUS_NAME));
        assert_eq!(ManagerProxy::PATH.as_ref().map(|p| p.as_str()), Some(OBJECT_PATH));
    }
}
