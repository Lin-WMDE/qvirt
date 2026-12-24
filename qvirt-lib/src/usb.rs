// SPDX-License-Identifier: GPL-3.0-only

//! USB devices of the host in a machine: the `[[usb]]` tables of `machine.toml`, the devices a
//! machine is given whenever they are plugged in, and what `HostUsb` and `MachineUsb` return.

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::hardware::{Arch, Board, Hardware, Usb};

/// A device the machine is given, an entry of `[[usb]]`. It is known by its vendor and product and
/// not by its serial number, which two devices of one kind may share; of several alike the machine
/// takes the one in `port`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// Four hexadecimal digits, as the device's `idVendor`.
    pub vendor: String,
    pub product: String,
    /// What the device said of itself, to show while it is not there; may be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The port of the host it was in last, `1-6.3`.
    pub port: String,
}

impl Remembered {
    /// `8564:4000`
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}:{}", self.vendor, self.product)
    }
}

/// What a device is to the host, as far as giving it away needs care. On the bus it is the string
/// of [`Kind::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It has disks, which the host may use.
    Storage,
    /// A keyboard, a mouse, a touch screen or a graphics tablet: the host does without it while a
    /// machine has it.
    Input,
    Other,
}

impl Kind {
    pub const ALL: &[Self] = &[Self::Storage, Self::Input, Self::Other];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Storage => "storage",
            Self::Input => "input",
            Self::Other => "other",
        }
    }

    /// A kind this build does not know is no care it could take.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == text).unwrap_or(Self::Other)
    }
}

/// A device plugged into the host, an entry of `HostUsb`: `(ssssassb)`. Hubs are not listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct HostDevice {
    /// The port it is in, `1-6.3`: what `AttachUsb` takes.
    pub port: String,
    /// The vendor and the product, `8564:4000`.
    pub id: String,
    /// What it says of itself; may be empty.
    pub name: String,
    /// [`Kind::as_str`]
    pub kind: String,
    /// Where the host has file systems of it mounted. They are unmounted when a machine is given
    /// the device.
    pub mounted: Vec<String>,
    /// The uuid of the machine that has it; empty for none.
    pub machine: String,
    /// A program that is no machine of the user's holds it.
    pub held: bool,
}

/// How a device a machine is given stands. On the bus it is the string of [`LinkState::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// The guest has it.
    Connected,
    /// It is being connected: the user may be asked for a password.
    Connecting,
    /// It is plugged into the host, and the machine does not have it: it is off, or saved.
    Ready,
    /// It is not plugged in.
    Absent,
    /// The machine runs without it, see [`MachineDevice::reason`]. It is tried again when it is
    /// plugged in anew, when the machine starts and by `AttachUsb`.
    Failed,
}

impl LinkState {
    pub const ALL: &[Self] = &[Self::Connected, Self::Connecting, Self::Ready, Self::Absent, Self::Failed];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Connecting => "connecting",
            Self::Ready => "ready",
            Self::Absent => "absent",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|state| state.as_str() == text)
    }
}

/// A device a machine is given, an entry of `MachineUsb`: `(sssss)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineDevice {
    /// The port of the host it is in, or was in last. With `id` it is what `DetachUsb` takes.
    pub port: String,
    pub id: String,
    pub name: String,
    /// [`LinkState::as_str`]
    pub state: String,
    /// Why a [`LinkState::Failed`] one is not connected; empty otherwise.
    pub reason: String,
}

impl MachineDevice {
    #[must_use]
    pub fn state(&self) -> Option<LinkState> {
        LinkState::parse(&self.state)
    }
}

/// The ports of the guest's root hub that are free for devices of the host: its tablet, and on ARM
/// its keyboard, are in the first ones. None for a board: QVirt does not give it devices.
///
/// The number of ports is the controller's, and a saved state holds it: it does not grow.
#[must_use]
pub fn guest_ports(hardware: &Hardware) -> &'static [u8] {
    match (hardware.usb, hardware.arch) {
        _ if hardware.board != Board::Generic => &[],
        (Usb::Uhci, _) => &[2],
        (Usb::Xhci, Arch::Aarch64) => &[3, 4],
        (Usb::Xhci, _) => &[2, 3, 4],
    }
}

#[cfg(test)]
mod tests {
    use zbus::Type;

    use super::{HostDevice, Kind, LinkState, MachineDevice, guest_ports};
    use crate::hardware::{Arch, Board, Hardware, Usb};

    #[test]
    fn devices_cross_the_bus_as_documented() {
        assert_eq!(HostDevice::SIGNATURE.to_string(), "(ssssassb)");
        assert_eq!(MachineDevice::SIGNATURE.to_string(), "(sssss)");
        for state in LinkState::ALL {
            assert_eq!(LinkState::parse(state.as_str()), Some(*state));
        }
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), *kind);
        }
        assert_eq!((LinkState::parse("lent"), Kind::parse("camera")), (None, Kind::Other));
    }

    #[test]
    fn a_guest_has_the_ports_its_own_devices_leave() {
        let machine = |arch, board, usb| Hardware { arch, board, usb, ..Hardware::default() };
        assert_eq!(guest_ports(&machine(Arch::X86_64, Board::Generic, Usb::Xhci)), [2, 3, 4]);
        assert_eq!(guest_ports(&machine(Arch::Aarch64, Board::Generic, Usb::Xhci)), [3, 4]);
        assert_eq!(guest_ports(&machine(Arch::X86_64, Board::Generic, Usb::Uhci)), [2]);
        let board = Board::ALL.iter().copied().find(|board| *board != Board::Generic).unwrap();
        assert_eq!(guest_ports(&machine(Arch::Aarch64, board, Usb::Xhci)), [] as [u8; 0]);
    }
}
