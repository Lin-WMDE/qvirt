// SPDX-License-Identifier: GPL-3.0-only

//! The order a machine boots its devices in. Each disk, CD drive and network card has a boot
//! place, the `boot` key of its table: 0 for none, then 1 and on. A machine none of whose
//! devices has one boots as every machine did before there was a choice: its first disk, then
//! its first CD drive unless that is the drivers drive.

use crate::network::{Network, NetworkInfo};
use crate::storage::{Cd, CdInfo, Disk, DiskInfo};

/// A device a machine boots from, by its kind and its position from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BootDevice {
    Disk(usize),
    Cd(usize),
    Network(usize),
}

impl BootDevice {
    /// The name `qvirt set --boot` takes: `disk1`, `cd2`, `net1`, numbered from 1.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Disk(index) => format!("disk{}", index + 1),
            Self::Cd(index) => format!("cd{}", index + 1),
            Self::Network(index) => format!("net{}", index + 1),
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let number = |rest: &str| rest.parse::<usize>().ok().filter(|number| *number > 0).map(|number| number - 1);
        if let Some(rest) = text.strip_prefix("disk") {
            number(rest).map(Self::Disk)
        } else if let Some(rest) = text.strip_prefix("cd") {
            number(rest).map(Self::Cd)
        } else {
            text.strip_prefix("net").and_then(number).map(Self::Network)
        }
    }
}

/// The boot places of a machine's devices, in the order of each kind's list: of the disks, of
/// the CD drives with whether each is the drivers drive, of the network cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    pub disks: Vec<u8>,
    pub cds: Vec<(u8, bool)>,
    pub cards: Vec<u8>,
}

impl Places {
    /// The places of a machine's devices.
    #[must_use]
    pub fn of(disks: &[Disk], cds: &[Cd], cards: &[Network]) -> Self {
        Self {
            disks: disks.iter().map(|disk| disk.boot).collect(),
            cds: cds.iter().map(|cd| (cd.boot, cd.drivers)).collect(),
            cards: cards.iter().map(|card| card.boot).collect(),
        }
    }

    /// Writes the places back into the devices they are of.
    pub fn write(&self, disks: &mut [Disk], cds: &mut [Cd], cards: &mut [Network]) {
        for (disk, place) in disks.iter_mut().zip(&self.disks) {
            disk.boot = *place;
        }
        for (cd, (place, _)) in cds.iter_mut().zip(&self.cds) {
            cd.boot = *place;
        }
        for (card, place) in cards.iter_mut().zip(&self.cards) {
            card.boot = *place;
        }
    }

    /// The places of a machine's devices as one order gives them: those of before closed up to
    /// 1 and on, none at all when the order is the default one.
    pub fn settle(disks: &mut [Disk], cds: &mut [Cd], cards: &mut [Network]) {
        let mut places = Self::of(disks, cds, cards);
        let order = places.order();
        places.set(&order);
        places.write(disks, cds, cards);
    }

    /// No device has a place: the default order.
    #[must_use]
    pub fn none(&self) -> bool {
        self.disks.iter().chain(self.cds.iter().map(|(place, _)| place)).chain(&self.cards).all(|place| *place == 0)
    }

    /// The order a machine of these devices boots in by default.
    #[must_use]
    pub fn default_order(&self) -> Vec<BootDevice> {
        let mut order = Vec::new();
        if !self.disks.is_empty() {
            order.push(BootDevice::Disk(0));
        }
        if self.cds.first().is_some_and(|(_, drivers)| !drivers) {
            order.push(BootDevice::Cd(0));
        }
        order
    }

    /// The devices the machine boots from, in order: those with a place, by it; none has one -
    /// the default order.
    #[must_use]
    pub fn order(&self) -> Vec<BootDevice> {
        if self.none() {
            return self.default_order();
        }
        let mut placed: Vec<(u8, BootDevice)> = Vec::new();
        placed.extend(self.disks.iter().enumerate().map(|(index, place)| (*place, BootDevice::Disk(index))));
        placed.extend(self.cds.iter().enumerate().map(|(index, (place, _))| (*place, BootDevice::Cd(index))));
        placed.extend(self.cards.iter().enumerate().map(|(index, place)| (*place, BootDevice::Network(index))));
        placed.retain(|(place, _)| *place > 0);
        // Stable: two devices of one place keep the order of the kinds and the lists.
        placed.sort_by_key(|(place, _)| *place);
        placed.into_iter().map(|(_, device)| device).collect()
    }

    /// The places that make `order`, 1 and on for the devices in it and 0 for the rest; all 0
    /// when it is the default order. A device the machine has not is left out.
    pub fn set(&mut self, order: &[BootDevice]) {
        for place in self.disks.iter_mut().chain(self.cds.iter_mut().map(|(place, _)| place)).chain(self.cards.iter_mut()) {
            *place = 0;
        }
        if order == self.default_order() {
            return;
        }
        let mut rank: u8 = 0;
        for device in order {
            let slot = match *device {
                BootDevice::Disk(index) => self.disks.get_mut(index),
                BootDevice::Cd(index) => self.cds.get_mut(index).map(|(place, _)| place),
                BootDevice::Network(index) => self.cards.get_mut(index),
            };
            if let Some(slot) = slot {
                rank = rank.saturating_add(1);
                *slot = rank;
            }
        }
    }

