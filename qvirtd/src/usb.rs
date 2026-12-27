// SPDX-License-Identifier: GPL-3.0-only

//! USB devices of the host, given to machines: which device a machine means, how one is taken from
//! the host and put into a QEMU, and how it goes back. Who has what and when is `manager/usb.rs`.
//!
//! QEMU gets a device as an open descriptor. The user cannot open most of them, and a disk must be
//! let go of by the host first, so the system service `qvirt-usb` opens those once the user gave a
//! password.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

use qvirt_lib::usb::{Kind, Remembered};
use qvirt_usb::usbfs::{attach_driver, release_interface};
use qvirt_usb::{Device, Host, Port};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use serde_json::json;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::sync::{OnceCell, watch};
use zbus::Variant;

use crate::machine;
use crate::qmp::Qmp;

/// How long the host gets to make a device plugged in ready before it is looked at.
const SETTLE: Duration = Duration::from_millis(300);
/// How often a disk the host uses is tried, `SETTLE` apart: the host may mount it behind the
/// password window, or be at it right now, and a file manager looks into what it has mounted.
const ATTEMPTS: usize = 4;
const GONE: &str = "the device was unplugged meanwhile";
/// The class of a keyboard's or a mouse's interface, and the protocols that are one. Many have
/// protocol 0, as a headset's buttons do.
const CLASS_HID: u8 = 0x03;
const HID_KEYBOARD_OR_MOUSE: [u8; 2] = [1, 2];

/// A device in QEMU is `host-<port>-<vendor>-<product>-<number>`, so a daemon started anew knows
/// from QEMU alone which device it is, and one plugged in again is another.
const IN_QEMU: &str = "host-";
/// A device that stands where one was when the state being loaded was saved: `absent-<guest port>`.
const STAND_IN: &str = "absent-";

#[zbus::proxy(interface = "fun.wmde.QVirtUsb", default_service = "fun.wmde.QVirtUsb", default_path = "/fun/wmde/QVirtUsb")]
trait Helper {
    fn open(&self, port: &str) -> zbus::Result<zbus::OwnedFd>;

    fn cancel(&self) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.freedesktop.UDisks2.Filesystem", default_service = "org.freedesktop.UDisks2")]
trait Filesystem {
    fn mount(&self, options: HashMap<&str, Variant<'_>>) -> zbus::Result<String>;

    fn unmount(&self, options: HashMap<&str, Variant<'_>>) -> zbus::Result<()>;
}

/// Which device it is: one plugged in again, of the same kind in the same port, is another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub port: Port,
    pub vendor: u16,
    pub product: u16,
    number: u32,
}

impl Who {
    pub fn of(device: &Device) -> Self {
        Self { port: device.port.clone(), vendor: device.vendor, product: device.product, number: device.number }
    }

    /// Its id in QEMU.
    pub fn in_qemu(&self) -> String {
        format!("{IN_QEMU}{}-{:04x}-{:04x}-{}", self.port, self.vendor, self.product, self.number)
    }

