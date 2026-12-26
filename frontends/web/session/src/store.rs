// SPDX-License-Identifier: GPL-3.0-only

//! The files a page shows and takes: the images it can give a machine, in `~/.qvirt/iso`, the
//! machines of other programs it can import, in `~/.qvirt/import`, the disks that are there
//! already, in `~/.qvirt/disks`, and the directories it can share with a guest, in
//! `~/.qvirt/shared`. The page shows no other file of the computer.

use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use qvirt_ui::import::PATTERNS;

use crate::settings;

/// Which of the directories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Store {
    Images,
    Imports,
    Disks,
    /// What it has are directories, each a shared folder's.
    Folders,
}

impl Store {
    pub const ALL: [Self; 4] = [Self::Images, Self::Imports, Self::Disks, Self::Folders];

    /// Its name in what the page and the session say to each other.
    pub fn id(self) -> &'static str {
        match self {
            Self::Images => "image",
            Self::Imports => "import",
            Self::Disks => "disk",
            Self::Folders => "folder",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|store| store.id() == id)
    }

    pub fn directory(self) -> PathBuf {
        settings::directory().join(match self {
            Self::Images => "iso",
            Self::Imports => "import",
            Self::Disks => "disks",
            Self::Folders => "shared",
        })
    }

    /// Whether a page may put a file called `name` there, and delete it. Of the machines only
    /// those that are one file: the others' disks lie beside them.
    pub fn takes(self, name: &str) -> bool {
        is_name(name)
            && match self {
                Self::Images | Self::Disks => true,
                Self::Imports => ends(name, ".ova"),
                Self::Folders => false,
            }
    }

    /// Whether a file called `name` is what the directory is for.
    fn is_for(self, name: &str) -> bool {
        is_name(name)
            && match self {
                Self::Images | Self::Disks => true,
                Self::Imports => PATTERNS.iter().any(|pattern| ends(name, pattern.trim_start_matches('*'))),
                Self::Folders => false,
            }
    }
}

fn ends(name: &str, extension: &str) -> bool {
    name.to_ascii_lowercase().ends_with(extension)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// From the directory: of a machine in one of its own there, `<directory>/<file>`.
    pub name: String,
    pub path: PathBuf,
    /// Of a directory 0: how much is in it nobody has counted.
    pub size: u64,
}

/// What is in the directory, and how many bytes more would go there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub items: Vec<Item>,
    pub free: u64,
}

impl Stored {
    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        self.items.iter().map(|item| item.path.clone())
    }

    pub fn has(&self, path: &Path) -> bool {
        self.items.iter().any(|item| item.path == path)
    }

    pub fn find(&self, name: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.name == name)
    }
}

/// The directory is there afterwards.
pub fn make(directory: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(directory)
}

/// Whether a file of the directory may be called `name`: a hidden one is not shown, and what is
/// no name at all would lead elsewhere.
pub fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && !name.starts_with('.') && !name.contains(|letter: char| letter == '/' || letter.is_control())
}

/// What `directory` has for `store`, by name; it is made when it is not there, for somebody to
/// put files in. A hidden file is none, and neither is a name the bus cannot carry.
pub fn read(store: Store, directory: &Path) -> io::Result<Stored> {
    make(directory)?;
    let mut items = Vec::new();
    collect(store, directory, "", &mut items)?;
    items.sort_by_cached_key(|item| item.name.to_lowercase());
    Ok(Stored { items, free: free(directory)? })
}

/// The files of `directory`, whose names begin with `before`; a machine may lie with its disks
/// in a directory of its own.
fn collect(store: Store, directory: &Path, before: &str, items: &mut Vec<Item>) -> io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // A link to a file counts as the file.
        let Ok(file) = std::fs::metadata(entry.path()) else { continue };
        if file.is_file() && store.is_for(name) {
            items.push(Item { name: format!("{before}{name}"), path: entry.path(), size: file.len() });
        } else if file.is_dir() && store == Store::Folders && is_name(name) {
            items.push(Item { name: name.to_owned(), path: entry.path(), size: 0 });
        } else if file.is_dir() && store == Store::Imports && before.is_empty() && is_name(name) {
            // One that is closed to the user has nothing for the page.
            if let Err(error) = collect(store, &entry.path(), &format!("{name}/"), items) {
                tracing::debug!("{}: {error}", entry.path().display());
            }
        }
    }
    Ok(())
}

