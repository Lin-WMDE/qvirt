// SPDX-License-Identifier: GPL-3.0-only

//! The fields of the Settings and Hardware sections: the selected machine's name, group, icon,
//! memory, processors, hardware, disks, CD drives, network cards and shared folders, and what of
//! them changed, for `UpdateMachine`.

use std::path::{Path, PathBuf};

use qvirt_lib::agent::AgentUse;
use qvirt_lib::boot::{BootDevice, Places};
use qvirt_lib::folder::{self, Folder, FolderInfo, FolderState};
use qvirt_lib::hardware::{Arch, Board, Conflict, DiskBus, Hardware, Nic};
use qvirt_lib::network::{self, Forward, Mode, Network, NetworkInfo};
use qvirt_lib::storage::{self, Cd, CdInfo, Disk, DiskInfo, Format, GIB, Storage};
use qvirt_lib::{MachineChanges, MachineDetails};

use crate::{names, units};

/// The size a new disk starts with, in GiB.
const NEW_DISK_GIB: u64 = 16;

/// What the machine has, to compare the fields with and to go back to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Machine {
    name: String,
    group: String,
    icon: String,
    memory_mib: u32,
    cpus: u32,
    hardware: Hardware,
    agent: AgentUse,
    disks: Vec<DiskFields>,
    cds: Vec<Cd>,
    networks: Vec<NetworkFields>,
    folders: Vec<FolderFields>,
    boot: Option<Vec<BootDevice>>,
}

/// A disk as the fields have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskFields {
    /// The image's absolute path; empty for a disk to be made.
    pub file: String,
    /// The image's format; none for an image the daemon is yet to look at.
    pub format: Option<Format>,
    pub bus: DiskBus,
    pub read_only: bool,
    /// The size as typed, in GiB; an image given to the machine keeps its own.
    pub size_gib: String,
    /// The size the disk has, in bytes; 0 for one not made or given yet, or one whose size
    /// could not be read.
    pub size: u64,
    /// What the image takes on the host, in bytes.
    pub used: u64,
    /// QVirt made the disk, in the machine's directory, or is to make it.
    pub own: bool,
    /// The disk is not the machine's yet: it is made or given on Apply.
    pub new: bool,
}

impl DiskFields {
    fn of(info: &DiskInfo) -> Self {
        Self {
            file: info.file.clone(),
            format: Format::parse(&info.format),
            bus: DiskBus::parse(&info.bus).unwrap_or_default(),
            read_only: info.read_only,
            size_gib: info.size.div_ceil(GIB).to_string(),
            size: info.size,
            used: info.used,
            own: info.own,
            new: false,
        }
    }

    /// The size field changes the disk: one to be made, or one of the machine's that grows.
    pub fn sized(&self) -> bool {
        if self.new { self.file.is_empty() } else { self.size > 0 && self.format.is_some_and(Format::grows) }
    }

    /// The disk as `UpdateMachine` takes it; a size field that makes no size is refused.
    fn info(&self) -> Result<DiskInfo, Invalid> {
        let size = if self.sized() {
            let gib = self.size_gib.trim().parse::<u64>().ok().filter(|gib| *gib > 0).ok_or(Invalid::Number)?;
            // The size as it is when the field says what it said: a size that is not whole GiB
            // stays.
            if !self.new && gib == self.size.div_ceil(GIB) { self.size } else { gib.checked_mul(GIB).ok_or(Invalid::Number)? }
        } else {
            self.size
        };
        if !self.new && size < self.size {
            return Err(Invalid::Shrink);
        }
        Ok(DiskInfo {
            file: self.file.clone(),
            format: self.format.map(Format::as_str).unwrap_or_default().to_owned(),
            bus: self.bus.as_str().to_owned(),
            read_only: self.read_only,
            size,
            used: self.used,
            own: self.own,
            // The form's boot order says it.
            boot: 0,
        })
    }

    /// The image's file name; none for a disk to be made.
    #[must_use]
    pub fn file_name(&self) -> Option<String> {
        (!self.file.is_empty()).then(|| Path::new(&self.file).file_name().map_or_else(|| self.file.clone(), |name| name.to_string_lossy().into_owned()))
    }
}

/// A change to a disk's fields.
#[derive(Clone, Debug)]
pub enum DiskEdit {
    /// The size in GiB, as typed.
    Size(String),
    Bus(DiskBus),
    ReadOnly(bool),
}

/// A change to the boot order.
#[derive(Clone, Copy, Debug)]
pub enum BootEdit {
    /// The device boots, after the others, or does not.
    Boot(BootDevice, bool),
    /// The device boots one place earlier.
    Up(BootDevice),
    /// The device boots one place later.
    Down(BootDevice),
}

/// A change to a CD drive's fields.
#[derive(Clone, Debug)]
pub enum CdEdit {
    /// An image put in, or none: the drive is emptied.
    Iso(Option<PathBuf>),
    /// The drive becomes the drivers drive, or stops being it.
    Drivers(bool),
}

/// A port forward as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForwardRow {
    pub udp: bool,
    pub host_addr: String,
    pub host_port: String,
    pub guest_port: String,
}

impl ForwardRow {
    fn of(forward: &Forward) -> Self {
        Self {
            udp: forward.protocol == "udp",
            host_addr: forward.host_addr.clone(),
            host_port: forward.host_port.to_string(),
            guest_port: forward.guest_port.to_string(),
        }
    }

    /// The rule, or `None` while a field does not make one.
    fn forward(&self) -> Option<Forward> {
        let forward = Forward {
            protocol: if self.udp { "udp" } else { "tcp" }.to_owned(),
            host_addr: self.host_addr.trim().to_owned(),
            host_port: self.host_port.trim().parse().ok()?,
            guest_port: self.guest_port.trim().parse().ok()?,
        };
        forward.is_valid().then_some(forward)
    }
}

/// One network card as fields: the values `MachineNetworks` gives, the numbers as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkFields {
    pub mode: Mode,
    pub nic: Nic,
    pub nat_net: String,
    pub forwards: Vec<ForwardRow>,
    pub internal: String,
    /// The host's bridge of a bridged card.
    pub bridge: String,
    pub tunnel_port: String,
    pub tunnel_remote: String,
    /// Empty for the machine's own default address.
    pub mac: String,
    pub link: bool,
    pub capture: bool,
}

impl NetworkFields {
    pub(crate) fn of(info: &NetworkInfo) -> Self {
        Self {
            mode: Mode::parse(&info.mode).unwrap_or_default(),
            nic: Nic::parse(&info.nic).unwrap_or_default(),
            nat_net: info.nat_net.clone(),
            forwards: info.forwards.iter().map(ForwardRow::of).collect(),
            internal: info.internal.clone(),
            bridge: info.bridge.clone(),
            tunnel_port: if info.tunnel_port == 0 { String::new() } else { info.tunnel_port.to_string() },
            tunnel_remote: info.tunnel_remote.clone(),
            mac: info.mac.clone(),
            link: info.link,
            capture: info.capture,
        }
    }