    fn parse(id: &str) -> Option<Self> {
        let mut parts = id.strip_prefix(IN_QEMU)?.rsplitn(4, '-');
        let number = parts.next()?.parse().ok()?;
        let product = u16::from_str_radix(parts.next()?, 16).ok()?;
        let vendor = u16::from_str_radix(parts.next()?, 16).ok()?;
        Some(Self { port: parts.next()?.parse().ok()?, vendor, product, number })
    }
}

/// `8564:4000`
pub fn id(device: &Device) -> String {
    format!("{:04x}:{:04x}", device.vendor, device.product)
}

pub fn remembered(device: &Device) -> Remembered {
    Remembered {
        vendor: format!("{:04x}", device.vendor),
        product: format!("{:04x}", device.product),
        name: device.name.clone(),
        port: device.port.to_string(),
    }
}

pub fn kind(device: &Device) -> Kind {
    let input = |interface: &qvirt_usb::Interface| {
        interface.input || interface.class == CLASS_HID && HID_KEYBOARD_OR_MOUSE.contains(&interface.protocol)
    };
    if device.is_storage() {
        Kind::Storage
    } else if device.interfaces.iter().any(input) {
        Kind::Input
    } else {
        Kind::Other
    }
}

/// The device each of `remembered` is, by its index in `devices`. One in the port it was in last
/// is that one; then those that moved take what is left of their kind, in order.
pub fn find(remembered: &[Remembered], devices: &[Device]) -> Vec<Option<usize>> {
    let mut found = vec![None; remembered.len()];
    for in_its_port in [true, false] {
        for (index, entry) in remembered.iter().enumerate() {
            if found[index].is_some() {
                continue;
            }
            found[index] = devices.iter().enumerate().position(|(at, device)| {
                id(device) == entry.id().to_ascii_lowercase()
                    && (!in_its_port || device.port.to_string() == entry.port)
                    && !found.contains(&Some(at))
            });
        }
    }
    found
}

/// Where the host has file systems of the device mounted: the partition's name and the path, as
/// `mountinfo` of `/proc/self` gives them.
fn mounts(mountinfo: &str, device: &Device) -> Vec<(String, String)> {
    let disks: Vec<&str> = device.interfaces.iter().flat_map(|interface| &interface.disks).map(|disk| disk.name.as_str()).collect();
    let mounts = mountinfo.lines().filter_map(|line| {
        let (mount, source) = line.split_once(" - ")?;
        let node = source.split(' ').nth(1)?.strip_prefix("/dev/")?;
        let path = mount.split(' ').nth(4)?;
        disks.iter().any(|disk| is_of_disk(node, disk)).then(|| (node.to_owned(), unescape(path)))
    });
    mounts.collect()
}

/// Whether `node` is the disk or a partition of it: `sda1` of `sda`, `mmcblk0p1` of `mmcblk0`.
fn is_of_disk(node: &str, disk: &str) -> bool {
    let Some(rest) = node.strip_prefix(disk) else { return false };
    let number = if disk.ends_with(|c: char| c.is_ascii_digit()) { rest.strip_prefix('p') } else { Some(rest) };
    rest.is_empty() || number.is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The kernel writes a space, a tab, a line break and a backslash of a path as `\040`.
fn unescape(path: &str) -> String {
    let mut out = Vec::new();
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let code = after.get(..3).filter(|_| byte == b'\\').and_then(|code| std::str::from_utf8(code).ok());
        if let Some(code) = code.and_then(|code| u8::from_str_radix(code, 8).ok()) {
            out.push(code);
            rest = &after[3..];
        } else {
            out.push(byte);
            rest = after;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where the host has file systems of the device mounted.
pub fn mounted(device: &Device) -> Vec<String> {
    if !device.is_storage() {
        return Vec::new();
    }
    match std::fs::read_to_string("/proc/self/mountinfo") {
        Ok(mountinfo) => mounts(&mountinfo, device).into_iter().map(|(_, path)| path).collect(),
        Err(error) => {
            tracing::warn!("what is mounted is not known: {error}");
            Vec::new()
        }
    }
}

/// The way to the host's devices.
#[derive(Default)]
pub struct Way {
    host: Host,
    /// The system bus. The helper remembers what was allowed for as long as this connection is
    /// there, so there is one for good.
    system: OnceCell<zbus::Connection>,
}

impl Way {
    /// The devices plugged in, hubs aside. Reading waits for a device being set up, so it is done
    /// off the daemon's thread.
    pub async fn devices(&self) -> Result<Vec<Device>, String> {
        let host = self.host.clone();
        let devices = tokio::task::spawn_blocking(move || host.devices()).await.map_err(|error| error.to_string())?;
        let mut devices = devices.map_err(|error| format!("the host's USB devices are not known: {error}"))?;
        devices.retain(|device| !device.is_hub());
        Ok(devices)
    }

    async fn system(&self) -> Result<&zbus::Connection, String> {
        let connected = self.system.get_or_try_init(zbus::Connection::system).await;
        connected.map_err(|error| format!("cannot reach the system bus: {error}"))
    }

    /// Takes the device from the host. The user is asked for a password unless they may open it
    /// themselves or gave one for it already. Once `stays` tells why the device is to stay with the
    /// host, the question is taken back.
    pub async fn take(&self, device: &Device, mut stays: watch::Receiver<Option<Refusal>>) -> Result<OwnedFd, Refusal> {
        if device.is_held() {
            return Err("another program holds the device".to_owned().into());
        }
        // Of a disk the host has to let go first, which the helper sees to.
        if !device.is_storage() {
            let (host, port) = (self.host.clone(), device.port.clone());
            let opened = tokio::task::spawn_blocking(move || host.open(&port)).await.map_err(|error| error.to_string())?;
            if let Ok((opened, descriptor)) = opened
                && opened.is_same(device)
            {
                return Ok(descriptor);
            }
        }
        let system = self.system().await?;
        let helper = HelperProxy::new(system).await.map_err(|error| error.to_string())?;
        let port = device.port.to_string();
        let mut unmounted = Vec::new();
        let mut refusal = Refusal::Other(String::new());
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(SETTLE).await;
            }
            if stays.borrow().is_some() {
                break;
            }
            // Its disks are not what they were: the host sets them up anew after a QEMU.
            let Some(now) = self.now(device).await else {
                refusal = GONE.to_owned().into();
                break;
            };
            if let Err(error) = unmount(system, &now, &mut unmounted).await {
                refusal = error.into();
                continue;
            }
            match open(&helper, &port, &mut stays).await {
                // The helper knows ports only, and gave what is there now.
                Ok(descriptor) if self.now(device).await.is_some() => return Ok(descriptor.into()),
                Ok(descriptor) => {
                    refusal = GONE.to_owned().into();
                    // What came in its place is off the host now, too.
                    let (host, port) = (self.host.clone(), device.port.clone());
                    if let Ok(Ok(other)) = tokio::task::spawn_blocking(move || host.device(&port)).await {
                        self.give_back(Who::of(&other), descriptor.into()).await;
                    }
                }
                Err(error) => {
                    let reason = qvirt_lib::describe(&error);
                    refusal = if is(&error, "Denied") { Refusal::User(reason) } else { reason.into() };
                    if is(&error, "InUse") {
                        continue;
                    }
                }
            }
            break;
        }
        // The user was to lose the disk to the machine, not to nobody.
        for node in unmounted {
            if let Err(error) = mount(system, &node).await {
                tracing::warn!("/dev/{node} stays unmounted: {}", qvirt_lib::describe(&error));
            }
        }
        Err(stays.borrow().clone().unwrap_or(refusal))
    }

    /// The device as it is now, if it is still the one in its port: one plugged in anew has
    /// another number.
    async fn now(&self, device: &Device) -> Option<Device> {
        let (host, port) = (self.host.clone(), device.port.clone());
        let now = tokio::task::spawn_blocking(move || host.device(&port)).await;
        now.ok()?.ok().filter(|now| now.is_same(device))
    }

    /// Lets the host have the device back: whatever held its interfaces through `descriptor` or a
    /// copy of it does no more, and the host looks for their drivers. QEMU does so itself when it
    /// lets go of a device; after one that was killed, or never took it, nobody else would.
    pub async fn give_back(&self, who: Who, descriptor: OwnedFd) {
        let host = self.host.clone();
        let back = tokio::task::spawn_blocking(move || {
            let Some(device) = host.device(&who.port).ok().filter(|device| Who::of(device) == who) else { return };
            for interface in device.interfaces {
                let number = interface.number;
                let back = release_interface(&descriptor, number).and_then(|()| attach_driver(&descriptor, number));
                if let Err(error) = back {
                    tracing::warn!("{}: the host has no driver for interface {number}: {error}", who.port);
                }
            }
        });
        if let Err(error) = back.await {
            tracing::error!("a USB device did not go back to the host: {error}");
        }
    }
}

/// Has the helper open the device in `port`. The question it asks the user meanwhile is taken back
/// once `stays` tells why; if the password came first, the device comes all the same.
async fn open(helper: &HelperProxy<'_>, port: &str, stays: &mut watch::Receiver<Option<Refusal>>) -> zbus::Result<zbus::OwnedFd> {
    let mut opening = std::pin::pin!(helper.open(port));
    // reason: what `wait_for` gives is a lock, not to be kept.
    let to_stay = async { drop(stays.wait_for(Option::is_some).await) };
    tokio::select! {
        opened = &mut opening => return opened,
        () = to_stay => {}
    }
    // A helper from before the update has no such method; the question stays then.
    if let Err(error) = helper.cancel().await {
        tracing::warn!("the question about the USB device in {port} is not taken back: {}", qvirt_lib::describe(&error));
    }
    opening.await
}

/// Whether the helper refused with the error `kind`.
fn is(error: &zbus::Error, kind: &str) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _) if name.strip_prefix("fun.wmde.QVirtUsb.Error.") == Some(kind))
}

