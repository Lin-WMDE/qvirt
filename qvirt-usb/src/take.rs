// SPDX-License-Identifier: GPL-3.0-only

//! Taking a device from the host: what may be given away at all, and how a disk is let go of so
//! that nothing gets hold of it on the way.

use std::io;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use qvirt_usb::usbfs::{attach_driver, detach_driver};
use qvirt_usb::{Device, Disk, Host, Interface, Port};
use rustix::fs::{FileType, Mode, OFlags};
use rustix::io::Errno;

/// How often a disk the host is not done with is looked at, and how long apart.
const LOOKS: usize = 15;
const PAUSE: Duration = Duration::from_millis(200);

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
    /// Another program holds it, or a machine has it, another user's among them.
    Held(String),
    /// The host uses a disk of it: a mounted file system, swap, an open LUKS, LVM or md volume.
    InUse(String),
    /// polkit did not allow it: no password was given, or a wrong one.
    Denied(String),
    /// polkit asks nobody: there is no program to show the question, or a rule forbids it outright.
    NobodyToAsk(String),
    Failed(String),
}

/// What was given away and the host has not got back, each device as it was before.
///
/// Until its guest sets the device up, QEMU has none of its interfaces, and nothing in sysfs tells
/// such a device from one nobody uses.
#[derive(Clone, Default)]
pub struct Given(Arc<Mutex<Vec<Device>>>);

impl Given {
    /// Whether nothing is away.
    pub fn is_empty(&self, host: &Host) -> bool {
        self.check(host).is_empty()
    }

    /// Forgets what the host has back or was unplugged. The lock is held while a device is looked
    /// at and while it is taken: seen before and judged after, it would count as back.
    fn check(&self, host: &Host) -> MutexGuard<'_, Vec<Device>> {
        let mut given = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        given.retain(|before| match host.device(&before.port) {
            Ok(now) => now.is_same(before) && is_away(before, &now),
            // It changes as it is read.
            Err(_) => host.devices.join(before.port.to_string()).exists(),
        });
        given
    }

    /// The device as it is now, unless it is one never given or given already.
    fn look(&self, host: &Host, device: &Device) -> Result<(MutexGuard<'_, Vec<Device>>, Device), Refusal> {
        let port = &device.port;
        let given = self.check(host);
        let now = host.device(port).map_err(|error| lost(port, &error))?;
        if !now.is_same(device) {
            return Err(Refusal::Gone(format!("another device was plugged into {port} meanwhile")));
        }
        refuse(&now)?;
        if given.iter().any(|before| before.is_same(&now)) {
            return Err(Refusal::Held(format!(
                "a machine has the device in {port}, or had it and the host did not get it back: plug it in anew then"
            )));
        }
        Ok((given, now))
    }
}

/// Whether the host still lacks the device it had as `before`: a driver of it is not back. Of one
/// the host had no driver for nothing tells.
fn is_away(before: &Device, now: &Device) -> bool {
    let mut drivers = before.interfaces.iter().filter(|was| was.has_driver()).peekable();
    if drivers.peek().is_some() && now.configuration != before.configuration {
        // The guest chose another, whose interfaces are other ones.
        return !now.interfaces.iter().any(Interface::has_driver);
    }
    !drivers.all(|was| now.interfaces.iter().any(|is| is.number == was.number && is.has_driver()))
}

/// A device opened, not yet given: the host still has it.
pub struct Opened {
    host: Host,
    given: Given,
    pub device: Device,
    descriptor: OwnedFd,
}

/// Opens the device in `port` and tells right away if it cannot be given: nobody is asked for a
/// password for nothing.
pub fn open(host: Host, given: Given, port: &Port) -> Result<Opened, Refusal> {
    let (device, descriptor) = host.open(port).map_err(|error| lost(port, &error))?;
    drop(claim_disks(&host, &given, &device)?);
    Ok(Opened { host, given, device, descriptor })
}