    /// The card as `UpdateMachine` takes it, or `None` while a port or a forward is not a value.
    fn info(&self) -> Option<NetworkInfo> {
        let tunnel_port = match self.tunnel_port.trim() {
            "" => 0,
            port => port.parse().ok()?,
        };
        Some(NetworkInfo {
            mode: self.mode.as_str().to_owned(),
            nic: self.nic.as_str().to_owned(),
            nat_net: self.nat_net.trim().to_owned(),
            forwards: self.forwards.iter().map(ForwardRow::forward).collect::<Option<_>>()?,
            internal: self.internal.trim().to_owned(),
            tunnel_port,
            tunnel_remote: self.tunnel_remote.trim().to_owned(),
            mac: self.mac.trim().to_owned(),
            link: self.link,
            capture: self.capture,
            capture_file: String::new(),
            // The form's boot order says it.
            boot: 0,
            bridge: self.bridge.clone(),
        })
    }
}

/// One change to a card's fields.
#[derive(Clone, Debug)]
pub enum NetworkEdit {
    /// A position in `Mode::ALL`.
    Mode(usize),
    /// A position in `Nic::ALL`.
    Nic(usize),
    NatNet(String),
    Internal(String),
    /// The bridge by its name, as the editor's choice lists it.
    Bridge(String),
    TunnelPort(String),
    TunnelRemote(String),
    Mac(String),
    Link(bool),
    Capture(bool),
    AddForward,
    RemoveForward(usize),
    /// The rule's protocol: 0 is TCP, 1 UDP.
    ForwardProtocol(usize, usize),
    ForwardAddr(usize, String),
    ForwardHostPort(usize, String),
    ForwardGuestPort(usize, String),
}

impl NetworkEdit {
    pub fn apply(self, fields: &mut NetworkFields) {
        match self {
            Self::Mode(index) => {
                if let Some(mode) = Mode::ALL.get(index) {
                    fields.mode = *mode;
                }
            }
            Self::Nic(index) => {
                if let Some(nic) = Nic::ALL.get(index) {
                    fields.nic = *nic;
                }
            }
            Self::NatNet(text) => fields.nat_net = text,
            Self::Internal(text) => fields.internal = text,
            Self::Bridge(name) => fields.bridge = name,
            Self::TunnelPort(text) => fields.tunnel_port = text,
            Self::TunnelRemote(text) => fields.tunnel_remote = text,
            Self::Mac(text) => fields.mac = text,
            Self::Link(on) => fields.link = on,
            Self::Capture(on) => fields.capture = on,
            // A new rule listens on the host alone; the ports are for the user to give.
            Self::AddForward => fields.forwards.push(ForwardRow {
                host_addr: "127.0.0.1".to_owned(),
                ..ForwardRow::default()
            }),
            Self::RemoveForward(index) => {
                if index < fields.forwards.len() {
                    fields.forwards.remove(index);
                }
            }
            Self::ForwardProtocol(index, protocol) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.udp = protocol == 1;
                }
            }
            Self::ForwardAddr(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.host_addr = text;
                }
            }
            Self::ForwardHostPort(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.host_port = text;
                }
            }
            Self::ForwardGuestPort(index, text) => {
                if let Some(row) = fields.forwards.get_mut(index) {
                    row.guest_port = text;
                }
            }
        }
    }
}

/// A shared folder as the fields have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFields {
    /// The directory's absolute path.
    pub path: String,
    /// The name the guest mounts the folder by, as typed.
    pub tag: String,
    pub read_only: bool,
    /// Which of the machine's folders it is; none for one that is not the machine's yet.
    of: Option<usize>,
}

impl FolderFields {
    fn of(index: usize, info: &FolderInfo) -> Self {
        Self { path: info.path.clone(), tag: info.tag.clone(), read_only: info.read_only, of: Some(index) }
    }

    fn folder(&self) -> Folder {
        Folder { path: PathBuf::from(&self.path), tag: self.tag.trim().to_owned(), read_only: self.read_only }
    }
}

/// A change to a shared folder's fields.
#[derive(Clone, Debug)]
pub enum FolderEdit {
    /// Another directory of the host.
    Path(PathBuf),
    /// The name in the guest, as typed.
    Tag(String),
    ReadOnly(bool),
}

/// A device of the Hardware section's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Memory,
    Cpus,
    /// The disk of this position, from 0.
    Disk(usize),
    /// The CD drive of this position, from 0.
    Cd(usize),
    /// The network card of this position, from 0.
    Network(usize),
    /// The shared folder of this position, from 0.
    Folder(usize),
    Video,
    Usb,
    Tpm,
}

impl Device {
    /// A device the machine may have or not: the disks, the CD drives, the network cards, the
    /// shared folders, the TPM; it always has the others.
    #[must_use]
    pub fn optional(self) -> bool {
        matches!(self, Device::Disk(_) | Device::Cd(_) | Device::Network(_) | Device::Folder(_) | Device::Tpm)
    }
}

/// What the Hardware section's Add menu puts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewDevice {
    /// An empty qcow2 disk the daemon makes.
    Disk,
    /// An image chosen in the file chooser.
    Image,
    Cd,
    Network,
    /// A directory chosen in the file chooser.
    Folder,
    Tpm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsForm {
    /// The machine the fields are of.
    pub uuid: String,
    pub name: String,
    /// As typed; `qvirt_lib::group::normalize` decides what it means.
    pub group: String,
    /// One of `qvirt_lib::icons::ICONS`.
    pub icon: String,
    pub memory_mib: String,
    pub cpus: String,
    /// The disk bus and `drivers` are the disks' and the CD drives', see [`Self::hardware`].
    pub hardware: Hardware,
    /// What the guest agent does for the machine; it changes while the machine runs too.
    pub agent: AgentUse,
    /// The disks in order.
    pub disks: Vec<DiskFields>,
    /// The CD drives in order.
    pub cds: Vec<Cd>,
    /// The network cards in order.
    pub networks: Vec<NetworkFields>,
    /// The shared folders in order.
    pub folders: Vec<FolderFields>,
    /// Where each card of the machine records its traffic.
    pub capture_files: Vec<String>,
    /// The devices the machine boots from, in order; none for the default order, which follows
    /// the devices (`Places::default_order`).
    pub boot: Option<Vec<BootDevice>>,
    /// `UpdateMachine` is under way.
    pub busy: bool,
    /// The icon popup is open.
    pub icon_picker: bool,
    /// The Hardware section's Add menu is open.
    pub device_menu: bool,
    /// How each folder of the machine stands, see [`Self::folder_state`].
    folder_states: Vec<Option<FolderState>>,
    machine: Machine,
}

/// Why the fields cannot be applied as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// A number field is not a positive whole number.
    Number,
    /// A disk would shrink.
    Shrink,
    /// The disks and the CD drives do not hold together (`storage::check`).
    Storage,
    /// The machine boots from nothing.
    Boot,
    /// The group has a control character or is too long.
    Group,
    Conflict(Conflict),
    /// A field of the network makes no value, or the values do not hold together
    /// (`Network::check`).
    Network,
    /// A shared folder has no name it can have, or the name of another (`folder::check`).
    Folder,
}

