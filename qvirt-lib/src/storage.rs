// SPDX-License-Identifier: GPL-3.0-only

//! A machine's disks and CD drives: the `[[disk]]` and `[[cd]]` tables of `machine.toml`, the
//! places QEMU gives them on the controller, the checks every front end and the daemon make,
//! and what `MachineStorage` returns.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::hardware::{Chipset, DiskBus, Hardware};

/// The most disks a machine has.
pub const MAX_DISKS: usize = 8;
/// The most CD drives a machine has.
pub const MAX_CDS: usize = 4;
/// The disk a machine is created with, in its directory.
pub const FIRST_DISK: &str = "disk.qcow2";
/// A board's SD card, in its directory: a raw image, as the board's start reads its boot
/// partition.
pub const SD_CARD: &str = "disk.img";
/// A gibibyte, the unit sizes are typed in.
pub const GIB: u64 = 1 << 30;
/// The ports of q35's AHCI controller.
const SATA_PORTS: u8 = 6;
/// The places of i440FX's IDE controller, channel and unit, in the order they are taken: the
/// disk the first, the CD drive the second, the drivers drive the third, as before a machine had
/// several.
const IDE_PLACES: [(u8, u8); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// The formats of the images a machine takes as disks, as `qemu-img info` names them and
/// `-blockdev driver=` takes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// QEMU's own: grows as it is written, the format of every disk QVirt makes.
    #[default]
    Qcow2,
    Raw,
    /// VirtualBox.
    Vdi,
    /// `VMware`.
    Vmdk,
    /// Hyper-V.
    Vhdx,
    /// Virtual PC and older Hyper-V: VHD.
    Vpc,
}

impl Format {
    pub const ALL: &[Self] = &[Self::Qcow2, Self::Raw, Self::Vdi, Self::Vmdk, Self::Vhdx, Self::Vpc];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Qcow2 => "qcow2",
            Self::Raw => "raw",
            Self::Vdi => "vdi",
            Self::Vmdk => "vmdk",
            Self::Vhdx => "vhdx",
            Self::Vpc => "vpc",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|format| format.as_str() == text)
    }

    /// `qemu-img resize` grows an image of this format.
    #[must_use]
    pub fn grows(self) -> bool {
        matches!(self, Self::Qcow2 | Self::Raw)
    }

    // reason: serde's skip_serializing_if hands the field by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_qcow2(&self) -> bool {
        *self == Self::Qcow2
    }
}

/// A disk: an entry of `[[disk]]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// A file name in the machine's directory for a disk QVirt made, an absolute path for an
    /// image the machine was given.
    pub file: PathBuf,
    #[serde(default, skip_serializing_if = "Format::is_qcow2")]
    pub format: Format,
    /// The disk's own bus; none for the machine's, `[hardware] disk_bus`, which the first disk
    /// is always on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<DiskBus>,
    /// The guest reads the disk and cannot write it; a virtio disk only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The disk's boot place, see [`crate::boot`]; 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub boot: u8,
}

// reason: serde's skip_serializing_if hands the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(place: &u8) -> bool {
    *place == 0
}

impl Disk {
    /// The disk a machine is created with.
    #[must_use]
    pub fn first() -> Self {
        Self { file: FIRST_DISK.into(), format: Format::Qcow2, bus: None, read_only: false, boot: 0 }
    }

    /// The image's path, `dir` being the machine's directory.
    #[must_use]
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(&self.file)
    }

    /// QVirt made the disk: it lives in the machine's directory and goes with the machine.
    #[must_use]
    pub fn own(&self) -> bool {
        self.file.is_relative()
    }
}

/// A CD drive: an entry of `[[cd]]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cd {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iso: Option<PathBuf>,
    /// The drive holds the virtio-win image, which the daemon downloads, and no ISO of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drivers: bool,
    /// The drive's boot place, see [`crate::boot`]; 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub boot: u8,
}

/// The bus disk `index` is on: the first disk is on the machine's bus, another on its own or the
/// machine's.
#[must_use]
pub fn bus_of(hardware: &Hardware, index: usize, disk: &Disk) -> DiskBus {
    if index == 0 { hardware.disk_bus } else { disk.bus.unwrap_or(hardware.disk_bus) }
}

