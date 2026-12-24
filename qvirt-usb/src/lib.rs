// SPDX-License-Identifier: GPL-3.0-only

//! The host's USB devices, as qvirtd and its helper see them.
//!
//! A device is given to a machine as a descriptor of its node in `/dev/bus/usb`, which the user
//! cannot open. The helper, the system service `qvirt-usb` (`main.rs`), opens it after polkit
//! asked for a password. This library is what both need: the devices from sysfs, the node, and
//! [`usbfs`].

pub mod usbfs;

use std::fmt::{self, Display};
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use rustix::fs::{FileType, Mode, OFlags};

/// The helper's name on the system bus, which is its interface's too.
pub const BUS_NAME: &str = "fun.wmde.QVirtUsb";
pub const OBJECT_PATH: &str = "/fun/wmde/QVirtUsb";

/// The class of a hub, of a device and of an interface.
pub const CLASS_HUB: u8 = 0x09;
/// The class of an interface of a disk, a stick or a card reader.
pub const CLASS_STORAGE: u8 = 0x08;

/// The major number of the nodes in `/dev/bus/usb`.
const USB_DEVICE_MAJOR: u32 = 189;
/// How many hubs deep a port is at most, the kernel's `MAX_TOPO_LEVEL`.
const MAX_DEPTH: usize = 6;
/// The longest name [`Device::name`] gives, in characters.
const MAX_NAME: usize = 60;

/// A port of the host as the kernel names it: `1-6.3` is port 3 of the hub at port 6 of bus 1.
/// Nothing else makes one, so it is safe as a file name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Port(String);

impl FromStr for Port {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let number = |text: &str| {
            (1..=3).contains(&text.len()) && !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit())
        };
        let port = text.split_once('-').is_some_and(|(bus, ports)| {
            number(bus) && ports.split('.').count() <= MAX_DEPTH && ports.split('.').all(number)
        });
        if port { Ok(Self(text.to_owned())) } else { Err("not a USB port of the host, such as 1-6.3".to_owned()) }
    }
}

impl Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A whole disk of the host, as `/sys/block` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    pub name: String,
    pub major: u32,
    pub minor: u32,
}

/// One interface of a device, in the configuration it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub class: u8,
    pub protocol: u8,
    /// The host's driver on it; `usbfs` when a program holds it.
    pub driver: Option<String>,
    /// The disks the host has of it.
    pub disks: Vec<Disk>,
    /// The host is worked with through it: a keyboard, a mouse, a touch screen or a graphics
    /// tablet. Known while the host's driver has it.
    pub input: bool,
}

impl Interface {
    /// Whether the host has a driver on it: `usbfs` stands for a program.
    #[must_use]
    pub fn has_driver(&self) -> bool {
        self.driver.as_deref().is_some_and(|driver| driver != "usbfs")
    }

    /// Whether the host has, or is about to have, a disk of it.
    #[must_use]
    pub fn is_storage(&self) -> bool {
        self.class == CLASS_STORAGE || !self.disks.is_empty()
    }
}

/// A USB device plugged into the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub port: Port,
    /// The bus and the device's number on it: another device in the same port has another.
    pub bus: u32,
    pub number: u32,
    pub vendor: u16,
    pub product: u16,
    /// What the device says of itself, with nothing in it but letters, digits and plain
    /// punctuation; empty if it says nothing.
    pub name: String,
    pub class: u8,
    /// In Mbit/s: 1.5 is 1.
    pub speed: u32,
    /// The configuration it is in; none before it is given one.
    pub configuration: Option<u8>,
    pub interfaces: Vec<Interface>,
}

impl Device {
    #[must_use]
    pub fn is_hub(&self) -> bool {
        self.class == CLASS_HUB || self.interfaces.iter().any(|interface| interface.class == CLASS_HUB)
    }

    #[must_use]
    pub fn is_storage(&self) -> bool {
        self.interfaces.iter().any(Interface::is_storage)
    }