impl SettingsForm {
    /// The fields of a machine; `name` and `icon` come from the list, the cards from
    /// `MachineNetworks`, the disks and drives from `MachineStorage`, the shared folders from
    /// `MachineFolders`, the rest from its details.
    pub fn new(
        uuid: String,
        name: String,
        icon: String,
        details: &MachineDetails,
        networks: &[NetworkInfo],
        storage: &Storage,
        folders: &[FolderInfo],
    ) -> Self {
        let machine = Machine {
            name,
            group: details.group.clone(),
            icon,
            memory_mib: details.memory_mib,
            cpus: details.cpus,
            hardware: names::details_hardware(details),
            agent: AgentUse { sync_time: details.sync_time, shutdown: details.agent_shutdown },
            disks: storage.disks.iter().map(DiskFields::of).collect(),
            cds: storage.cds.iter().filter_map(|info| info.to_cd().ok()).collect(),
            networks: networks.iter().map(NetworkFields::of).collect(),
            folders: folders.iter().enumerate().map(|(index, info)| FolderFields::of(index, info)).collect(),
            boot: {
                let places = Places {
                    disks: storage.disks.iter().map(|disk| disk.boot).collect(),
                    cds: storage.cds.iter().map(|cd| (cd.boot, cd.drivers)).collect(),
                    cards: networks.iter().map(|card| card.boot).collect(),
                };
                (!places.none()).then(|| places.order())
            },
        };
        let mut settings = Self {
            uuid,
            name: String::new(),
            group: String::new(),
            icon: String::new(),
            memory_mib: String::new(),
            cpus: String::new(),
            hardware: Hardware::default(),
            agent: AgentUse::default(),
            disks: Vec::new(),
            cds: Vec::new(),
            networks: machine.networks.clone(),
            folders: Vec::new(),
            capture_files: networks.iter().map(|info| info.capture_file.clone()).collect(),
            boot: None,
            busy: false,
            icon_picker: false,
            device_menu: false,
            folder_states: folders.iter().map(FolderInfo::state).collect(),
            machine,
        };
        settings.reset();
        settings
    }

    /// The fields back to what the machine has.
    pub fn reset(&mut self) {
        let machine = &self.machine;
        self.name.clone_from(&machine.name);
        self.group.clone_from(&machine.group);
        self.icon.clone_from(&machine.icon);
        self.memory_mib = machine.memory_mib.to_string();
        self.cpus = machine.cpus.to_string();
        self.hardware = machine.hardware;
        self.agent = machine.agent;
        self.disks.clone_from(&machine.disks);
        self.cds.clone_from(&machine.cds);
        self.networks.clone_from(&machine.networks);
        self.folders.clone_from(&machine.folders);
        self.boot.clone_from(&machine.boot);
    }

    /// The boot places that give `boot`, for these devices.
    fn places(boot: Option<&Vec<BootDevice>>, disks: usize, cds: &[Cd], cards: usize) -> Places {
        let mut places = Places { disks: vec![0; disks], cds: cds.iter().map(|cd| (0, cd.drivers)).collect(), cards: vec![0; cards] };
        if let Some(order) = boot {
            places.set(order);
        }
        places
    }

    /// The devices the machine boots from, in order, as the fields have them; none while every
    /// switch is off.
    #[must_use]
    pub fn boot_order(&self) -> Vec<BootDevice> {
        match &self.boot {
            Some(order) => order.clone(),
            None => Self::places(None, self.disks.len(), &self.cds, self.networks.len()).default_order(),
        }
    }

    /// The rows of the boot list: the devices the machine boots from in their order, then the
    /// rest - disks, CD drives, network cards - each with whether it boots.
    pub fn boot_rows(&self) -> Vec<(BootDevice, bool)> {
        let order = self.boot_order();
        let rest = (0..self.disks.len())
            .map(BootDevice::Disk)
            .chain((0..self.cds.len()).map(BootDevice::Cd))
            .chain((0..self.networks.len()).map(BootDevice::Network))
            .filter(|device| !order.contains(device))
            .map(|device| (device, false));
        order.iter().map(|device| (*device, true)).chain(rest).collect()
    }

    /// Changes the boot order. An order that is the default one is kept as none, so it goes on
    /// following the devices.
    pub fn edit_boot(&mut self, edit: BootEdit) {
        let mut order = self.boot_order();
        match edit {
            BootEdit::Boot(device, true) if !order.contains(&device) => order.push(device),
            BootEdit::Boot(device, false) => order.retain(|each| *each != device),
            BootEdit::Up(device) => {
                if let Some(place) = order.iter().position(|each| *each == device).filter(|place| *place > 0) {
                    order.swap(place, place - 1);
                }
            }
            BootEdit::Down(device) => {
                if let Some(place) = order.iter().position(|each| *each == device).filter(|place| place + 1 < order.len()) {
                    order.swap(place, place + 1);
                }
            }
            BootEdit::Boot(..) => {}
        }
        self.set_boot(order);
    }

    fn set_boot(&mut self, order: Vec<BootDevice>) {
        let default = Self::places(None, self.disks.len(), &self.cds, self.networks.len()).default_order();
        self.boot = (order != default).then_some(order);
    }

    /// The boot order without `gone`; the devices of its kind after it move up a place.
    /// An order left with nothing is the default one.
    fn boot_without(&mut self, gone: BootDevice) {
        let Some(order) = self.boot.take() else {
            return;
        };
        let moved = |device: BootDevice| match (device, gone) {
            (BootDevice::Disk(index), BootDevice::Disk(at)) if index > at => BootDevice::Disk(index - 1),
            (BootDevice::Cd(index), BootDevice::Cd(at)) if index > at => BootDevice::Cd(index - 1),
            (BootDevice::Network(index), BootDevice::Network(at)) if index > at => BootDevice::Network(index - 1),
            _ => device,
        };
        let order: Vec<BootDevice> = order.into_iter().filter(|device| *device != gone).map(moved).collect();
        if !order.is_empty() {
            self.set_boot(order);
        }
    }

    /// The hardware as the fields have it: the machine's bus is the first disk's, `drivers` says
    /// whether a CD drive is the drivers drive.
    #[must_use]
    pub fn effective_hardware(&self) -> Hardware {
        Hardware {
            disk_bus: self.disks.first().map_or(self.hardware.disk_bus, |disk| disk.bus),
            drivers: self.cds.iter().any(|cd| cd.drivers),
            ..self.hardware
        }
    }

    /// The buses disk `index` may be on: the first any, as the machine's bus is its; another
    /// virtio or the controller the machine has. An ARM machine's disks are all on virtio.
    #[must_use]
    pub fn bus_choices(&self, index: usize) -> Vec<DiskBus> {
        let controller = storage::controller(&self.effective_hardware());
        if matches!(controller, DiskBus::Virtio | DiskBus::Sd) {
            vec![controller]
        } else if index == 0 {
            // SD is a board's alone.
            DiskBus::ALL.iter().copied().filter(|bus| *bus != DiskBus::Sd).collect()
        } else {
            vec![DiskBus::Virtio, controller]
        }
    }

    /// Changes disk `index`. The first disk's bus is the machine's: a disk on the controller
    /// moves with it to the controller the new bus makes, as the daemon moves it. Only a virtio
    /// disk is read-only.
    pub fn edit_disk(&mut self, index: usize, edit: DiskEdit) {
        let before = storage::controller(&self.effective_hardware());
        let Some(disk) = self.disks.get_mut(index) else {
            return;
        };
        match edit {
            DiskEdit::Size(text) => disk.size_gib = text,
            DiskEdit::Bus(bus) => {
                disk.bus = bus;
                disk.read_only &= bus == DiskBus::Virtio;
                let after = storage::controller(&self.effective_hardware());
                for other in self.disks.iter_mut().skip(1) {
                    if other.bus == before && before != after {
                        other.bus = after;
                    }
                }
            }
            DiskEdit::ReadOnly(on) => disk.read_only = on && disk.bus == DiskBus::Virtio,
        }
    }

