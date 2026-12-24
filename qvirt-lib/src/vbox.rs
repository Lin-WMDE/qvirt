// SPDX-License-Identifier: GPL-3.0-only

//! A VirtualBox machine read for import: its settings file (`.vbox`) turned into what a QVirt
//! machine is made of, and the notes on what does not come along. Both layouts are read: the
//! one of VirtualBox 6.1 and 7.0, with the processor, the chipset and the clock in `Hardware`,
//! and the one of 7.1, which moved them into `Platform`.
//!
//! What a machine is: its name and first group, the template its `OSType` names, memory,
//! processors, the firmware, the disks and CD drives by their controllers, the network cards
//! with their model, address, cable and mode (NAT with its forwards, an internal network), the
//! shared folders, USB, a TPM, the clock and Hyper-V. What is not, and is noted: a saved state,
//! the UEFI variables and the TPM's contents, an appliance's shared folders, 3D, modes QVirt has not (bridged, host-only, NAT
//! networks), a controller QVirt has not. A machine with snapshots is refused: its disks are
//! difference images, which QEMU does not read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::folder::{self, Folder, FolderInfo, FolderState, MAX_FOLDERS};
use crate::hardware::{Arch, Board, Clock, DiskBus, Firmware, Hardware, Nic, Usb, Video};
use crate::network::{self, Forward, MAX_CARDS, Mode, Network, NetworkInfo};
use crate::ova::Member;
use crate::storage::{self, Format, MAX_CDS, MAX_DISKS};
use crate::template::{self, Template};

/// A disk of the plan: the image and the bus it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceDisk {
    /// The image, or the archive it is in.
    pub path: PathBuf,
    /// Where the image is in the archive `path`, for a disk of an `.ova`.
    pub within: Option<Member>,
    pub format: Format,
    pub bus: DiskBus,
}

impl SourceDisk {
    /// The image as a person reads it: its file, or the archive's path with its name in it.
    #[must_use]
    pub fn shown(&self) -> PathBuf {
        self.within.as_ref().map_or_else(|| self.path.clone(), |member| self.path.join(&member.name))
    }
}

/// What does not come along, or comes changed: a code a front end words, and what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ImportNote {
    /// One of the `NOTE_` codes.
    pub code: String,
    /// What it is about: a card's number, a controller, a file; empty for the machine.
    pub detail: String,
}

/// The machine had a saved state; it comes powered off.
pub const NOTE_SAVED_STATE: &str = "saved-state";
/// The machine had snapshots, which do not come along (their disks are not its current ones).
pub const NOTE_SNAPSHOTS: &str = "snapshots";
/// UEFI: the boot entries and the Secure Boot state stay in VirtualBox's NVRAM file.
pub const NOTE_UEFI_VARIABLES: &str = "uefi-variables";
/// The TPM comes empty: its keys stay with VirtualBox.
pub const NOTE_TPM_STATE: &str = "tpm-state";
/// A TPM 1.2, which QVirt has not.
pub const NOTE_TPM_12: &str = "tpm-1.2";
/// A controller QVirt has not: its disks go on SATA. Detail: the controller's type.
pub const NOTE_CONTROLLER: &str = "controller";
/// An IDE disk of a UEFI machine goes on SATA: IDE makes a machine that boots BIOS.
pub const NOTE_IDE_TO_SATA: &str = "ide-to-sata";
/// A card's mode QVirt has not: it comes as NAT. Detail: the card's number and the mode.
pub const NOTE_NETWORK_MODE: &str = "network-mode";
/// A card attached to nothing: it comes as NAT with its cable out. Detail: the card's number.
pub const NOTE_NOT_ATTACHED: &str = "not-attached";
/// A card model QVirt has not: it comes as e1000. Detail: the card's number and the model.
pub const NOTE_NIC_MODEL: &str = "nic-model";
/// A card bridged to a device of the host that is no bridge QEMU may join, nor a port of one:
/// it comes on NAT. Detail: the card's number and the device.
pub const NOTE_BRIDGE: &str = "bridge";
/// A card bridged in VirtualBox comes on NAT because the importer asked so
/// (`ImportOptions::bridges`). Detail: the card's number and VirtualBox's device.
pub const NOTE_BRIDGE_OFF: &str = "bridge-off";
/// A CD drive's image is not there, or a host drive: the drive comes empty. Detail: the image.
pub const NOTE_CD_EMPTY: &str = "cd-empty";
/// Floppy drives do not come along.
pub const NOTE_FLOPPY: &str = "floppy";
/// Shared folders do not come along: an appliance's, whose paths are another computer's, or as
/// the importer asked (`ImportOptions::folders`). Detail: how many.
pub const NOTE_SHARED_FOLDERS: &str = "shared-folders";
/// A shared folder's directory is not on the host or is closed to the user: the folder stays
/// behind, for the machine would not start with it. Detail: its path.
pub const NOTE_FOLDER_MISSING: &str = "folder-missing";
/// A shared folder for writing comes read-only: a guest that writes in it could put another file
/// of the user's in the place of what QVirt or a machine uses. Detail: its path and what that is,
/// on a line each.
pub const NOTE_FOLDER_READ_ONLY: &str = "folder-read-only";
/// A shared folder lies in one the guest of a machine writes in, which could put another directory
/// in its place: it stays behind. Detail: its path and the machine's name, on a line each.
pub const NOTE_FOLDER_REPLACEABLE: &str = "folder-replaceable";
/// The shared folders come, and the guest mounts them another way than VirtualBox's.
pub const NOTE_FOLDERS_MOUNT: &str = "folders-mount";
/// 3D acceleration does not come along: the screen is VGA.
pub const NOTE_3D: &str = "3d";
/// More disks, drives or cards than a QVirt machine has: the rest stay behind. Detail: what.
pub const NOTE_TOO_MANY: &str = "too-many";
/// The machine is in a group of groups: it comes into the first. Detail: the group path.
pub const NOTE_NESTED_GROUP: &str = "nested-group";
/// A card of an appliance on one of its networks, which QVirt has not: it comes on NAT. Detail:
/// the card's number and the network's name.
pub const NOTE_NETWORK_NAMED: &str = "network-named";
/// The appliance is signed: the signature is not checked, only the manifest's sums.
pub const NOTE_SIGNATURE: &str = "signature";

