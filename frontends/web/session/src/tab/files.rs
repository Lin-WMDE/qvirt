// SPDX-License-Identifier: GPL-3.0-only

//! The files of `store.rs`: the lists of them, what the browser says of a file it sent, their
//! deletion, and the machine imported from one.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qvirt_lib::storage::Storage;
use qvirt_lib::vbox::ImportPlan;
use qvirt_lib::{ManagerProxy, OUTDATED};
use qvirt_ui::sections::Section;

use super::{Answer, Tab, said};
use crate::model::Dialog;
use crate::store::{self, Store, Stored};

impl Tab {
    /// Opens the choice of a disk or a directory for the device `id`, if it needs one.
    pub(super) fn open_pick(&mut self, id: &str) {
        self.model.open_pick(id);
        if let Some(pick) = self.model.pick {
            self.read_stored(pick.store());
        }
    }

    pub(super) fn read_stored(&mut self, store: Store) {
        if self.questions.stored[store as usize].ask() {
            self.spawn(async move {
                let directory = store.directory();
                let read = tokio::task::spawn_blocking(move || store::read(store, &store.directory())).await;
                let stored = read.map_err(io::Error::other).and_then(|read| read).unwrap_or_else(|error| {
                    tracing::warn!("{}: {error}", directory.display());
                    Stored::default()
                });
                Answer::Stored(store, stored)
            });
        }
    }

    pub(super) fn stored_read(&mut self, store: Store, stored: Stored) {
        self.model.set_stored(store, stored);
        if self.questions.stored[store as usize].answered() {
            // What has come since may not be among these.
            self.read_stored(store);
            return;
        }
        let Some((field, name)) = self.come.take_if(|(field, _)| store_of(field) == store) else { return };
        if field.starts_with("new/") || field.starts_with("import/") {
            self.edit(&field, &name);
        } else if store == Store::Images
            && let Some((uuid, field)) = field.split_once('/')
            // The person may be at another machine by now.
            && self.model.selected.as_deref() == Some(uuid)
            && let Some(path) = self.model.stored(store).find(&name).map(|image| image.path.to_string_lossy().into_owned())
        {
            self.edit(field, &path);
        }
    }

    /// The buttons of the list of the images and of the Import dialog, and what the browser says
    /// of a file it sent.
    pub(super) fn files(&mut self, act: &str, arg: String, value: String) {
        match act {
            "images" => {
                self.model.store = true;
                self.read_stored(Store::Images);
            }
            "images-close" => self.model.store = false,
            "import" => {
                self.model.open_import();
                self.read_stored(Store::Imports);
            }
            "import-close" => (self.model.import, self.importing) = (None, None),
            "import-confirmed" => {
                let Some((path, options)) = self.model.submit_import() else { return };
                let asking = self.asking();
                self.importing = Some(asking);
                self.ask(|manager| async move { Answer::Made(asking, said(manager.import_machine(&path, options).await)) });
            }
            "image-delete" => self.ask_used(Store::Images, arg, false),
            "disk-delete" => self.ask_used(Store::Disks, arg, false),
            "import-delete" => {
                if self.model.stored(Store::Imports).find(&arg).is_some() && Store::Imports.takes(&arg) {
                    self.model.dialog = Some(Dialog::DeleteFile { store: Store::Imports, name: arg, used: Vec::new(), disk_of: Vec::new() });
                }
            }
            "image-delete-confirmed" => self.delete(Store::Images, arg),
            "import-delete-confirmed" => self.delete(Store::Imports, arg),
            // A machine may have taken it under the question.
            "disk-delete-confirmed" => self.ask_used(Store::Disks, arg, true),
            "pick" => self.model.take_pick(&arg),
            "pick-close" => self.model.pick = None,
            "uploaded" => {
                let store = store_of(&arg);
                self.come = Some((arg, value));
                self.read_stored(store);
            }
            "upload-failed" => self.not_uploaded(Store::of(&value).unwrap_or(Store::Images), &arg),
            "upload-stop" => {
                if let Ok(id) = arg.parse() {
                    self.shared.uploads.remove(id);
                }
            }
            _ => tracing::warn!("the page asked for {act:?}"),
        }
    }