    /// Changes CD drive `index`. A machine has one drivers drive, which holds no image of its own.
    pub fn edit_cd(&mut self, index: usize, edit: CdEdit) {
        if index >= self.cds.len() {
            return;
        }
        match edit {
            CdEdit::Iso(iso) => self.cds[index].iso = iso,
            CdEdit::Drivers(on) => {
                if on {
                    for cd in &mut self.cds {
                        cd.drivers = false;
                    }
                    self.cds[index].iso = None;
                }
                self.cds[index].drivers = on;
            }
        }
    }

    /// Changes shared folder `index`. A folder that is not the machine's yet and still has the
    /// name of its directory takes the name of the new one; a folder the guest may mount already
    /// keeps its name.
    pub fn edit_folder(&mut self, index: usize, edit: FolderEdit) {
        let taken = self.other_tags(index);
        let Some(folder) = self.folders.get_mut(index) else {
            return;
        };
        match edit {
            FolderEdit::Path(path) => {
                let named_after = |path: &Path| folder::free_tag(&directory_name(path), &taken);
                if folder.of.is_none() && folder.tag == named_after(Path::new(&folder.path)) {
                    folder.tag = named_after(&path);
                }
                folder.path = path.to_string_lossy().into_owned();
            }
            FolderEdit::Tag(tag) => folder.tag = tag,
            FolderEdit::ReadOnly(on) => folder.read_only = on,
        }
    }

    /// The names of the folders other than `index`.
    fn other_tags(&self, index: usize) -> Vec<String> {
        self.folders.iter().enumerate().filter(|(each, _)| *each != index).map(|(_, folder)| folder.tag.trim().to_owned()).collect()
    }

    /// How shared folder `index` stands; none for one that is not the machine's yet or has
    /// another directory in the fields than the machine has.
    #[must_use]
    pub fn folder_state(&self, index: usize) -> Option<FolderState> {
        let folder = self.folders.get(index)?;
        let of = folder.of?;
        (self.machine.folders.get(of)?.path == folder.path).then(|| self.folder_states.get(of).copied().flatten())?
    }

    /// Takes how the machine's folders stand now, under fields someone is editing: they are not
    /// made anew with every state of the machine.
    pub fn follow_folders(&mut self, folders: &[FolderInfo]) {
        let same = folders.len() == self.machine.folders.len() && folders.iter().zip(&self.machine.folders).all(|(info, was)| info.tag == was.tag);
        if same {
            self.folder_states = folders.iter().map(FolderInfo::state).collect();
        }
    }

    /// What differs from the machine, or why the fields cannot go as they are. Nothing that
    /// differs is an empty set of changes.
    ///
    /// # Errors
    ///
    /// The [`Invalid`] that keeps the fields from going to the daemon.
    pub fn changes(&self) -> Result<MachineChanges, Invalid> {
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or(Invalid::Number);
        let machine = &self.machine;
        let memory_mib = number(&self.memory_mib)?;
        let cpus = number(&self.cpus)?;
        if let Some(conflict) = self.effective_hardware().conflict() {
            return Err(Invalid::Conflict(conflict));
        }
        let group = qvirt_lib::group::normalize(&self.group).map_err(|_| Invalid::Group)?;
        let mut changes = MachineChanges::default();
        let name = self.name.trim();
        if name != machine.name {
            changes.name = Some(name.to_owned());
        }
        if group != machine.group {
            changes.group = Some(group);
        }
        if self.icon != machine.icon {
            changes.icon = Some(self.icon.clone());
        }
        changes.memory_mib = (memory_mib != machine.memory_mib).then_some(memory_mib);
        changes.cpus = (cpus != machine.cpus).then_some(cpus);
        // The disk bus goes with the disks, `drivers` with the CD drives.
        let (new, old) = (self.hardware, machine.hardware);
        changes.firmware = (new.firmware != old.firmware).then(|| new.firmware.as_str().to_owned());
        changes.nic = (new.nic != old.nic).then(|| new.nic.as_str().to_owned());
        changes.video = (new.video != old.video).then(|| new.video.as_str().to_owned());
        changes.usb = (new.usb != old.usb).then(|| new.usb.as_str().to_owned());
        changes.tpm = (new.tpm != old.tpm).then_some(new.tpm);
        changes.clock = (new.clock != old.clock).then(|| new.clock.as_str().to_owned());
        changes.hyperv = (new.hyperv != old.hyperv).then_some(new.hyperv);
        let (new, old) = (self.agent, machine.agent);
        changes.sync_time = (new.sync_time != old.sync_time).then_some(new.sync_time);
        changes.agent_shutdown = (new.shutdown != old.shutdown).then_some(new.shutdown);
        if self.boot.as_ref().is_some_and(Vec::is_empty) {
            return Err(Invalid::Boot);
        }
        self.storage_changes(&mut changes)?;
        self.network_changes(&mut changes)?;
        self.folder_changes(&mut changes)?;
        Ok(changes)
    }

    /// The boot places of the fields and of the machine.
    fn both_places(&self) -> (Places, Places) {
        let machine = &self.machine;
        (
            Self::places(self.boot.as_ref(), self.disks.len(), &self.cds, self.networks.len()),
            Self::places(machine.boot.as_ref(), machine.disks.len(), &machine.cds, machine.networks.len()),
        )
    }

    /// The disks' and the CD drives' part of `changes`: all disks when one of them differs, all
    /// drives when one of them does. They are checked as the daemon checks them.
    fn storage_changes(&self, changes: &mut MachineChanges) -> Result<(), Invalid> {
        let (now, was) = self.both_places();
        let mut disks: Vec<DiskInfo> = self.disks.iter().map(DiskFields::info).collect::<Result<_, _>>()?;
        let mut before: Vec<DiskInfo> = self.machine.disks.iter().filter_map(|disk| disk.info().ok()).collect();
        for (disk, place) in disks.iter_mut().zip(&now.disks) {
            disk.boot = *place;
        }
        for (disk, place) in before.iter_mut().zip(&was.disks) {
            disk.boot = *place;
        }
        let hardware = self.effective_hardware();
        // A disk to be made has no file yet: a name of its own stands for it.
        let mut planned: Vec<Disk> = self
            .disks
            .iter()
            .enumerate()
            .map(|(index, disk)| Disk {
                file: if disk.file.is_empty() { PathBuf::from(format!("new-{index}.qcow2")) } else { PathBuf::from(&disk.file) },
                format: disk.format.unwrap_or_default(),
                bus: Some(disk.bus),
                read_only: disk.read_only,
                boot: 0,
            })
            .collect();
        storage::settle_buses(&mut planned, &self.machine.hardware, &hardware);
        storage::check(&hardware, &planned, &self.cds).map_err(|_| Invalid::Storage)?;
        if disks != before {
            changes.disks = Some(disks);
        }
        let cds_of = |cds: &[Cd], places: &Places| -> Vec<CdInfo> {
            cds.iter().zip(&places.cds).map(|(cd, (place, _))| CdInfo { boot: *place, ..CdInfo::of(cd) }).collect()
        };
        let cds = cds_of(&self.cds, &now);
        if cds != cds_of(&self.machine.cds, &was) {
            changes.cds = Some(cds);
        }
        Ok(())
    }