    /// Whether a program holds it, a machine's QEMU among them.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.interfaces.iter().any(|interface| interface.driver.as_deref() == Some("usbfs"))
    }

    /// Whether `other` is this very device, not another one in its port.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        let who = |device: &Self| (device.bus, device.number, device.vendor, device.product);
        self.port == other.port && who(self) == who(other)
    }
}

/// Where the host's devices are read.
#[derive(Clone, Debug)]
pub struct Host {
    /// `/sys/bus/usb/devices`
    pub devices: PathBuf,
    /// `/dev`
    pub nodes: PathBuf,
}

impl Default for Host {
    fn default() -> Self {
        Self { devices: "/sys/bus/usb/devices".into(), nodes: "/dev".into() }
    }
}

impl Host {
    /// The devices plugged in, in the order of their ports, hubs among them. One unplugged on the
    /// way is left out.
    ///
    /// # Errors
    ///
    /// When sysfs has no list of them.
    pub fn devices(&self) -> io::Result<Vec<Device>> {
        let mut devices = Vec::new();
        for entry in fs::read_dir(&self.devices)? {
            let Ok(port) = entry?.file_name().to_string_lossy().parse::<Port>() else { continue };
            devices.extend(self.device(&port).ok());
        }
        let place = |device: &Device| -> Vec<u32> {
            device.port.0.split(['-', '.']).filter_map(|number| number.parse().ok()).collect()
        };
        devices.sort_by_key(place);
        Ok(devices)
    }

    /// The device in `port`.
    ///
    /// # Errors
    ///
    /// When there is none, or it is unplugged while it is read.
    pub fn device(&self, port: &Port) -> io::Result<Device> {
        let dir = self.devices.join(&port.0);
        // First: the kernel answers this once the device plugged in is set up, and what its
        // interfaces are to the host is there only then. It writes an empty line for none.
        let configuration = fs::read_to_string(dir.join("bConfigurationValue")).ok().and_then(|text| text.trim().parse().ok());
        let mut interfaces = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            // Port 1-6 has its interfaces beside the devices of its own ports, 1-6.1.
            let of_this = entry.file_name().to_string_lossy().strip_prefix(&port.0).is_some_and(|rest| rest.starts_with(':'));
            if of_this {
                interfaces.push(interface(&entry.path())?);
            }
        }
        interfaces.sort_by_key(|interface| interface.number);
        let said = |name: &str| fs::read_to_string(dir.join(name)).map(|text| plain(&text)).unwrap_or_default();
        let (maker, product) = (said("manufacturer"), said("product"));
        let name = if product.contains(&maker) { product } else { format!("{maker} {product}") };
        Ok(Device {
            port: port.clone(),
            bus: decimal(&dir.join("busnum"))?,
            number: decimal(&dir.join("devnum"))?,
            vendor: hex(&dir.join("idVendor"))?,
            product: hex(&dir.join("idProduct"))?,
            name: name.trim().chars().take(MAX_NAME).collect(),
            class: hex_byte(&dir.join("bDeviceClass"))?,
            speed: decimal(&dir.join("speed"))?,
            configuration,
            interfaces,
        })
    }

    /// Opens the device in `port` for reading and writing. The descriptor is of the very device
    /// returned with it: it is dead once that one is unplugged, whatever takes its place.
    ///
    /// # Errors
    ///
    /// When there is no device, the user may not open it, or it was changed on the way.
    pub fn open(&self, port: &Port) -> io::Result<(Device, OwnedFd)> {
        let device = self.device(port)?;
        let node = self.nodes.join(format!("bus/usb/{:03}/{:03}", device.bus, device.number));
        let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let descriptor = rustix::fs::open(node, flags, Mode::empty())?;
        let stat = rustix::fs::fstat(&descriptor)?;
        let place = (rustix::fs::major(stat.st_rdev), rustix::fs::minor(stat.st_rdev));
        let wanted = (USB_DEVICE_MAJOR, (device.bus.wrapping_sub(1) << 7) | (device.number.wrapping_sub(1) & 0x7f));
        if FileType::from_raw_mode(stat.st_mode) != FileType::CharacterDevice || place != wanted {
            return Err(io::Error::other("the device's node is not of a USB device"));
        }
        // The device descriptor, which usbfs gives first. Not read(): the offset is shared with
        // whoever is given the descriptor.
        let mut raw = [0; 18];
        let read = rustix::io::pread(&descriptor, &mut raw, 0)?;
        let ids = (u16::from_ne_bytes([raw[8], raw[9]]), u16::from_ne_bytes([raw[10], raw[11]]));
        if read != raw.len() || ids != (device.vendor, device.product) || !self.device(port)?.is_same(&device) {
            return Err(io::Error::other("another device was plugged in meanwhile"));
        }
        Ok((device, descriptor))
    }
}