/// Why a machine was not given a device.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The user's own doing: no password was given, or the device was taken away meanwhile.
    User(String),
    /// The machine was turned off meanwhile. The device has not failed: the next start asks for it.
    TurnedOff,
    Other(String),
}

/// The refusal of a device the user took away from the machine while it was being connected.
pub fn taken_away() -> Refusal {
    Refusal::User("the device was taken away from the machine meanwhile".to_owned())
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::User(reason) | Self::Other(reason) => reason,
            Self::TurnedOff => "the machine was turned off meanwhile",
        })
    }
}

/// The options of a call to udisks2 that asks the user nothing: what they did not mount is not
/// unmounted for a machine.
fn no_questions() -> HashMap<&'static str, Variant<'static>> {
    HashMap::from([("auth.no_user_interaction", Variant::from(true))])
}

async fn filesystem<'a>(system: &'a zbus::Connection, node: &str) -> zbus::Result<FilesystemProxy<'a>> {
    // The names of disks are letters and digits, which udisks2 leaves as they are.
    let path = format!("/org/freedesktop/UDisks2/block_devices/{node}");
    FilesystemProxy::builder(system).path(path).build().await
}

async fn mount(system: &zbus::Connection, node: &str) -> zbus::Result<String> {
    filesystem(system, node).await?.mount(no_questions()).await
}