    /// The network's part of `changes`: every card, when one of them differs. The cards are
    /// checked as the daemon checks them; a MAC address left empty is the card's own default.
    fn network_changes(&self, changes: &mut MachineChanges) -> Result<(), Invalid> {
        let (now, was) = self.both_places();
        let mut infos: Vec<NetworkInfo> = self.networks.iter().map(NetworkFields::info).collect::<Option<_>>().ok_or(Invalid::Network)?;
        for (info, place) in infos.iter_mut().zip(&now.cards) {
            info.boot = *place;
        }
        let cards: Vec<Network> = infos
            .iter()
            .enumerate()
            .map(|(index, info)| info.to_card(&self.uuid, index))
            .collect::<Result<_, _>>()
            .map_err(|_| Invalid::Network)?;
        network::check_cards(&cards, &self.uuid).map_err(|_| Invalid::Network)?;
        let mut before: Vec<NetworkInfo> = self.machine.networks.iter().filter_map(NetworkFields::info).collect();
        for (info, place) in before.iter_mut().zip(&was.cards) {
            info.boot = *place;
        }
        if infos != before {
            changes.networks = Some(infos);
        }
        Ok(())
    }

    /// The shared folders' part of `changes`: every folder, when one of them differs. They are
    /// checked as the daemon checks them.
    fn folder_changes(&self, changes: &mut MachineChanges) -> Result<(), Invalid> {
        let folders: Vec<Folder> = self.folders.iter().map(FolderFields::folder).collect();
        folder::check(&self.effective_hardware(), &folders).map_err(|_| Invalid::Folder)?;
        if folders != self.machine.folders.iter().map(FolderFields::folder).collect::<Vec<_>>() {
            // The daemon does not read the state.
            changes.folders = Some(folders.iter().map(|folder| FolderInfo::of(folder, FolderState::Ready)).collect());
        }
        Ok(())
    }

    /// The machine's devices as the fields have them, in the list's order: a device added or
    /// removed in the fields shows before it is applied.
    pub fn devices(&self) -> Vec<Device> {
        [Device::Memory, Device::Cpus]
            .into_iter()
            .chain((0..self.disks.len()).map(Device::Disk))
            .chain((0..self.cds.len()).map(Device::Cd))
            .chain((0..self.networks.len()).map(Device::Network))
            .chain((0..self.folders.len()).map(Device::Folder))
            .chain([Device::Video, Device::Usb, Device::Tpm])
            .filter(|device| self.has(*device))
            .collect()
    }

    #[must_use]
    pub fn has(&self, device: Device) -> bool {
        match device {
            Device::Disk(index) => index < self.disks.len(),
            Device::Cd(index) => index < self.cds.len(),
            Device::Network(index) => index < self.networks.len(),
            Device::Folder(index) => index < self.folders.len(),
            Device::Tpm => self.hardware.tpm,
            // A board's screen and USB are its own, nothing to choose.
            Device::Video | Device::Usb => self.hardware.board == Board::Generic,
            _ => true,
        }
    }

    /// What the Add menu offers, in its order: a new disk and an image while there are fewer
    /// disks than `MAX_DISKS`, a CD drive, a network card, a shared folder, the TPM while there
    /// is none.
    #[must_use]
    pub fn addable(&self) -> Vec<NewDevice> {
        let mut addable = Vec::new();
        // A board has its SD card and no other drive, no shared folder and no TPM.
        if self.hardware.board != Board::Generic {
            if self.networks.len() < network::MAX_CARDS {
                addable.push(NewDevice::Network);
            }
            return addable;
        }
        if self.disks.len() < storage::MAX_DISKS {
            addable.extend([NewDevice::Disk, NewDevice::Image]);
        }
        if self.cds.len() < storage::MAX_CDS {
            addable.push(NewDevice::Cd);
        }
        if self.networks.len() < network::MAX_CARDS {
            addable.push(NewDevice::Network);
        }
        if self.folders.len() < folder::MAX_FOLDERS {
            addable.push(NewDevice::Folder);
        }
        // An ARM machine takes no TPM: its firmware does not start with one.
        if !self.hardware.tpm && self.hardware.arch != Arch::Aarch64 {
            addable.push(NewDevice::Tpm);
        }
        addable
    }

    /// Puts a disk in for the image at `path`, after the others, on the machine's bus; the
    /// daemon finds its format. Returns the device to select.
    pub fn add_image(&mut self, path: &Path) -> Option<Device> {
        if self.disks.len() >= storage::MAX_DISKS {
            return None;
        }
        let bus = self.effective_hardware().disk_bus;
        self.disks.push(DiskFields {
            file: path.to_string_lossy().into_owned(),
            format: None,
            bus,
            read_only: false,
            size_gib: String::new(),
            size: 0,
            used: 0,
            own: false,
            new: true,
        });
        Some(Device::Disk(self.disks.len() - 1))
    }

    /// Shares the directory at `path`, after the other folders, for reading and writing, under
    /// its own name or one made of it that no other folder has. Returns the device to select.
    pub fn add_folder(&mut self, path: &Path) -> Option<Device> {
        if self.folders.len() >= folder::MAX_FOLDERS || !folder::possible(&self.hardware) {
            return None;
        }
        let index = self.folders.len();
        let tag = folder::free_tag(&directory_name(path), &self.other_tags(index));
        self.folders.push(FolderFields { path: path.to_string_lossy().into_owned(), tag, read_only: false, of: None });
        Some(Device::Folder(index))
    }

    /// Puts a device in, after the others of its kind, and returns it to select: an empty disk
    /// on the machine's bus; an empty CD drive; a network card on NAT with the machine's model
    /// and a MAC address of its own that no other card has, so it keeps it when cards before it
    /// go; a TPM. An image comes through [`Self::add_image`], a shared folder through
    /// [`Self::add_folder`].
    pub fn add(&mut self, device: NewDevice) -> Option<Device> {
        match device {
            NewDevice::Disk if self.disks.len() < storage::MAX_DISKS => {
                let bus = self.effective_hardware().disk_bus;
                self.disks.push(DiskFields {
                    file: String::new(),
                    format: Some(Format::Qcow2),
                    bus,
                    read_only: false,
                    size_gib: NEW_DISK_GIB.to_string(),
                    size: 0,
                    used: 0,
                    own: true,
                    new: true,
                });
                Some(Device::Disk(self.disks.len() - 1))
            }
            NewDevice::Cd if self.cds.len() < storage::MAX_CDS => {
                self.cds.push(Cd::default());
                Some(Device::Cd(self.cds.len() - 1))
            }
            NewDevice::Network if self.networks.len() < network::MAX_CARDS => {
                let taken: Vec<String> = self.networks.iter().map(|card| card.mac.clone()).collect();
                let mac = network::free_mac(&self.uuid, self.networks.len(), &taken);
                self.networks.push(NetworkFields {
                    mode: Mode::Nat,
                    nic: self.hardware.nic,
                    nat_net: network::DEFAULT_NAT_NET.to_owned(),
                    forwards: Vec::new(),
                    internal: String::new(),
                    bridge: String::new(),
                    tunnel_port: String::new(),
                    tunnel_remote: String::new(),
                    mac,
                    link: true,
                    capture: false,
                });
                Some(Device::Network(self.networks.len() - 1))
            }
            NewDevice::Tpm => {
                self.hardware.tpm = true;
                Some(Device::Tpm)
            }
            _ => None,
        }
    }

