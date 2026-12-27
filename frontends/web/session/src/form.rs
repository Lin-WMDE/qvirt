// SPDX-License-Identifier: GPL-3.0-only

//! The form the Settings and the Hardware section edit, `qvirt_ui::settings::SettingsForm`, by the
//! names its fields have in the page: `memory`, `disk-0/size`, `network-1/forward-0/host`. A field
//! that cannot change now takes nothing, whatever the browser says.

use std::path::PathBuf;

use qvirt_lib::boot::BootDevice;
use qvirt_lib::bridge::Bridges;
use qvirt_lib::network::Mode;
use qvirt_lib::{MachineChanges, MachineInfo, State, icons};
use qvirt_ui::bridges;
use qvirt_ui::fields::HardwareField;
use qvirt_ui::settings::{BootEdit, CdEdit, Device, DiskEdit, FolderEdit, NetworkEdit, NewDevice, SettingsForm};

use crate::model::Model;
use crate::pick::is_kept;
use crate::store::Store;

/// The ways to plug a card in, in the order the windows list them.
pub const MODES: [Mode; 4] = [Mode::Nat, Mode::Bridge, Mode::Internal, Mode::Tunnel];

/// The devices the page can add, in the order of the windows' menu.
const NEW: [(NewDevice, &str); 6] = [
    (NewDevice::Disk, "disk"),
    (NewDevice::Image, "image"),
    (NewDevice::Cd, "cd"),
    (NewDevice::Network, "network"),
    (NewDevice::Folder, "folder"),
    (NewDevice::Tpm, "tpm"),
];

/// The states of the machine in which a field changes.
enum Needs {
    /// Any.
    Nothing,
    /// Any but saved: the machine goes on with the image it was saved with.
    NotSaved,
    Stopped,
}

fn needs(field: &str) -> Needs {
    match field.split('/').collect::<Vec<_>>()[..] {
        ["name" | "group" | "icon" | "sync-time" | "agent-shutdown"] | [_, "link" | "capture" | "forwards"] | [_, _, _] => Needs::Nothing,
        [_, "iso"] => Needs::NotSaved,
        _ => Needs::Stopped,
    }
}

/// Whether `field` is the switch of a shared folder that no guest may write in.
fn reads_only(form: &SettingsForm, field: &str) -> bool {
    let folder = field.strip_suffix("/read-only").and_then(device).and_then(|device| match device {
        Device::Folder(index) => form.folders.get(index),
        _ => None,
    });
    folder.is_some_and(|folder| folder.read_only && is_kept(&folder.path))
}

/// A device's name in the page: `memory`, `disk-0`.
pub fn device_id(device: Device) -> String {
    match device {
        Device::Memory => "memory".to_owned(),
        Device::Cpus => "cpus".to_owned(),
        Device::Disk(index) => format!("disk-{index}"),
        Device::Cd(index) => format!("cd-{index}"),
        Device::Network(index) => format!("network-{index}"),
        Device::Folder(index) => format!("folder-{index}"),
        Device::Video => "video".to_owned(),
        Device::Usb => "usb".to_owned(),
        Device::Tpm => "tpm".to_owned(),
    }
}

pub fn device(id: &str) -> Option<Device> {
    let (kind, index) = match id.split_once('-') {
        Some((kind, index)) => (kind, Some(index.parse().ok()?)),
        None => (id, None),
    };
    Some(match (kind, index) {
        ("memory", None) => Device::Memory,
        ("cpus", None) => Device::Cpus,
        ("disk", Some(index)) => Device::Disk(index),
        ("cd", Some(index)) => Device::Cd(index),
        ("network", Some(index)) => Device::Network(index),
        ("folder", Some(index)) => Device::Folder(index),
        ("video", None) => Device::Video,
        ("usb", None) => Device::Usb,
        ("tpm", None) => Device::Tpm,
        _ => return None,
    })
}

/// A device of the boot order as one of the list's.
pub fn booting(device: BootDevice) -> Device {
    match device {
        BootDevice::Disk(index) => Device::Disk(index),
        BootDevice::Cd(index) => Device::Cd(index),
        BootDevice::Network(index) => Device::Network(index),
    }
}

impl Model {
    /// The selected machine's form, once its facts are there.
    pub fn form(&self) -> Option<&SettingsForm> {
        self.form.as_ref().filter(|form| Some(&form.uuid) == self.selected.as_ref())
    }

    pub fn form_mut(&mut self) -> Option<&mut SettingsForm> {
        self.form.as_mut().filter(|form| Some(&form.uuid) == self.selected.as_ref())
    }

