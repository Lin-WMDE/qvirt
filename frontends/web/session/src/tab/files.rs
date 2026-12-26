// SPDX-License-Identifier: GPL-3.0-only

//! The files of `store.rs`: the lists of them, what the browser says of a file it sent, their
//! deletion, and the machine imported from one.

use std::io;
use std::path::{Path, PathBuf};

use qvirt_lib::storage::CdInfo;
use qvirt_lib::vbox::ImportPlan;
use qvirt_lib::{ManagerProxy, OUTDATED};
use qvirt_ui::sections::Section;

use super::{Answer, Tab, said};
use crate::model::Dialog;
use crate::store::{self, Store, Stored};

impl Tab {
    pub(super) fn read_stored(&mut self, store: Store) {
        let question = match store {
            Store::Images => &mut self.questions.images,
            Store::Imports => &mut self.questions.imports,
        };
        if question.ask() {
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
        let again = match store {
            Store::Images => {
                self.model.set_stored(stored);
                self.questions.images.answered()
            }
            Store::Imports => {
                self.model.set_imports(stored);
                self.questions.imports.answered()
            }
        };
        if again {
            // What has come since may not be among these.
            self.read_stored(store);
            return;
        }
        let Some((field, name)) = self.come.take_if(|(field, _)| store_of(field) == store) else { return };
        if field.starts_with("new/") || field.starts_with("import/") {
            self.edit(&field, &name);
        } else if let Some((uuid, field)) = field.split_once('/')
            // The person may be at another machine by now.
            && self.model.selected.as_deref() == Some(uuid)
            && let Some(path) = self.model.stored.find(&name).map(|image| image.path.to_string_lossy().into_owned())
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
            "image-delete" => {
                if let Some(path) = self.model.stored.find(&arg).map(|image| image.path.clone()) {
                    self.ask(|manager| async move { Answer::Used(arg, used(&manager, path).await) });
                }
            }
            "import-delete" => {
                if self.model.imports.find(&arg).is_some() && Store::Imports.takes(&arg) {
                    self.model.dialog = Some(Dialog::DeleteFile { store: Store::Imports, name: arg, used: Vec::new() });
                }
            }
            "image-delete-confirmed" => self.delete(Store::Images, arg),
            "import-delete-confirmed" => self.delete(Store::Imports, arg),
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
        if !self.model.uploads.iter().any(|upload| upload.store == store && upload.name == name) {
            return;
        }
        // Its line says why: it is shown when nothing that is open has it.
        match store {
            Store::Images => self.model.store |= self.model.new.is_none() && self.model.section != Section::Hardware,
            Store::Imports => {
                self.model.open_import();
                self.read_stored(store);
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
            self.ask(|manager| async move { Answer::Inspected(asking, said(manager.inspect_import(&path).await).map(Box::new)) });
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
    if field.starts_with("import/") { Store::Imports } else { Store::Images }
}

/// The machines that have `image` in a drive. One that cannot be read is passed over: the answer
/// is a word of warning.
async fn used(manager: &ManagerProxy<'static>, image: PathBuf) -> Vec<String> {
    let mut drives = Vec::new();
    for machine in manager.list_machines().await.unwrap_or_default() {
        if let Ok(storage) = manager.machine_storage(&machine.uuid).await {
            drives.push((machine.name, storage.cds));
        }
    }
    // By where they lead: a link on the way makes two names of one file.
    let same = move || {
        let image = image.canonicalize().unwrap_or(image);
        let has = |cds: &[CdInfo]| cds.iter().any(|cd| !cd.iso.is_empty() && Path::new(&cd.iso).canonicalize().is_ok_and(|iso| iso == image));
        drives.into_iter().filter(|(_, cds)| has(cds)).map(|(name, _)| name).collect()
    };
    tokio::task::spawn_blocking(same).await.unwrap_or_default()
}