    /// Takes an optional device out; the ones after it move up a place. A disk's image and a
    /// shared folder's directory stay on the host.
    pub fn remove(&mut self, device: Device) {
        match device {
            // Without disks the machine keeps the bus it has, as the daemon keeps it.
            Device::Disk(index) if index < self.disks.len() => {
                self.disks.remove(index);
                self.boot_without(BootDevice::Disk(index));
            }
            Device::Cd(index) if index < self.cds.len() => {
                self.cds.remove(index);
                self.boot_without(BootDevice::Cd(index));
            }
            Device::Network(index) if index < self.networks.len() => {
                self.networks.remove(index);
                self.boot_without(BootDevice::Network(index));
            }
            Device::Folder(index) if index < self.folders.len() => {
                self.folders.remove(index);
            }
            Device::Tpm => self.hardware.tpm = false,
            _ => {}
        }
    }

    /// Some field differs from the machine.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.changes().map_or(true, |changes| changes != MachineChanges::default())
    }

    /// Pages built from `other` read the same as from this form. What a disk takes on the host
    /// grows all the while its machine runs, so it counts as its words have it.
    #[must_use]
    pub fn reads_as(&self, other: &Self) -> bool {
        let mut form = self.clone();
        let disks = form.disks.iter_mut().zip(&other.disks);
        for (disk, theirs) in disks.chain(form.machine.disks.iter_mut().zip(&other.machine.disks)) {
            if units::size(disk.used) == units::size(theirs.used) {
                disk.used = theirs.used;
            }
        }
        form == *other
    }
}