impl Opened {
    /// Takes the device from the host. The password window may have been open for minutes, so
    /// nothing seen before it counts.
    ///
    /// A disk of the device is claimed first: while the claim is held the kernel lets nobody mount
    /// it or a partition of it. Then the host's drivers go, and the disk with them. So there is no
    /// moment in which the disk is both the host's and the machine's.
    pub fn take(self) -> Result<Taken, Refusal> {
        let (mut given, now, claims) = claim_disks(&self.host, &self.given, &self.device)?;
        let port = &now.port;
        let mut taken = Taken { port: port.clone(), descriptor: Some(self.descriptor), interfaces: Vec::new() };
        // Of every interface: a card reader may show no disk until a card is in it, and a disk may
        // say it is something else. QEMU puts them back: it marks an interface it found without a
        // driver for that.
        for interface in &now.interfaces {
            taken.detach(interface.number).map_err(|error| match error {
                Errno::BUSY => held(port),
                error => lost(port, &error.into()),
            })?;
        }
        drop(claims);
        given.push(now);
        Ok(taken)
    }
}

/// A device that is off the host. It goes back unless [`Taken::give`] gives it away: closing its
/// descriptor puts no driver back.
pub struct Taken {
    port: Port,
    descriptor: Option<OwnedFd>,
    interfaces: Vec<u8>,
}

impl Taken {
    fn detach(&mut self, interface: u8) -> Result<(), Errno> {
        self.interfaces.push(interface);
        self.descriptor.as_ref().map_or(Ok(()), |descriptor| detach_driver(descriptor, interface))
    }

    /// The descriptor; there is one until this takes it.
    pub fn give(mut self) -> Option<OwnedFd> {
        self.descriptor.take()
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        let Some(descriptor) = &self.descriptor else { return };
        for &number in &self.interfaces {
            if let Err(error) = attach_driver(descriptor, number) {
                tracing::warn!("{}: the driver of interface {number} is not back: {error}", self.port);
            }
        }
    }
}

/// What is never given away.
fn refuse(device: &Device) -> Result<(), Refusal> {
    let port = &device.port;
    if device.is_hub() {
        return Err(Refusal::Hub(format!("{port} is a hub: give the machine a device plugged into it")));
    }
    if device.is_held() {
        return Err(held(port));
    }
    Ok(())
}

fn held(port: &Port) -> Refusal {
    Refusal::Held(format!("another program holds the device in {port}"))
}

/// The lock of [`Given`], the device as it is now and a claim on every disk of it.
type Claimed<'a> = (MutexGuard<'a, Vec<Device>>, Device, Vec<OwnedFd>);

/// Looks at the device anew, refuses what is not given and claims every disk of it until the
/// claims are dropped. The host needs a moment for a disk that comes or goes, as when a QEMU has
/// just let go of the device: it is waited for. So is one that came while the others were opened,
/// which may take a disk long.
fn claim_disks<'a>(host: &Host, given: &'a Given, device: &Device) -> Result<Claimed<'a>, Refusal> {
    let disks = |device: &Device| -> Vec<Disk> { device.interfaces.iter().flat_map(|interface| interface.disks.clone()).collect() };
    for _ in 0..LOOKS {
        let seen = disks(&given.look(host, device)?.1);
        let claims: Option<Vec<OwnedFd>> = seen.iter().map(|disk| claim(host, disk)).collect::<Result<_, _>>()?;
        if let Some(claims) = claims {
            let (given, now) = given.look(host, device)?;
            if disks(&now) == seen {
                return Ok((given, now, claims));
            }
        }
        std::thread::sleep(PAUSE);
    }
    Err(Refusal::Failed(format!("the host does not get done with a disk of the device in {}", device.port)))
}

