// SPDX-License-Identifier: GPL-3.0-only

//! The start of a Raspberry Pi. On the board its firmware reads `config.txt` on the SD card's
//! boot partition, the first FAT one, loads the kernel, the initramfs and the board's device
//! tree it names, and gives the kernel `cmdline.txt`. QEMU's `raspi` machines have no such
//! firmware: the daemon reads the same before each start and hands it to QEMU as `-kernel`,
//! `-initrd`, `-dtb` and `-append`, so a kernel the guest updates boots the next time.
//!
//! Of `config.txt` it takes `kernel`, `initramfs` and `ramfsfile`, `auto_initramfs`,
//! `device_tree`, `cmdline`, `os_prefix` and `upstream_kernel`, under the conditional sections
//! of the emulated model; overlays it does not apply. The kernel is the 64-bit one,
//! `kernel8.img`, when `config.txt` names none. Of the device tree it turns on what QEMU has and
//! the board's tree leaves off (`enabled_nodes`), as an overlay would.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use qvirt_lib::hardware::Board;

/// What the start puts before `cmdline.txt`, as the board's firmware puts its own there: the
/// mini UART, whose console `serial0` is on a Pi 3 and 4, and the watchdog left alone. QEMU's
/// BCM2835 watchdog resets the board the moment it is started instead of when it runs out, so
/// neither Raspberry Pi OS's initramfs, which opens it to disarm it, nor systemd, whose
/// `RuntimeWatchdogSec` the system sets, may start it.
const FIRMWARE_CMDLINE: &str = "8250.nr_uarts=1 watchdog_disarm=0 systemd.watchdog_sec=off";
/// The largest file the start loads: more than any kernel or initramfs.
const MAX_FILE: u64 = 256 << 20;
/// The MBR partition types of FAT.
const FAT_TYPES: [u8; 6] = [0x01, 0x04, 0x06, 0x0b, 0x0c, 0x0e];
/// The model filters of `config.txt`; a section of another kind is a condition QVirt does not
/// meet (`[tryboot]`, a GPIO, a display, a serial number).
const MODELS: &[&str] = &[
    "none", "pi0", "pi0w", "pi02", "pi1", "pi2", "pi3", "pi3+", "pi4", "pi400", "pi5", "pi500", "cm1", "cm3", "cm3+", "cm4",
    "cm4s", "cm5",
];

/// What QEMU boots the board with: the files in the machine's runtime directory.
#[derive(Debug, PartialEq, Eq)]
pub struct Boot {
    pub kernel: PathBuf,
    pub initrd: Option<PathBuf>,
    pub dtb: PathBuf,
    pub cmdline: String,
}

/// What `config.txt` says to load, by the names on the boot partition.
#[derive(Debug, PartialEq, Eq)]
struct Config {
    kernel: String,
    initramfs: Option<String>,
    auto_initramfs: bool,
    device_tree: Option<String>,
    cmdline: String,
    os_prefix: String,
    upstream_kernel: bool,
}

/// The model filter of the board's sections, `[pi4]`.
fn model(board: Board) -> &'static str {
    match board {
        Board::Generic => "",
        Board::Raspi3b => "pi3",
        Board::Raspi4b => "pi4",
    }
}

/// The nodes of the board's device tree the start turns on: devices QEMU emulates that the tree
/// leaves off. The Pi 4's USB ports are on PCI Express through a `VL805`, which QEMU 11.1 has not; its
/// DWC2 OTG port, off unless the `dwc2` overlay turns it on, is the USB QEMU gives it, the
/// keyboard, the tablet and the network card on it.
fn enabled_nodes(board: Board) -> &'static [&'static str] {
    match board {
        Board::Raspi4b => &["/soc/usb@7e980000"],
        Board::Generic | Board::Raspi3b => &[],
    }
}