/// A note in English, for the command line; the windows word it in their language by its code.
#[must_use]
pub fn note_text(note: &ImportNote) -> String {
    let detail = note.detail.as_str();
    match note.code.as_str() {
        NOTE_SAVED_STATE => "the machine has a saved state, which does not come along: it comes powered off, as if its power was cut".into(),
        NOTE_SNAPSHOTS => "the snapshots do not come along, only the machine's current state".into(),
        NOTE_UEFI_VARIABLES => "the UEFI variables do not come along: the boot entries and Secure Boot's state; the firmware boots the disk's default loader".into(),
        NOTE_TPM_STATE => "the TPM comes empty: its keys stay with VirtualBox (BitLocker asks for its recovery key)".into(),
        NOTE_TPM_12 => "QVirt has no TPM 1.2: the machine comes without a TPM".into(),
        NOTE_CONTROLLER => format!("QVirt has no {detail} controller: its disks go on SATA, and Windows may not boot from them"),
        NOTE_IDE_TO_SATA => "the IDE disk of a UEFI machine goes on SATA".into(),
        NOTE_NETWORK_MODE => format!("card {detail} is attached in a way QVirt has not: it comes on NAT"),
        NOTE_NOT_ATTACHED => format!("card {detail} is attached to nothing: it comes on NAT with its cable out"),
        NOTE_BRIDGE => {
            let (number, device) = detail.split_once(' ').unwrap_or((detail, ""));
            format!("card {number} is bridged to {device}, which is no bridge of this host that QEMU may join: it comes on NAT")
        }
        NOTE_BRIDGE_OFF => {
            let (number, device) = detail.split_once(' ').unwrap_or((detail, ""));
            format!("card {number} is bridged to {device} in VirtualBox: it comes on NAT, as the importer asked")
        }
        NOTE_NIC_MODEL => format!("card {detail} is of a model QVirt has not: it comes as Intel e1000"),
        NOTE_CD_EMPTY => format!("the CD drive's image {detail} is not there: the drive comes empty"),
        NOTE_FLOPPY => "floppy drives do not come along".into(),
        NOTE_SHARED_FOLDERS => format!("{detail} shared folders do not come along"),
        NOTE_FOLDER_MISSING => format!("the shared folder {detail} is not there or cannot be read: it stays behind"),
        NOTE_FOLDER_READ_ONLY => {
            let (folder, used) = detail.split_once('\n').unwrap_or((detail, ""));
            format!("the shared folder {folder} comes read-only: writing in it, the guest could replace {used}")
        }
        NOTE_FOLDER_REPLACEABLE => {
            let (folder, machine) = detail.split_once('\n').unwrap_or((detail, ""));
            format!("the shared folder {folder} stays behind: it lies in one the guest of {machine} writes in, which could replace it")
        }
        NOTE_FOLDERS_MOUNT => "the shared folders are to be connected in the guest anew: qvirt folders NAME prints how, with --connect it does it in Windows".into(),
        NOTE_3D => "3D acceleration does not come along: the screen is VGA".into(),
        NOTE_TOO_MANY => format!("more than a QVirt machine has ({detail}): the rest stay behind"),
        NOTE_NESTED_GROUP => format!("the group {detail} has groups in it: the machine comes into the first"),
        NOTE_NETWORK_NAMED => {
            let (number, name) = detail.split_once(' ').unwrap_or((detail, ""));
            format!("card {number} is on the appliance's network {name}: it comes on NAT")
        }
        NOTE_SIGNATURE => "the appliance is signed: its signature is not checked, only the sums of its files".into(),
        other => format!("{other} {detail}"),
    }
}

/// What an import makes, as the daemon's `InspectImport` returns it: the machine's name, group
/// and template, its numbers and hardware as `CreateOptions` and `MachineDetails` carry them,
/// its disks with their sizes, its CD drives' images, its cards, its shared folders, every file
/// of the host the import reads and every directory it shares (`sources`, absolute) and the
/// notes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ImportPlan {
    pub name: String,
    pub group: String,
    /// The template's id.
    pub os: String,
    pub memory_mib: u32,
    pub cpus: u32,
    pub firmware: String,
    pub disk_bus: String,
    pub nic: String,
    pub video: String,
    pub usb: String,
    pub tpm: bool,
    pub clock: String,
    pub hyperv: bool,
    pub disks: Vec<ImportDisk>,
    /// The image of each CD drive; empty for an empty drive.
    pub cds: Vec<String>,
    pub networks: Vec<NetworkInfo>,
    /// The state of each says nothing here: `ready`.
    pub folders: Vec<FolderInfo>,
    pub sources: Vec<String>,
    pub notes: Vec<ImportNote>,
}

/// A disk of [`ImportPlan`]: `(sssttt)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ImportDisk {
    /// The image, absolute; one in an archive as the archive's path and its name in it.
    pub source: String,
    /// [`Format`].
    pub format: String,
    /// [`DiskBus`].
    pub bus: String,
    /// The size the guest sees, in bytes; 0 when it cannot be read.
    pub size: u64,
    /// What the image takes on the host, in bytes: about what a copy takes.
    pub used: u64,
    /// A spare place, so the type can grow without a new signature; 0.
    pub reserved: u64,
}

/// A VirtualBox machine as QVirt will have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub name: String,
    pub group: String,
    pub template: &'static Template,
    pub memory_mib: u32,
    pub cpus: u32,
    pub hardware: Hardware,
    /// In order; the first is the machine's boot disk.
    pub disks: Vec<SourceDisk>,
    /// The image of each CD drive; `None` for an empty drive.
    pub cds: Vec<Option<PathBuf>>,
    pub networks: Vec<Network>,
    pub folders: Vec<Folder>,
    pub notes: Vec<ImportNote>,
}

impl Plan {
    /// Every file of the host the import reads or attaches, absolute: the disks, or the archive
    /// they are in, and the images; and every directory it shares with the guest.
    #[must_use]
    pub fn sources(&self) -> Vec<PathBuf> {
        let mut sources: Vec<PathBuf> = Vec::new();
        let folders = self.folders.iter().map(|folder| &folder.path);
        for path in self.disks.iter().map(|disk| &disk.path).chain(self.cds.iter().flatten()).chain(folders) {
            if !sources.contains(path) {
                sources.push(path.clone());
            }
        }
        sources
    }

    /// The plan as the bus carries it; the disks' sizes are the daemon's to fill.
    #[must_use]
    pub fn info(&self) -> ImportPlan {
        let hardware = self.hardware;
        ImportPlan {
            name: self.name.clone(),
            group: self.group.clone(),
            os: self.template.id.to_owned(),
            memory_mib: self.memory_mib,
            cpus: self.cpus,
            firmware: hardware.firmware.as_str().to_owned(),
            disk_bus: hardware.disk_bus.as_str().to_owned(),
            nic: hardware.nic.as_str().to_owned(),
            video: hardware.video.as_str().to_owned(),
            usb: hardware.usb.as_str().to_owned(),
            tpm: hardware.tpm,
            clock: hardware.clock.as_str().to_owned(),
            hyperv: hardware.hyperv,
            disks: self
                .disks
                .iter()
                .map(|disk| ImportDisk {
                    source: disk.shown().to_string_lossy().into_owned(),
                    format: disk.format.as_str().to_owned(),
                    bus: disk.bus.as_str().to_owned(),
                    ..ImportDisk::default()
                })
                .collect(),
            cds: self.cds.iter().map(|cd| cd.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()).collect(),
            networks: self
                .networks
                .iter()
                .enumerate()
                .map(|(index, card)| {
                    let mut info = NetworkInfo::of(card, "", index, hardware.nic, String::new());
                    // A card that brings no address gets the machine's own, which its uuid
                    // makes: none yet.
                    if card.mac.is_empty() {
                        info.mac.clear();
                    }
                    info
                })
                .collect(),
            folders: self.folders.iter().map(|folder| FolderInfo::of(folder, FolderState::Ready)).collect(),
            sources: self.sources().iter().map(|path| path.to_string_lossy().into_owned()).collect(),
            notes: self.notes.clone(),
        }
    }
}

