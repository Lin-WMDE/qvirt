// SPDX-License-Identifier: GPL-3.0-only

//! What the Hardware section takes from the directories of `store.rs` where a window has the
//! desktop's dialog of files: a disk that is there already, and a shared folder's directory.

use std::path::Path;

use qvirt_ui::sections::Section;
use qvirt_ui::settings::{Device, FolderEdit, NewDevice};

use crate::form;
use crate::model::Model;
use crate::settings;
use crate::store::{Item, Store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Disk,
    Folder,
    /// Another directory for the shared folder of this place.
    Directory(usize),
}

impl Pick {
    /// The device of the Add menu that needs a choice first.
    pub fn of(device: NewDevice) -> Option<Self> {
        match device {
            NewDevice::Image => Some(Self::Disk),
            NewDevice::Folder => Some(Self::Folder),
            _ => None,
        }
    }

    pub fn store(self) -> Store {
        match self {
            Self::Disk => Store::Disks,
            Self::Folder | Self::Directory(_) => Store::Folders,
        }
    }
}

/// Whether the daemon keeps guests from writing in `path`: it does in all of `~/.qvirt`, where the
/// machines are.
pub fn is_kept(path: &str) -> bool {
    Path::new(path).starts_with(settings::directory())
}

impl Model {
    /// Opens the choice for `id`: a device of the Add menu, or a shared folder there is.
    pub fn open_pick(&mut self, id: &str) {
        let new = self.addable().into_iter().find(|(_, known)| *known == id).and_then(|(device, _)| Pick::of(device));
        let there = form::device(id).and_then(|device| match device {
            Device::Folder(index) if self.form()?.has(device) => Some(Pick::Directory(index)),
            _ => None,
        });
        self.pick = new.or(there);
        self.settle_pick();
    }

    /// The choice is over once the machine does not take a device any more, or another section or
    /// machine is shown.
    pub fn settle_pick(&mut self) {
        if self.section != Section::Hardware || !self.takes_devices() {
            self.pick = None;
        }
    }

    /// Whether `item` can be chosen: a disk is in a machine once.
    pub fn can_pick(&self, item: &Item) -> bool {
        self.pick != Some(Pick::Disk) || self.form().is_some_and(|form| form.disks.iter().all(|disk| Path::new(&disk.file) != item.path))
    }

    /// Takes the chosen one, by its name in the list, and shows the device.
    pub fn take_pick(&mut self, name: &str) {
        let Some(pick) = self.pick else { return };
        let Some(path) = self.stored(pick.store()).find(name).filter(|item| self.can_pick(item)).map(|item| item.path.clone()) else { return };
        self.pick = None;
        let Some(form) = self.form_mut() else { return };
        let chosen = match pick {
            Pick::Disk => form.add_image(&path),
            Pick::Folder => form.add_folder(&path),
            Pick::Directory(index) => {
                form.edit_folder(index, FolderEdit::Path(path.clone()));
                Some(Device::Folder(index))
            }
        };
        if let Some(Device::Folder(index)) = chosen
            && is_kept(&path.to_string_lossy())
        {
            form.edit_folder(index, FolderEdit::ReadOnly(true));
        }
        self.device = chosen.unwrap_or(self.device);
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::{MachineChanges, State};
    use qvirt_ui::sections::Section;
    use qvirt_ui::settings::Device;

    use super::Pick;
    use crate::form::tests::{formed, stored_in};
    use crate::model::Model;
    use crate::model::tests::machine;
    use crate::store::Store;

    fn with_files(state: State) -> Model {
        let mut model = formed(state);
        model.set_stored(Store::Disks, stored_in(Store::Disks, &["old.vmdk", "win.vhdx"]));
        model.set_stored(Store::Folders, stored_in(Store::Folders, &["docs", "Музика"]));
        model
    }

    fn changes(model: &Model) -> MachineChanges {
        model.form().expect("the form").changes().expect("changes")
    }

    #[test]
    fn a_disk_that_is_there_becomes_the_machines() {
        let mut model = with_files(State::Stopped);
        model.open_pick("image");
        assert_eq!(model.pick, Some(Pick::Disk));
        for name in ["docs", "../iso/arch.iso", "/etc/shadow", ""] {
            model.take_pick(name);
        }
        assert_eq!(changes(&model), MachineChanges::default());
        model.take_pick("old.vmdk");
        assert_eq!((model.pick, model.device()), (None, Device::Disk(1)));
        let disks = changes(&model).disks.expect("disks");
        assert!(disks[1].file.ends_with("/.qvirt/disks/old.vmdk") && !disks[1].read_only);
        // Once is enough.
        model.open_pick("image");
        model.take_pick("old.vmdk");
        assert_eq!(changes(&model).disks.expect("disks").len(), 2);
    }

    #[test]
    fn a_folder_of_qvirts_own_is_for_reading_only() {
        let mut model = with_files(State::Stopped);
        model.open_pick("folder");
        model.take_pick("Музика");
        assert_eq!(model.device(), Device::Folder(1));
        let folders = changes(&model).folders.expect("folders");
        assert!(folders[1].path.ends_with("/.qvirt/shared/Музика") && folders[1].read_only && !folders[0].read_only);
        assert!(!model.edit("folder-1/read-only", "off") && model.edit("folder-0/read-only", "on") && model.edit("folder-0/read-only", "off"));
        // Another directory for one that was elsewhere; it keeps the name the guest knows.
        model.open_pick("folder-0");
        model.take_pick("Музика");
        let folder = changes(&model).folders.expect("folders").remove(0);
        assert!(folder.path.ends_with("/shared/Музика") && folder.read_only && folder.tag == "docs");
    }

    #[test]
    fn only_a_machine_that_takes_devices_is_asked_for_one() {
        for id in ["disk", "tpm", "memory", "folder-7", "disk-0", ""] {
            let mut model = with_files(State::Stopped);
            model.open_pick(id);
            assert_eq!(model.pick, None, "{id}");
        }
        let mut model = with_files(State::Running);
        model.open_pick("folder");
        assert_eq!(model.pick, None);
        // Nor is it any longer once another page has started it or this one shows something else.
        let mut model = with_files(State::Stopped);
        model.open_pick("folder");
        model.set_machines(vec![machine("a", State::Running, "")]);
        assert_eq!(model.pick, None);
        let mut model = with_files(State::Stopped);
        model.open_pick("folder");
        model.section = Section::Log;
        model.settle_pick();
        assert_eq!(model.pick, None);
    }
}