    /// The place `device` boots in, from 1; none when it does not boot.
    #[must_use]
    pub fn index_of(&self, device: BootDevice) -> Option<usize> {
        self.order().iter().position(|each| *each == device).map(|rank| rank + 1)
    }
}

/// Gives a machine's devices, as the bus carries them, the boot places that make `order`; `None`
/// is the default order, for which no device keeps a place. The command line and other clients
/// of `UpdateMachine` set a boot order with it.
///
/// # Errors
///
/// A device in `order` the machine does not have.
pub fn set_order(
    disks: &mut [DiskInfo],
    cds: &mut [CdInfo],
    cards: &mut [NetworkInfo],
    order: Option<&[BootDevice]>,
) -> Result<(), String> {
    let mut places = Places {
        disks: disks.iter().map(|disk| disk.boot).collect(),
        cds: cds.iter().map(|cd| (cd.boot, cd.drivers)).collect(),
        cards: cards.iter().map(|card| card.boot).collect(),
    };
    let order = order.map_or_else(|| places.default_order(), <[BootDevice]>::to_vec);
    for device in &order {
        let has = match *device {
            BootDevice::Disk(index) => index < disks.len(),
            BootDevice::Cd(index) => index < cds.len(),
            BootDevice::Network(index) => index < cards.len(),
        };
        if !has {
            return Err(format!("the machine has no {}", device.name()));
        }
    }
    places.set(&order);
    for (disk, place) in disks.iter_mut().zip(&places.disks) {
        disk.boot = *place;
    }
    for (cd, (place, _)) in cds.iter_mut().zip(&places.cds) {
        cd.boot = *place;
    }
    for (card, place) in cards.iter_mut().zip(&places.cards) {
        card.boot = *place;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{BootDevice, Places, set_order};
    use crate::network::NetworkInfo;
    use crate::storage::{CdInfo, DiskInfo};

    #[test]
    fn an_order_goes_onto_the_devices_as_the_bus_carries_them() {
        let disk = DiskInfo::default;
        let (mut disks, mut cds, mut cards) = (vec![disk(), disk()], vec![CdInfo::default()], vec![NetworkInfo::default()]);
        let order = [BootDevice::Network(0), BootDevice::Disk(1)];
        set_order(&mut disks, &mut cds, &mut cards, Some(&order)).unwrap();
        assert_eq!((disks[0].boot, disks[1].boot, cds[0].boot, cards[0].boot), (0, 2, 0, 1));
        // The default order keeps no places; a device the machine has not is refused.
        set_order(&mut disks, &mut cds, &mut cards, None).unwrap();
        assert_eq!((disks[1].boot, cards[0].boot), (0, 0));
        assert_eq!(
            set_order(&mut disks, &mut cds, &mut cards, Some(&[BootDevice::Cd(1)])),
            Err("the machine has no cd2".to_owned())
        );
    }

    fn places(disks: &[u8], cds: &[(u8, bool)], cards: &[u8]) -> Places {
        Places { disks: disks.to_vec(), cds: cds.to_vec(), cards: cards.to_vec() }
    }

    #[test]
    fn a_machine_without_places_boots_as_before() {
        assert_eq!(places(&[0, 0], &[(0, false)], &[0]).order(), [BootDevice::Disk(0), BootDevice::Cd(0)]);
        // The drivers drive is never booted from by default.
        assert_eq!(places(&[0], &[(0, true), (0, false)], &[]).order(), [BootDevice::Disk(0)]);
        assert_eq!(places(&[], &[(0, false)], &[0]).order(), [BootDevice::Cd(0)]);
        assert_eq!(places(&[], &[], &[0]).order(), []);
        assert_eq!(places(&[0], &[(0, false)], &[]).index_of(BootDevice::Cd(0)), Some(2));
    }

    #[test]
    fn places_give_the_order_and_back() {
        let mut machine = places(&[0, 0], &[(0, false)], &[0]);
        let order = [BootDevice::Network(0), BootDevice::Disk(1), BootDevice::Cd(0)];
        machine.set(&order);
        assert_eq!(machine, places(&[0, 2], &[(3, false)], &[1]));
        assert_eq!(machine.order(), order);
        assert_eq!(machine.index_of(BootDevice::Disk(0)), None);
        // The default order is no places at all.
        machine.set(&[BootDevice::Disk(0), BootDevice::Cd(0)]);
        assert!(machine.none());
        // A device the machine has not is left out; the places close up.
        machine.set(&[BootDevice::Disk(5), BootDevice::Cd(0)]);
        assert_eq!(machine, places(&[0, 0], &[(1, false)], &[0]));
        // Ties keep the order of the kinds.
        assert_eq!(places(&[1], &[(1, false)], &[1]).order(), [BootDevice::Disk(0), BootDevice::Cd(0), BootDevice::Network(0)]);
    }

    #[test]
    fn boot_devices_have_names() {
        for device in [BootDevice::Disk(0), BootDevice::Cd(1), BootDevice::Network(7)] {
            assert_eq!(BootDevice::parse(&device.name()), Some(device));
        }
        assert_eq!(BootDevice::name(BootDevice::Cd(1)), "cd2");
        assert_eq!(BootDevice::parse("disk0"), None);
        assert_eq!(BootDevice::parse("usb1"), None);
    }
}