/// How many bytes more would go into `directory`.
pub fn free(directory: &Path) -> io::Result<u64> {
    let space = rustix::fs::statvfs(directory)?;
    Ok(space.f_bavail.saturating_mul(space.f_frsize))
}

/// Deletes the file `name`; of a link, the link.
pub fn delete(store: Store, directory: &Path, name: &str) -> io::Result<()> {
    if !store.takes(name) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    std::fs::remove_file(directory.join(name))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Store, delete, is_name, read};

    /// A home of the test's own.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir().join(format!("qvirt-web-store-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            Self(home)
        }

        fn write(&self, name: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
            std::fs::write(path, "abc").expect("written");
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(store: Store, directory: &Path) -> Vec<String> {
        read(store, directory).expect("read").items.into_iter().map(|item| item.name).collect()
    }

    #[test]
    fn the_images_are_the_files_of_one_directory() {
        let home = Home::new("images");
        let directory = home.0.join("iso");
        assert_eq!(read(Store::Images, &directory).expect("made").items, []);
        for name in ["iso/b.iso", "iso/A.iso", "iso/.upload", "iso/old/c.iso", "elsewhere.iso"] {
            home.write(name);
        }
        std::os::unix::fs::symlink(home.0.join("elsewhere.iso"), directory.join("c.iso")).expect("linked");
        std::os::unix::fs::symlink(home.0.join("gone.iso"), directory.join("d.iso")).expect("linked");
        let stored = read(Store::Images, &directory).expect("read");
        assert_eq!(names(Store::Images, &directory), ["A.iso", "b.iso", "c.iso"]);
        assert!(stored.free > 0 && stored.items.iter().all(|item| item.size == 3));
        assert!(stored.has(&directory.join("b.iso")) && stored.find("b.iso").is_some() && stored.find("elsewhere.iso").is_none());
        for name in ["../elsewhere.iso", ".upload", "old/c.iso", ""] {
            delete(Store::Images, &directory, name).expect_err(name);
        }
        delete(Store::Images, &directory, "c.iso").expect("deleted");
        assert_eq!(names(Store::Images, &directory), ["A.iso", "b.iso"]);
        assert!(home.0.join("elsewhere.iso").exists());
    }

    #[test]
    fn a_machine_to_import_may_lie_with_its_disks() {
        let home = Home::new("imports");
        let directory = home.0.join("import");
        for name in ["Web.OVA", "web.vmdk", "Win 10/Win 10.vbox", "Win 10/Win 10.vbox-prev", "Win 10/Win 10.vdi", "Win 10/Logs/old.vbox", ".hidden/a.ovf", "db/db.ovf"] {
            home.write(&format!("import/{name}"));
        }
        assert_eq!(names(Store::Imports, &directory), ["db/db.ovf", "Web.OVA", "Win 10/Win 10.vbox"]);
        // One of several files is not the page's to delete.
        for name in ["db/db.ovf", "web.vmdk", "../import/Web.OVA"] {
            delete(Store::Imports, &directory, name).expect_err(name);
        }
        delete(Store::Imports, &directory, "Web.OVA").expect("deleted");
        assert_eq!(names(Store::Imports, &directory).len(), 2);
    }

    #[test]
    fn a_folder_to_share_is_a_directory() {
        let home = Home::new("folders");
        for name in ["shared/docs/a.txt", "shared/Музика/b/c.ogg", "shared/.hidden/d", "shared/file.txt", "elsewhere/e"] {
            home.write(name);
        }
        let directory = home.0.join("shared");
        assert_eq!(names(Store::Folders, &directory), ["docs", "Музика"]);
        // They are the user's: the page takes nothing there and deletes nothing.
        for name in ["docs", "file.txt", "../elsewhere"] {
            assert!(!Store::Folders.takes(name));
            delete(Store::Folders, &directory, name).expect_err(name);
        }
        assert_eq!(names(Store::Disks, &directory), ["file.txt"]);
    }

    #[test]
    fn a_name_leads_nowhere_else() {
        assert!(is_name("Образ 24.04 (копія).iso"));
        for name in ["", ".", "..", ".hidden", "a/b", "/etc/passwd", "a\nb", "a\0b", &"a".repeat(256)] {
            assert!(!is_name(name), "{name:?}");
        }
        assert!(Store::Imports.takes("Win 10.ova") && !Store::Imports.takes("win.vbox") && !Store::Imports.takes(".ova"));
    }
}
