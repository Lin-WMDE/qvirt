// SPDX-License-Identifier: GPL-3.0-only

//! The images a page can give a machine: the files in `~/.qvirt/iso`. The page shows no other
//! file of the computer.

use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::settings;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub path: PathBuf,
    pub size: u64,
}

impl Image {
    pub fn name(&self) -> &str {
        // reason: `read` takes no other.
        self.path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
    }
}

/// What is in the directory, and how many bytes more would go there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub images: Vec<Image>,
    pub free: u64,
}

impl Stored {
    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        self.images.iter().map(|image| image.path.clone())
    }

    pub fn has(&self, path: &Path) -> bool {
        self.images.iter().any(|image| image.path == path)
    }

    pub fn find(&self, name: &str) -> Option<&Image> {
        self.images.iter().find(|image| image.name() == name)
    }
}

/// `~/.qvirt/iso`
pub fn directory() -> PathBuf {
    settings::directory().join("iso")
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

/// The images in `directory`, by name; it is made when it is not there, for somebody to put them
/// in. A hidden file is none, and neither is a name the bus cannot carry.
pub fn read(directory: &Path) -> io::Result<Stored> {
    make(directory)?;
    let mut images = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        // A link to an image counts as the image.
        if entry.file_name().to_str().is_some_and(is_name)
            && let Ok(file) = std::fs::metadata(entry.path())
            && file.is_file()
        {
            images.push(Image { path: entry.path(), size: file.len() });
        }
    }
    images.sort_by_cached_key(|image| image.name().to_lowercase());
    Ok(Stored { images, free: free(directory)? })
}

/// How many bytes more would go into `directory`.
pub fn free(directory: &Path) -> io::Result<u64> {
    let space = rustix::fs::statvfs(directory)?;
    Ok(space.f_bavail.saturating_mul(space.f_frsize))
}

/// Deletes the image `name`; of a link, the link.
pub fn delete(directory: &Path, name: &str) -> io::Result<()> {
    if !is_name(name) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    std::fs::remove_file(directory.join(name))
}

#[cfg(test)]
mod tests {
    use super::{delete, is_name, read};

    #[test]
    fn the_images_are_the_files_of_one_directory() {
        let home = std::env::temp_dir().join(format!("qvirt-web-images-{}", std::process::id()));
        let directory = home.join("iso");
        assert_eq!(read(&directory).expect("made").images, []);
        std::fs::create_dir(directory.join("old")).expect("made");
        for name in ["b.iso", "A.iso", ".upload"] {
            std::fs::write(directory.join(name), "abc").expect("written");
        }
        std::fs::write(home.join("elsewhere.iso"), "").expect("written");
        std::os::unix::fs::symlink(home.join("elsewhere.iso"), directory.join("c.iso")).expect("linked");
        std::os::unix::fs::symlink(home.join("gone.iso"), directory.join("d.iso")).expect("linked");
        let stored = read(&directory).expect("read");
        for name in ["../elsewhere.iso", ".upload", ""] {
            delete(&directory, name).expect_err(name);
        }
        delete(&directory, "c.iso").expect("deleted");
        let left = read(&directory).expect("read");
        let target = home.join("elsewhere.iso").exists();
        std::fs::remove_dir_all(&home).expect("removed");
        let names = |stored: &super::Stored| stored.images.iter().map(|image| (image.name().to_owned(), image.size)).collect::<Vec<_>>();
        assert_eq!(names(&stored), [("A.iso".to_owned(), 3), ("b.iso".to_owned(), 3), ("c.iso".to_owned(), 0)]);
        assert_eq!(names(&left), names(&stored)[..2]);
        assert!(target && stored.free > 0);
        assert!(stored.has(&directory.join("b.iso")) && stored.find("b.iso").is_some() && stored.find("elsewhere.iso").is_none());
    }

    #[test]
    fn a_name_leads_nowhere_else() {
        assert!(is_name("Образ 24.04 (копія).iso"));
        for name in ["", ".", "..", ".hidden", "a/b", "/etc/passwd", "a\nb", "a\0b", &"a".repeat(256)] {
            assert!(!is_name(name), "{name:?}");
        }
    }
}
