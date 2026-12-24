// SPDX-License-Identifier: GPL-3.0-only

//! The lights under a machine's screen: which of its drives served a request, and whether a
//! packet passed its network cards, between the last two readings of `DeviceActivity`. A
//! frontend draws a [`Light`] as its icon, in the accent colour while it is busy.

use qvirt_lib::stats::{DeviceActivity, device};

use crate::fl;

/// A device of the machine and whether it did something between the last two readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// One of `qvirt_lib::stats::device`.
    pub name: String,
    pub reads: u64,
    pub writes: u64,
    pub busy: bool,
}

/// The devices after a new reading: a device is busy when its counts moved since `before`. One
/// not read before, as on the first reading, is not busy: nothing says what it did.
#[must_use]
pub fn devices_after(before: &[Device], readings: Vec<DeviceActivity>) -> Vec<Device> {
    readings
        .into_iter()
        .map(|reading| {
            let busy = before
                .iter()
                .find(|device| device.name == reading.device)
                .is_some_and(|device| (device.reads, device.writes) != (reading.reads, reading.writes));
            Device {
                name: reading.device,
                reads: reading.reads,
                writes: reading.writes,
                busy,
            }
        })
        .collect()
}

/// A light as a frontend shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Light {
    /// An icon of the icon theme.
    pub icon: &'static str,
    /// For the tooltip.
    pub name: String,
    pub busy: bool,
    /// The right button opens [`crate::screen_menu::cables`] on it.
    pub cables: bool,
}

/// The lights of a machine's devices, in the order the daemon gives them. `cables` says whether
/// the cable of each network card is in; none read yet is an empty list.
#[must_use]
pub fn lights(devices: &[Device], cables: &[bool]) -> Vec<Light> {
    let unplugged = !cables.is_empty() && !cables.contains(&true);
    devices
        .iter()
        .map(|each| {
            let (icon, name) = match each.name.as_str() {
                device::DISK => ("drive-harddisk-symbolic", fl!("drive-disk")),
                device::CD => ("media-optical-symbolic", fl!("drive-cd")),
                device::DRIVERS => ("media-optical-symbolic", fl!("drive-drivers")),
                device::NETWORK if unplugged => ("network-wired-disconnected-symbolic", fl!("light-network-unplugged")),
                device::NETWORK => ("network-wired-symbolic", fl!("light-network")),
                other => ("drive-harddisk-symbolic", other.to_owned()),
            };
            Light { icon, name, busy: each.busy, cables: each.name == device::NETWORK && !cables.is_empty() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use qvirt_lib::stats::DeviceActivity;

    use super::{devices_after, lights};

    fn reading(device: &str, reads: u64, writes: u64) -> DeviceActivity {
        DeviceActivity {
            device: device.to_owned(),
            reads,
            writes,
        }
    }

    #[test]
    fn a_device_is_busy_when_its_counts_moved() {
        let first = devices_after(&[], vec![reading("disk", 10, 5), reading("cd", 3, 0)]);
        assert!(first.iter().all(|device| !device.busy));
        let second = devices_after(&first, vec![reading("disk", 10, 6), reading("cd", 3, 0)]);
        assert_eq!(second.iter().map(|device| device.busy).collect::<Vec<_>>(), [true, false]);
        // A device that came after the reading before is not busy yet.
        let third = devices_after(&second, vec![reading("disk", 10, 6), reading("cd", 3, 0), reading("drivers", 1, 0)]);
        assert_eq!(third.iter().map(|device| device.busy).collect::<Vec<_>>(), [false, false, false]);
    }

    #[test]
    fn the_network_s_light_shows_the_cables_and_has_their_menu() {
        let devices = devices_after(&[], vec![reading("disk", 1, 1), reading("network", 4, 0)]);
        let network = |cables: &[bool]| lights(&devices, cables).swap_remove(1);
        assert_eq!((network(&[true]).icon, network(&[true]).cables), ("network-wired-symbolic", true));
        // One cable in is enough; the cables not read yet are no cables pulled out.
        assert_eq!(network(&[false, true]).icon, "network-wired-symbolic");
        assert_eq!((network(&[]).icon, network(&[]).cables), ("network-wired-symbolic", false));
        let out = network(&[false, false]);
        assert_eq!(out.icon, "network-wired-disconnected-symbolic");
        assert_ne!(out.name, network(&[true]).name);
        assert!(!lights(&devices, &[true])[0].cables);
    }
}