    /// Whether `field` can change now.
    pub fn open(&self, field: &str) -> bool {
        let state = self.selected().and_then(MachineInfo::state);
        self.form().is_some_and(|form| !form.busy && !reads_only(form, field))
            && match needs(field) {
                Needs::Nothing => true,
                Needs::NotSaved => state != Some(State::Saved),
                Needs::Stopped => state == Some(State::Stopped),
            }
    }

    /// The fields follow the machine unless somebody is editing them; how its shared folders stand
    /// follows it even then. After the changes were `applied` the fields start over.
    pub fn follow_form(&mut self, applied: bool) {
        let (Some(machine), Some(facts)) = (self.selected(), self.facts()) else { return };
        let new = SettingsForm::new(machine.uuid.clone(), machine.name.clone(), machine.icon.clone(), &facts.details, &facts.networks, &facts.storage, &facts.folders);
        let folders = facts.folders.clone();
        match self.form_mut() {
            Some(form) if !applied && (form.busy || form.dirty()) => form.follow_folders(&folders),
            _ => self.form = Some(new),
        }
    }

    /// Puts what the browser sent into `field`; whether it was taken.
    pub fn edit(&mut self, field: &str, value: &str) -> bool {
        if !self.open(field) {
            return false;
        }
        let images = self.images();
        let Self { form: Some(form), bridges, .. } = self else { return false };
        put(form, field, value, &images, bridges.as_ref()).is_some()
    }

    /// The fields back to what the machine has.
    pub fn reset_form(&mut self) {
        if let Some(form) = self.form_mut().filter(|form| !form.busy) {
            form.reset();
        }
    }

    /// What differs from the machine, to be sent to the daemon; the fields wait for its answer.
    pub fn apply_form(&mut self) -> Option<(String, MachineChanges)> {
        let form = self.form_mut().filter(|form| !form.busy)?;
        let changes = form.changes().ok().filter(|changes| *changes != MachineChanges::default())?;
        form.busy = true;
        Some((form.uuid.clone(), changes))
    }

    /// The daemon did not take the changes, or nobody knows: the fields stay as they were typed.
    pub fn release_form(&mut self) {
        if let Some(form) = &mut self.form {
            form.busy = false;
        }
    }

    /// The images a CD drive can have: those of `~/.qvirt/iso` and, before them, what the drives have
    /// from elsewhere.
    pub fn images(&self) -> Vec<PathBuf> {
        let had = self.facts().into_iter().flat_map(|facts| &facts.storage.cds).map(|cd| PathBuf::from(&cd.iso));
        let now = self.form().into_iter().flat_map(|form| &form.cds).filter_map(|cd| cd.iso.clone());
        let mut images: Vec<PathBuf> = Vec::new();
        for image in had.chain(now) {
            if !image.as_os_str().is_empty() && !images.contains(&image) && !self.stored(Store::Images).has(&image) {
                images.push(image);
            }
        }
        images.extend(self.stored(Store::Images).paths());
        images
    }

    /// The device whose fields are shown: the chosen one while there is such, else the memory.
    pub fn device(&self) -> Device {
        Some(self.device).filter(|device| self.form().is_some_and(|form| form.has(*device))).unwrap_or(Device::Memory)
    }

    /// Whether devices come and go now.
    pub fn takes_devices(&self) -> bool {
        self.open("devices")
    }

    /// What can be added, with its name in the page.
    pub fn addable(&self) -> Vec<(NewDevice, &'static str)> {
        let addable = self.form().map(SettingsForm::addable).unwrap_or_default();
        NEW.into_iter().filter(|(device, _)| addable.contains(device)).collect()
    }

    /// Adds a device and shows it; for what has to be chosen first see `pick.rs`.
    pub fn add_device(&mut self, id: &str) {
        let new = self.addable().into_iter().find(|(_, known)| *known == id).filter(|_| self.takes_devices());
        if let Some(added) = new.and_then(|(device, _)| self.form_mut()?.add(device)) {
            self.device = added;
        }
    }

    pub fn remove_device(&mut self, id: &str) {
        let gone = device(id).filter(|device| device.optional() && self.takes_devices());
        if let Some((device, form)) = gone.and_then(|device| Some((device, self.form_mut()?))) {
            form.remove(device);
            self.device = Device::Memory;
        }
    }
}

