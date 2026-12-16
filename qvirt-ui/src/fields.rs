// SPDX-License-Identifier: GPL-3.0-only

//! The hardware rows the New dialog's expert mode and Settings share: what a change of one does
//! to the hardware, and the rows in their order. A frontend draws each row as a dropdown or a
//! switch, or as text where it cannot change now.

use qvirt_lib::hardware::{Clock, DiskBus, Firmware, Hardware, Nic, Usb, Video};

/// One hardware row changed: a position in the choice's `ALL`, or the TPM switch.
#[derive(Clone, Copy, Debug)]
pub enum HardwareField {
    Firmware(usize),
    DiskBus(usize),
    Nic(usize),
    Video(usize),
    Usb(usize),
    Tpm(bool),
    Drivers(bool),
    Clock(usize),
    Hyperv(bool),
}

impl HardwareField {
    /// Writes the change into `hardware`; a position outside the list changes nothing.
    pub fn apply(self, hardware: &mut Hardware) {
        match self {
            Self::Firmware(index) => set(&mut hardware.firmware, Firmware::ALL, index),
            Self::DiskBus(index) => set(&mut hardware.disk_bus, DiskBus::ALL, index),
            Self::Nic(index) => set(&mut hardware.nic, Nic::ALL, index),
            Self::Video(index) => set(&mut hardware.video, Video::ALL, index),
            Self::Usb(index) => set(&mut hardware.usb, Usb::ALL, index),
            Self::Tpm(on) => hardware.tpm = on,
            Self::Drivers(on) => hardware.drivers = on,
            Self::Clock(index) => set(&mut hardware.clock, Clock::ALL, index),
            Self::Hyperv(on) => hardware.hyperv = on,
        }
    }
}

fn set<T: Copy>(value: &mut T, all: &[T], index: usize) {
    if let Some(choice) = all.get(index) {
        *value = *choice;
    }
}

/// One hardware row, for placing the rows in groups of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Firmware,
    DiskBus,
    Nic,
    Video,
    Usb,
    Tpm,
    Drivers,
    /// Only in Settings: the New dialog takes the template's.
    Clock,
    /// Only in Settings, as `Clock`.
    Hyperv,
}

impl Part {
    /// In the order the New dialog shows them.
    pub const ALL: [Part; 7] = [Part::Firmware, Part::DiskBus, Part::Nic, Part::Video, Part::Usb, Part::Tpm, Part::Drivers];
}

/// The buses a machine's first disk takes: all but SD, which is a board's alone and the last of
/// `DiskBus::ALL`, so a position here is one there.
pub const MACHINE_BUSES: &[DiskBus] = &[DiskBus::Virtio, DiskBus::Sata, DiskBus::Ide];

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::DiskBus;

    #[test]
    fn a_machine_s_buses_are_the_first_of_all() {
        assert_eq!(super::MACHINE_BUSES, &DiskBus::ALL[..DiskBus::ALL.len() - 1]);
        assert_eq!(DiskBus::ALL.last(), Some(&DiskBus::Sd));
    }
}
