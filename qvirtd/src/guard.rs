// SPDX-License-Identifier: GPL-3.0-only

//! What a machine takes from the host is what the user gave it, not what a guest put in its
//! place: the refusals over [`qvirt_lib::swap`], for the machines' shared folders, disks and
//! images, and the way an image from a folder a guest writes in is opened. Every machine's
//! folders count, a stopped one's too.

use std::os::fd::OwnedFd;
use std::path::Path;

use qvirt_lib::folder::Folder;
use qvirt_lib::swap::{Through, Written, same, through};
use rustix::fs::{CWD, FileType, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;

use crate::machine::{Dirs, Machine};
use crate::snapshots;

/// The shared folders the guests of `machines` write in.
pub fn written(machines: &[Machine]) -> Vec<Written> {
    machines
        .iter()
        .flat_map(|machine| {
            let folders = machine.folders.iter().filter(|folder| !folder.read_only);
            folders.map(|folder| Written { path: folder.path.clone(), machine: machine.name.clone() })
        })
        .collect()
}

/// Refuses a disk, an image copied into one or a file imported that a guest can replace.
///
/// # Errors
///
/// `path` is looked up in a folder a guest writes in.
pub fn file(path: &Path, written: &[Written]) -> Result<(), String> {
    match through(path, written) {
        None => Ok(()),
        Some(Through { folder, .. }) => Err(format!(
            "{} lies in {}, a shared folder the guest of {} writes in, and a guest can put another file of yours in its place: move it out of that folder or make the folder read-only",
            path.display(),
            folder.path.display(),
            folder.machine
        )),
    }
}

/// Refuses a shared folder of one of `machines` that a guest can replace, and one for writing
/// that what a machine has, now or in a snapshot, or QVirt's own directories lie in. An image in
/// a CD drive keeps no folder from being shared: see [`image`].
///
/// # Errors
///
/// The folder is one of these.
pub fn folder(folder: &Folder, machines: &[Machine], dirs: &Dirs) -> Result<(), String> {
    let path = folder.path.display();
    if let Some(Through { folder: outer, .. }) = through(&folder.path, &written(machines)) {
        return Err(format!(
            "{path} cannot be shared: it lies in {}, a shared folder the guest of {} writes in, and a guest can put a link to another directory in its place: share a directory outside it or make that folder read-only",
            outer.path.display(),
            outer.machine
        ));
    }
    if folder.read_only {
        return Ok(());
    }
    let this = [Written { path: folder.path.clone(), machine: String::new() }];
    for dir in dirs.own() {
        let own = [Written { path: dir.to_path_buf(), machine: String::new() }];
        if same(dir, &folder.path) || through(dir, &this).is_some() || through(&folder.path, &own).is_some() {
            return Err(format!(
                "{path} cannot be shared for writing: QVirt keeps its machines in {}: share it read-only or choose another directory",
                dir.display()
            ));
        }
    }
    for machine in machines {
        let dir = dirs.machine(&machine.uuid);
        let inside = |machine: &Machine| {
            let disks = machine.disks.iter().map(|disk| disk.path(&dir));
            let mut uses = disks.chain(machine.folders.iter().map(|folder| folder.path.clone()));
            uses.find(|used| through(used, &this).is_some())
        };
        if let Some(used) = inside(machine) {
            return Err(format!(
                "{path} cannot be shared for writing: {}, which {} uses, lies in it, and the guest could put another file of yours in its place: move it or share the folder read-only",
                used.display(),
                machine.name
            ));
        }
        if let Some(used) = snapshots::settings(&dir, &machine.uuid).iter().find_map(inside) {
            return Err(format!(
                "{path} cannot be shared for writing: {}, which a snapshot of {} uses, lies in it, and the guest could put another file of yours in its place: delete the snapshot or share the folder read-only",
                used.display(),
                machine.name
            ));
        }
    }
    Ok(())
}

/// Refuses a machine whose folders or disks a guest can replace; `machines` are all of them,
/// this one among them.
///
/// # Errors
///
/// What [`folder`] and [`file`] refuse.
pub fn machine(machine: &Machine, machines: &[Machine], dirs: &Dirs) -> Result<(), String> {
    for shared in &machine.folders {
        folder(shared, machines, dirs)?;
    }
    let written = written(machines);
    let dir = dirs.machine(&machine.uuid);
    machine.disks.iter().try_for_each(|disk| file(&disk.path(&dir), &written))
}

/// The image `path` of a CD drive, opened here when it lies in a folder a guest writes in, for
/// QEMU to read by the descriptor; `None` when QEMU opens it by its path, as it does any other.
/// The descriptor is of a file of that folder: no link the guest put there is followed, and
/// what the guest does to the name later changes nothing.
///
/// # Errors
///
/// The path goes through a link in the folder, or leads to no file.
pub fn image(path: &Path, written: &[Written]) -> Result<Option<OwnedFd>, String> {
    let Some(Through { folder, dir, rest }) = through(path, written) else {
        return Ok(None);
    };
    let cannot = |error: Errno| format!("cannot open {}: {error}", path.display());
    let dir = rustix::fs::openat(CWD, &dir, OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty()).map_err(cannot)?;
    // Without O_NONBLOCK a FIFO of the guest's would hold the daemon.
    let opened = rustix::fs::openat2(
        &dir,
        &rest,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
    );
    let opened = opened.map_err(|error| match error {
        Errno::LOOP | Errno::XDEV => format!(
            "{} goes through {} inside {}, a shared folder the guest of {} writes in: give the image itself",
            path.display(),
            if error == Errno::LOOP { "a link" } else { "a .." },
            folder.path.display(),
            folder.machine
        ),
        error => cannot(error),
    })?;
    let stat = rustix::fs::fstat(&opened).map_err(cannot)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(format!("{} is not a file", path.display()));
    }
    Ok(Some(opened))
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use qvirt_lib::folder::Folder;
    use qvirt_lib::storage::Disk;

    use super::{file, folder, image, machine, written};
    use crate::machine::{Dirs, Machine};

    /// A home for a test, with QVirt's directories and a folder `share`; gone with it.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qvirt-guard-{name}-{}", std::process::id()));
            for sub in ["share/sub", "disks", "run/qvirt", ".qvirt/machines", ".qvirt/drivers"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            for file in ["share/a.iso", "share/a.qcow2", "disks/b.qcow2", "secret"] {
                std::fs::write(dir.join(file), file).unwrap();
            }
            Self(dir.canonicalize().unwrap())
        }

        fn dirs(&self) -> Dirs {
            let own = self.0.join(".qvirt");
            Dirs { machines: own.join("machines"), runtime: self.0.join("run/qvirt"), drivers: own.join("drivers") }
        }

        fn folder(&self, path: &str, read_only: bool) -> Folder {
            Folder { path: self.0.join(path), tag: "share".into(), read_only }
        }

        /// A machine named `name` with a disk of its own, the disks and the folders given.
        fn machine(&self, name: &str, disks: &[&str], folders: &[Folder]) -> Machine {
            let given = disks.iter().map(|disk| Disk { file: self.0.join(disk), ..Disk::first() });
            Machine {
                name: name.into(),
                uuid: name.into(),
                disks: std::iter::once(Disk::first()).chain(given).collect(),
                folders: folders.to_vec(),
                ..crate::machine::tests::machine(None)
            }
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_disk_comes_from_no_folder_a_guest_writes_in() {
        let home = Home::new("disks");
        let machines = [home.machine("debian", &[], &[home.folder("share", false)]), home.machine("fedora", &["share/a.qcow2"], &[])];
        let open = written(&machines);
        let error = file(&home.0.join("share/a.qcow2"), &open).unwrap_err();
        assert!(error.contains("the guest of debian writes in"), "{error}");
        assert_eq!(file(&home.0.join("disks/b.qcow2"), &open), Ok(()));
        // A machine that had the disk before does not start with it.
        assert!(machine(&machines[1], &machines, &home.dirs()).unwrap_err().contains("a.qcow2 lies in"));
        // Closed for writing, the folder is any other directory.
        let machines = [home.machine("debian", &[], &[home.folder("share", true)]), machines[1].clone()];
        assert_eq!(machine(&machines[1], &machines, &home.dirs()), Ok(()));
        assert_eq!(machine(&machines[0], &machines, &home.dirs()), Ok(()));
    }

    #[test]
    fn a_folder_a_guest_can_replace_is_not_shared() {
        let home = Home::new("nested");
        let dirs = home.dirs();
        let outer = home.machine("debian", &[], &[home.folder("share", false)]);
        for read_only in [true, false] {
            let inner = home.folder("share/sub", read_only);
            let error = folder(&inner, std::slice::from_ref(&outer), &dirs).unwrap_err();
            assert!(error.contains("share/sub cannot be shared: it lies in"), "{error}");
        }
        // The same folder for a second machine, by its own name.
        let second = home.machine("fedora", &[], &[home.folder("share", false)]);
        assert_eq!(folder(&second.folders[0], &[outer, second.clone()], &dirs), Ok(()));
        // The other order: the outer one is asked for while the inner one is shared.
        let inner = home.machine("debian", &[], &[home.folder("share/sub", true)]);
        let error = folder(&home.folder("share", false), std::slice::from_ref(&inner), &dirs).unwrap_err();
        assert!(error.contains("share/sub, which debian uses, lies in it"), "{error}");
        assert_eq!(folder(&home.folder("share", true), &[inner], &dirs), Ok(()));
    }

    #[test]
    fn what_a_machine_uses_and_qvirts_own_are_not_opened_for_writing() {
        let home = Home::new("own");
        let dirs = home.dirs();
        let machines = [home.machine("fedora", &["disks/b.qcow2"], &[])];
        let refused = |path: &str| folder(&home.folder(path, false), &machines, &dirs).err().unwrap_or_default();
        assert!(refused("disks").contains("b.qcow2, which fedora uses"), "{}", refused("disks"));
        for path in ["", ".qvirt", ".qvirt/machines", ".qvirt/machines/x", "run", "run/qvirt"] {
            assert!(refused(path).contains("QVirt keeps its machines in"), "{path}: {}", refused(path));
            if home.0.join(path).exists() {
                assert_eq!(folder(&home.folder(path, true), &machines, &dirs), Ok(()));
            }
        }
        assert_eq!(refused("share"), "");
        // The home's `.qvirt` is a link to another disk of the host's.
        std::fs::create_dir(home.0.join("data")).unwrap();
        std::fs::rename(home.0.join(".qvirt"), home.0.join("data/qvirt")).unwrap();
        symlink(home.0.join("data/qvirt"), home.0.join(".qvirt")).unwrap();
        for path in ["data", "data/qvirt", "data/qvirt/drivers"] {
            assert!(refused(path).contains("QVirt keeps its machines in"), "{path}: {}", refused(path));
        }
    }

    #[test]
    fn what_a_snapshot_has_is_not_opened_for_writing_either() {
        let home = Home::new("snapshot");
        let dirs = home.dirs();
        // The machine left the disk and the folder out after the snapshot.
        let then = home.machine("fedora", &["disks/b.qcow2"], &[home.folder("share/sub", true)]);
        let at = dirs.machine("fedora").join("snapshots/one");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("machine.toml"), then.to_toml().unwrap()).unwrap();
        let list = "[[snapshot]]\nid = \"one\"\nname = \"one\"\ncreated = \"2026-12-24T12:31:07Z\"\nimages = []\n";
        std::fs::write(dirs.machine("fedora").join("snapshots.toml"), list).unwrap();
        let machines = [home.machine("fedora", &[], &[])];
        for (path, used) in [("disks", "b.qcow2"), ("share", "share/sub")] {
            let error = folder(&home.folder(path, false), &machines, &dirs).unwrap_err();
            assert!(error.contains(&format!("{used}, which a snapshot of fedora uses")), "{error}");
            assert_eq!(folder(&home.folder(path, true), &machines, &dirs), Ok(()));
        }
    }

    #[test]
    fn an_image_of_a_written_folder_is_opened_without_following_the_guest() {
        let home = Home::new("image");
        let open = written(&[home.machine("debian", &[], &[home.folder("share", false)])]);
        let at = |path: &str| home.0.join(path);
        assert!(image(&at("secret"), &open).unwrap().is_none());
        let read = |path: &str| {
            let mut text = String::new();
            std::fs::File::from(image(&at(path), &open).unwrap().unwrap()).read_to_string(&mut text).unwrap();
            text
        };
        assert_eq!(read("share/a.iso"), "share/a.iso");
        // The user's own link outside the folder is followed.
        symlink(at("share"), at("alias")).unwrap();
        assert_eq!(read("alias/a.iso"), "share/a.iso");

        symlink(at("secret"), at("share/file.iso")).unwrap();
        symlink(at("disks"), at("share/dir")).unwrap();
        for path in ["share/file.iso", "share/dir/b.qcow2"] {
            let error = image(&at(path), &open).unwrap_err();
            assert!(error.contains("goes through a link inside"), "{path}: {error}");
        }
        assert!(image(&at("share/sub/../../secret"), &open).unwrap_err().contains("goes through a .. inside"));
        assert!(image(&at("share/none.iso"), &open).unwrap_err().starts_with("cannot open"));
        assert!(image(&at("share/sub"), &open).unwrap_err().ends_with("is not a file"));
        // A FIFO nobody writes to does not hold the caller.
        rustix::fs::mknodat(rustix::fs::CWD, at("share/pipe.iso"), rustix::fs::FileType::Fifo, rustix::fs::Mode::RUSR, 0).unwrap();
        assert!(image(&at("share/pipe.iso"), &open).unwrap_err().ends_with("is not a file"));
        assert!(image(Path::new("/"), &open).unwrap().is_none());
    }
}