/// Turns the node at `path` of the flattened device tree `dtb` on: its `status = "disabled"`
/// becomes "okay" in place, the value keeping its length with NULs after the word, which the
/// kernel reads as "okay". Whether such a node was there; a tree that does not read changes in
/// nothing.
fn enable_node(dtb: &mut [u8], path: &str) -> bool {
    const BEGIN_NODE: u32 = 1;
    const END_NODE: u32 = 2;
    const PROP: u32 = 3;
    const NOP: u32 = 4;
    let word = |dtb: &[u8], at: usize| -> Option<u32> {
        let bytes = dtb.get(at..at + 4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let index = |value: u32| usize::try_from(value).ok();
    let (Some(0xd00d_feed), Some(off_struct), Some(off_strings)) = (word(dtb, 0), word(dtb, 8).and_then(index), word(dtb, 12).and_then(index)) else {
        return false;
    };
    let text = |dtb: &[u8], at: usize| -> Option<String> {
        let rest = dtb.get(at..)?;
        let end = rest.iter().position(|byte| *byte == 0)?;
        String::from_utf8(rest[..end].to_vec()).ok()
    };
    let mut at = off_struct;
    let mut nodes: Vec<String> = Vec::new();
    loop {
        let Some(token) = word(dtb, at) else {
            return false;
        };
        at += 4;
        match token {
            BEGIN_NODE => {
                let Some(name) = text(dtb, at) else {
                    return false;
                };
                at = (at + name.len() + 1 + 3) & !3;
                nodes.push(name);
            }
            END_NODE => {
                if nodes.pop().is_none() {
                    return false;
                }
            }
            PROP => {
                let (Some(len), Some(name_at)) = (word(dtb, at).and_then(index), word(dtb, at + 4).and_then(index)) else {
                    return false;
                };
                at += 8;
                let here = nodes.get(1..).map(|names| format!("/{}", names.join("/")));
                if here.as_deref() == Some(path)
                    && text(dtb, off_strings + name_at).as_deref() == Some("status")
                    && dtb.get(at..at + len) == Some(b"disabled\0".as_slice())
                {
                    dtb[at..at + len].fill(0);
                    dtb[at..at + 4].copy_from_slice(b"okay");
                    return true;
                }
                at = (at + len + 3) & !3;
            }
            NOP => {}
            _ => return false,
        }
    }
}

/// The board's device trees: the Raspberry Pi kernel's name and the mainline kernel's.
fn device_trees(board: Board) -> [&'static str; 2] {
    match board {
        Board::Generic => ["", ""],
        Board::Raspi3b => ["bcm2710-rpi-3-b.dtb", "bcm2837-rpi-3-b.dtb"],
        Board::Raspi4b => ["bcm2711-rpi-4-b.dtb", "bcm2711-rpi-4-b.dtb"],
    }
}

fn parse(text: &str, board: Board) -> Config {
    let mut config = Config {
        kernel: "kernel8.img".to_owned(),
        initramfs: None,
        auto_initramfs: false,
        device_tree: None,
        cmdline: "cmdline.txt".to_owned(),
        os_prefix: String::new(),
        upstream_kernel: false,
    };
    // A model filter holds until another model filter or `[all]`; any other condition until
    // `[all]`.
    let (mut model_holds, mut other_holds) = (true, true);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            let section = section.trim().to_ascii_lowercase();
            if section == "all" {
                (model_holds, other_holds) = (true, true);
            } else if MODELS.contains(&section.as_str()) {
                model_holds = section == model(board);
            } else {
                other_holds = false;
            }
            continue;
        }
        if !(model_holds && other_holds) {
            continue;
        }
        // `initramfs FILE followkernel`, the one line without `=`.
        if let Some(rest) = line.strip_prefix("initramfs")
            && rest.starts_with(char::is_whitespace)
        {
            config.initramfs = rest.split_whitespace().next().map(str::to_owned);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "kernel" => value.clone_into(&mut config.kernel),
            // A list the firmware loads one after another; QEMU takes one.
            "ramfsfile" => config.initramfs = value.split(',').next().map(str::to_owned),
            "auto_initramfs" => config.auto_initramfs = value == "1",
            "device_tree" => config.device_tree = (!value.is_empty()).then(|| value.to_owned()),
            "cmdline" => value.clone_into(&mut config.cmdline),
            "os_prefix" => value.clone_into(&mut config.os_prefix),
            "upstream_kernel" => config.upstream_kernel = value == "1",
            _ => {}
        }
    }
    config
}