/// `None` for a field or a value there is not.
fn put(form: &mut SettingsForm, field: &str, value: &str, images: &[PathBuf], bridges: Option<&Bridges>) -> Option<()> {
    let text = || value.to_owned();
    let on = value == "on";
    let place = || value.parse::<usize>().ok();
    let mut hardware = |field: HardwareField| field.apply(&mut form.hardware);
    match field.split('/').collect::<Vec<_>>()[..] {
        ["name"] => form.name = text(),
        ["group"] => form.group = text(),
        ["icon"] => form.icon = Some(text()).filter(|name| icons::known(name))?,
        ["memory"] => form.memory_mib = text(),
        ["cpus"] => form.cpus = text(),
        ["sync-time"] => form.agent.sync_time = on,
        ["agent-shutdown"] => form.agent.shutdown = on,
        ["firmware"] => hardware(HardwareField::Firmware(place()?)),
        ["hyperv"] => hardware(HardwareField::Hyperv(on)),
        ["clock"] => hardware(HardwareField::Clock(place()?)),
        ["video"] => hardware(HardwareField::Video(place()?)),
        ["usb"] => hardware(HardwareField::Usb(place()?)),
        ["boot", id] => {
            let device = match device(id).filter(|device| form.has(*device))? {
                Device::Disk(index) => BootDevice::Disk(index),
                Device::Cd(index) => BootDevice::Cd(index),
                Device::Network(index) => BootDevice::Network(index),
                _ => return None,
            };
            form.edit_boot(match value {
                "up" => BootEdit::Up(device),
                "down" => BootEdit::Down(device),
                _ => BootEdit::Boot(device, on),
            });
        }
        [id, field] => match (device(id)?, field) {
            (Device::Disk(index), "size") => form.edit_disk(index, DiskEdit::Size(text())),
            (Device::Disk(index), "bus") => {
                let bus = *form.bus_choices(index).get(place()?)?;
                form.edit_disk(index, DiskEdit::Bus(bus));
            }
            (Device::Disk(index), "read-only") => form.edit_disk(index, DiskEdit::ReadOnly(on)),
            (Device::Cd(index), "iso") => {
                let iso = if value.is_empty() { None } else { Some(images.iter().find(|image| image.as_os_str() == value)?.clone()) };
                form.edit_cd(index, CdEdit::Iso(iso));
            }
            (Device::Cd(index), "drivers") => form.edit_cd(index, CdEdit::Drivers(on)),
            (Device::Folder(index), "tag") => form.edit_folder(index, FolderEdit::Tag(text())),
            (Device::Folder(index), "read-only") => form.edit_folder(index, FolderEdit::ReadOnly(on)),
            (Device::Network(index), field) => {
                let edit = match field {
                    "mode" => {
                        let mode = MODES.get(place()?)?;
                        NetworkEdit::Mode(Mode::ALL.iter().position(|each| each == mode)?)
                    }
                    "nic" => NetworkEdit::Nic(place()?),
                    "nat-net" => NetworkEdit::NatNet(text()),
                    "internal" => NetworkEdit::Internal(text()),
                    "bridge" => NetworkEdit::Bridge(text()),
                    "tunnel-port" => NetworkEdit::TunnelPort(text()),
                    "tunnel-remote" => NetworkEdit::TunnelRemote(text()),
                    "mac" => NetworkEdit::Mac(text()),
                    "link" => NetworkEdit::Link(on),
                    "capture" => NetworkEdit::Capture(on),
                    "forwards" => NetworkEdit::AddForward,
                    _ => return None,
                };
                let card = form.networks.get_mut(index)?;
                edit.apply(card);
                // A card just made bridged takes the first bridge it may join.
                bridges::settle(card, bridges);
            }
            _ => return None,
        },
        [id, rule, field] => {
            let (Device::Network(card), Some(rule)) = (device(id)?, rule.strip_prefix("forward-").and_then(|rule| rule.parse().ok())) else { return None };
            let edit = match field {
                "protocol" => NetworkEdit::ForwardProtocol(rule, place()?),
                "address" => NetworkEdit::ForwardAddr(rule, text()),
                "host" => NetworkEdit::ForwardHostPort(rule, text()),
                "guest" => NetworkEdit::ForwardGuestPort(rule, text()),
                "remove" => NetworkEdit::RemoveForward(rule),
                _ => return None,
            };
            edit.apply(form.networks.get_mut(card)?);
        }
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;

    use qvirt_lib::boot::BootDevice;
    use qvirt_lib::bridge::{BridgeInfo, Bridges, helper};
    use qvirt_lib::folder::FolderInfo;
    use qvirt_lib::network::{Mode, NetworkInfo};
    use qvirt_lib::storage::{CdInfo, DiskInfo, GIB, Storage};
    use qvirt_lib::{MachineChanges, MachineDetails, State};
    use qvirt_ui::settings::Device;

    use super::{device, device_id};
        use crate::model::tests::{machine, model};
    use crate::model::{Facts, Model};
    use crate::store::{Item, Store, Stored};

    fn at(directory: &std::path::Path, names: &[&str]) -> Stored {
        Stored { items: names.iter().map(|name| Item { name: (*name).to_owned(), path: directory.join(name), size: GIB }).collect(), free: 90 * GIB }
    }

    pub fn stored(names: &[&str]) -> Stored {
        at(std::path::Path::new("/home/olha/.qvirt/iso"), names)
    }

    /// As they are in the directory of `store` in the home of the tests.
    pub fn stored_in(store: Store, names: &[&str]) -> Stored {
        at(&store.directory(), names)
    }

    pub fn facts() -> Facts {
        Facts {
            details: MachineDetails {
                group: String::new(),
                cpus: 2,
                memory_mib: 2048,
                disk_bytes: 20 * GIB,
                disk_used_bytes: GIB,
                iso: "/srv/alpine.iso".into(),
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
            },
            networks: vec![NetworkInfo {
                mode: "nat".into(),
                nic: "virtio".into(),
                nat_net: "10.0.2.0/24".into(),
                mac: "52:54:00:12:34:56".into(),
                link: true,
                ..NetworkInfo::default()
            }],
            storage: Storage {
                disks: vec![DiskInfo { file: "/m/disk.qcow2".into(), format: "qcow2".into(), bus: "virtio".into(), size: 20 * GIB, used: GIB, own: true, ..DiskInfo::default() }],
                cds: vec![CdInfo { iso: "/srv/alpine.iso".into(), ..CdInfo::default() }],
            },
            folders: vec![FolderInfo { path: "/srv/docs".into(), tag: "docs".into(), read_only: false, state: "ready".into() }],
        }
    }

    /// A page with the machine `a` in this state, its form and two images to choose from.
    pub fn formed(state: State) -> Model {
        let mut model = model("/m/uuid-a/hardware");
        model.set_machines(vec![machine("a", state, "")]);
        model.facts = Some(("uuid-a".into(), facts()));
        model.set_stored(Store::Images, stored(&["arch.iso", "debian.iso"]));
        model.follow_form(false);
        model
    }

    fn changes(model: &Model) -> MachineChanges {
        model.form().expect("the form").changes().expect("changes")
    }

    #[test]
    fn a_device_is_known_by_its_name() {
        for known in [Device::Memory, Device::Cpus, Device::Disk(0), Device::Cd(12), Device::Network(1), Device::Folder(3), Device::Video, Device::Usb, Device::Tpm] {
            assert_eq!(device(&device_id(known)), Some(known));
        }
        for unknown in ["", "disk", "disk-", "disk-x", "disk--1", "memory-0", "floppy"] {
            assert_eq!(device(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn a_field_takes_what_the_browser_says() {
        let mut model = formed(State::Stopped);
        for (field, value) in [("name", "beta"), ("memory", "4096"), ("disk-0/size", "24"), ("network-0/link", "off"), ("folder-0/read-only", "on"), ("agent-shutdown", "off")] {
            assert!(model.edit(field, value), "{field}");
        }
        let changed = changes(&model);
        assert_eq!((changed.name.as_deref(), changed.memory_mib, changed.agent_shutdown), (Some("beta"), Some(4096), Some(false)));
        assert_eq!(changed.disks.expect("disks")[0].size, 24 * GIB);
        assert!(!changed.networks.expect("cards")[0].link && changed.folders.expect("folders")[0].read_only);
        model.reset_form();
        assert_eq!(changes(&model), MachineChanges::default());
        // What is no field, no device and no choice changes nothing.
        for (field, value) in [("", "x"), ("uuid", "x"), ("icon", "../secret"), ("firmware", "99"), ("firmware", "bios"), ("disk-7/bus", "9"), ("network-7/link", "off"), ("network-0/forward-x/host", "1"), ("disk-0/file", "/etc/shadow"), ("folder-0/path", "/"), ("boot/memory", "on"), ("boot/disk-7", "on")] {
            model.edit(field, value);
            assert_eq!(changes(&model), MachineChanges::default(), "{field} = {value}");
        }
    }

    #[test]
    fn a_drive_takes_only_the_images_that_are_offered() {
        let mut model = formed(State::Running);
        assert_eq!(model.images()[0], PathBuf::from("/srv/alpine.iso"));
        assert!(!model.edit("cd-0/iso", "/etc/shadow") && !model.edit("cd-0/iso", "arch.iso"));
        assert!(model.edit("cd-0/iso", "/home/olha/.qvirt/iso/arch.iso"));
        assert_eq!(changes(&model).cds.expect("drives")[0].iso, "/home/olha/.qvirt/iso/arch.iso");
        // The one it had can come back, though it is from elsewhere.
        assert!(model.edit("cd-0/iso", "") && model.edit("cd-0/iso", "/srv/alpine.iso"));
        assert_eq!(changes(&model), MachineChanges::default());
    }

    #[test]
    fn the_state_of_the_machine_closes_the_fields() {
        let taken = |state: State| {
            let mut model = formed(state);
            [("name", "b"), ("network-0/link", "off"), ("network-0/forwards", ""), ("network-0/forward-0/host", "80"), ("cd-0/iso", ""), ("memory", "1"), ("cd-0/drivers", "on"), ("boot/disk-0", "off")]
                .map(|(field, value)| u8::from(model.edit(field, value)))
        };
        assert_eq!(taken(State::Stopped), [1, 1, 1, 1, 1, 1, 1, 1]);
        assert_eq!(taken(State::Running), [1, 1, 1, 1, 1, 0, 0, 0]);
        assert_eq!(taken(State::Saved), [1, 1, 1, 1, 0, 0, 0, 0]);
        // Nothing changes under a call to the daemon, and nothing is sent twice.
        let mut model = formed(State::Stopped);
        assert_eq!(model.apply_form(), None);
        model.edit("cpus", "4");
        let (uuid, sent) = model.apply_form().expect("changes");
        assert_eq!((uuid.as_str(), sent.cpus), ("uuid-a", Some(4)));
        assert!(!model.edit("cpus", "8") && model.apply_form().is_none());
        model.release_form();
        assert!(model.edit("cpus", "8"));
    }

    #[test]
    fn the_form_follows_the_machine_until_somebody_edits_it() {
        let mut model = formed(State::Stopped);
        let grow = |model: &mut Model, memory_mib| model.facts.as_mut().expect("facts").1.details.memory_mib = memory_mib;
        grow(&mut model, 3000);
        model.follow_form(false);
        assert_eq!(model.form().expect("the form").memory_mib, "3000");
        model.edit("cpus", "x");
        grow(&mut model, 5000);
        model.follow_form(false);
        assert_eq!((model.form().expect("the form").memory_mib.as_str(), model.form().expect("the form").cpus.as_str()), ("3000", "x"));
        model.follow_form(true);
        assert_eq!((model.form().expect("the form").memory_mib.as_str(), model.form().expect("the form").cpus.as_str()), ("5000", "2"));
        // Another machine has another form.
        model.set_machines(vec![machine("b", State::Stopped, "")]);
        assert!(model.form().is_none() && !model.edit("name", "x"));
    }

    #[test]
    fn devices_come_and_go() {
        let mut model = formed(State::Stopped);
        assert_eq!(model.addable().iter().map(|(_, id)| *id).collect::<Vec<_>>(), ["disk", "image", "cd", "network", "folder", "tpm"]);
        model.add_device("disk");
        assert_eq!(model.device(), Device::Disk(1));
        // Nothing has been chosen for it.
        model.add_device("image");
        model.edit("boot/disk-1", "on");
        model.edit("boot/disk-1", "up");
        model.edit("boot/disk-1", "up");
        assert_eq!(model.form().expect("the form").boot_order()[0], BootDevice::Disk(1));
        model.remove_device("disk-1");
        assert_eq!(model.device(), Device::Memory);
        assert_eq!(changes(&model), MachineChanges::default());
        // A device every machine has stays, and so does every one of a machine that runs.
        model.remove_device("video");
        model.set_machines(vec![machine("a", State::Running, "")]);
        model.add_device("tpm");
        model.remove_device("disk-0");
        assert_eq!(changes(&model), MachineChanges::default());
    }

    #[test]
    fn a_card_made_bridged_takes_a_bridge() {
        let mut model = formed(State::Stopped);
        model.bridges = Some(Bridges {
            helper: helper::OK.into(),
            helper_path: String::new(),
            acl_read: true,
            bridges: vec![BridgeInfo { name: "br0".into(), allowed: true, wireless: false, ports: true }],
        });
        assert!(model.edit("network-0/mode", "1"));
        let card = &model.form().expect("the form").networks[0];
        assert_eq!((card.mode, card.bridge.as_str()), (Mode::Bridge, "br0"));
    }
}