fn interface(dir: &Path) -> io::Result<Interface> {
    let (mut disks, mut input) = (Vec::new(), false);
    find(dir, 0, &mut disks, &mut input)?;
    disks.sort_by(|one, other| one.name.cmp(&other.name));
    let driver = fs::read_link(dir.join("driver")).ok();
    Ok(Interface {
        number: hex_byte(&dir.join("bInterfaceNumber"))?,
        class: hex_byte(&dir.join("bInterfaceClass"))?,
        protocol: hex_byte(&dir.join("bInterfaceProtocol"))?,
        driver: driver.and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned())),
        disks,
        input,
    })
}

/// What the host has of an interface: its disks, a directory `block` with one directory per disk,
/// as in `host8/target8:0:0/8:0:0:0/block/sda` and `mmc_host/mmc0/mmc0:0001/block/mmcblk0`, and
/// its input devices, a directory `input` with one per device, as in `0003:80EE:0021.0001/input/input3`.
fn find(dir: &Path, depth: usize, disks: &mut Vec<Disk>, input: &mut bool) -> io::Result<()> {
    // Deeper than any driver nests them, so that nothing in sysfs keeps the reader for long.
    if depth > 8 {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        // The links lead out of the device: `driver`, `subsystem`.
        if !entry.file_type()?.is_dir() {
            continue;
        }
        if entry.file_name() == "input" {
            for device in fs::read_dir(entry.path())? {
                let marks = device?.path().join("capabilities");
                *input |= marks.is_dir() && is_worked_with(&marks)?;
            }
            continue;
        }
        if entry.file_name() != "block" {
            find(&entry.path(), depth + 1, disks, input)?;
            continue;
        }
        for disk in fs::read_dir(entry.path())? {
            let disk = disk?;
            let numbers = fs::read_to_string(disk.path().join("dev"))?;
            let (major, minor) = numbers.trim().split_once(':').ok_or_else(|| unread(&disk.path()))?;
            disks.push(Disk {
                name: disk.file_name().to_string_lossy().into_owned(),
                major: major.parse().map_err(|_| unread(&disk.path()))?,
                minor: minor.parse().map_err(|_| unread(&disk.path()))?,
            });
        }
    }
    Ok(())
}

/// Whether the host is worked with through the input device with these `capabilities`, told by the
/// marks udev goes by: a keyboard has every key of the first rows, a mouse the left button and two
/// axes, a screen or a tablet a touch or a pen. The buttons of a headset and a gamepad have none of
/// it. A gamepad's touchpad reports a finger and is left out; a touchpad for the host is a mouse too.
fn is_worked_with(capabilities: &Path) -> io::Result<bool> {
    // As `linux/input-event-codes.h` numbers them.
    const FIRST_ROWS: std::ops::RangeInclusive<usize> = 1..=31;
    const BTN_LEFT: usize = 0x110;
    const BTN_TOOL_PEN: usize = 0x140;
    const BTN_TOOL_FINGER: usize = 0x145;
    const BTN_TOUCH: usize = 0x14a;
    const BTN_STYLUS: usize = 0x14b;
    const X_AND_Y: [usize; 2] = [0, 1];

    let (keys, moves, places) = (bits(&capabilities.join("key"))?, bits(&capabilities.join("rel"))?, bits(&capabilities.join("abs"))?);
    let key = |number| has(&keys, number);
    if FIRST_ROWS.into_iter().all(key) {
        return Ok(true);
    }
    let pen = key(BTN_TOOL_PEN) || key(BTN_STYLUS);
    let places = X_AND_Y.iter().all(|&axis| has(&places, axis)) && (pen || !key(BTN_TOOL_FINGER));
    let moves = X_AND_Y.iter().all(|&axis| has(&moves, axis));
    Ok(key(BTN_LEFT) && (moves || places) || places && (pen || key(BTN_TOUCH)))
}