/// The initramfs `auto_initramfs` loads with `kernel`: `initramfs8` with `kernel8.img`.
fn auto_initramfs(kernel: &str) -> Option<String> {
    let rest = kernel.strip_prefix("kernel")?.strip_suffix(".img")?;
    Some(format!("initramfs{rest}"))
}

/// Reads what the board's firmware would from the SD card `card`, a raw image, and writes the
/// kernel, the initramfs and the device tree to `into`.
///
/// # Errors
///
/// The card has no FAT boot partition, no 64-bit kernel or no device tree of the board, or a
/// file does not read or write; in words for the daemon's refusal.
pub fn prepare(card: &Path, board: Board, into: &Path) -> Result<Boot, String> {
    let file = File::open(card).map_err(|error| format!("cannot open the SD card {}: {error}", card.display()))?;
    let (start, len) = boot_partition(&file)?;
    let fs = fatfs::FileSystem::new(Partition { file, start, len, pos: 0 }, fatfs::FsOptions::new())
        .map_err(|error| format!("the boot partition of the SD card does not read as FAT: {error}"))?;
    let root = fs.root_dir();
    let exists = |name: &str| root.open_file(name).is_ok();
    let text = |name: &str| -> String {
        let mut text = String::new();
        if let Ok(file) = root.open_file(name) {
            let _ = file.take(MAX_FILE).read_to_string(&mut text);
        }
        text
    };
    let config = parse(&text("config.txt"), board);
    // `os_prefix` goes before every name; a file it does not have is taken without it.
    let find = |names: &[String]| names.iter().find(|name| exists(name)).cloned();
    let prefixed = |name: &str| [format!("{}{name}", config.os_prefix), name.to_owned()];

    let kernel = find(&prefixed(&config.kernel)).ok_or_else(|| {
        format!("the SD card has no kernel {}: QVirt boots a Raspberry Pi system's 64-bit kernel", config.kernel)
    })?;
    let initramfs = match &config.initramfs {
        Some(name) => Some(find(&prefixed(name)).ok_or_else(|| format!("the SD card has no initramfs {name}"))?),
        None if config.auto_initramfs => auto_initramfs(&config.kernel).and_then(|name| find(&prefixed(&name))),
        None => None,
    };
    let [downstream, upstream] = device_trees(board);
    let candidates: Vec<String> = if let Some(name) = &config.device_tree {
        prefixed(name).to_vec()
    } else {
        let (first, second) = if config.upstream_kernel { (upstream, downstream) } else { (downstream, upstream) };
        let mut names = prefixed(first).to_vec();
        names.extend(prefixed(second));
        names.push(format!("broadcom/{upstream}"));
        names
    };
    let dtb = find(&candidates).ok_or_else(|| format!("the SD card has no device tree of the board, {downstream}"))?;
    let cmdline = find(&prefixed(&config.cmdline)).map(|name| text(&name)).unwrap_or_default();
    let cmdline = format!("{FIRMWARE_CMDLINE} {}", cmdline.lines().next().unwrap_or_default().trim()).trim_end().to_owned();

    std::fs::create_dir_all(into).map_err(|error| format!("cannot create {}: {error}", into.display()))?;
    let copy = |name: &str, to: &str| -> Result<PathBuf, String> {
        let path = into.join(to);
        let source = root.open_file(name).map_err(|error| format!("cannot read {name} on the SD card: {error}"))?;
        let mut target = File::create(&path).map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        let copied = io::copy(&mut source.take(MAX_FILE + 1), &mut target)
            .map_err(|error| format!("cannot copy {name} from the SD card: {error}"))?;
        if copied > MAX_FILE {
            return Err(format!("{name} on the SD card is larger than {} MiB", MAX_FILE >> 20));
        }
        Ok(path)
    };
    let initrd_path = into.join("initrd");
    let _ = std::fs::remove_file(&initrd_path);
    let dtb = copy(&dtb, "board.dtb")?;
    if !enabled_nodes(board).is_empty() {
        let mut tree = std::fs::read(&dtb).map_err(|error| format!("cannot read {}: {error}", dtb.display()))?;
        for node in enabled_nodes(board) {
            enable_node(&mut tree, node);
        }
        std::fs::write(&dtb, tree).map_err(|error| format!("cannot write {}: {error}", dtb.display()))?;
    }
    Ok(Boot {
        kernel: copy(&kernel, "kernel")?,
        initrd: initramfs.map(|name| copy(&name, "initrd")).transpose()?,
        dtb,
        cmdline,
    })
}

