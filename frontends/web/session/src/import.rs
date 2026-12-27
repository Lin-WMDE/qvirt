// SPDX-License-Identifier: GPL-3.0-only

//! The Import dialog: a file of `~/.qvirt/import`, and once the daemon has read it the windows'
//! `qvirt_ui::import::ImportForm`. Its fields are `import/file`, `import/name`, `import/group`
//! and `import/link`. A machine somebody sent may name any file of the user's as its disk or its
//! CD, and would have it: the page imports what came with the machine.

use std::path::{Component, Path, PathBuf};

use qvirt_lib::vbox::{ImportNote, ImportPlan, NOTE_FOLDER_READ_ONLY, NOTE_FOLDERS_MOUNT, NOTE_SHARED_FOLDERS};
use qvirt_lib::ImportOptions;
use qvirt_ui::import::ImportForm;

use crate::model::Model;
use crate::store::Store;

#[derive(Default)]
pub struct Import {
    /// The file, by its name in the list.
    pub file: Option<String>,
    /// The daemon is reading it.
    pub reading: bool,
    pub form: Option<ImportForm>,
    /// Why there is no form.
    pub refused: Option<String>,
}

impl Import {
    pub fn busy(&self) -> bool {
        self.form.as_ref().is_some_and(|form| form.busy)
    }
}

impl Model {
    pub fn open_import(&mut self) {
        if self.import.is_none() && self.machines.is_some() {
            self.import = Some(Import::default());
        }
    }

    /// Chooses the file `name`, or none; its path when the daemon is to read it.
    pub fn choose_import(&mut self, name: &str) -> Option<String> {
        let item = self.stored(Store::Imports).find(name).cloned();
        let import = self.import.as_mut().filter(|import| !import.busy())?;
        *import = Import { file: item.as_ref().map(|item| item.name.clone()), reading: item.is_some(), ..Import::default() };
        item.map(|item| item.path.to_string_lossy().into_owned())
    }

    /// The daemon's answer about the chosen file.
    pub fn import_read(&mut self, plan: Result<ImportPlan, String>) {
        let file = self.import.as_ref().and_then(|import| import.file.as_ref());
        let path = file.and_then(|name| self.stored(Store::Imports).find(name)).map(|item| item.path.clone());
        let Some(import) = &mut self.import else { return };
        import.reading = false;
        let Some(path) = path else { return };
        match plan {
            Ok(mut plan) => {
                leave_folders(&mut plan);
                import.form = Some(ImportForm::new(path, plan));
            }
            Err(error) => import.refused = Some(error),
        }
    }

    /// Puts what the browser sent into `field`; whether it was taken.
    pub fn edit_import(&mut self, field: &str, value: &str) -> bool {
        let Some(form) = self.import.as_mut().and_then(|import| import.form.as_mut()).filter(|form| !form.busy) else { return false };
        match field {
            "name" => value.clone_into(&mut form.name),
            "group" => value.clone_into(&mut form.group),
            "link" if form.can_link() => form.link = value == "on",
            _ => return false,
        }
        true
    }

    /// The file and the options of the machine to be made; the fields wait for the daemon.
    pub fn submit_import(&mut self) -> Option<(String, ImportOptions)> {
        let form = self.import.as_mut()?.form.as_mut().filter(|form| !form.busy)?;
        let options = ImportOptions { folders: Some(false), ..form.options()? };
        form.start();
        Some((form.path.to_string_lossy().into_owned(), options))
    }

    /// The files are others now: one that is gone is no longer chosen.
    pub fn imports_changed(&mut self) {
        let chosen = self.import.as_ref().filter(|import| !import.busy()).and_then(|import| import.file.as_ref());
        if chosen.is_some_and(|name| self.stored(Store::Imports).find(name).is_none()) {
            self.import = Some(Import::default());
        }
    }
}