/// Unmounts the device's file systems; the names of their partitions go into `unmounted`.
async fn unmount(system: &zbus::Connection, device: &Device, unmounted: &mut Vec<String>) -> Result<(), String> {
    if !device.is_storage() {
        return Ok(());
    }
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").map_err(|error| format!("what is mounted is not known: {error}"))?;
    for (node, path) in mounts(&mountinfo, device) {
        let done = match filesystem(system, &node).await {
            Ok(filesystem) => filesystem.unmount(no_questions()).await,
            Err(error) => Err(error),
        };
        done.map_err(|error| format!("{path} is not unmounted, and the host uses the device: {}", qvirt_lib::describe(&error)))?;
        tracing::info!("{path} unmounted for a machine");
        if !unmounted.contains(&node) {
            unmounted.push(node);
        }
    }
    Ok(())
}

/// The devices of the host in a QEMU, those unplugged meanwhile among them, and the guest's port
/// each is in.
pub async fn in_qemu(qmp: &Qmp) -> Result<Vec<(Who, u8)>, String> {
    const DEVICES: &str = "/machine/peripheral";
    let listed = qmp.execute("qom-list", Some(json!({ "path": DEVICES }))).await?;
    let mut devices = Vec::new();
    for who in listed.as_array().into_iter().flatten().filter_map(|entry| Who::parse(entry.get("name")?.as_str()?)) {
        let place = json!({ "path": format!("{DEVICES}/{}", who.in_qemu()), "property": "port" });
        let port = qmp.execute("qom-get", Some(place)).await?;
        let port = port.as_str().and_then(|port| port.parse().ok()).ok_or("QEMU did not say in which port a USB device is")?;
        devices.push((who, port));
    }
    Ok(devices)
}

/// Puts a device into the guest's `port`. The port is named: left to itself QEMU puts a USB 1.1
/// hub into the last free one, and whatever comes after is slow.
pub async fn plug(qmp: &Qmp, who: &Who, port: u8, descriptor: impl AsFd) -> Result<(), String> {
    let id = who.in_qemu();
    let added = qmp.execute_with_fd("add-fd", Some(json!({ "opaque": id })), descriptor.as_fd()).await?;
    let set = added.get("fdset-id").and_then(serde_json::Value::as_u64).ok_or("QEMU took the device's descriptor and did not name it")?;
    let device = json!({ "driver": "usb-host", "id": id, "bus": "usb.0", "port": port.to_string(), "hostdevice": format!("/dev/fdset/{set}") });
    let plugged = qmp.execute("device_add", Some(device)).await;
    // The device has a copy of its own by now.
    if let Err(error) = qmp.execute("remove-fd", Some(json!({ "fdset-id": set }))).await {
        tracing::warn!("the descriptor of {id} stays in QEMU: {error}");
    }
    plugged.map(drop)
}