/// A set of numbers as the kernel writes it: words in hexadecimal, the highest first.
fn bits(path: &Path) -> io::Result<Vec<usize>> {
    let text = fs::read_to_string(path)?;
    text.split_whitespace().map(|word| usize::from_str_radix(word, 16).map_err(|_| unread(path))).collect()
}

fn has(bits: &[usize], number: usize) -> bool {
    let size = usize::BITS as usize;
    bits.iter().rev().nth(number / size).is_some_and(|word| word >> (number % size) & 1 == 1)
}

/// What a device says of itself, fit for a password window: a device may say anything, a line
/// break, a mark of a markup or one that turns the text around.
fn plain(text: &str) -> String {
    let kept = |c: char| if c.is_alphanumeric() || " -_.,+/()#:".contains(c) { c } else { ' ' };
    let text: String = text.chars().take(4 * MAX_NAME).map(kept).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn unread(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{} is not as the kernel writes it", path.display()))
}

/// A number the kernel writes in decimal, without what follows a point: a slow device's speed
/// is `1.5`.
fn decimal(path: &Path) -> io::Result<u32> {
    let text = fs::read_to_string(path)?;
    text.trim().split('.').next().and_then(|whole| whole.parse().ok()).ok_or_else(|| unread(path))
}

fn hex(path: &Path) -> io::Result<u16> {
    u16::from_str_radix(fs::read_to_string(path)?.trim(), 16).map_err(|_| unread(path))
}

fn hex_byte(path: &Path) -> io::Result<u8> {
    u8::from_str_radix(fs::read_to_string(path)?.trim(), 16).map_err(|_| unread(path))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use super::{Disk, Host, Port, plain};

    /// A tree like sysfs's in a directory of its own, gone with the test.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("qvirt-usb-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn write(&self, dir: &str, files: &[(&str, &str)]) {
            let dir = self.0.join(dir);
            fs::create_dir_all(&dir).unwrap();
            for (name, text) in files {
                fs::write(dir.join(name), format!("{text}\n")).unwrap();
            }
        }

        fn device(&self, port: &str, number: &str, ids: (&str, &str), class: &str) {
            self.write(port, &[("busnum", "1"), ("devnum", number), ("idVendor", ids.0), ("idProduct", ids.1), ("bDeviceClass", class), ("speed", "480")]);
        }

        fn interface(&self, dir: &str, number: &str, class: &str, driver: Option<&str>) {
            self.write(dir, &[("bInterfaceNumber", number), ("bInterfaceClass", class), ("bInterfaceProtocol", "50")]);
            if let Some(driver) = driver {
                symlink(Path::new("../../../bus/usb/drivers").join(driver), self.0.join(dir).join("driver")).unwrap();
            }
        }

        fn host(&self) -> Host {
            Host { devices: self.0.clone(), nodes: self.0.join("dev") }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn port(text: &str) -> Port {
        text.parse().unwrap()
    }

    #[test]
    fn a_port_is_nothing_but_a_port() {
        for good in ["1-6", "1-6.3", "12-1.2.3.4.5.6", "255-14"] {
            assert_eq!(port(good).to_string(), good);
        }
        let bad = [
            "", "1", "1-", "-1", "usb1", "1-0", "0-1", "1-01", "1-6.", "1-6..3", "1-6:1.0", "1-0:1.0", "1-6/..", "../1-6", "1-6\0", "1-6 ", "+1-6",
            "1-6.3.3.3.3.3.3", "1-1000", "1-6-3", "\u{661}-6",
        ];
        for bad in bad {
            assert!(bad.parse::<Port>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_card_reader_is_read_with_its_disks() {
        let tree = Tree::new("reader");
        tree.device("1-12", "54", ("8564", "4000"), "00");
        tree.write("1-12", &[("manufacturer", "Transcend"), ("product", "USB3.0 Card Reader")]);
        tree.interface("1-12/1-12:1.0", "00", "08", Some("usb-storage"));
        tree.write("1-12/1-12:1.0/host8/target8:0:0/8:0:0:1/block/sdb", &[("dev", "8:16")]);
        // A partition is no disk of its own.
        tree.write("1-12/1-12:1.0/host8/target8:0:0/8:0:0:1/block/sdb/sdb1", &[("dev", "8:17")]);
        tree.write("1-12/1-12:1.0/host8/target8:0:0/8:0:0:0/block/sda", &[("dev", "8:0")]);
        // A link that leads round in a circle is not followed.
        symlink(tree.0.join("1-12"), tree.0.join("1-12/1-12:1.0/host8/device")).unwrap();
        let device = tree.host().device(&port("1-12")).unwrap();
        assert_eq!((device.bus, device.number, device.vendor, device.product, device.speed), (1, 54, 0x8564, 0x4000, 480));
        assert_eq!(device.name, "Transcend USB3.0 Card Reader");
        assert!(device.is_storage() && !device.is_hub() && !device.is_held());
        let disk = |name: &str, minor| Disk { name: name.to_owned(), major: 8, minor };
        assert_eq!(device.interfaces[0].disks, [disk("sda", 0), disk("sdb", 16)]);
        assert_eq!(device.interfaces[0].driver.as_deref(), Some("usb-storage"));
    }

    /// Whether an input device with these `capabilities` is one the host is worked with through.
    fn input(tree: &Tree, name: &str, key: &str, rel: &str, abs: &str) -> bool {
        let dir = format!("{name}/{name}:1.0");
        tree.device(name, "3", ("80ee", "0021"), "00");
        tree.interface(&dir, "00", "03", Some("usbhid"));
        // A headset's volume wheel beside it is no such device, and a light of a keyboard no input device.
        for (device, key, rel, abs) in [("input1", "3800000000 e000000000000 0", "0", "0"), ("input2", key, rel, abs)] {
            tree.write(&format!("{dir}/0003:80EE:0021.0001/input/{device}/capabilities"), &[("key", key), ("rel", rel), ("abs", abs)]);
        }
        tree.write(&format!("{dir}/0003:80EE:0021.0001/input/input2/input2::capslock"), &[("brightness", "0")]);
        tree.host().device(&port(name)).unwrap().interfaces[0].input
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn what_the_host_is_worked_with_through_is_told_from_buttons() {
        let tree = Tree::new("input");
        // As the kernel has them of real devices.
        assert!(input(&tree, "1-1", "1f0000 0 0 0 0", "1940", "3"), "VirtualBox's tablet, a mouse that says where it is");
        assert!(input(&tree, "1-2", "1f0000 0 0 0 0", "903", "0"), "a mouse");
        assert!(input(&tree, "1-3", "1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe", "0", "0"), "a keyboard");
        assert!(!input(&tree, "1-4", "1 100000000000000 0 0 0", "0", "0"), "a headset's buttons");
        assert!(!input(&tree, "1-5", "0", "0", "10000000000"), "a headset's other axis");
        let media = "3f00733fff 0 0 483ffff17aff32d bfd4444600000000 1 130ff38b17d000 677bfad9415fed 19ed68000004400 10000002";
        assert!(!input(&tree, "1-6", media, "1040", "100000000"), "a keyboard's media keys alone");
        // Made of the numbers of their buttons: 0x14a a touch, 0x140 and 0x14b a pen, 0x145 a finger, 0x130 a gamepad's.
        assert!(input(&tree, "1-7", "400 0 0 0 0 0", "0", "3"), "a touch screen");
        assert!(input(&tree, "1-8", "c01 0 0 0 0 0", "0", "3"), "a graphics tablet");
        assert!(!input(&tree, "1-9", "420 10000 0 0 0 0", "0", "3"), "a gamepad's touchpad");
        assert!(!input(&tree, "1-10", "7fdb000000000000 0 0 0 0", "0", "3f"), "a gamepad");
    }

    #[test]
    fn a_hub_keeps_what_is_plugged_into_it_apart() {
        let tree = Tree::new("hub");
        tree.device("1-6", "4", ("174c", "2074"), "09");
        tree.interface("1-6/1-6:1.0", "00", "09", Some("hub"));
        for (at, number) in [("1-6.10", "7"), ("1-6.2", "5"), ("1-13", "9")] {
            tree.device(at, number, ("09da", "2268"), "00");
            tree.interface(&format!("{at}/{at}:1.0"), "00", "03", Some("usbfs"));
        }
        // In sysfs a hub's devices are in its directory, too.
        tree.device("1-6/1-6.2", "5", ("09da", "2268"), "00");
        tree.write("usb1", &[]);
        tree.write("1-0:1.0", &[]);
        // Unplugged while it is read: a directory with nothing in it any more.
        tree.write("1-3", &[]);
        let devices = tree.host().devices().unwrap();
        let ports: Vec<_> = devices.iter().map(|device| (device.port.to_string(), device.is_hub(), device.is_held())).collect();
        let expected = [("1-6", true, false), ("1-6.2", false, true), ("1-6.10", false, true), ("1-13", false, true)];
        assert_eq!(ports, expected.map(|(port, hub, held)| (port.to_owned(), hub, held)));
        assert_eq!(devices[0].interfaces.len(), 1);
    }

    #[test]
    fn another_device_in_the_port_is_another_device() {
        let tree = Tree::new("another");
        tree.device("1-2", "5", ("09da", "2268"), "00");
        let first = tree.host().device(&port("1-2")).unwrap();
        assert!(first.is_same(&tree.host().device(&port("1-2")).unwrap()));
        tree.device("1-2", "6", ("09da", "2268"), "00");
        assert!(!first.is_same(&tree.host().device(&port("1-2")).unwrap()));
        assert!(tree.host().device(&port("1-3")).is_err());
    }

    #[test]
    fn a_name_brings_nothing_but_words() {
        assert_eq!(plain("  USB\tKeyboard \n"), "USB Keyboard");
        assert_eq!(plain("<b>$(id)</b>\u{202e}drac\u{0}&amp;"), "b (id) /b drac amp");
        let tree = Tree::new("name");
        tree.device("1-2", "5", ("09da", "2268"), "00");
        tree.write("1-2", &[("manufacturer", "ACME"), ("product", &"ACME long ".repeat(40))]);
        let name = tree.host().device(&port("1-2")).unwrap().name;
        assert!(name.starts_with("ACME long ACME") && name.chars().count() <= 60, "{name}");
    }

    #[test]
    fn a_node_that_is_no_usb_device_is_not_opened() {
        let tree = Tree::new("node");
        tree.device("1-2", "5", ("09da", "2268"), "00");
        tree.write("dev/bus/usb/001", &[("005", "not a device")]);
        assert!(tree.host().open(&port("1-2")).unwrap_err().to_string().contains("not of a USB device"));
        // Nor through a link.
        fs::remove_file(tree.0.join("dev/bus/usb/001/005")).unwrap();
        symlink("/dev/null", tree.0.join("dev/bus/usb/001/005")).unwrap();
        assert!(tree.host().open(&port("1-2")).is_err());
    }
}