/// The template of a VirtualBox guest type (`OSType`): the system's own, else the generic one of
/// its family. VirtualBox names 64-bit types with `_64`.
#[must_use]
pub fn template_of(os_type: &str) -> &'static Template {
    let bits64 = os_type.ends_with("_64");
    let base = os_type.trim_end_matches("_64");
    let windows = |x64: &'static str, x86: &'static str| if bits64 { x64 } else { x86 };
    let id = match base {
        "Windows11" => "windows11",
        "Windows10" => windows("windows10", "windows10-32"),
        "Windows81" | "Windows8" => windows("windows81", "windows81-32"),
        "Windows7" => windows("windows7", "windows7-32"),
        "WindowsVista" => windows("windowsvista", "windowsvista-32"),
        "WindowsXP" => "windowsxp",
        "Windows2000" => "windows2000",
        "Windows2003" => "server2003",
        "Windows2008" => windows("server2008r2", "server2008"),
        "Windows2012" => "server2012r2",
        "Windows2016" => "server2016",
        "Windows2019" => "server2019",
        "Windows2022" => "server2022",
        "Windows2025" => "server2025",
        "ArchLinux" => "arch",
        _ if base.starts_with("Debian") => "debian",
        _ if base.contains("Mint") => "mint",
        _ if base.contains("ubuntu") || base.starts_with("Ubuntu") => "ubuntu",
        _ if base.starts_with("Fedora") => "fedora",
        _ if base.to_ascii_lowercase().starts_with("opensuse") => "opensuse",
        _ if base.starts_with("Windows") => "other",
        _ if base.starts_with("Linux") || base.starts_with("RedHat") || base.starts_with("Oracle") || base.starts_with("Gentoo") => {
            template::FALLBACK
        }
        _ => "other",
    };
    template::find(id).or_else(|| template::find("other")).unwrap_or(&template::TEMPLATES[0])
}

/// The child elements of `node` named `name`, in any namespace.
pub(crate) fn children<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &'static str) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    node.children().filter(move |child| child.has_tag_name(name))
}

pub(crate) fn child<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &'static str) -> Option<roxmltree::Node<'a, 'input>> {
    children(node, name).next()
}

