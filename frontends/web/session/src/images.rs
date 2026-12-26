// SPDX-License-Identifier: GPL-3.0-only

//! The images a page can put into a CD drive: the files in `~/.qvirt/iso`. The page shows no other
//! file of the computer.

use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::settings;

/// `~/.qvirt/iso`
pub fn directory() -> PathBuf {
    settings::directory().join("iso")
}

/// The images in `directory`, by name; it is made when it is not there, for somebody to put them
/// in. A hidden file is none, and neither is a name the bus cannot carry.
pub fn read(directory: &Path) -> io::Result<Vec<PathBuf>> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    let mut images = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        // A link to an image counts as the image.
        if entry.file_name().to_str().is_some_and(|name| !name.starts_with('.')) && entry.path().is_file() {
            images.push(entry.path());
        }
    }
    images.sort_by_cached_key(|image| image.to_string_lossy().to_lowercase());
    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn the_images_are_the_files_of_one_directory() {
        let home = std::env::temp_dir().join(format!("qvirt-web-images-{}", std::process::id()));
        let directory = home.join("iso");
        assert_eq!(read(&directory).expect("made"), [] as [std::path::PathBuf; 0]);
        std::fs::create_dir(directory.join("old")).expect("made");
        for name in ["b.iso", "A.iso", ".upload"] {
            std::fs::write(directory.join(name), "").expect("written");
        }
        std::fs::write(home.join("elsewhere.iso"), "").expect("written");
        std::os::unix::fs::symlink(home.join("elsewhere.iso"), directory.join("c.iso")).expect("linked");
        std::os::unix::fs::symlink(home.join("gone.iso"), directory.join("d.iso")).expect("linked");
        let images = read(&directory).expect("read");
        std::fs::remove_dir_all(&home).expect("removed");
        assert_eq!(images, ["A.iso", "b.iso", "c.iso"].map(|name| directory.join(name)));
    }
}