/// The controller the CD drives and the disks not on virtio sit on: SATA on q35, IDE on i440FX.
/// An ARM machine has neither: its disks are all on virtio, and its CD drives on a virtio-scsi
/// controller of their own. A board has its SD card slot and nothing else.
#[must_use]
pub fn controller(hardware: &Hardware) -> DiskBus {
    match hardware.chipset() {
        Chipset::Q35 => DiskBus::Sata,
        Chipset::I440fx => DiskBus::Ide,
        Chipset::Virt => DiskBus::Virtio,
        Chipset::Board(_) => DiskBus::Sd,
    }
}

/// The places the machine's controller has for its disks off virtio and its CD drives.
#[must_use]
pub fn controller_places(hardware: &Hardware) -> usize {
    match controller(hardware) {
        DiskBus::Ide => IDE_PLACES.len(),
        DiskBus::Sata => usize::from(SATA_PORTS),
        DiskBus::Virtio => MAX_CDS,
        DiskBus::Sd => 0,
    }
}

/// The size an SD card of at least `bytes` has: QEMU takes cards of a power of two only.
#[must_use]
pub fn sd_size(bytes: u64) -> u64 {
    bytes.max(GIB).checked_next_power_of_two().unwrap_or(bytes)
}

/// A place on the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// An AHCI port.
    Sata(u8),
    /// An IDE channel and unit.
    Ide(u8, u8),
    /// A SCSI target of the virtio-scsi controller, an ARM machine's CD drives' place.
    Scsi(u8),
}

impl Place {
    /// The device properties that put a device there.
    #[must_use]
    pub fn properties(self) -> String {
        match self {
            Self::Sata(port) => format!(",bus=ide.{port}"),
            Self::Ide(channel, unit) => format!(",bus=ide.{channel},unit={unit}"),
            Self::Scsi(target) => format!(",bus=scsi.0,scsi-id={target}"),
        }
    }
}

/// The places of the devices on the controller: of each disk, none for one on virtio, and of
/// each CD drive. The first disk takes the first place, the CD drives the next ones in order,
/// the other disks the rest; so the disk, the CD drive and the drivers drive of a machine made
/// before there were several keep their places, and its saved state finds them.
///
/// # Errors
///
/// The devices are more than the controller has places for.
pub fn places(hardware: &Hardware, disks: &[Disk], cds: &[Cd]) -> Result<(Vec<Option<Place>>, Vec<Place>), String> {
    let controller = controller(hardware);
    let all: Vec<Place> = match controller {
        DiskBus::Ide => IDE_PLACES.iter().map(|(channel, unit)| Place::Ide(*channel, *unit)).collect(),
        DiskBus::Sata => (0..SATA_PORTS).map(Place::Sata).collect(),
        // An ARM machine's: its disks are all on virtio, and so this has the CD drives alone.
        DiskBus::Virtio => (0..u8::try_from(MAX_CDS).unwrap_or(u8::MAX)).map(Place::Scsi).collect(),
        // A board's: its SD card has a slot of its own, and there is no other.
        DiskBus::Sd => Vec::new(),
    };
    let count = all.len();
    let mut free = all.into_iter();
    let mut take = || {
        free.next().ok_or_else(|| {
            format!("the {} controller has {count} places for the CD drives and the disks not on VirtIO", controller.as_str().to_uppercase())
        })
    };
    let on_controller = |index: usize, disk: &Disk| !matches!(bus_of(hardware, index, disk), DiskBus::Virtio | DiskBus::Sd);
    let mut disk_places = vec![None; disks.len()];
    if let Some(first) = disks.first()
        && on_controller(0, first)
    {
        disk_places[0] = Some(take()?);
    }
    let cd_places = cds.iter().map(|_| take()).collect::<Result<Vec<_>, _>>()?;
    for (index, disk) in disks.iter().enumerate().skip(1) {
        if on_controller(index, disk) {
            disk_places[index] = Some(take()?);
        }
    }
    Ok((disk_places, cd_places))
}

/// Settles the buses of `disks` for hardware that was `before`: the first disk is on the
/// machine's bus and keeps none of its own; another stays on its bus, and one on the controller
/// moves with it to the controller `hardware` has, SATA and IDE being the chipset's. A bus that
/// is the machine's is not kept. A disk without a bus of its own was on the bus `before` gave it.
pub fn settle_buses(disks: &mut [Disk], before: &Hardware, hardware: &Hardware) {
    let (old, new) = (controller(before), controller(hardware));
    for (index, disk) in disks.iter_mut().enumerate() {
        if index == 0 {
            disk.bus = None;
            continue;
        }
        let mut bus = disk.bus.unwrap_or(before.disk_bus);
        if bus == old && bus != DiskBus::Virtio {
            bus = new;
        }
        disk.bus = (bus != hardware.disk_bus).then_some(bus);
    }
}