pub async fn unplug(qmp: &Qmp, who: &Who) -> Result<(), String> {
    qmp.execute("device_del", Some(json!({ "id": who.in_qemu() }))).await.map(drop)
}

/// The stand-in for a device that was in the guest's `port` when its state was saved, for the
/// command line: the state does not load without a device of that kind there. No device of the host
/// is on bus 255.
pub fn stand_in(port: u8) -> String {
    format!("usb-host,id={STAND_IN}{port},bus=usb.0,port={port},hostbus=255,vendorid=0xffff,productid=0xffff")
}

/// Takes the stand-ins out of a guest that has gone on from its state: it sees its devices
/// unplugged, and what is there is plugged in next.
pub async fn remove_stand_ins(qmp: &Qmp, ports: &[u8]) {
    for port in ports {
        if let Err(error) = qmp.execute("device_del", Some(json!({ "id": format!("{STAND_IN}{port}") }))).await {
            tracing::warn!("port {port} of the guest stays taken: {error}");
        }
    }
}

/// Notes beside a state about to be written into `dir` which of the guest's ports have a device of
/// the host.
pub async fn note_ports(qmp: &Qmp, dir: &Path) -> Result<(), String> {
    let ports: Vec<String> = in_qemu(qmp).await?.iter().map(|(_, port)| port.to_string()).collect();
    if !ports.is_empty() {
        return machine::replace(dir, machine::SAVED_USB, &format!("{}\n", ports.join(" ")));
    }
    // Of a state before this one.
    match std::fs::remove_file(dir.join(machine::SAVED_USB)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(format!("cannot remove {}: {error}", dir.join(machine::SAVED_USB).display())),
        _ => Ok(()),
    }
}

/// The guest's ports [`note_ports`] noted beside the state in `dir`.
pub fn noted_ports(dir: &Path) -> Vec<u8> {
    let noted = std::fs::read_to_string(dir.join(machine::SAVED_USB)).unwrap_or_default();
    noted.split_whitespace().filter_map(|port| port.parse().ok()).collect()
}

/// Tells when a device of the host was plugged in or unplugged: its node comes and goes in
/// `/dev/bus/usb`, in a directory per bus.
pub struct Watch {
    events: AsyncFd<OwnedFd>,
    dir: PathBuf,
}

impl Watch {
    /// # Errors
    ///
    /// The host has no USB, or the kernel no watch left.
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        // SAFETY: an `OwnedFd` is open and the same for as long as it lives, and nothing takes it
        // out of the `AsyncFd`.
        let events = unsafe { AsyncFd::register_with_interest(events, Interest::READABLE) }?;
        let watch = Self { events, dir };
        watch.look()?;
        Ok(watch)
    }

    /// Watches every bus there is; one watched already stays so.
    fn look(&self) -> io::Result<()> {
        let flags = WatchFlags::CREATE | WatchFlags::DELETE | WatchFlags::ONLYDIR;
        inotify::add_watch(&self.events, &self.dir, flags)?;
        for bus in std::fs::read_dir(&self.dir)?.flatten() {
            // A bus may go as it is looked at.
            let _ = inotify::add_watch(&self.events, bus.path(), flags);
        }
        Ok(())
    }

    /// Waits for the next change, and until the host is done with it.
    pub async fn changed(&self) -> io::Result<()> {
        let mut buffer = [0; 4096];
        self.events.readable().await?.clear_ready();
        tokio::time::sleep(SETTLE).await;
        while rustix::io::read(&self.events, &mut buffer).is_ok_and(|read| read > 0) {}
        self.look()
    }
}

/// What is mounted on the host. A disk is mounted a while after it is plugged in, with no word of
/// it from [`Watch`].
pub struct Mounts(AsyncFd<std::fs::File>);

impl Mounts {
    /// # Errors
    ///
    /// The kernel gives no mounts to follow.
    pub fn new() -> io::Result<Self> {
        let mounts = std::fs::File::open("/proc/self/mountinfo")?;
        // SAFETY: as in `Watch::new`. The kernel tells of a change of this file as of something
        // urgent to read.
        Ok(Self(unsafe { AsyncFd::register_with_interest(mounts, Interest::PRIORITY) }?))
    }