/// Holds the import of `file` to the files of its own directory, and for a CD drive to `images`: the
/// daemon takes no other after this, should the machine's file say something else by then.
///
/// # Errors
///
/// The file it would take from elsewhere.
pub fn hold(plan: &mut ImportPlan, file: &Path, images: &Path) -> Result<(), PathBuf> {
    // One that is not there is for the daemon to miss, but it must not lead elsewhere either.
    let real = |path: &Path| path.canonicalize().ok().or_else(|| (!path.components().any(|part| part == Component::ParentDir)).then(|| path.to_path_buf()));
    let within = |path: &Path, directory: &Path| real(directory).is_some_and(|directory| path.starts_with(directory));
    // Of a link the file it leads to: that is the one chosen, and the daemon looks beside it.
    let file = real(file).unwrap_or_else(|| file.to_path_buf());
    let own = file.parent().unwrap_or(&file);
    let held: Result<Vec<String>, PathBuf> = plan
        .sources
        .iter()
        // The shared folders stay behind.
        .filter(|source| plan.folders.iter().all(|folder| folder.path != **source))
        .map(|source| {
            let path = real(Path::new(source)).filter(|path| within(path, own) || plan.cds.contains(source) && within(path, images));
            path.map(|path| path.to_string_lossy().into_owned()).ok_or_else(|| source.into())
        })
        .collect();
    plan.sources = held?;
    Ok(())
}