    /// Asks which machines have the file `name`; the answer is the question before it is deleted,
    /// or, once that is `confirmed`, its end.
    fn ask_used(&mut self, store: Store, name: String, confirmed: bool) {
        self.model.dialog = None;
        if let Some(path) = self.model.stored(store).find(&name).map(|item| item.path.clone()) {
            self.ask(move |manager| async move { Answer::Used { store, used: used(&manager, store, path).await, name, confirmed } });
        }
    }

    pub(super) fn used(&mut self, store: Store, name: String, used: Result<Used, String>, confirmed: bool) {
        match used {
            Ok(Used { disk_of, .. }) if confirmed && disk_of.is_empty() => self.delete(store, name),
            Ok(Used { drives, disk_of }) => self.model.dialog = Some(Dialog::DeleteFile { store, name, used: drives, disk_of }),
            Err(error) => self.fail(error),
        }
    }

    fn delete(&mut self, store: Store, name: String) {
        self.model.dialog = None;
        self.spawn(async move {
            let deleted = tokio::task::spawn_blocking(move || store::delete(store, &store.directory(), &name)).await;
            Answer::Deleted(store, deleted.map_err(io::Error::other).and_then(|deleted| deleted).map_err(|error| error.to_string()))
        });
    }

    fn not_uploaded(&mut self, store: Store, name: &str) {
        if self.shared.uploads.is_lost(store, name) {
            self.fail(self.shared.words().image_lost(name));
            return;
        }
        let Some(failed) = self.model.uploads.iter().find(|upload| upload.store == store && upload.name == name).map(|upload| upload.failed.clone()) else { return };
        // Its line says why: it is shown when nothing that is open has it.
        match store {
            Store::Images => self.model.store |= self.model.new.is_none() && self.model.section != Section::Hardware,
            Store::Imports => {
                self.model.open_import();
                self.read_stored(store);
            }
            // Their list opens for a machine alone, and that may be another by now.
            Store::Disks | Store::Folders => {
                if self.model.pick.is_none() {
                    self.fail(format!("{name}: {}", failed.unwrap_or_default()));
                }
            }
        }
    }

    /// Has the daemon read the file `name`, which the Import dialog then shows.
    pub(super) fn inspect(&mut self, name: &str) {
        if self.model.import.as_ref().is_none_or(crate::import::Import::busy) {
            return;
        }
        self.importing = None;
        if let Some(path) = self.model.choose_import(name) {
            let asking = self.asking();
            self.importing = Some(asking);
            let shared = Arc::clone(&self.shared);
            self.ask(|manager| async move {
                let plan = said(manager.inspect_import(&path).await).and_then(|mut plan| {
                    let held = crate::import::hold(&mut plan, Path::new(&path), &Store::Images.directory());
                    held.map(|()| Box::new(plan)).map_err(|file| shared.words().import_outside(&file.to_string_lossy()))
                });
                Answer::Inspected(asking, plan)
            });
        }
    }

    pub(super) fn inspected(&mut self, asking: u64, plan: Result<ImportPlan, String>) {
        // Another file was chosen meanwhile.
        if self.importing.take_if(|importing| *importing == asking).is_none() {
            return;
        }
        if plan.as_ref().is_err_and(|error| error == OUTDATED) {
            self.model.import = None;
            self.fail(OUTDATED.to_owned());
            return;
        }
        self.model.import_read(plan);
    }
}

/// Where a file for the field `field` goes.
fn store_of(field: &str) -> Store {
    match field.split_once('/') {
        Some(("import", _)) => Store::Imports,
        Some(("disk", _)) => Store::Disks,
        _ => Store::Images,
    }
}

/// The names of the machines that have a file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Used {
    /// In a drive.
    drives: Vec<String>,
    /// As a disk, now or in a snapshot.
    disk_of: Vec<String>,
}