/// Checks a machine's disks and CD drives with its hardware: their count, the bus of each disk,
/// read-only disks, the images, the drivers drive and the places on the controller.
///
/// # Errors
///
/// What is wrong, in words for the daemon's refusal.
pub fn check(hardware: &Hardware, disks: &[Disk], cds: &[Cd]) -> Result<(), String> {
    if disks.len() > MAX_DISKS {
        return Err(format!("a machine has at most {MAX_DISKS} disks"));
    }
    if cds.len() > MAX_CDS {
        return Err(format!("a machine has at most {MAX_CDS} CD drives"));
    }
    let controller = controller(hardware);
    if controller == DiskBus::Sd && (disks.len() != 1 || !cds.is_empty()) {
        return Err("a board has its SD card, and no other disk and no CD drive".into());
    }
    for (index, disk) in disks.iter().enumerate() {
        let number = index + 1;
        let bus = bus_of(hardware, index, disk);
        if bus != DiskBus::Virtio && controller == DiskBus::Virtio {
            return Err(format!("disk {number} is on {}: an ARM machine takes VirtIO disks only", bus.as_str().to_uppercase()));
        }
        if bus != DiskBus::Virtio && bus != controller {
            return Err(format!(
                "disk {number} is on {}, which a machine with {} has not",
                bus.as_str().to_uppercase(),
                controller.as_str().to_uppercase()
            ));
        }
        if disk.read_only && bus != DiskBus::Virtio {
            return Err(format!("disk {number}: only a VirtIO disk can be read-only"));
        }
        if bus == DiskBus::Sd && disk.format != Format::Raw {
            return Err("a board's SD card is a raw image, whose boot partition its start reads".into());
        }
        let plain_name = disk.file.components().count() == 1 && disk.file.file_name().is_some();
        if !(disk.file.is_absolute() || plain_name) {
            return Err(format!("disk {number}: {} is not an image", disk.file.display()));
        }
        if disks[..index].iter().any(|other| other.file == disk.file) {
            return Err(format!("disk {number}: two disks use {}", disk.file.display()));
        }
    }
    if cds.iter().filter(|cd| cd.drivers).count() > 1 {
        return Err("a machine has one drivers drive at most".into());
    }
    if cds.iter().any(|cd| cd.drivers && cd.iso.is_some()) {
        return Err("the drivers drive holds the virtio-win image and no other".into());
    }
    places(hardware, disks, cds).map(|_| ())
}

/// One disk on the bus: `(sssbttby)`. `MachineStorage` returns the values in effect;
/// `UpdateMachine`'s `disks` takes the disks as they are to be: one of the machine's by its
/// `file`, a new one with `file` empty and the size it is made with, an image the machine is given
/// by its absolute path, whose `format` the daemon finds. `used` and `own` are not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DiskInfo {
    /// The image's absolute path; empty for a disk to be made.
    pub file: String,
    /// [`Format`].
    pub format: String,
    /// The [`DiskBus`] the disk is on.
    pub bus: String,
    pub read_only: bool,
    /// The size the guest sees, in bytes; a larger one grows the disk, 0 leaves it as it is.
    pub size: u64,
    /// What the image takes on the host, in bytes.
    pub used: u64,
    /// QVirt made the disk, in the machine's directory: it goes with the machine.
    pub own: bool,
    /// The boot place, see [`crate::boot`].
    pub boot: u8,
}

impl DiskInfo {
    /// Disk `index` of a machine whose directory is `dir`, with its sizes.
    #[must_use]
    pub fn of(disk: &Disk, index: usize, hardware: &Hardware, dir: &Path, (size, used): (u64, u64)) -> Self {
        Self {
            file: disk.path(dir).to_string_lossy().into_owned(),
            format: disk.format.as_str().to_owned(),
            bus: bus_of(hardware, index, disk).as_str().to_owned(),
            read_only: disk.read_only,
            size,
            used,
            own: disk.own(),
            boot: disk.boot,
        }
    }
}