/// A directory's own name, for its folder's name in the guest.
fn directory_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use qvirt_lib::folder::{FolderInfo, FolderState};
    use qvirt_lib::hardware::DiskBus;
    use qvirt_lib::network::{Forward, NetworkInfo, default_mac};
    use qvirt_lib::storage::{CdInfo, DiskInfo, GIB, Storage};
    use qvirt_lib::{MachineChanges, MachineDetails};

    use super::{BootEdit, CdEdit, Device, DiskEdit, FolderEdit, Invalid, NetworkEdit, NewDevice, SettingsForm};

    fn network() -> NetworkInfo {
        NetworkInfo {
            mode: "nat".into(),
            nic: "virtio".into(),
            nat_net: "10.0.2.0/24".into(),
            forwards: vec![Forward::parse("2222:22").unwrap()],
            mac: default_mac("u"),
            link: true,
            ..NetworkInfo::default()
        }
    }

    fn storage() -> Storage {
        Storage {
            disks: vec![DiskInfo {
                file: "/m/u/disk.qcow2".into(),
                format: "qcow2".into(),
                bus: "virtio".into(),
                read_only: false,
                size: 20 * GIB,
                used: GIB,
                own: true,
                boot: 0,
            }],
            cds: vec![CdInfo { iso: "/home/u/alpine.iso".into(), ..CdInfo::default() }],
        }
    }

    fn form() -> SettingsForm {
        SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &[network()], &storage(), &[])
    }

    pub fn details() -> MachineDetails {
        MachineDetails {
            group: String::new(),
            cpus: 2,
            memory_mib: 2048,
            disk_bytes: 20 * 1024 * 1024 * 1024,
            disk_used_bytes: 0,
            iso: "/home/u/alpine.iso".into(),
            machine_type: "pc-q35-11.1".into(),
            firmware: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
            arch: "x86_64".into(),
            os: "alpine".into(),
            boot: "uefi".into(),
            disk_bus: "virtio".into(),
            nic: "virtio".into(),
            video: "virtio".into(),
            usb: "xhci".into(),
            tpm: false,
            drivers: false,
            clock: "utc".into(),
            hyperv: false,
            sync_time: true,
            agent_shutdown: true,
            fit_screen: true,
        }
    }

    #[test]
    fn only_what_differs_is_sent() {
        let mut settings = form();
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        assert!(!settings.dirty());
        settings.memory_mib = "4096".into();
        settings.edit_cd(0, CdEdit::Iso(None));
        settings.name = " beta ".into();
        settings.icon = "windows".into();
        settings.group = " Servers ".into();
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                name: Some("beta".into()),
                group: Some("Servers".into()),
                icon: Some("windows".into()),
                memory_mib: Some(4096),
                cds: Some(vec![CdInfo::default()]),
                ..MachineChanges::default()
            })
        );
        settings.reset();
        assert!(!settings.dirty());
    }

    #[test]
    fn a_reading_that_says_the_same_reads_the_same() {
        let read = |details: &MachineDetails, storage: &Storage, folders: &[FolderInfo]| {
            SettingsForm::new("u".into(), "alpine".into(), "computer".into(), details, &[network()], storage, folders)
        };
        let shown = form();
        assert!(form().reads_as(&shown));
        // A running guest wrote a little, then enough for the words to change.
        let mut written = storage();
        written.disks[0].used += 64 * 1024;
        assert!(read(&details(), &written, &[]).reads_as(&shown));
        written.disks[0].used += GIB;
        assert!(!read(&details(), &written, &[]).reads_as(&shown));
        // Changed from outside the window.
        assert!(!read(&MachineDetails { memory_mib: 4096, ..details() }, &storage(), &[]).reads_as(&shown));
        let mut ejected = storage();
        ejected.cds[0].iso = String::new();
        assert!(!read(&details(), &ejected, &[]).reads_as(&shown));
        // A folder that stands otherwise than it did.
        let folder = |state: FolderState| FolderInfo { path: "/home/u/src".into(), tag: "src".into(), state: state.as_str().into(), ..FolderInfo::default() };
        let with_folder = read(&details(), &storage(), &[folder(FolderState::Shared)]);
        assert!(read(&details(), &storage(), &[folder(FolderState::Shared)]).reads_as(&with_folder));
        assert!(!read(&details(), &storage(), &[folder(FolderState::Lost)]).reads_as(&with_folder));
    }

    #[test]
    fn an_arm_machine_keeps_its_disks_on_virtio() {
        let arm = MachineDetails { arch: "aarch64".into(), machine_type: "virt-11.1".into(), ..details() };
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &arm, &[network()], &storage(), &[]);
        assert_eq!(settings.bus_choices(0), [DiskBus::Virtio]);
        assert!(!settings.addable().contains(&NewDevice::Tpm));
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        settings.hardware.video = qvirt_lib::hardware::Video::Vga;
        assert_eq!(settings.changes(), Err(Invalid::Conflict(qvirt_lib::hardware::Conflict::NotOnArm)));
        // An x86 machine's first disk takes every bus.
        assert_eq!(form().bus_choices(0).len(), DiskBus::ALL.len() - 1);
    }

    #[test]
    fn a_board_has_its_own_devices() {
        let pi = MachineDetails {
            arch: "aarch64".into(),
            machine_type: "raspi4b".into(),
            disk_bus: "sd".into(),
            memory_mib: 2048,
            cpus: 4,
            ..details()
        };
        let card = DiskInfo {
            file: "/home/u/.qvirt/machines/u/disk.img".into(),
            format: "raw".into(),
            bus: "sd".into(),
            size: 8 * GIB,
            own: true,
            ..DiskInfo::default()
        };
        let settings = SettingsForm::new("u".into(), "pi".into(), "distributor-logo-raspbian".into(), &pi, &[network()], &Storage { disks: vec![card], cds: Vec::new() }, &[]);
        assert_eq!(settings.hardware.board, qvirt_lib::hardware::Board::Raspi4b);
        assert_eq!(settings.bus_choices(0), [DiskBus::Sd]);
        // The board's SD card is all the drives it has, and its screen and USB are no choice.
        assert_eq!(settings.addable(), [NewDevice::Network]);
        assert!(!settings.has(Device::Video) && !settings.has(Device::Usb));
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
    }

    #[test]
    fn the_agent_switches_go_alone() {
        let mut settings = form();
        settings.agent.shutdown = false;
        assert_eq!(settings.changes(), Ok(MachineChanges { agent_shutdown: Some(false), ..MachineChanges::default() }));
        settings.agent.sync_time = false;
        settings.agent.shutdown = true;
        assert_eq!(settings.changes(), Ok(MachineChanges { sync_time: Some(false), ..MachineChanges::default() }));
        settings.reset();
        assert!(!settings.dirty());
    }

    #[test]
    fn a_disk_does_not_shrink_and_uefi_needs_no_ide() {
        let mut settings = form();
        settings.edit_disk(0, DiskEdit::Size("10".into()));
        assert_eq!(settings.changes(), Err(Invalid::Shrink));
        settings.edit_disk(0, DiskEdit::Size("24".into()));
        assert_eq!(settings.changes().unwrap().disks.unwrap()[0].size, 24 * GIB);
        settings.edit_disk(0, DiskEdit::Size("20".into()));
        settings.edit_disk(0, DiskEdit::Bus(DiskBus::Ide));
        assert!(matches!(settings.changes(), Err(Invalid::Conflict(_))));
        settings.edit_disk(0, DiskEdit::Bus(DiskBus::Virtio));
        settings.edit_disk(0, DiskEdit::Size("lots".into()));
        assert_eq!(settings.changes(), Err(Invalid::Number));
        // GiB that overflow bytes are no size, not one that wrapped round to a plausible one.
        settings.edit_disk(0, DiskEdit::Size("17179869216".into()));
        assert_eq!(settings.changes(), Err(Invalid::Number));
        assert_eq!(crate::text::device_detail(&settings, Device::Disk(0), None).split(", ").next(), Some("17179869216"));
    }

    #[test]
    fn the_boot_order_goes_with_the_devices() {
        use qvirt_lib::boot::BootDevice::{Cd, Disk, Network};
        let mut settings = form();
        // The default: the disk, then the drive; the card does not boot.
        assert_eq!(settings.boot_rows(), [(Disk(0), true), (Cd(0), true), (Network(0), false)]);
        settings.edit_boot(BootEdit::Boot(Network(0), true));
        settings.edit_boot(BootEdit::Up(Network(0)));
        settings.edit_boot(BootEdit::Boot(Disk(0), false));
        assert_eq!(settings.boot, Some(vec![Network(0), Cd(0)]));
        let changes = settings.changes().unwrap();
        // The lists whose places change go: the drive gets the second, the card the first; the
        // disk had none before, as the default order has none.
        assert_eq!(changes.disks, None);
        assert_eq!(changes.cds.unwrap()[0].boot, 2);
        assert_eq!(changes.networks.unwrap()[0].boot, 1);
        // The default order is no order: nothing changes.
        settings.edit_boot(BootEdit::Boot(Network(0), false));
        settings.edit_boot(BootEdit::Boot(Disk(0), true));
        settings.edit_boot(BootEdit::Up(Disk(0)));
        assert_eq!(settings.boot, None);
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        // Nothing to boot from is refused, and shown as nothing.
        settings.edit_boot(BootEdit::Boot(Disk(0), false));
        settings.edit_boot(BootEdit::Boot(Cd(0), false));
        assert_eq!(settings.changes(), Err(Invalid::Boot));
        assert!(settings.boot_rows().iter().all(|(_, on)| !on));
        // A device that goes leaves the order; the ones after it move up.
        settings.reset();
        settings.add(NewDevice::Disk);
        settings.edit_boot(BootEdit::Boot(Disk(1), true));
        settings.edit_boot(BootEdit::Up(Disk(1)));
        settings.edit_boot(BootEdit::Up(Disk(1)));
        assert_eq!(settings.boot, Some(vec![Disk(1), Disk(0), Cd(0)]));
        settings.remove(Device::Disk(0));
        // The new disk is now the first, and first in the order: the default one again.
        assert_eq!(settings.boot, None);
        assert_eq!(settings.boot_order(), [Disk(0), Cd(0)]);
    }

    #[test]
    fn disks_and_drives_come_and_go_in_the_fields() {
        let mut settings = form();
        assert_eq!(settings.addable(), [NewDevice::Disk, NewDevice::Image, NewDevice::Cd, NewDevice::Network, NewDevice::Folder, NewDevice::Tpm]);
        assert_eq!(settings.add(NewDevice::Disk), Some(Device::Disk(1)));
        assert_eq!(settings.add_image(Path::new("/srv/old.vdi")), Some(Device::Disk(2)));
        assert_eq!(settings.add(NewDevice::Cd), Some(Device::Cd(1)));
        settings.edit_cd(1, CdEdit::Drivers(true));
        settings.edit_disk(2, DiskEdit::ReadOnly(true));
        let changes = settings.changes().unwrap();
        let disks = changes.disks.unwrap();
        // A new disk has its size and no file; a given image its path and no size.
        assert_eq!((disks[1].file.as_str(), disks[1].size, disks[1].bus.as_str()), ("", 16 * GIB, "virtio"));
        assert_eq!((disks[2].file.as_str(), disks[2].size, disks[2].read_only), ("/srv/old.vdi", 0, true));
        assert_eq!(changes.cds.unwrap()[1], CdInfo { drivers: true, ..CdInfo::default() });
        // The first disk's bus is the machine's: SATA, and a SATA disk is never read-only.
        assert_eq!(settings.bus_choices(1), [DiskBus::Virtio, DiskBus::Sata]);
        settings.edit_disk(1, DiskEdit::Bus(DiskBus::Sata));
        settings.edit_disk(0, DiskEdit::Bus(DiskBus::Sata));
        settings.edit_disk(0, DiskEdit::ReadOnly(true));
        assert!(!settings.disks[0].read_only);
        // BIOS and IDE: the disk on SATA goes over to IDE with the machine.
        settings.hardware.firmware = qvirt_lib::hardware::Firmware::Bios;
        settings.edit_disk(0, DiskEdit::Bus(DiskBus::Ide));
        assert_eq!(settings.disks[1].bus, DiskBus::Ide);
        assert_eq!(settings.bus_choices(2), [DiskBus::Virtio, DiskBus::Ide]);
        // IDE has four places: two IDE disks and three drives are one too many.
        assert!(settings.changes().is_ok());
        settings.add(NewDevice::Cd);
        assert_eq!(settings.changes(), Err(Invalid::Storage));
        settings.remove(Device::Cd(0));
        assert!(settings.changes().is_ok());
        // Everything goes; the machine keeps the bus it has.
        for _ in 0..3 {
            settings.remove(Device::Disk(0));
        }
        for _ in 0..2 {
            settings.remove(Device::Cd(0));
        }
        assert_eq!(settings.devices()[..2], [Device::Memory, Device::Cpus]);
        assert_eq!(settings.effective_hardware().disk_bus, DiskBus::Virtio);
        let changes = settings.changes().unwrap();
        assert_eq!((changes.disks, changes.cds), (Some(Vec::new()), Some(Vec::new())));
    }

    #[test]
    fn shared_folders_come_and_go_in_the_fields() {
        let shared = |path: &str, tag: &str, state: FolderState| FolderInfo { path: path.into(), tag: tag.into(), read_only: false, state: state.as_str().into() };
        let has = [shared("/home/u/Docs", "docs", FolderState::Ready)];
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), "computer".into(), &details(), &[network()], &storage(), &has);
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        assert_eq!(settings.folder_state(0), Some(FolderState::Ready));
        // A new one is named after its directory, and after another one when that is chosen.
        assert_eq!(settings.add_folder(Path::new("/srv/docs")), Some(Device::Folder(1)));
        assert_eq!((settings.folders[1].tag.as_str(), settings.folder_state(1)), ("docs-2", None));
        settings.edit_folder(1, FolderEdit::Path("/srv/My photos".into()));
        assert_eq!(settings.folders[1].tag, "My-photos");
        settings.edit_folder(1, FolderEdit::Tag(" photos ".into()));
        settings.edit_folder(1, FolderEdit::Path("/srv/Other".into()));
        settings.edit_folder(1, FolderEdit::ReadOnly(true));
        assert_eq!(settings.devices()[4..6], [Device::Network(0), Device::Folder(0)]);
        let sent = settings.changes().unwrap().folders.unwrap();
        assert_eq!((sent[1].path.as_str(), sent[1].tag.as_str(), sent[1].read_only), ("/srv/Other", "photos", true));
        // The names are checked as the daemon checks them.
        settings.edit_folder(1, FolderEdit::Tag("docs".into()));
        assert_eq!(settings.changes(), Err(Invalid::Folder));
        settings.edit_folder(1, FolderEdit::Tag("my photos".into()));
        assert_eq!(settings.changes(), Err(Invalid::Folder));
        // The machine's folder keeps the name its guest knows, and the state is the old directory's.
        settings.remove(Device::Folder(1));
        settings.edit_folder(0, FolderEdit::Path("/home/u/Papers".into()));
        assert_eq!((settings.folders[0].tag.as_str(), settings.folder_state(0)), ("docs", None));
        settings.edit_folder(0, FolderEdit::Path("/home/u/Docs".into()));
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        // The state follows the machine under fields that are being edited.
        settings.add_folder(Path::new("/srv/a"));
        settings.follow_folders(&[shared("/home/u/Docs", "docs", FolderState::Lost)]);
        assert_eq!((settings.folder_state(0), settings.folder_state(1)), (Some(FolderState::Lost), None));
        settings.remove(Device::Folder(0));
        assert_eq!((settings.folders[0].path.as_str(), settings.folder_state(0)), ("/srv/a", None));
        for index in 1..qvirt_lib::folder::MAX_FOLDERS {
            assert!(settings.addable().contains(&NewDevice::Folder));
            assert_eq!(settings.add_folder(Path::new("/srv/a")), Some(Device::Folder(index)));
        }
        assert!(!settings.addable().contains(&NewDevice::Folder) && settings.add_folder(Path::new("/srv/a")).is_none());
        assert!(settings.changes().is_ok());
    }

    #[test]
    fn the_network_sends_what_differs_and_checks_it() {
        let mut settings = form();
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        let card = |settings: &mut SettingsForm, edit: NetworkEdit| edit.apply(&mut settings.networks[0]);
        card(&mut settings, NetworkEdit::AddForward);
        // A new rule waits for its ports.
        assert_eq!(settings.changes(), Err(Invalid::Network));
        card(&mut settings, NetworkEdit::ForwardHostPort(1, "3389".into()));
        card(&mut settings, NetworkEdit::ForwardGuestPort(1, "3389".into()));
        card(&mut settings, NetworkEdit::ForwardProtocol(1, 1));
        card(&mut settings, NetworkEdit::Link(false));
        let sent = settings.changes().unwrap().networks.unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].forwards, [Forward::parse("2222:22").unwrap(), Forward::parse("udp:3389:3389").unwrap()]);
        assert!(!sent[0].link);
        // A second rule on the same port is refused, as the daemon refuses it.
        card(&mut settings, NetworkEdit::ForwardProtocol(1, 0));
        card(&mut settings, NetworkEdit::ForwardHostPort(1, "2222".into()));
        assert_eq!(settings.changes(), Err(Invalid::Network));
        settings.reset();

        // The internal network needs a name; the model and the MAC address go as typed.
        card(&mut settings, NetworkEdit::Mode(1));
        assert_eq!(settings.changes(), Err(Invalid::Network));
        card(&mut settings, NetworkEdit::Internal(" lab ".into()));
        card(&mut settings, NetworkEdit::Nic(4));
        card(&mut settings, NetworkEdit::Mac("52:54:00:AA:BB:CC".into()));
        let sent = settings.changes().unwrap().networks.unwrap();
        assert_eq!((sent[0].mode.as_str(), sent[0].internal.as_str(), sent[0].nic.as_str()), ("internal", "lab", "pcnet"));
        assert_eq!(sent[0].mac, "52:54:00:AA:BB:CC");
        assert_eq!(settings.changes().map(|changes| changes.tpm), Ok(None));
    }

    #[test]
    fn optional_devices_come_and_go_in_the_fields() {
        let mut settings = form();
        assert_eq!(
            settings.devices(),
            [Device::Memory, Device::Cpus, Device::Disk(0), Device::Cd(0), Device::Network(0), Device::Video, Device::Usb]
        );
        assert_eq!(settings.add(NewDevice::Tpm), Some(Device::Tpm));
        assert_eq!(settings.add(NewDevice::Network), Some(Device::Network(1)));
        // The new card is NAT with the machine's model and a MAC address the first does not have.
        let second = &settings.networks[1];
        assert_eq!((second.mode, second.nic), (qvirt_lib::network::Mode::Nat, qvirt_lib::hardware::Nic::Virtio));
        assert_ne!(second.mac, settings.networks[0].mac);
        assert!(!settings.addable().contains(&NewDevice::Tpm));
        let changes = settings.changes().unwrap();
        assert_eq!(changes.tpm, Some(true));
        assert_eq!(changes.networks.map(|cards| cards.len()), Some(2));
        // The first card goes; the second moves up and keeps its MAC address.
        let mac = settings.networks[1].mac.clone();
        settings.remove(Device::Network(0));
        assert_eq!(settings.networks.len(), 1);
        assert_eq!(settings.networks[0].mac, mac);
        settings.remove(Device::Network(0));
        assert_eq!(settings.changes().unwrap().networks, Some(Vec::new()));
        // A device every machine has cannot go.
        settings.remove(Device::Video);
        assert!(settings.devices().contains(&Device::Video));
    }
}