/// The machines that have `file`, of `store`. With an image one that cannot be read is passed
/// over: the answer is a word of warning. With a disk it is an error, as a machine's disk is not
/// to be deleted.
async fn used(manager: &ManagerProxy<'static>, store: Store, file: PathBuf) -> Result<Used, String> {
    let mut machines = Vec::new();
    for machine in said(manager.list_machines().await)? {
        match storages(manager, &machine.uuid).await {
            Ok(storages) => machines.push((machine.name, storages)),
            Err(error) if store == Store::Disks => return Err(format!("{}: {error}", machine.name)),
            Err(error) => tracing::debug!("{}: {error}", machine.name),
        }
    }
    let used = tokio::task::spawn_blocking(move || users(&file, machines)).await;
    used.map_err(|error| error.to_string())
}

/// The disks and drives a machine has now and in each of its snapshots.
async fn storages(manager: &ManagerProxy<'static>, uuid: &str) -> Result<Vec<Storage>, String> {
    let mut storages = vec![said(manager.machine_storage(uuid).await)?];
    for snapshot in said(manager.machine_snapshots(uuid).await)?.list {
        storages.push(said(manager.snapshot_settings(uuid, &snapshot.id).await)?.storage);
    }
    Ok(storages)
}

/// Of the machines, each with the disks and drives of now and of its snapshots, the ones that
/// have `file`. By where the paths lead: a link on the way makes two names of one file.
fn users(file: &Path, machines: Vec<(String, Vec<Storage>)>) -> Used {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let file = real(file);
    let mut used = Used::default();
    for (name, storages) in machines {
        if storages.iter().flat_map(|storage| &storage.disks).any(|disk| has(&real(Path::new(&disk.file)), &file)) {
            used.disk_of.push(name);
        } else if storages.first().is_some_and(|now| now.cds.iter().any(|cd| !cd.iso.is_empty() && real(Path::new(&cd.iso)) == file)) {
            used.drives.push(name);
        }
    }
    used
}

/// Whether `file` is the disk `disk` or a part of it: a `VMware` disk may have its data in files
/// beside it that are named after it, `web-flat.vmdk` or `web-s001.vmdk` of `web.vmdk`.
fn has(disk: &Path, file: &Path) -> bool {
    let vmdk = |path: &Path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("vmdk"));
    let stem = |path: &Path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let part = || vmdk(disk) && vmdk(file) && disk.parent() == file.parent() && stem(file).strip_prefix(&stem(disk)).is_some_and(|rest| rest.starts_with('-'));
    disk == file || part()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use qvirt_lib::storage::{CdInfo, DiskInfo, Storage};

    use super::{Used, users};

    #[test]
    fn a_disk_of_a_machine_is_known_with_its_parts_and_in_its_snapshots() {
        let storage = |disk: &str, iso: &str| Storage { disks: vec![DiskInfo { file: disk.into(), ..DiskInfo::default() }], cds: vec![CdInfo { iso: iso.into(), ..CdInfo::default() }] };
        let machines = || {
            vec![
                ("now".to_owned(), vec![storage("/d/web.vmdk", "/d/arch.iso")]),
                ("then".to_owned(), vec![storage("/m/disk.qcow2", ""), storage("/d/old.qcow2", "/d/gone.iso")]),
            ]
        };
        let of = |file: &str| {
            let Used { drives, disk_of } = users(Path::new(file), machines());
            (drives.join(","), disk_of.join(","))
        };
        for (file, drives, disk_of) in [
            ("/d/web.vmdk", "", "now"),
            ("/d/web-flat.vmdk", "", "now"),
            ("/d/web-s001.vmdk", "", "now"),
            ("/d/old.qcow2", "", "then"),
            ("/d/arch.iso", "now", ""),
            // Of a snapshot's images nothing is said.
            ("/d/gone.iso", "", ""),
            ("/d/web2.vmdk", "", ""),
            ("/d/web-flat.qcow2", "", ""),
            ("/e/web-flat.vmdk", "", ""),
        ] {
            assert_eq!(of(file), (drives.to_owned(), disk_of.to_owned()), "{file}");
        }
    }
}