/// The element at `path` under `node`, a step a name.
fn at<'a, 'input>(node: roxmltree::Node<'a, 'input>, path: &[&'static str]) -> Option<roxmltree::Node<'a, 'input>> {
    path.iter().try_fold(node, |node, name| child(node, name))
}

/// A hard disk a machine's drives name by its UUID: one of its media registry, or a disk of the
/// appliance it came in.
pub(crate) struct Medium {
    pub path: PathBuf,
    pub within: Option<Member>,
    /// VirtualBox's name of its format; an appliance's disk is a VMDK.
    pub format: String,
    /// Under another disk: a difference image, a snapshot's.
    pub differencing: bool,
}

/// A UUID as a key: VirtualBox writes it in braces in one place and without in another.
pub(crate) fn uuid_key(uuid: &str) -> String {
    uuid.trim().trim_start_matches('{').trim_end_matches('}').to_ascii_lowercase()
}

/// The hard disks and the CD images of a media registry, by UUID; their locations are under `dir`.
fn media(registry: Option<roxmltree::Node<'_, '_>>, dir: &Path) -> (HashMap<String, Medium>, HashMap<String, String>) {
    fn disks(node: roxmltree::Node<'_, '_>, dir: &Path, differencing: bool, out: &mut HashMap<String, Medium>) {
        for disk in children(node, "HardDisk") {
            if let Some(uuid) = disk.attribute("uuid") {
                out.insert(
                    uuid_key(uuid),
                    Medium {
                        path: dir.join(disk.attribute("location").unwrap_or_default()),
                        within: None,
                        format: disk.attribute("format").unwrap_or_default().to_owned(),
                        differencing,
                    },
                );
            }
            disks(disk, dir, true, out);
        }
    }
    let mut hard_disks = HashMap::new();
    let mut images = HashMap::new();
    if let Some(registry) = registry {
        if let Some(list) = child(registry, "HardDisks") {
            disks(list, dir, false, &mut hard_disks);
        }
        if let Some(list) = child(registry, "DVDImages") {
            for image in children(list, "Image") {
                if let (Some(uuid), Some(location)) = (image.attribute("uuid"), image.attribute("location")) {
                    images.insert(uuid_key(uuid), location.to_owned());
                }
            }
        }
    }
    (hard_disks, images)
}

/// The bus a VirtualBox controller's disks go on, and whether QVirt has that controller.
fn bus_of(controller: &str) -> (DiskBus, bool) {
    match controller {
        "AHCI" => (DiskBus::Sata, true),
        "PIIX3" | "PIIX4" | "ICH6" => (DiskBus::Ide, true),
        "VirtioSCSI" => (DiskBus::Virtio, true),
        _ => (DiskBus::Sata, false),
    }
}

/// The format of a VirtualBox disk QVirt takes; `None` for one it does not.
fn format_of(format: &str) -> Option<Format> {
    match format.to_ascii_uppercase().as_str() {
        "VDI" => Some(Format::Vdi),
        "VMDK" => Some(Format::Vmdk),
        "VHD" => Some(Format::Vpc),
        "VHDX" => Some(Format::Vhdx),
        _ => None,
    }
}

/// The model of a VirtualBox card; `None` for one QVirt has not.
fn nic_of(model: &str) -> Option<Nic> {
    match model {
        "Am79C970A" | "Am79C973" | "Am79C960" => Some(Nic::Pcnet),
        "82540EM" | "82543GC" | "82545EM" => Some(Nic::E1000),
        "82574" | "82583V" => Some(Nic::E1000e),
        "virtio" => Some(Nic::Virtio),
        _ => None,
    }
}

/// `080027A1B2C3` as `08:00:27:a1:b2:c3`.
pub(crate) fn mac_of(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() != 12 || !text.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let pairs: Vec<String> = text.as_bytes().chunks(2).map(|pair| String::from_utf8_lossy(pair).to_ascii_lowercase()).collect();
    network::parse_mac(&pairs.join(":"))
}

/// An internal network's name as QVirt takes it: what `network::valid_name` refuses becomes a
/// dash, and a name it still refuses is VirtualBox's default, `intnet`.
fn internal_name(name: &str) -> String {
    let fixed: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect();
    let fixed = fixed.trim_start_matches('.').to_owned();
    if network::valid_name(&fixed) { fixed } else { "intnet".to_owned() }
}

/// Puts each bridged card of `plan` on NAT, with a note: the importer wants no bridge.
pub fn drop_bridges(plan: &mut Plan) {
    for (index, card) in plan.networks.iter_mut().enumerate() {
        if card.mode == Mode::Bridge {
            plan.notes.push(ImportNote { code: NOTE_BRIDGE_OFF.into(), detail: format!("{} {}", index + 1, card.bridge) });
            card.mode = Mode::Nat;
            card.bridge.clear();
        }
    }
}

/// Leaves the shared folders of `plan` behind, with a note.
pub fn leave_folders(plan: &mut Plan) {
    if plan.folders.is_empty() {
        return;
    }
    plan.notes.retain(|note| ![NOTE_FOLDERS_MOUNT, NOTE_FOLDER_READ_ONLY].contains(&note.code.as_str()));
    plan.notes.push(ImportNote { code: NOTE_SHARED_FOLDERS.into(), detail: plan.folders.len().to_string() });
    plan.folders.clear();
}

/// Leaves behind the shared folders the machine would not start with, each with a note, and notes
/// that the guest mounts the others anew.
fn settle_folders(plan: &mut Plan) {
    let notes = &mut plan.notes;
    plan.folders.retain(|folder| {
        let there = folder.path.is_absolute() && std::fs::read_dir(&folder.path).is_ok();
        if !there {
            notes.push(ImportNote { code: NOTE_FOLDER_MISSING.into(), detail: folder.path.to_string_lossy().into_owned() });
        }
        there
    });
    if plan.folders.len() > MAX_FOLDERS {
        notes.push(ImportNote { code: NOTE_TOO_MANY.into(), detail: format!("folders {}", plan.folders.len()) });
        plan.folders.truncate(MAX_FOLDERS);
    }
    if !plan.folders.is_empty() {
        notes.push(ImportNote { code: NOTE_FOLDERS_MOUNT.into(), detail: String::new() });
    }
}

/// Leaves behind each shared folder of `plan` that lies in one the guest of a machine writes in,
/// which `replaceable` names, and makes read-only each one for writing in which the guest could
/// replace what `used` finds, by the folder and the plan with the folders that come. Notes both.
pub fn resolve_folders(plan: &mut Plan, replaceable: impl Fn(&Path) -> Option<String>, used: impl Fn(&Path, &Plan) -> Option<PathBuf>) {
    let mut notes = Vec::new();
    plan.folders.retain(|folder| {
        let machine = replaceable(&folder.path);
        notes.extend(machine.iter().map(|machine| ImportNote {
            code: NOTE_FOLDER_REPLACEABLE.into(),
            detail: format!("{}\n{machine}", folder.path.display()),
        }));
        machine.is_none()
    });
    for index in 0..plan.folders.len() {
        let folder = &plan.folders[index];
        if folder.read_only {
            continue;
        }
        if let Some(used) = used(&folder.path, plan) {
            let detail = format!("{}\n{}", folder.path.display(), used.display());
            notes.push(ImportNote { code: NOTE_FOLDER_READ_ONLY.into(), detail });
            plan.folders[index].read_only = true;
        }
    }
    let mount = plan.notes.iter().position(|note| note.code == NOTE_FOLDERS_MOUNT).map(|index| plan.notes.remove(index));
    plan.notes.append(&mut notes);
    plan.notes.extend(mount.filter(|_| !plan.folders.is_empty()));
}

/// Gives each bridged card of `plan` the bridge `bridge_for` finds for the host device VirtualBox
/// bridged it to; a card it finds none for comes on NAT, with a note.
pub fn resolve_bridges(plan: &mut Plan, bridge_for: impl Fn(&str) -> Option<String>) {
    for (index, card) in plan.networks.iter_mut().enumerate() {
        if card.mode != Mode::Bridge {
            continue;
        }
        if let Some(bridge) = bridge_for(&card.bridge) {
            card.bridge = bridge;
        } else {
            plan.notes.push(ImportNote { code: NOTE_BRIDGE.into(), detail: format!("{} {}", index + 1, card.bridge) });
            card.mode = Mode::Nat;
            card.bridge.clear();
        }
    }
}

/// Reads the settings file `xml` of a VirtualBox machine in the directory `dir`.
///
/// # Errors
///
/// The text is not a VirtualBox machine, or one QVirt does not take: an ARM machine, one whose
/// disk is a difference image (it has snapshots), one without a disk, a disk not in its own
/// media registry or of a format QVirt does not take; in words for the daemon's refusal.
pub fn plan(xml: &str, dir: &Path) -> Result<Plan, String> {
    let document = roxmltree::Document::parse(xml).map_err(|error| format!("the file is no VirtualBox machine: {error}"))?;
    let machine = child(document.root_element(), "Machine").filter(|_| document.root_element().has_tag_name("VirtualBox"));
    let Some(machine) = machine else {
        return Err("the file is no VirtualBox machine: it has no Machine element".into());
    };
    let (hard_disks, images) = media(child(machine, "MediaRegistry"), dir);
    let mut plan = machine_plan(machine, &hard_disks, &images, dir, |uuid| {
        format!("disk {uuid} is not in the machine's own media registry: VirtualBox keeps it in its global one; move the machine to VirtualBox 4 or later settings")
    })?;
    settle_folders(&mut plan);
    Ok(plan)
}

/// Reads the `Machine` element of a VirtualBox machine: of its settings file, or the one an
/// appliance VirtualBox exported carries. Its drives' disks are among `hard_disks` and their
/// images among `images` (locations under `dir`), by UUID; `missing` words a disk that is not.
/// The shared folders are as VirtualBox has them, whether or not the host has their directories.
///
/// # Errors
///
/// As [`plan`].
#[allow(clippy::too_many_lines)] // one part of the machine after another
pub(crate) fn machine_plan(
    machine: roxmltree::Node<'_, '_>,
    hard_disks: &HashMap<String, Medium>,
    images: &HashMap<String, String>,
    dir: &Path,
    missing: impl Fn(&str) -> String,
) -> Result<Plan, String> {
    let Some(hardware_node) = child(machine, "Hardware") else {
        return Err("the VirtualBox machine has no Hardware element".into());
    };
    // 7.1 moved the processor, the chipset and the clock into Platform.
    let platform = child(machine, "Platform");
    if platform.and_then(|platform| platform.attribute("architecture")).is_some_and(|arch| arch != "x86") {
        return Err("an ARM VirtualBox machine is not imported".into());
    }
    let settings = platform.unwrap_or(hardware_node);
    let mut notes = Vec::new();
    let mut note = |code: &str, detail: String| notes.push(ImportNote { code: code.to_owned(), detail });

    let name = machine.attribute("name").unwrap_or("VirtualBox").trim().to_owned();
    let groups = at(machine, &["Groups", "Group"]).and_then(|group| group.attribute("name")).unwrap_or("/");
    let parts: Vec<&str> = groups.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() > 1 {
        note(NOTE_NESTED_GROUP, groups.to_owned());
    }
    let group = parts.first().copied().unwrap_or_default().to_owned();
    let template = template_of(machine.attribute("OSType").unwrap_or_default());
    if machine.attribute("stateFile").is_some_and(|file| !file.is_empty()) {
        note(NOTE_SAVED_STATE, String::new());
    }

    let memory_mib = child(hardware_node, "Memory").and_then(|memory| memory.attribute("RAMSize")).and_then(|size| size.parse().ok()).unwrap_or(template.memory_mib);
    let cpus = child(settings, "CPU").and_then(|cpu| cpu.attribute("count")).and_then(|count| count.parse().ok()).unwrap_or(1);
    let firmware = match child(hardware_node, "Firmware").and_then(|firmware| firmware.attribute("type")) {
        Some(kind) if kind.starts_with("EFI") || kind == "2" => Firmware::Uefi,
        _ => Firmware::Bios,
    };
    if firmware == Firmware::Uefi {
        note(NOTE_UEFI_VARIABLES, String::new());
    }
    let tpm = match child(hardware_node, "TrustedPlatformModule").and_then(|tpm| tpm.attribute("type")) {
        Some("v2_0" | "Swtpm") => true,
        Some("v1_2") => {
            note(NOTE_TPM_12, String::new());
            false
        }
        _ => false,
    };
    if tpm {
        note(NOTE_TPM_STATE, String::new());
    }
    let clock = match child(settings, "RTC").and_then(|rtc| rtc.attribute("localOrUTC")) {
        Some("UTC") => Clock::Utc,
        _ => Clock::Localtime,
    };
    let hyperv = match child(hardware_node, "Paravirt").and_then(|paravirt| paravirt.attribute("provider")) {
        Some("HyperV") => true,
        None | Some("Default") => template.hardware.hyperv,
        Some(_) => false,
    };
    let controllers: Vec<&str> = at(hardware_node, &["USB", "Controllers"])
        .map(|list| children(list, "Controller").filter_map(|controller| controller.attribute("type")).collect())
        .unwrap_or_default();
    let usb = if controllers.is_empty() || controllers.iter().any(|kind| matches!(*kind, "XHCI" | "EHCI")) { Usb::Xhci } else { Usb::Uhci };
    if child(hardware_node, "Display").and_then(|display| display.attribute("accelerate3D")) == Some("true") {
        note(NOTE_3D, String::new());
    }
    let mut folders: Vec<Folder> = Vec::new();
    for shared in at(hardware_node, &["SharedFolders"]).into_iter().flat_map(|list| children(list, "SharedFolder")) {
        let taken: Vec<String> = folders.iter().map(|folder| folder.tag.clone()).collect();
        folders.push(Folder {
            path: PathBuf::from(shared.attribute("hostPath").unwrap_or_default()),
            tag: folder::free_tag(shared.attribute("name").unwrap_or_default(), &taken),
            read_only: shared.attribute("writable") != Some("true"),
        });
    }

    // The drives, by controller, port and device.
    let mut disks = Vec::new();
    let mut cds = Vec::new();
    let mut floppy = false;
    let mut controllers_noted = Vec::new();
    for controller in at(hardware_node, &["StorageControllers"]).into_iter().flat_map(|list| children(list, "StorageController")) {
        let kind = controller.attribute("type").unwrap_or_default();
        let (bus, known) = bus_of(kind);
        let mut devices: Vec<roxmltree::Node<'_, '_>> = children(controller, "AttachedDevice").collect();
        let place = |device: &roxmltree::Node<'_, '_>, name| device.attribute(name).and_then(|value| value.parse::<u32>().ok()).unwrap_or(0);
        devices.sort_by_key(|device| (place(device, "port"), place(device, "device")));
        for device in devices {
            match device.attribute("type") {
                Some("HardDisk") => {
                    let uuid = child(device, "Image").and_then(|image| image.attribute("uuid")).unwrap_or_default();
                    let Some(medium) = hard_disks.get(&uuid_key(uuid)) else {
                        return Err(missing(uuid));
                    };
                    if medium.differencing {
                        return Err("the machine has snapshots: its disks are VirtualBox difference images, which QEMU does not read; delete the snapshots in VirtualBox and import it again".into());
                    }
                    let Some(format) = format_of(&medium.format) else {
                        let shown = medium.within.as_ref().map_or_else(|| medium.path.display().to_string(), |member| member.name.clone());
                        return Err(format!("disk {shown} is in {} format, which QVirt does not take", medium.format));
                    };
                    if !known && !controllers_noted.contains(&kind) {
                        controllers_noted.push(kind);
                        note(NOTE_CONTROLLER, kind.to_owned());
                    }
                    disks.push(SourceDisk { path: medium.path.clone(), within: medium.within.clone(), format, bus });
                }
                Some("DVD") => {
                    let image = child(device, "Image").and_then(|image| image.attribute("uuid")).and_then(|uuid| images.get(&uuid_key(uuid)));
                    let path = image.map(|location| dir.join(location)).filter(|path| path.is_file());
                    if path.is_none() && (image.is_some() || child(device, "HostDrive").is_some()) {
                        note(NOTE_CD_EMPTY, image.cloned().or_else(|| child(device, "HostDrive").and_then(|drive| drive.attribute("src")).map(str::to_owned)).unwrap_or_default());
                    }
                    cds.push(path);
                }
                Some("Floppy") => floppy = true,
                _ => {}
            }
        }
    }
    if floppy {
        note(NOTE_FLOPPY, String::new());
    }
    if disks.is_empty() {
        return Err("the VirtualBox machine has no disk".into());
    }
    if machine.attribute("currentSnapshot").is_some() || child(machine, "Snapshot").is_some() {
        note(NOTE_SNAPSHOTS, String::new());
    }
    // The cards, by slot.
    let mut adapters: Vec<roxmltree::Node<'_, '_>> = at(hardware_node, &["Network"])
        .into_iter()
        .flat_map(|list| children(list, "Adapter"))
        .filter(|adapter| adapter.attribute("enabled") == Some("true"))
        .collect();
    adapters.sort_by_key(|adapter| adapter.attribute("slot").and_then(|slot| slot.parse::<u32>().ok()).unwrap_or(0));
    let mut networks = Vec::new();
    for adapter in adapters {
        let number = (networks.len() + 1).to_string();
        let model = adapter.attribute("type").unwrap_or("Am79C973");
        let nic = nic_of(model).unwrap_or_else(|| {
            note(NOTE_NIC_MODEL, format!("{number} {model}"));
            Nic::E1000
        });
        let mut card = Network {
            nic: Some(nic),
            mac: adapter.attribute("MACAddress").and_then(mac_of).unwrap_or_default(),
            link: adapter.attribute("cable") != Some("false"),
            ..Network::default()
        };
        let attachment = adapter.children().find(|node| node.is_element() && !node.has_tag_name("DisabledModes"));
        match attachment.map(|node| node.tag_name().name()) {
            Some("NAT") => {
                let nat = attachment.unwrap_or(adapter);
                card.forwards = children(nat, "Forwarding")
                    .filter_map(|rule| {
                        Some(Forward {
                            // VirtualBox's NATProtocol: 0 is UDP, 1 TCP.
                            protocol: if rule.attribute("proto") == Some("0") { "udp" } else { "tcp" }.to_owned(),
                            // An empty host address is every address, as VirtualBox has it.
                            host_addr: rule.attribute("hostip").filter(|ip| !ip.is_empty()).unwrap_or("0.0.0.0").to_owned(),
                            host_port: rule.attribute("hostport")?.parse().ok()?,
                            guest_port: rule.attribute("guestport")?.parse().ok()?,
                        })
                    })
                    .collect();
            }
            Some("InternalNetwork") => {
                card.mode = Mode::Internal;
                card.internal = internal_name(attachment.and_then(|node| node.attribute("name")).unwrap_or("intnet"));
            }
            // VirtualBox bridges to a device of the host; which bridge of this host that is,
            // `resolve_bridges` finds.
            Some("BridgedInterface") => {
                card.mode = Mode::Bridge;
                attachment.and_then(|node| node.attribute("name")).unwrap_or_default().clone_into(&mut card.bridge);
            }
            Some(mode) => note(NOTE_NETWORK_MODE, format!("{number} {mode}")),
            None => {
                note(NOTE_NOT_ATTACHED, number);
                card.link = false;
            }
        }
        networks.push(card);
    }
    Ok(assemble(Parts {
        name,
        group,
        template,
        memory_mib,
        cpus,
        firmware,
        video: Video::Vga,
        usb,
        tpm,
        clock,
        hyperv,
        disks,
        cds,
        networks,
        folders,
        notes,
    }))
}

/// What a machine of an import is made of, before [`assemble`] fits it to a QVirt machine.
pub(crate) struct Parts {
    pub name: String,
    pub group: String,
    pub template: &'static Template,
    pub memory_mib: u32,
    pub cpus: u32,
    pub firmware: Firmware,
    pub video: Video,
    pub usb: Usb,
    pub tpm: bool,
    pub clock: Clock,
    pub hyperv: bool,
    /// In order, the first the boot disk; at least one.
    pub disks: Vec<SourceDisk>,
    pub cds: Vec<Option<PathBuf>>,
    /// Each with its own model; [`assemble`] takes the first's for the machine's.
    pub networks: Vec<Network>,
    pub folders: Vec<Folder>,
    pub notes: Vec<ImportNote>,
}

/// Fits `parts` to a QVirt machine: what is more than it has stays behind, the machine's bus is
/// its first disk's (UEFI boots no IDE disk here) and its card model its first card's.
pub(crate) fn assemble(parts: Parts) -> Plan {
    let Parts { name, group, template, memory_mib, cpus, firmware, video, usb, tpm, clock, hyperv, mut disks, mut cds, mut networks, folders, mut notes } = parts;
    let mut note = |code: &str, detail: String| notes.push(ImportNote { code: code.to_owned(), detail });
    let (all_disks, all_cds) = (disks.len(), cds.len());
    disks.truncate(MAX_DISKS);
    cds.truncate(MAX_CDS);
    if networks.len() > MAX_CARDS {
        note(NOTE_TOO_MANY, format!("cards {}", networks.len()));
        networks.truncate(MAX_CARDS);
    }
    let mut disk_bus = disks.first().map_or(DiskBus::Sata, |disk| disk.bus);
    if firmware == Firmware::Uefi && disk_bus == DiskBus::Ide {
        note(NOTE_IDE_TO_SATA, String::new());
        disk_bus = DiskBus::Sata;
    }
    // The machine's card model is the first card's; a card of it has none of its own.
    let nic = networks.first().and_then(|card| card.nic).unwrap_or(template.hardware.nic);
    for card in &mut networks {
        if card.nic == Some(nic) {
            card.nic = None;
        }
    }
    let hardware = Hardware {
        arch: Arch::X86_64,
        board: Board::Generic,
        firmware,
        disk_bus,
        nic,
        video,
        usb,
        tpm,
        drivers: false,
        clock,
        hyperv,
    };
    // The other disks on the controller the machine has, as a change of bus moves them.
    let controller = storage::controller(&hardware);
    for (index, disk) in disks.iter_mut().enumerate() {
        if index == 0 {
            disk.bus = disk_bus;
        } else if disk.bus != DiskBus::Virtio && disk.bus != controller {
            disk.bus = controller;
        }
    }
    // The controller's places take the disks off virtio and every CD drive: what does not fit
    // stays behind, the CD drives before the disks.
    let room = storage::controller_places(&hardware);
    let mut taken = 0;
    disks.retain(|disk| {
        taken += usize::from(disk.bus == controller);
        disk.bus != controller || taken <= room
    });
    cds.truncate(room.saturating_sub(taken.min(room)));
    if disks.len() < all_disks {
        note(NOTE_TOO_MANY, format!("disks {all_disks}"));
    }
    if cds.len() < all_cds {
        note(NOTE_TOO_MANY, format!("cd {all_cds}"));
    }
    Plan { name, group, template, memory_mib, cpus: cpus.max(1), hardware, disks, cds, networks, folders, notes }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{NOTE_IDE_TO_SATA, NOTE_NETWORK_MODE, NOTE_NOT_ATTACHED, NOTE_SAVED_STATE, NOTE_UEFI_VARIABLES, plan, template_of};
    use crate::hardware::{Clock, DiskBus, Firmware, Nic, Usb};
    use crate::network::Mode;
    use crate::storage::Format;

    /// A Windows 10 machine as VirtualBox 7.1 writes it: Platform, EFI, TPM 2.0, SATA and an
    /// `NVMe` disk, a CD with an ISO, a NAT card with forwards, an internal network, a bridged
    /// card and one attached to nothing.
    const WINDOWS_71: &str = r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.20-linux">
  <Machine uuid="{1}" name="Win 10" OSType="Windows10_64" stateFile="Snapshots/{1}.sav">
    <MediaRegistry>
      <HardDisks>
        <HardDisk uuid="{a}" location="Win 10.vdi" format="VDI" type="Normal"/>
        <HardDisk uuid="{b}" location="/srv/data.vmdk" format="VMDK" type="Normal"/>
      </HardDisks>
      <DVDImages>
        <Image uuid="{c}" location="/nonexistent/win.iso"/>
      </DVDImages>
    </MediaRegistry>
    <Groups><Group name="/Lab/Windows"/></Groups>
    <Platform architecture="x86">
      <Chipset type="ICH9"/>
      <RTC localOrUTC="local"/>
      <CPU count="4"/>
      <x86><CPU><PAE enabled="true"/></CPU></x86>
    </Platform>
    <Hardware>
      <Memory RAMSize="8192"/>
      <Firmware type="EFI"/>
      <TrustedPlatformModule type="v2_0"/>
      <Paravirt provider="Default"/>
      <Display controller="VBoxSVGA" VRAMSize="128"/>
      <USB><Controllers><Controller name="xHCI" type="XHCI"/></Controllers></USB>
      <Network>
        <Adapter slot="0" enabled="true" MACAddress="080027A1B2C3" type="82540EM">
          <NAT><Forwarding name="rdp" proto="1" hostport="3389" guestport="3389"/><Forwarding name="dns" proto="0" hostip="127.0.0.1" hostport="5353" guestport="53"/></NAT>
        </Adapter>
        <Adapter slot="1" enabled="true" MACAddress="080027000002" type="virtio"><InternalNetwork name="my lab"/></Adapter>
        <Adapter slot="2" enabled="true" MACAddress="080027000003" type="82540EM"><DisabledModes><NAT/></DisabledModes><BridgedInterface name="eth0"/></Adapter>
        <Adapter slot="3" enabled="true" MACAddress="080027000004" type="82540EM" cable="false"/>
        <Adapter slot="4" enabled="false" type="82540EM"/>
        <Adapter slot="5" enabled="true" MACAddress="080027000005" type="82540EM"><HostOnlyInterface name="vboxnet0"/></Adapter>
      </Network>
      <StorageControllers>
        <StorageController name="NVMe" type="NVMe" PortCount="1">
          <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{b}"/></AttachedDevice>
        </StorageController>
        <StorageController name="SATA" type="AHCI" PortCount="2">
          <AttachedDevice type="DVD" port="1" device="0"><Image uuid="{c}"/></AttachedDevice>
          <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{a}"/></AttachedDevice>
        </StorageController>
      </StorageControllers>
    </Hardware>
  </Machine>
</VirtualBox>"#;

    /// An Ubuntu machine as VirtualBox 6.1 and 7.0 write it: everything in Hardware, BIOS, IDE.
    const UBUNTU_61: &str = r#"<VirtualBox xmlns="http://www.virtualbox.org/" version="1.18-linux">
  <Machine uuid="{2}" name="ubuntu" OSType="Ubuntu_64">
    <MediaRegistry><HardDisks><HardDisk uuid="{d}" location="ubuntu.vdi" format="VDI" type="Normal"/></HardDisks></MediaRegistry>
    <Hardware>
      <CPU count="2"/>
      <Memory RAMSize="2048"/>
      <RTC localOrUTC="UTC"/>
      <Network><Adapter slot="0" enabled="true" MACAddress="0800270000AA" type="Am79C973"><NAT/></Adapter></Network>
      <StorageControllers>
        <StorageController name="IDE" type="PIIX4" PortCount="2">
          <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{d}"/></AttachedDevice>
          <AttachedDevice type="DVD" port="1" device="0"/>
        </StorageController>
      </StorageControllers>
    </Hardware>
  </Machine>
</VirtualBox>"#;

    #[test]
    fn shared_folders_come_where_their_directories_are() {
        let dir = std::env::temp_dir().join(format!("qvirt-vbox-folders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let here = dir.to_string_lossy();
        let folders = format!(
            r#"<SharedFolders>
        <SharedFolder name="My docs" hostPath="{here}" writable="true" autoMount="true"/>
        <SharedFolder name="My-docs" hostPath="{here}" writable="false"/>
        <SharedFolder name="gone" hostPath="{here}/gone" writable="true"/>
      </SharedFolders>
      <StorageControllers>"#
        );
        let xml = UBUNTU_61.replacen("<StorageControllers>", &folders, 1);
        let mut plan = plan(&xml, Path::new("/vms")).unwrap();
        let tags: Vec<(&str, bool)> = plan.folders.iter().map(|folder| (folder.tag.as_str(), folder.read_only)).collect();
        assert_eq!(tags, [("My-docs", false), ("My-docs-2", true)]);
        assert_eq!(codes(&plan), [super::NOTE_FOLDER_MISSING, super::NOTE_FOLDERS_MOUNT]);
        crate::folder::check(&plan.hardware, &plan.folders).unwrap();
        // The caller allows what the guest gets, not only what the import reads.
        assert_eq!(plan.sources().iter().filter(|path| **path == dir).count(), 1);
        assert_eq!(plan.info().folders.len(), 2);
        // One closed for writing says so before how they are mounted, and no more once none comes.
        super::resolve_folders(&mut plan, |_| None, |path, plan| (plan.folders.len() == 2).then(|| path.join("vm")));
        assert!(plan.folders.iter().all(|folder| folder.read_only));
        assert_eq!(codes(&plan), [super::NOTE_FOLDER_MISSING, super::NOTE_FOLDER_READ_ONLY, super::NOTE_FOLDERS_MOUNT]);
        assert_eq!(plan.notes[1].detail, format!("{here}\n{here}/vm"));
        let mut none = plan.clone();
        super::resolve_folders(&mut none, |_| Some("debian".into()), |_, _| None);
        assert_eq!((none.folders.len(), codes(&none).last().copied()), (0, Some(super::NOTE_FOLDER_REPLACEABLE)));
        super::leave_folders(&mut plan);
        assert_eq!(codes(&plan), [super::NOTE_FOLDER_MISSING, super::NOTE_SHARED_FOLDERS]);
        assert_eq!((plan.notes[1].detail.as_str(), plan.folders.len(), plan.sources().contains(&dir)), ("2", 0, false));
        // No more than a machine has.
        let many = format!(r#"<SharedFolder name="docs" hostPath="{here}" writable="true"/>"#).repeat(10);
        let xml = UBUNTU_61.replacen("<StorageControllers>", &format!("<SharedFolders>{many}</SharedFolders><StorageControllers>"), 1);
        let plan = super::plan(&xml, Path::new("/vms")).unwrap();
        assert_eq!((plan.folders.len(), plan.notes[0].detail.as_str()), (crate::folder::MAX_FOLDERS, "folders 10"));
        std::fs::remove_dir(&dir).unwrap();
    }

    fn codes(plan: &super::Plan) -> Vec<&str> {
        plan.notes.iter().map(|note| note.code.as_str()).collect()
    }

    #[test]
    fn a_virtualbox_7_1_windows_machine() {
        let plan = plan(WINDOWS_71, Path::new("/home/u/VirtualBox VMs/Win 10")).unwrap();
        assert_eq!((plan.name.as_str(), plan.group.as_str(), plan.template.id), ("Win 10", "Lab", "windows10"));
        assert_eq!((plan.memory_mib, plan.cpus), (8192, 4));
        let hardware = plan.hardware;
        assert_eq!((hardware.firmware, hardware.tpm, hardware.clock, hardware.usb), (Firmware::Uefi, true, Clock::Localtime, Usb::Xhci));
        // Default paravirtualization of a Windows guest is Hyper-V, as the template has it.
        assert!(hardware.hyperv);
        // The NVMe controller comes first, and its disk goes on SATA; the SATA disk after it.
        assert_eq!(plan.disks.len(), 2);
        assert_eq!((plan.disks[0].path.as_path(), plan.disks[0].format, plan.disks[0].bus), (Path::new("/srv/data.vmdk"), Format::Vmdk, DiskBus::Sata));
        assert_eq!(plan.disks[1].path, Path::new("/home/u/VirtualBox VMs/Win 10/Win 10.vdi"));
        assert_eq!(hardware.disk_bus, DiskBus::Sata);
        // The ISO is not there: the drive comes empty.
        assert_eq!(plan.cds, [None]);
        assert_eq!(plan.networks.len(), 5);
        let nat = &plan.networks[0];
        assert_eq!((nat.mode, nat.nic, nat.mac.as_str()), (Mode::Nat, None, "08:00:27:a1:b2:c3"));
        assert_eq!(hardware.nic, Nic::E1000);
        assert_eq!(nat.forwards[0].hostfwd(), "tcp:0.0.0.0:3389-:3389");
        assert_eq!(nat.forwards[1].hostfwd(), "udp:127.0.0.1:5353-:53");
        let internal = &plan.networks[1];
        assert_eq!((internal.mode, internal.internal.as_str(), internal.nic), (Mode::Internal, "my-lab", Some(Nic::Virtio)));
        assert!(!plan.networks[3].link);
        assert_eq!(plan.networks[4].mode, Mode::Nat);
        assert!(plan.notes.contains(&super::ImportNote { code: NOTE_NETWORK_MODE.into(), detail: "5 HostOnlyInterface".into() }));
        let codes = codes(&plan);
        for code in ["saved-state", "uefi-variables", "tpm-state", "controller", "cd-empty", "network-mode", "not-attached", "nested-group"] {
            assert!(codes.contains(&code), "{code} in {codes:?}");
        }
        // A bridged card keeps VirtualBox's device until the host's bridge is found for it.
        assert_eq!((plan.networks[2].mode, plan.networks[2].bridge.as_str()), (Mode::Bridge, "eth0"));
        let mut found = plan.clone();
        super::resolve_bridges(&mut found, |device| (device == "eth0").then(|| "br0".to_owned()));
        assert_eq!((found.networks[2].mode, found.networks[2].bridge.as_str()), (Mode::Bridge, "br0"));
        let mut none = plan.clone();
        super::resolve_bridges(&mut none, |_| None);
        assert_eq!((none.networks[2].mode, none.networks[2].bridge.as_str()), (Mode::Nat, ""));
        assert!(none.notes.contains(&super::ImportNote { code: super::NOTE_BRIDGE.into(), detail: "3 eth0".into() }));
        let mut off = plan.clone();
        super::drop_bridges(&mut off);
        assert_eq!((off.networks[2].mode, off.networks[2].bridge.as_str(), off.networks[2].link), (Mode::Nat, "", plan.networks[2].link));
        assert!(off.notes.contains(&super::ImportNote { code: super::NOTE_BRIDGE_OFF.into(), detail: "3 eth0".into() }));
        assert!(plan.notes.contains(&super::ImportNote { code: NOTE_NOT_ATTACHED.into(), detail: "4".into() }));
        assert_eq!(plan.sources(), [Path::new("/srv/data.vmdk"), Path::new("/home/u/VirtualBox VMs/Win 10/Win 10.vdi")]);
        let info = plan.info();
        assert_eq!((info.os.as_str(), info.firmware.as_str(), info.disks[0].bus.as_str()), ("windows10", "uefi", "sata"));
        assert_eq!(info.networks[0].mac, "08:00:27:a1:b2:c3");
    }

    #[test]
    fn a_virtualbox_6_1_ubuntu_machine() {
        let plan = plan(UBUNTU_61, Path::new("/vms/ubuntu")).unwrap();
        assert_eq!((plan.template.id, plan.memory_mib, plan.cpus), ("ubuntu", 2048, 2));
        assert_eq!((plan.hardware.firmware, plan.hardware.disk_bus, plan.hardware.clock), (Firmware::Bios, DiskBus::Ide, Clock::Utc));
        assert_eq!((plan.hardware.nic, plan.hardware.hyperv), (Nic::Pcnet, false));
        // The empty drive comes as an empty drive, with no note.
        assert_eq!(plan.cds, [None]);
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
        assert_eq!(plan.group, "");
    }

    #[test]
    fn what_cannot_come_is_refused_or_noted() {
        // UEFI with an IDE disk: the disk goes on SATA.
        let uefi = UBUNTU_61.replace("<Memory RAMSize=\"2048\"/>", "<Memory RAMSize=\"2048\"/><Firmware type=\"EFI\"/>");
        let plan = plan(&uefi, Path::new("/vms/ubuntu")).unwrap();
        assert_eq!(plan.hardware.disk_bus, DiskBus::Sata);
        assert!(codes(&plan).contains(&NOTE_IDE_TO_SATA) && codes(&plan).contains(&NOTE_UEFI_VARIABLES));
        // Snapshots: the current disk is a difference image under the base one.
        let snapshots = UBUNTU_61.replace(
            "<HardDisk uuid=\"{d}\" location=\"ubuntu.vdi\" format=\"VDI\" type=\"Normal\"/>",
            "<HardDisk uuid=\"{base}\" location=\"ubuntu.vdi\" format=\"VDI\"><HardDisk uuid=\"{d}\" location=\"Snapshots/{d}.vdi\" format=\"VDI\"/></HardDisk>",
        );
        assert!(super::plan(&snapshots, Path::new("/vms")).unwrap_err().starts_with("the machine has snapshots"));
        let raw = UBUNTU_61.replace("format=\"VDI\"", "format=\"iSCSI\"");
        assert!(super::plan(&raw, Path::new("/vms")).unwrap_err().contains("iSCSI format"));
        let arm = UBUNTU_61.replace("<Hardware>", "<Platform architecture=\"ARM\"/><Hardware>");
        assert_eq!(super::plan(&arm, Path::new("/vms")).unwrap_err(), "an ARM VirtualBox machine is not imported");
        assert!(super::plan("<VirtualBox/>", Path::new("/vms")).is_err());
        assert!(super::plan("not xml", Path::new("/vms")).is_err());
        let saved = UBUNTU_61.replace("OSType=\"Ubuntu_64\"", "OSType=\"Ubuntu_64\" stateFile=\"x.sav\"");
        assert!(codes(&super::plan(&saved, Path::new("/vms")).unwrap()).contains(&NOTE_SAVED_STATE));
        // Four more disks on SATA move onto i440FX's IDE, which has four places: one disk and
        // the CD drive stay behind, as the plan says, and the machine passes the checks.
        let crowded = UBUNTU_61
            .replace(
                "format=\"VDI\" type=\"Normal\"/></HardDisks>",
                "format=\"VDI\" type=\"Normal\"/><HardDisk uuid=\"{e}\" location=\"e.vdi\" format=\"VDI\"/><HardDisk uuid=\"{f}\" location=\"f.vdi\" format=\"VDI\"/><HardDisk uuid=\"{g}\" location=\"g.vdi\" format=\"VDI\"/><HardDisk uuid=\"{h}\" location=\"h.vdi\" format=\"VDI\"/></HardDisks>",
            )
            .replace(
                "</StorageControllers>",
                "<StorageController name=\"SATA\" type=\"AHCI\" PortCount=\"4\"><AttachedDevice type=\"HardDisk\" port=\"0\" device=\"0\"><Image uuid=\"{e}\"/></AttachedDevice><AttachedDevice type=\"HardDisk\" port=\"1\" device=\"0\"><Image uuid=\"{f}\"/></AttachedDevice><AttachedDevice type=\"HardDisk\" port=\"2\" device=\"0\"><Image uuid=\"{g}\"/></AttachedDevice><AttachedDevice type=\"HardDisk\" port=\"3\" device=\"0\"><Image uuid=\"{h}\"/></AttachedDevice></StorageController></StorageControllers>",
            );
        let plan = super::plan(&crowded, Path::new("/vms/ubuntu")).unwrap();
        assert_eq!((plan.disks.len(), plan.cds.len()), (4, 0));
        assert!(plan.disks.iter().all(|disk| disk.bus == DiskBus::Ide));
        let too_many: Vec<&str> = plan.notes.iter().filter(|note| note.code == super::NOTE_TOO_MANY).map(|note| note.detail.as_str()).collect();
        assert_eq!(too_many, ["disks 5", "cd 1"]);
        let disks: Vec<crate::storage::Disk> =
            plan.disks.iter().map(|disk| crate::storage::Disk { file: disk.path.clone(), format: disk.format, bus: Some(disk.bus), read_only: false, boot: 0 }).collect();
        assert_eq!(crate::storage::check(&plan.hardware, &disks, &[]), Ok(()));
    }

    #[test]
    fn guest_types_name_templates() {
        let id = |os| template_of(os).id;
        assert_eq!(id("Windows11_64"), "windows11");
        assert_eq!(id("Windows10"), "windows10-32");
        assert_eq!(id("Windows7_64"), "windows7");
        assert_eq!(id("WindowsXP"), "windowsxp");
        assert_eq!(id("Windows2019_64"), "server2019");
        assert_eq!(id("Debian12_64"), "debian");
        assert_eq!(id("Ubuntu22_LTS_64"), "ubuntu");
        assert_eq!(id("Fedora_64"), "fedora");
        assert_eq!(id("OpenSUSE_Leap_64"), "opensuse");
        assert_eq!(id("ArchLinux_64"), "arch");
        assert_eq!(id("Linux26_64"), "linux");
        assert_eq!(id("FreeBSD_64"), "other");
        assert_eq!(id(""), "other");
    }
}
