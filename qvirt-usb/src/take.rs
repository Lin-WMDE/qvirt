// SPDX-License-Identifier: GPL-3.0-only

//! Taking a device from the host: what may be given away at all, and how a disk is let go of so
//! that nothing gets hold of it on the way.

use std::io;
use std::os::fd::OwnedFd;

use qvirt_usb::usbfs::{attach_driver, detach_driver};
use qvirt_usb::{Device, Disk, Host, Port};
use rustix::fs::{FileType, Mode, OFlags};
use rustix::io::Errno;

/// Why a device is not given away. Each has its name on the bus, which the daemon goes by.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "fun.wmde.QVirtUsb.Error")]
pub enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    /// The port is not written as one, the caller has a question open.
    Invalid(String),
    /// Unplugged, or another device came in its place.
    Gone(String),
    /// A hub: whatever is behind it would go too.
    Hub(String),
    /// Another program holds it, another user's machine among them.
    Held(String),
    /// The host uses a disk of it: a mounted file system, swap, an open LUKS, LVM or md volume.
    InUse(String),
    /// polkit did not allow it: no password was given, or a wrong one.
    Denied(String),
    /// polkit has nobody to ask.
    NobodyToAsk(String),
    Failed(String),
}

/// A device opened, not yet given: the host still has it.
pub struct Opened {
    host: Host,
    pub device: Device,
    descriptor: OwnedFd,
}

/// Opens the device in `port` and tells right away if it cannot be given: nobody is asked for a
/// password for nothing.
pub fn open(host: Host, port: &Port) -> Result<Opened, Refusal> {
    let (device, descriptor) = host.open(port).map_err(|error| lost(port, &error))?;
    refuse(&device)?;
    claim_disks(&host, &device)?;
    Ok(Opened { host, device, descriptor })
}

impl Opened {
    /// Takes the device from the host and gives its descriptor. The password window may have been
    /// open for minutes, so nothing seen before it counts.
    ///
    /// A disk of the device is claimed first: while the claim is held the kernel lets nobody mount
    /// it or a partition of it. Then the host's driver goes, and the disk with it. So there is no
    /// moment in which the disk is both the host's and the machine's.
    pub fn take(self) -> Result<OwnedFd, Refusal> {
        let port = &self.device.port;
        let now = self.host.device(port).map_err(|error| lost(port, &error))?;
        if !now.is_same(&self.device) {
            return Err(Refusal::Gone(format!("another device was plugged into {port} meanwhile")));
        }
        refuse(&now)?;
        let claims = claim_disks(&self.host, &now)?;
        let mut detached = Vec::new();
        // QEMU takes the other interfaces' drivers off itself. It puts these ones back as well: it
        // marks an interface it found without a driver for that.
        for interface in now.interfaces.iter().filter(|interface| interface.is_storage()) {
            detached.push(interface.number);
            if let Err(error) = detach_driver(&self.descriptor, interface.number) {
                for number in detached {
                    if let Err(error) = attach_driver(&self.descriptor, number) {
                        tracing::warn!("{port}: the driver of interface {number} is not back: {error}");
                    }
                }
                return Err(lost(port, &error.into()));
            }
        }
        drop(claims);
        Ok(self.descriptor)
    }
}

/// What is never given away.
fn refuse(device: &Device) -> Result<(), Refusal> {
    let port = &device.port;
    if device.is_hub() {
        return Err(Refusal::Hub(format!("{port} is a hub: give the machine a device plugged into it")));
    }
    if device.is_held() {
        return Err(Refusal::Held(format!("another program holds the device in {port}")));
    }
    Ok(())
}

/// Claims every disk of the device until the result is dropped.
fn claim_disks(host: &Host, device: &Device) -> Result<Vec<OwnedFd>, Refusal> {
    let disks = device.interfaces.iter().flat_map(|interface| &interface.disks);
    disks.map(|disk| claim(host, disk)).collect()
}

/// Opens the whole disk with `O_EXCL`, which the kernel refuses while anything in it has the disk
/// or one of its partitions, whichever mount namespace that is in. `O_NONBLOCK` is for a card
/// reader without a card and for a CD drive, whose tray would close.
fn claim(host: &Host, disk: &Disk) -> Result<OwnedFd, Refusal> {
    let name = &disk.name;
    let failed = |error: io::Error| Refusal::Failed(format!("cannot look whether the host uses /dev/{name}: {error}"));
    let flags = OFlags::RDONLY | OFlags::EXCL | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let claim = match rustix::fs::open(host.nodes.join(name), flags, Mode::empty()) {
        Err(Errno::BUSY) => return Err(Refusal::InUse(format!("the host uses the disk /dev/{name}: unmount it first"))),
        opened => opened.map_err(|error| failed(error.into()))?,
    };
    let stat = rustix::fs::fstat(&claim).map_err(|error| failed(error.into()))?;
    let numbers = (rustix::fs::major(stat.st_rdev), rustix::fs::minor(stat.st_rdev));
    if FileType::from_raw_mode(stat.st_mode) != FileType::BlockDevice || numbers != (disk.major, disk.minor) {
        return Err(failed(io::Error::other("the node is not of that disk")));
    }
    Ok(claim)
}

/// A device that cannot be opened or read: mostly it is not there any more.
fn lost(port: &Port, error: &io::Error) -> Refusal {
    if matches!(Errno::from_io_error(error), Some(Errno::NOENT | Errno::NODEV | Errno::NXIO)) {
        return Refusal::Gone(format!("there is no device in {port} any more"));
    }
    Refusal::Failed(format!("cannot take the device in {port}: {error}"))
}

#[cfg(test)]
mod tests {
    use qvirt_usb::{Device, Disk, Host, Interface};

    use super::{Refusal, claim, refuse};

    fn device(class: u8, driver: &str) -> Device {
        let interface = Interface { number: 0, class: 8, protocol: 0x50, driver: Some(driver.to_owned()), disks: Vec::new() };
        Device {
            port: "1-6.3".parse().unwrap(),
            bus: 1,
            number: 5,
            vendor: 0x8564,
            product: 0x4000,
            name: String::new(),
            class,
            speed: 480,
            interfaces: vec![interface],
        }
    }

    #[test]
    fn a_hub_and_a_device_held_stay() {
        assert!(refuse(&device(0, "usb-storage")).is_ok());
        assert!(matches!(refuse(&device(9, "hub")), Err(Refusal::Hub(_))));
        assert!(matches!(refuse(&device(0, "usbfs")), Err(Refusal::Held(_))));
    }

    #[test]
    fn a_node_that_is_not_the_disk_is_no_claim() {
        // /dev/null opens, and is no disk; without a node the disk cannot be claimed either.
        let host = Host::default();
        for name in ["null", "qvirt-no-such-disk"] {
            let disk = Disk { name: name.to_owned(), major: 1, minor: 3 };
            assert!(matches!(claim(&host, &disk), Err(Refusal::Failed(_))), "{name}");
        }
    }
}