    /// Waits for the next change.
    pub async fn changed(&self) -> io::Result<()> {
        self.0.ready(Interest::PRIORITY).await?.clear_ready();
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use qvirt_lib::usb::{Kind, Remembered};
    use qvirt_usb::{Device, Disk, Interface};

    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    use tokio::sync::{Notify, watch};
    use zbus::fdo;

    use super::{Watch, Way, Who, find, in_qemu, is_of_disk, kind, mounts, noted_ports, plug, remembered, taken_away};
    use crate::machine;
    use crate::qmp::Qmp;

    fn device(port: &str, product: u16, number: u32) -> Device {
        Device {
            port: port.parse().unwrap(),
            bus: 1,
            number,
            vendor: 0x12d1,
            product,
            name: "Mobile".into(),
            class: 0,
            speed: 480,
            configuration: Some(1),
            interfaces: Vec::new(),
        }
    }

    fn with(class: u8, protocol: u8, disks: &[&str]) -> Device {
        let disks = disks.iter().map(|name| Disk { name: (*name).to_owned(), major: 8, minor: 0 }).collect();
        Device { interfaces: vec![Interface { number: 0, class, protocol, driver: None, disks, input: false }], ..device("1-6", 1, 5) }
    }

    #[test]
    fn a_device_is_known_again_by_its_id_in_qemu() {
        let who = Who::of(&device("1-6.3.4", 0x155e, 102));
        assert_eq!(who.in_qemu(), "host-1-6.3.4-12d1-155e-102");
        assert_eq!(Who::parse("host-1-6.3.4-12d1-155e-102"), Some(who.clone()));
        assert_ne!(Who::of(&device("1-6.3.4", 0x155e, 103)), who);
        for other in ["host-1-6.3.4-12d1-155e", "host-6-12d1-155e-1", "absent-2", "net0", "host-"] {
            assert_eq!(Who::parse(other), None, "{other}");
        }
    }

    #[test]
    fn two_alike_are_told_apart_by_their_ports() {
        let devices = [device("1-6.3.3", 0x155e, 91), device("1-6.3.4", 0x155e, 102), device("1-13", 0x1006, 64)];
        let entry = |device: &Device, port: &str| Remembered { port: port.to_owned(), ..remembered(device) };
        let phone = |port| entry(&devices[0], port);
        assert_eq!(find(&[phone("1-6.3.4"), phone("1-6.3.3")], &devices), [Some(1), Some(0)]);
        // The first moved: it does not take the second's place, though it is asked about first.
        assert_eq!(find(&[phone("1-2"), phone("1-6.3.3")], &devices), [Some(1), Some(0)]);
        assert_eq!(find(&[phone("1-2")], &devices), [Some(0)]);
        // Three remembered, two there, and another kind in a port that was one's.
        assert_eq!(find(&[phone("1-13"), phone("1-4"), phone("1-5")], &devices), [Some(0), Some(1), None]);
        assert_eq!(find(&[entry(&devices[2], "1-13")], &devices[..2]), [None]);
    }

    #[test]
    fn what_needs_care_is_told() {
        assert_eq!(kind(&with(0x08, 0x50, &[])), Kind::Storage);
        assert_eq!(kind(&with(0xff, 0, &["mmcblk0"])), Kind::Storage);
        assert_eq!(kind(&with(0x03, 1, &[])), Kind::Input);
        // The buttons of a headset, and a tablet: only the host's input devices tell them apart.
        let mut device = with(0x03, 0, &[]);
        assert_eq!(kind(&device), Kind::Other);
        device.interfaces[0].input = true;
        assert_eq!(kind(&device), Kind::Input);
        assert_eq!(kind(&with(0x02, 1, &[])), Kind::Other);
    }

    #[test]
    fn what_the_host_has_mounted_of_a_disk() {
        let mountinfo = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
90 22 8:17 / /run/media/u/MY\\040STICK rw,nosuid shared:55 - vfat /dev/sdb1 rw,uid=1000
91 22 0:60 / /run/media/u/data rw shared:56 - btrfs /dev/sdb2 rw
92 22 8:1 / /mnt/a rw - ext4 /dev/sda1 rw
93 22 65:161 / /mnt/ab rw - ext4 /dev/sdab1 rw
94 22 0:50 / /proc rw - proc proc rw
";
        let of = |disks: &[&str]| mounts(mountinfo, &with(8, 0x50, disks));
        let pair = |node: &str, path: &str| (node.to_owned(), path.to_owned());
        assert_eq!(of(&["sdb"]), [pair("sdb1", "/run/media/u/MY STICK"), pair("sdb2", "/run/media/u/data")]);
        assert_eq!(of(&["sda", "sdc"]), [pair("sda1", "/mnt/a")]);
        assert_eq!(of(&[]), []);
        let cases = [("sdb", "sdb", true), ("mmcblk0p1", "mmcblk0", true), ("mmcblk01", "mmcblk0", false), ("mmcblk10", "mmcblk1", false), ("sdb1a", "sdb", false)];
        for (node, disk, is) in cases {
            assert_eq!(is_of_disk(node, disk), is, "{node} of {disk}");
        }
    }

    #[test]
    fn the_ports_beside_a_state_are_read_as_written() {
        let dir = std::env::temp_dir().join(format!("qvirt-usb-ports-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(noted_ports(&dir), [] as [u8; 0]);
        machine::replace(&dir, machine::SAVED_USB, "2 4\n").unwrap();
        assert_eq!(noted_ports(&dir), [2, 4]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A QEMU that has a device in port 2 and takes no other one; what it was asked.
    async fn answer(listener: tokio::net::UnixListener) -> Vec<Value> {
        let (stream, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = stream.into_split();
        writer.write_all(b"{\"QMP\": {}}\n").await.unwrap();
        let mut lines = tokio::io::BufReader::new(reader).lines();
        let mut asked = Vec::new();
        while let Ok(Some(line)) = lines.next_line().await {
            let mut command: Value = serde_json::from_str(&line).unwrap();
            let id = command["id"].take();
            let answer = match command["execute"].as_str().unwrap() {
                "qom-list" => json!([{ "name": "type" }, { "name": "host-1-6-8564-4000-12" }, { "name": "net0" }]),
                "qom-get" => json!("2"),
                "add-fd" => json!({ "fdset-id": 7, "fd": 30 }),
                _ => json!({}),
            };
            let answer = if command["execute"] == "device_add" {
                json!({ "error": { "class": "GenericError", "desc": "speed mismatch" }, "id": id })
            } else {
                json!({ "return": answer, "id": id })
            };
            writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
            asked.push(command);
        }
        asked
    }

    #[tokio::test]
    async fn a_device_qemu_does_not_take_leaves_no_descriptor_there() {
        let path = std::env::temp_dir().join(format!("qvirt-usb-qmp-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let asked = tokio::spawn(answer(tokio::net::UnixListener::bind(&path).unwrap()));
        let qmp = Qmp::connect(&path).await.unwrap();
        let who = Who::of(&device("1-6", 0x155e, 5));
        let there = in_qemu(&qmp).await.unwrap();
        assert_eq!(there, [(Who::parse("host-1-6-8564-4000-12").unwrap(), 2)]);
        assert_eq!(plug(&qmp, &who, 3, std::io::stdin()).await.unwrap_err(), "speed mismatch");
        drop(qmp);
        std::fs::remove_file(&path).unwrap();
        let asked = asked.await.unwrap();
        let device = json!({ "driver": "usb-host", "id": who.in_qemu(), "bus": "usb.0", "port": "3", "hostdevice": "/dev/fdset/7" });
        assert_eq!(asked[asked.len() - 2]["arguments"], device);
        assert_eq!(asked[asked.len() - 1], json!({ "execute": "remove-fd", "arguments": { "fdset-id": 7 }, "id": null }));
    }

    /// The helper with a password window nobody answers: it is there until it is taken back.
    #[derive(Clone, Default)]
    pub struct Window {
        pub opened: Arc<Notify>,
        taken_back: Arc<Notify>,
        /// The password was given at the last moment.
        allowed: bool,
    }

    #[zbus::interface(name = "fun.wmde.QVirtUsb")]
    impl Window {
        async fn open(&self, port: &str) -> fdo::Result<zbus::OwnedFd> {
            assert!(["1-6", "1-7"].contains(&port), "{port}");
            self.opened.notify_one();
            self.taken_back.notified().await;
            let descriptor = std::os::fd::OwnedFd::from(std::fs::File::open("/dev/null").unwrap());
            if self.allowed { Ok(descriptor.into()) } else { Err(fdo::Error::Failed("taken back".to_owned())) }
        }

        fn cancel(&self) {
            self.taken_back.notify_one();
        }
    }

    /// A host with sticks in the ports 1-6 and 1-7, its devices in the directory `devices`, and
    /// with this window for its helper. The other end of the connection is returned to be kept.
    pub async fn way(devices: PathBuf, window: Window) -> (Way, zbus::Connection) {
        for (port, number) in [("1-6", "5"), ("1-7", "6")] {
            let device = devices.join(port);
            let interface = device.join(format!("{port}:1.0"));
            std::fs::create_dir_all(&interface).unwrap();
            let said = [("busnum", "1"), ("devnum", number), ("idVendor", "8564"), ("idProduct", "4000"), ("bDeviceClass", "00"), ("speed", "480")];
            for (name, value) in said {
                std::fs::write(device.join(name), value).unwrap();
            }
            for (name, value) in [("bInterfaceNumber", "00"), ("bInterfaceClass", "08"), ("bInterfaceProtocol", "50")] {
                std::fs::write(interface.join(name), value).unwrap();
            }
        }
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let helper = zbus::connection::Builder::unix_stream(theirs).server(zbus::Guid::generate()).p2p().serve_at("/fun/wmde/QVirtUsb", window);
        let (helper, ours) = tokio::try_join!(helper.build(), zbus::connection::Builder::unix_stream(ours).p2p().build()).unwrap();
        let host = qvirt_usb::Host { devices, nodes: "/nowhere".into() };
        (Way { host, system: tokio::sync::OnceCell::new_with(Some(ours)) }, helper)
    }

    #[tokio::test]
    async fn a_device_taken_away_takes_its_password_window_along() {
        const SOON: Duration = Duration::from_secs(5);
        for allowed in [false, true] {
            let window = Window { allowed, ..Window::default() };
            let devices = std::env::temp_dir().join(format!("qvirt-usb-way-{}-{allowed}", std::process::id()));
            let (way, _helper) = way(devices, window.clone()).await;
            let device = way.devices().await.unwrap().remove(0);
            let (why, stays) = watch::channel(None);
            let taking = tokio::time::timeout(SOON, way.take(&device, stays));
            let (taken, ()) = tokio::join!(taking, async {
                window.opened.notified().await;
                why.send_replace(Some(taken_away()));
            });
            // Allowed at the last moment it comes, and whoever asked gives it back.
            let taken = taken.expect("the question is taken back").map(drop);
            assert_eq!(taken, if allowed { Ok(()) } else { Err(taken_away()) });
            // Taken away before the question: nobody is asked.
            let stays = why.subscribe();
            assert_eq!(tokio::time::timeout(SOON, way.take(&device, stays)).await.unwrap().map(drop), Err(taken_away()));
            assert!(tokio::time::timeout(Duration::from_millis(50), window.opened.notified()).await.is_err());
            std::fs::remove_dir_all(&way.host.devices).unwrap();
        }
    }

    #[tokio::test]
    async fn a_device_plugged_in_is_seen_also_on_a_new_bus() {
        let dir = std::env::temp_dir().join(format!("qvirt-usb-watch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("001")).unwrap();
        let watch = Watch::new(dir.clone()).unwrap();
        let seen = async || tokio::time::timeout(std::time::Duration::from_secs(5), watch.changed()).await.unwrap().unwrap();
        std::fs::write(dir.join("001/005"), "").unwrap();
        seen().await;
        std::fs::create_dir(dir.join("002")).unwrap();
        seen().await;
        std::fs::write(dir.join("002/001"), "").unwrap();
        seen().await;
        std::fs::remove_file(dir.join("001/005")).unwrap();
        seen().await;
        // Nothing more: what was seen is not told again.
        assert!(tokio::time::timeout(std::time::Duration::from_millis(400), watch.changed()).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