/// The offset and the length of the card's first FAT partition, from its MBR.
fn boot_partition(file: &File) -> Result<(u64, u64), String> {
    let mut mbr = [0u8; 512];
    file.read_exact_at(&mut mbr, 0).map_err(|error| format!("cannot read the SD card: {error}"))?;
    if mbr[510..] != [0x55, 0xaa] {
        return Err("the SD card has no partition table".into());
    }
    mbr[446..510]
        .as_chunks::<16>()
        .0
        .iter()
        .find_map(|entry| {
            let field = |at: usize| u64::from(u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]));
            let (start, sectors) = (field(8), field(12));
            (FAT_TYPES.contains(&entry[4]) && sectors > 0).then_some((start * 512, sectors * 512))
        })
        .ok_or_else(|| "the SD card has no FAT boot partition".into())
}

/// The boot partition of the card, read only: the start writes nothing to it.
struct Partition {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl Read for Partition {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.len.saturating_sub(self.pos)).unwrap_or(usize::MAX);
        let want = buf.len().min(left);
        let read = self.file.read_at(&mut buf[..want], self.start + self.pos)?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Write for Partition {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "the boot partition is read only"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Partition {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        };
        self.pos = pos.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek before the partition"))?;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};
    use std::path::PathBuf;

    use qvirt_lib::hardware::Board;

    use super::{Config, parse, prepare};

    /// Raspberry Pi OS's own, of 2025.
    const RASPIOS: &str = "\
# For more options and information see
# http://rptl.io/configtxt
dtparam=audio=on
camera_auto_detect=1
display_auto_detect=1
auto_initramfs=1
dtoverlay=vc4-kms-v3d
max_framebuffers=2
disable_fw_kms_setup=1
arm_64bit=1
disable_overscan=1
arm_boost=1

[cm4]
otg_mode=1

[cm5]
dtoverlay=dwc2,dr_mode=host

[all]
";

    /// Ubuntu's for the Pi, cut down.
    const UBUNTU: &str = "\
[all]
kernel=vmlinuz
cmdline=cmdline.txt
initramfs initrd.img followkernel

[pi4]
max_framebuffers=2
arm_boost=1

[tryboot]
kernel=vmlinuz.new

[all]
arm_64bit=1
";

    #[test]
    fn config_txt_names_what_the_firmware_loads() {
        let raspios = parse(RASPIOS, Board::Raspi4b);
        assert_eq!(raspios.kernel, "kernel8.img");
        assert!(raspios.auto_initramfs);
        assert_eq!(raspios.initramfs, None);
        assert_eq!(raspios.cmdline, "cmdline.txt");
        let ubuntu = parse(UBUNTU, Board::Raspi3b);
        assert_eq!(ubuntu.kernel, "vmlinuz");
        assert_eq!(ubuntu.initramfs.as_deref(), Some("initrd.img"));
        // Sections of another model are not the board's; a condition QVirt does not meet holds
        // until [all].
        let sections = "[pi5]\nkernel=kernel_2712.img\n[pi3]\ndevice_tree=a.dtb\n[pi4]\ndevice_tree=b.dtb\n[gpio4=1]\nkernel=x\n[pi4]\nkernel=y\n[all]\nos_prefix=current/\n";
        let pi4 = parse(sections, Board::Raspi4b);
        assert_eq!((pi4.kernel.as_str(), pi4.device_tree.as_deref()), ("kernel8.img", Some("b.dtb")));
        assert_eq!(pi4.os_prefix, "current/");
        let pi3 = parse(sections, Board::Raspi3b);
        assert_eq!((pi3.kernel.as_str(), pi3.device_tree.as_deref()), ("kernel8.img", Some("a.dtb")));
        assert_eq!(
            parse("", Board::Raspi3b),
            Config {
                kernel: "kernel8.img".into(),
                initramfs: None,
                auto_initramfs: false,
                device_tree: None,
                cmdline: "cmdline.txt".into(),
                os_prefix: String::new(),
                upstream_kernel: false,
            }
        );
        assert_eq!(super::auto_initramfs("kernel_2712.img").as_deref(), Some("initramfs_2712"));
        assert_eq!(super::auto_initramfs("vmlinuz"), None);
    }

    /// An SD card image with one FAT partition holding `files`, at `name` in a fresh directory.
    fn card(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        const START: usize = 2048 * 512;
        const SIZE: usize = 16 << 20;
        let mut image = vec![0u8; START + SIZE];
        let entry = 446;
        image[entry + 4] = 0x0c;
        image[entry + 8..entry + 12].copy_from_slice(&2048u32.to_le_bytes());
        image[entry + 12..entry + 16].copy_from_slice(&u32::try_from(SIZE / 512).unwrap().to_le_bytes());
        image[510..512].copy_from_slice(&[0x55, 0xaa]);
        {
            let mut part = Cursor::new(&mut image[START..]);
            fatfs::format_volume(&mut part, fatfs::FormatVolumeOptions::new()).unwrap();
            let fs = fatfs::FileSystem::new(&mut part, fatfs::FsOptions::new()).unwrap();
            let root = fs.root_dir();
            for (path, data) in files {
                if let Some((dir, _)) = path.rsplit_once('/') {
                    root.create_dir(dir).unwrap();
                }
                root.create_file(path).unwrap().write_all(data).unwrap();
            }
        }
        let dir = std::env::temp_dir().join(format!("qvirt-raspi-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("disk.img");
        std::fs::write(&path, image).unwrap();
        path
    }

    #[test]
    fn the_start_loads_what_the_card_names() {
        let path = card("raspios", &[
            ("config.txt", RASPIOS.as_bytes()),
            ("cmdline.txt", b"console=serial0,115200 console=tty1 root=PARTUUID=1234-02 rootwait\n"),
            ("kernel8.img", b"kernel"),
            ("initramfs8", b"initramfs"),
            ("bcm2711-rpi-4-b.dtb", b"pi4"),
            ("bcm2710-rpi-3-b.dtb", b"pi3"),
        ]);
        let into = path.with_file_name("boot");
        let boot = prepare(&path, Board::Raspi3b, &into).unwrap();
        assert_eq!(
            boot.cmdline,
            "8250.nr_uarts=1 watchdog_disarm=0 systemd.watchdog_sec=off console=serial0,115200 console=tty1 root=PARTUUID=1234-02 rootwait"
        );
        assert_eq!(std::fs::read(&boot.kernel).unwrap(), b"kernel");
        assert_eq!(std::fs::read(boot.initrd.as_ref().unwrap()).unwrap(), b"initramfs");
        assert_eq!(std::fs::read(&boot.dtb).unwrap(), b"pi3");
        let boot = prepare(&path, Board::Raspi4b, &into).unwrap();
        assert_eq!(std::fs::read(&boot.dtb).unwrap(), b"pi4");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // os_prefix, an initramfs config.txt names and a mainline device tree in its directory.
        let path = card("prefix", &[
            ("config.txt", b"kernel=vmlinuz\ninitramfs initrd.img followkernel\nos_prefix=current/\n"),
            ("current/vmlinuz", b"new"),
            ("initrd.img", b"rd"),
            ("broadcom/bcm2837-rpi-3-b.dtb", b"mainline"),
        ]);
        let into = path.with_file_name("boot");
        let boot = prepare(&path, Board::Raspi3b, &into).unwrap();
        assert_eq!(std::fs::read(&boot.kernel).unwrap(), b"new");
        assert_eq!(std::fs::read(boot.initrd.as_ref().unwrap()).unwrap(), b"rd");
        assert_eq!(std::fs::read(&boot.dtb).unwrap(), b"mainline");
        assert_eq!(boot.cmdline, super::FIRMWARE_CMDLINE);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());

        // A 32-bit system's card has no kernel8.img.
        let path = card("bits32", &[("kernel7.img", b"k"), ("bcm2710-rpi-3-b.dtb", b"d")]);
        let error = prepare(&path, Board::Raspi3b, &path.with_file_name("boot")).unwrap_err();
        assert_eq!(error, "the SD card has no kernel kernel8.img: QVirt boots a Raspberry Pi system's 64-bit kernel");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A flattened device tree of `/`, `/soc` and `/soc/usb@7e980000` with `status`.
    fn tree(status: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        let word = |body: &mut Vec<u8>, value: u32| body.extend(value.to_be_bytes());
        let node = |body: &mut Vec<u8>, name: &str| {
            body.extend(1u32.to_be_bytes());
            body.extend(name.as_bytes());
            body.push(0);
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
        };
        node(&mut body, "");
        node(&mut body, "soc");
        node(&mut body, "usb@7e980000");
        word(&mut body, 3);
        word(&mut body, u32::try_from(status.len()).unwrap());
        word(&mut body, 0);
        body.extend(status);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
        for _ in 0..3 {
            word(&mut body, 2);
        }
        word(&mut body, 9);
        let strings = b"status\0";
        let off_struct = 40u32;
        let off_strings = off_struct + u32::try_from(body.len()).unwrap();
        let mut dtb = Vec::new();
        for value in [0xd00d_feed, off_strings + 8, off_struct, off_strings, 0, 17, 16, 0, 8, u32::try_from(body.len()).unwrap()] {
            dtb.extend(u32::to_be_bytes(value));
        }
        dtb.extend(body);
        dtb.extend(strings);
        dtb
    }

    #[test]
    fn the_pi_4_s_usb_is_turned_on() {
        let mut dtb = tree(b"disabled\0");
        assert!(super::enable_node(&mut dtb, "/soc/usb@7e980000"));
        let at = dtb.windows(4).position(|window| window == b"okay").unwrap();
        assert_eq!(&dtb[at..at + 9], b"okay\0\0\0\0\0");
        assert_eq!(dtb.len(), tree(b"disabled\0").len());
        // A node that is on, another path, a tree that is no tree: nothing changes.
        let mut on = tree(b"okay\0");
        assert!(!super::enable_node(&mut on, "/soc/usb@7e980000"));
        assert!(!super::enable_node(&mut tree(b"disabled\0"), "/soc/usb@7e9800"));
        assert!(!super::enable_node(&mut [0u8; 64], "/soc/usb@7e980000"));
        assert_eq!(super::enabled_nodes(Board::Raspi4b), ["/soc/usb@7e980000"]);
    }

    #[test]
    fn a_card_without_a_fat_partition_does_not_start() {
        let dir = std::env::temp_dir().join(format!("qvirt-raspi-{}-blank", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("disk.img");
        std::fs::write(&path, vec![0u8; 4096]).unwrap();
        assert_eq!(prepare(&path, Board::Raspi4b, &dir.join("boot")).unwrap_err(), "the SD card has no partition table");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