/// Opens the whole disk with `O_EXCL`, which the kernel refuses while anything in it has the disk
/// or one of its partitions, whichever mount namespace that is in. `O_NONBLOCK` is for a card
/// reader without a card and for a CD drive, whose tray would close. None for a disk that is not
/// there yet or not any more.
fn claim(host: &Host, disk: &Disk) -> Result<Option<OwnedFd>, Refusal> {
    let name = &disk.name;
    let failed = |error: io::Error| Refusal::Failed(format!("cannot look whether the host uses /dev/{name}: {error}"));
    let flags = OFlags::RDONLY | OFlags::EXCL | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let claim = match rustix::fs::open(host.nodes.join(name), flags, Mode::empty()) {
        Err(Errno::BUSY) => return Err(Refusal::InUse(format!("the host uses the disk /dev/{name}: a file system, swap or another volume of it"))),
        Err(Errno::NXIO | Errno::NOENT) => return Ok(None),
        opened => opened.map_err(|error| failed(error.into()))?,
    };
    let stat = rustix::fs::fstat(&claim).map_err(|error| failed(error.into()))?;
    let numbers = (rustix::fs::major(stat.st_rdev), rustix::fs::minor(stat.st_rdev));
    if FileType::from_raw_mode(stat.st_mode) != FileType::BlockDevice || numbers != (disk.major, disk.minor) {
        return Err(failed(io::Error::other("the node is not of that disk")));
    }
    Ok(Some(claim))
}

/// A device that cannot be opened or read: mostly it is not there any more.
pub fn lost(port: &Port, error: &io::Error) -> Refusal {
    if matches!(Errno::from_io_error(error), Some(Errno::NOENT | Errno::NODEV | Errno::NXIO)) {
        return Refusal::Gone(format!("there is no device in {port} any more"));
    }
    Refusal::Failed(format!("cannot take the device in {port}: {error}"))
}

#[cfg(test)]
mod tests {
    use qvirt_usb::{Device, Disk, Host, Interface};

    use super::{Refusal, claim, is_away, refuse};

    fn device(class: u8, driver: &str) -> Device {
        let interface = Interface { number: 0, class: 8, protocol: 0x50, driver: Some(driver.to_owned()), disks: Vec::new(), input: false };
        Device {
            port: "1-6.3".parse().unwrap(),
            bus: 1,
            number: 5,
            vendor: 0x8564,
            product: 0x4000,
            name: String::new(),
            class,
            speed: 480,
            configuration: Some(1),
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
    fn a_device_is_away_until_its_drivers_are_back() {
        let with = |configuration, drivers: &[Option<&str>]| {
            let mut device = device(0, "usb-storage");
            let interface = device.interfaces.remove(0);
            device.configuration = configuration;
            device.interfaces = drivers
                .iter()
                .zip(0..)
                .map(|(driver, number)| Interface { number, driver: driver.map(str::to_owned), ..interface.clone() })
                .collect();
            device
        };
        let before = with(Some(1), &[Some("usb-storage"), None, Some("usbhid")]);
        // The guest has not set it up, has set it up, and QEMU puts one driver back after another.
        assert!(is_away(&before, &with(Some(1), &[None, None, None])));
        assert!(is_away(&before, &with(Some(1), &[Some("usbfs"), Some("usbfs"), Some("usbfs")])));
        assert!(is_away(&before, &with(Some(1), &[Some("usb-storage"), None, None])));
        assert!(!is_away(&before, &before));
        // The guest took the configuration away, or chose another.
        assert!(is_away(&before, &with(None, &[])));
        assert!(is_away(&before, &with(Some(2), &[None])));
        assert!(!is_away(&before, &with(Some(2), &[None, Some("cdc_ether")])));
        // The host had no driver for it.
        assert!(!is_away(&with(Some(1), &[None]), &with(Some(1), &[None])));
        assert!(!is_away(&with(Some(1), &[None]), &with(Some(2), &[None])));
    }

    #[test]
    fn a_node_that_is_not_the_disk_is_no_claim() {
        let host = Host::default();
        let disk = |name: &str| Disk { name: name.to_owned(), major: 1, minor: 3 };
        // /dev/null opens, and is no disk.
        assert!(matches!(claim(&host, &disk("null")), Err(Refusal::Failed(_))));
        // One without a node may come yet.
        assert!(matches!(claim(&host, &disk("qvirt-no-such-disk")), Ok(None)));
    }
}