/// One CD drive on the bus: `(sby)`. A drivers drive has no `iso`: the daemon puts the
/// virtio-win image in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CdInfo {
    /// The image's absolute path, or empty.
    pub iso: String,
    pub drivers: bool,
    /// The boot place, see [`crate::boot`].
    pub boot: u8,
}

impl CdInfo {
    #[must_use]
    pub fn of(cd: &Cd) -> Self {
        Self {
            iso: cd.iso.as_ref().map(|iso| iso.to_string_lossy().into_owned()).unwrap_or_default(),
            drivers: cd.drivers,
            boot: cd.boot,
        }
    }

    /// The drive as `machine.toml` keeps it.
    ///
    /// # Errors
    ///
    /// The image is not an absolute path.
    pub fn to_cd(&self) -> Result<Cd, String> {
        let iso = (!self.iso.is_empty()).then(|| PathBuf::from(&self.iso));
        if let Some(iso) = &iso
            && !iso.is_absolute()
        {
            return Err(format!("{} is not an absolute path", iso.display()));
        }
        Ok(Cd { iso, drivers: self.drivers, boot: self.boot })
    }
}

/// What `MachineStorage` returns: `(a(sssbttby)a(sby))`, the disks and the CD drives in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Storage {
    pub disks: Vec<DiskInfo>,
    pub cds: Vec<CdInfo>,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Cd, Disk, DiskInfo, Format, GIB, Place, SD_CARD, bus_of, check, controller, places, sd_size, settle_buses};
    use crate::hardware::{DiskBus, Hardware};

    fn hardware(disk_bus: DiskBus) -> Hardware {
        Hardware { disk_bus, ..Hardware::default() }
    }

    fn disk(file: &str, bus: Option<DiskBus>) -> Disk {
        Disk { file: file.into(), bus, ..Disk::first() }
    }

    #[test]
    fn a_machine_of_before_keeps_its_places() {
        let cds = [Cd::default(), Cd { drivers: true, ..Cd::default() }];
        let first = [Disk::first()];
        let sata = places(&hardware(DiskBus::Sata), &first, &cds).unwrap();
        assert_eq!(sata, (vec![Some(Place::Sata(0))], vec![Place::Sata(1), Place::Sata(2)]));
        let ide = places(&hardware(DiskBus::Ide), &first, &cds).unwrap();
        assert_eq!(ide, (vec![Some(Place::Ide(0, 0))], vec![Place::Ide(1, 0), Place::Ide(1, 1)]));
        // A VirtIO disk leaves the first port to the CD drive.
        let virtio = places(&hardware(DiskBus::Virtio), &first, &cds).unwrap();
        assert_eq!(virtio, (vec![None], vec![Place::Sata(0), Place::Sata(1)]));
        assert_eq!(Place::Ide(1, 1).properties(), ",bus=ide.1,unit=1");
    }

    #[test]
    fn an_arm_machine_has_its_cd_drives_on_scsi_and_its_disks_on_virtio() {
        let arm = Hardware { arch: crate::hardware::Arch::Aarch64, ..Hardware::default() };
        assert_eq!(controller(&arm), DiskBus::Virtio);
        let cds = [Cd::default(), Cd::default()];
        let disks = [Disk::first(), disk("disk-2.qcow2", None)];
        assert_eq!(places(&arm, &disks, &cds), Ok((vec![None, None], vec![Place::Scsi(0), Place::Scsi(1)])));
        assert_eq!(Place::Scsi(1).properties(), ",bus=scsi.0,scsi-id=1");
        assert!(check(&arm, &disks, &cds).is_ok());
        let sata = [Disk::first(), disk("disk-2.qcow2", Some(DiskBus::Sata))];
        assert_eq!(check(&arm, &sata, &cds), Err("disk 2 is on SATA: an ARM machine takes VirtIO disks only".to_owned()));
    }

    #[test]
    fn a_board_has_its_sd_card_alone() {
        let board = crate::hardware::Board::Raspi4b.hardware();
        assert_eq!(controller(&board), DiskBus::Sd);
        let card = [Disk { file: SD_CARD.into(), format: Format::Raw, ..Disk::first() }];
        assert_eq!(places(&board, &card, &[]), Ok((vec![None], Vec::new())));
        assert!(check(&board, &card, &[]).is_ok());
        let refusal = Err("a board has its SD card, and no other disk and no CD drive".to_owned());
        assert_eq!(check(&board, &card, &[Cd::default()]), refusal);
        assert_eq!(check(&board, &[card[0].clone(), disk("disk-2.qcow2", None)], &[]), refusal);
        assert_eq!(check(&board, &[], &[]), refusal);
        assert!(check(&board, &[Disk::first()], &[]).is_err());
        // QEMU's SD cards are a power of two in size, a gibibyte at least.
        assert_eq!(sd_size(3_000_000_000), 4 * GIB);
        assert_eq!(sd_size(8 * GIB), 8 * GIB);
        assert_eq!(sd_size(1), GIB);
    }

    #[test]
    fn more_disks_take_the_places_after_the_cd_drives() {
        let disks = [Disk::first(), disk("disk-2.qcow2", Some(DiskBus::Sata)), disk("/srv/a.vdi", None)];
        let (disk_places, cd_places) = places(&hardware(DiskBus::Virtio), &disks, &[Cd::default()]).unwrap();
        assert_eq!((disk_places, cd_places), (vec![None, Some(Place::Sata(1)), None], vec![Place::Sata(0)]));
        // IDE has four places.
        let ide: Vec<Disk> = (0..4).map(|index| disk(&format!("d{index}"), None)).collect();
        assert!(places(&hardware(DiskBus::Ide), &ide, &[Cd::default()]).is_err());
    }

    #[test]
    fn buses_settle_with_the_chipset() {
        let sata = hardware(DiskBus::Sata);
        let ide = Hardware { firmware: crate::hardware::Firmware::Bios, ..hardware(DiskBus::Ide) };
        // Every disk is given its bus: the first goes the IDE way, the SATA one with the controller,
        // the VirtIO one stays.
        let mut disks = [
            disk("disk.qcow2", Some(DiskBus::Ide)),
            disk("disk-2.qcow2", Some(DiskBus::Sata)),
            disk("disk-3.qcow2", Some(DiskBus::Virtio)),
        ];
        settle_buses(&mut disks, &sata, &ide);
        assert_eq!(disks.each_ref().map(|disk| disk.bus), [None, None, Some(DiskBus::Virtio)]);
        assert_eq!(bus_of(&ide, 1, &disks[1]), DiskBus::Ide);
        assert_eq!(controller(&ide), DiskBus::Ide);
        assert!(check(&ide, &disks, &[]).is_ok());
    }

    #[test]
    fn what_a_machine_cannot_have_is_refused() {
        let q35 = hardware(DiskBus::Virtio);
        assert!(check(&q35, &[Disk::first(), disk("disk-2.qcow2", Some(DiskBus::Ide))], &[]).is_err());
        let read_only = Disk { read_only: true, ..Disk::first() };
        assert!(check(&q35, std::slice::from_ref(&read_only), &[]).is_ok());
        assert!(check(&hardware(DiskBus::Sata), &[read_only], &[]).is_err());
        assert!(check(&q35, &[Disk::first(), Disk::first()], &[]).is_err());
        assert!(check(&q35, &[disk("../x.qcow2", None)], &[]).is_err());
        let drivers = Cd { drivers: true, ..Cd::default() };
        assert!(check(&q35, &[], &[drivers.clone(), drivers.clone()]).is_err());
        assert!(check(&q35, &[], &[Cd { iso: Some("/a.iso".into()), drivers: true, boot: 0 }]).is_err());
        assert!(check(&q35, &[], &[drivers]).is_ok());
    }

    #[test]
    fn disks_cross_the_bus_with_their_values() {
        let given = Disk { file: "/srv/w.vdi".into(), format: Format::Vdi, bus: Some(DiskBus::Sata), read_only: false, boot: 0 };
        let info = DiskInfo::of(&given, 1, &hardware(DiskBus::Virtio), Path::new("/m/u"), (2, 1));
        assert_eq!((info.file.as_str(), info.format.as_str(), info.bus.as_str(), info.own), ("/srv/w.vdi", "vdi", "sata", false));
        let own = DiskInfo::of(&Disk::first(), 0, &hardware(DiskBus::Virtio), Path::new("/m/u"), (2, 1));
        assert_eq!((own.file.as_str(), own.bus.as_str(), own.own), ("/m/u/disk.qcow2", "virtio", true));
        assert_eq!(Format::parse("vpc"), Some(Format::Vpc));
        assert!(Format::Raw.grows() && !Format::Vdi.grows());
    }
}