/// `VirtualBox`'s shared folders stay behind, as the import is asked to leave them: the page
/// gives a guest no directory it does not show.
fn leave_folders(plan: &mut ImportPlan) {
    if plan.folders.is_empty() {
        return;
    }
    plan.notes.retain(|note| ![NOTE_FOLDERS_MOUNT, NOTE_FOLDER_READ_ONLY].contains(&note.code.as_str()));
    plan.notes.push(ImportNote { code: NOTE_SHARED_FOLDERS.into(), detail: plan.folders.len().to_string() });
    plan.folders.clear();
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;

    use qvirt_lib::State;
    use qvirt_lib::folder::FolderInfo;
    use qvirt_lib::vbox::{ImportDisk, ImportNote, ImportPlan, NOTE_FOLDERS_MOUNT, NOTE_SHARED_FOLDERS};

    use super::{Import, hold};
    use crate::model::Model;
    use crate::model::tests::{machine, model};
    use crate::store::{Item, Store, Stored};

    pub fn plan() -> ImportPlan {
        ImportPlan {
            name: "Win <10>".into(),
            os: "windows10".into(),
            memory_mib: 4096,
            cpus: 2,
            disks: vec![ImportDisk { source: "/home/olha/.qvirt/import/win/win.vdi".into(), format: "vdi".into(), bus: "sata".into(), size: 40 << 30, used: 15 << 30, reserved: 0 }],
            folders: vec![FolderInfo { path: "/home/olha/docs".into(), tag: "docs".into(), read_only: false, state: "ready".into() }],
            notes: vec![ImportNote { code: NOTE_FOLDERS_MOUNT.into(), detail: String::new() }],
            ..ImportPlan::default()
        }
    }

    /// The dialog is open, with two files to choose from.
    pub fn opened() -> Model {
        let mut model = model("/");
        model.set_machines(vec![machine("web", State::Running, "")]);
        model.open_import();
        let item = |name: &str| Item { name: name.into(), path: PathBuf::from("/home/olha/.qvirt/import").join(name), size: 1 << 30 };
        model.set_stored(Store::Imports, Stored { items: vec![item("web.ova"), item("win/win.vbox")], free: 1 << 40 });
        model
    }

    #[test]
    fn a_file_is_read_and_then_imported_once() {
        let mut model = opened();
        assert_eq!(model.choose_import("/etc/passwd"), None);
        assert_eq!(model.choose_import("win/win.vbox").as_deref(), Some("/home/olha/.qvirt/import/win/win.vbox"));
        assert!(model.submit_import().is_none() && !model.edit_import("name", "x"));
        model.import_read(Ok(plan()));
        // The folders stay behind and the page says so.
        let codes = |model: &Model| -> Vec<String> {
            let form = model.import.as_ref().and_then(|import| import.form.as_ref()).expect("a form");
            assert_eq!(form.plan.folders, []);
            form.plan.notes.iter().map(|note| note.code.clone()).collect()
        };
        assert_eq!(codes(&model), [NOTE_SHARED_FOLDERS]);
        assert!(model.edit_import("name", "Work") && model.edit_import("link", "on") && !model.edit_import("folders", "on"));
        let (path, options) = model.submit_import().expect("options");
        assert!(path.ends_with("win.vbox"));
        assert_eq!((options.name.as_deref(), options.link, options.folders), (Some("Work"), Some(true), Some(false)));
        // While it goes nothing of the dialog moves.
        assert!(model.submit_import().is_none() && model.choose_import("web.ova").is_none() && !model.edit_import("name", "x"));
        model.set_stored(Store::Imports, Stored::default());
        assert!(model.import.as_ref().is_some_and(Import::busy));
    }

    #[test]
    fn a_refusal_and_a_file_that_goes_leave_no_form() {
        let mut model = opened();
        model.choose_import("web.ova");
        model.import_read(Err("no machine in it".into()));
        assert!(model.import.as_ref().is_some_and(|import| import.form.is_none() && import.refused.is_some() && !import.reading));
        model.set_stored(Store::Imports, Stored::default());
        assert!(model.import.as_ref().is_some_and(|import| import.file.is_none() && import.refused.is_none()));
    }

    #[test]
    fn a_machine_takes_what_came_with_it() {
        let home = std::env::temp_dir().join(format!("qvirt-web-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for directory in ["import/win/disks", "import/other", "iso", "Documents"] {
            std::fs::create_dir_all(home.join(directory)).expect("a directory");
        }
        for file in ["import/win/disks/win.vdi", "import/other/other.vdi", "iso/linux.iso", "Documents/passwords.kdbx"] {
            std::fs::write(home.join(file), "x").expect("a file");
        }
        std::os::unix::fs::symlink(home.join("Documents/passwords.kdbx"), home.join("import/win/link.iso")).expect("a link");
        let path = |path: &str| home.join(path).to_string_lossy().into_owned();
        let held = |disk: &str, cd: &str, folder: &str| {
            let mut plan = ImportPlan { sources: vec![path(disk), path(cd), path(folder)], cds: vec![path(cd)], ..plan() };
            plan.folders[0].path = path(folder);
            hold(&mut plan, &home.join("import/win/win.vbox"), &home.join("iso")).map(|()| plan.sources)
        };
        let (disk, docs) = ("import/win/disks/win.vdi", "Documents");
        assert_eq!(held(disk, "import/win/../../iso/linux.iso", docs), Ok(vec![path(disk), path("iso/linux.iso")]));
        assert_eq!(held(disk, "import/win/gone.iso", docs), Ok(vec![path(disk), path("import/win/gone.iso")]));
        for elsewhere in ["import/win/../../Documents/passwords.kdbx", "Documents/passwords.kdbx", "import/win/link.iso", "import/other/other.vdi", "import/win/../../gone.iso"] {
            assert_eq!(held(disk, elsewhere, docs), Err(path(elsewhere).into()));
            assert_eq!(held(elsewhere, "import/win/gone.iso", docs), Err(path(elsewhere).into()));
        }
        // The file is a link, to a machine that lies elsewhere with its disks.
        std::fs::create_dir(home.join("vms")).expect("a directory");
        for file in ["vms/far.vbox", "vms/far.vdi"] {
            std::fs::write(home.join(file), "x").expect("a file");
        }
        std::os::unix::fs::symlink(home.join("vms/far.vbox"), home.join("import/far.vbox")).expect("a link");
        let far = |disk: &str| {
            let mut plan = ImportPlan { sources: vec![path(disk)], folders: Vec::new(), ..plan() };
            hold(&mut plan, &home.join("import/far.vbox"), &home.join("iso")).map(|()| plan.sources)
        };
        assert_eq!((far("vms/far.vdi"), far("import/other/other.vdi")), (Ok(vec![path("vms/far.vdi")]), Err(path("import/other/other.vdi").into())));
        // The images are for drives.
        assert_eq!(held("iso/linux.iso", "import/win/gone.iso", docs), Err(path("iso/linux.iso").into()));
        // A file that is called a shared folder too is left out, and the daemon refuses it.
        assert_eq!(held(disk, "Documents/passwords.kdbx", "Documents/passwords.kdbx"), Ok(vec![path(disk)]));
        std::fs::remove_dir_all(&home).expect("removed");
    }
}
