// SPDX-License-Identifier: GPL-3.0-only

//! What a machine takes from the host is what the user gave it, not what a guest put in its
//! place: the refusals over [`qvirt_lib::swap`], for the machines' shared folders, disks and
//! images, and the way an image from a folder a guest writes in is opened. Every machine's
//! folders count, a stopped one's too.

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use qvirt_lib::folder::Folder;
use qvirt_lib::swap::{Through, Written, same, through};
use qvirt_lib::vbox::{self, Plan};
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
    match used(&folder.path, machines, dirs) {
        None => Ok(()),
        Some(Used { path: dir, owner: Owner::QVirt }) => Err(format!(
            "{path} cannot be shared for writing: QVirt keeps its machines in {}: share it read-only or choose another directory",
            dir.display()
        )),
        Some(Used { path: used, owner: Owner::Machine(machine) }) => Err(format!(
            "{path} cannot be shared for writing: {}, which {machine} uses, lies in it, and the guest could put another file of yours in its place: move it or share the folder read-only",
            used.display()
        )),
        Some(Used { path: used, owner: Owner::Snapshot(machine) }) => Err(format!(
            "{path} cannot be shared for writing: {}, which a snapshot of {machine} uses, lies in it, and the guest could put another file of yours in its place: delete the snapshot or share the folder read-only",
            used.display()
        )),
    }
}

/// What a guest that writes in a folder could replace.
struct Used {
    path: PathBuf,
    owner: Owner,
}

/// Whose it is: a directory of QVirt's own, or a disk or a shared folder a machine of this name
/// has now or in a snapshot, which going back gives it again.
enum Owner {
    QVirt,
    Machine(String),
    Snapshot(String),
}

/// The first of what QVirt and `machines` use that a guest writing in `folder` could replace.
fn used(folder: &Path, machines: &[Machine], dirs: &Dirs) -> Option<Used> {
    let this = writes(folder);
    let own = dirs.own().into_iter().find(|dir| same(dir, folder) || through(dir, &this).is_some() || through(folder, &writes(dir)).is_some());
    if let Some(dir) = own {
        return Some(Used { path: dir.to_path_buf(), owner: Owner::QVirt });
    }
    machines.iter().find_map(|machine| {
        let dir = dirs.machine(&machine.uuid);
        let inside = |machine: &Machine| {
            let disks = machine.disks.iter().map(|disk| disk.path(&dir));
            let mut uses = disks.chain(machine.folders.iter().map(|folder| folder.path.clone()));
            uses.find(|used| through(used, &this).is_some())
        };
        let now = inside(machine).map(|path| (path, Owner::Machine(machine.name.clone())));
        let (path, owner) = now.or_else(|| {
            let then = snapshots::settings(&dir, &machine.uuid).iter().find_map(inside)?;
            Some((then, Owner::Snapshot(machine.name.clone())))
        })?;
        Some(Used { path, owner })
    })
}

/// `path` as a folder a guest writes in, of no machine.
fn writes(path: &Path) -> [Written; 1] {
    [Written { path: path.to_path_buf(), machine: String::new() }]
}

/// Has the shared folders of a machine to import pass [`machine`], beside `machines`, all there
/// are: one [`folder`] refuses for writing comes read-only, one it refuses at all stays behind,
/// and the plan notes it. A folder the machine's own disks lie in comes read-only whether they are
/// copied or used where they are: the plan is shown before that is chosen.
pub fn import(plan: &mut Plan, machines: &[Machine], dirs: &Dirs) {
    let written = written(machines);
    let replaceable = |folder: &Path| through(folder, &written).map(|through| through.folder.machine.clone());
    vbox::resolve_folders(plan, replaceable, |folder, plan| {
        let this = writes(folder);
        let disks = plan.disks.iter().map(|disk| &disk.path);
        let mut own = disks.chain(plan.folders.iter().map(|folder| &folder.path));
        used(folder, machines, dirs).map(|used| used.path).or_else(|| {
            own.find(|used| through(used, &this).is_some())
                .or_else(|| plan.cds.iter().flatten().find(|iso| image(iso, &this).is_err()))
                .cloned()
        })
    });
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
    use qvirt_lib::vbox::{self, Plan};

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

        /// A machine with a snapshot in which it had these disks and folders, and none now.
        fn left(&self, name: &str, disks: &[&str], folders: &[Folder]) -> Machine {
            let dir = self.dirs().machine(name);
            let at = dir.join("snapshots/one");
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("machine.toml"), self.machine(name, disks, folders).to_toml().unwrap()).unwrap();
            let list = "[[snapshot]]\nid = \"one\"\nname = \"one\"\ncreated = \"2026-12-24T12:31:07Z\"\nimages = []\n";
            std::fs::write(dir.join("snapshots.toml"), list).unwrap();
            self.machine(name, &[], &[])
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

    /// What the daemon makes, beside `machines`, of a VirtualBox machine with the disk
    /// `disks/b.qcow2`, the image `iso` in its drive and the folders given, each with whether the
    /// guest writes in it.
    fn plan(home: &Home, iso: &str, folders: &[(&str, bool)], machines: &[Machine]) -> Plan {
        let at = |path: &str| home.0.join(path).display().to_string();
        let folders: Vec<String> = folders
            .iter()
            .map(|(path, writable)| format!(r#"<SharedFolder name="{path}" hostPath="{}" writable="{writable}"/>"#, at(path)))
            .collect();
        let folders = folders.concat();
        let xml = format!(
            r#"<VirtualBox xmlns="http://www.virtualbox.org/" version="1.18-linux"><Machine uuid="{{2}}" name="ubuntu" OSType="Ubuntu_64">
            <MediaRegistry><HardDisks><HardDisk uuid="{{d}}" location="{}" format="VDI" type="Normal"/></HardDisks>
            <DVDImages><Image uuid="{{i}}" location="{}"/></DVDImages></MediaRegistry>
            <Hardware><CPU count="2"/><Memory RAMSize="2048"/><SharedFolders>{folders}</SharedFolders>
            <StorageControllers><StorageController name="IDE" type="PIIX4" PortCount="2">
            <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{{d}}"/></AttachedDevice>
            <AttachedDevice type="DVD" port="1" device="0"><Image uuid="{{i}}"/></AttachedDevice>
            </StorageController></StorageControllers></Hardware></Machine></VirtualBox>"#,
            at("disks/b.qcow2"),
            at(iso)
        );
        let file = home.0.join("ubuntu.vbox");
        std::fs::write(&file, xml).unwrap();
        crate::manager::read_import(&file, false, machines, &home.dirs()).unwrap().plan
    }

    /// The folders of an import, each one's path in the home and whether it is read-only, and the
    /// code and the detail of its notes but the one on mounting them.
    type Imported = (Vec<(String, bool)>, Vec<(String, String)>);

    /// What comes of the folders of a VirtualBox machine beside `machines`. The machine made of the
    /// plan passes the guard, its disk copied or used where it is, and its drive opens.
    fn imported(home: &Home, iso: &str, folders: &[(&str, bool)], machines: &[Machine]) -> Imported {
        let dirs = home.dirs();
        let plan = plan(home, iso, folders, machines);
        for disks in [&[][..], &["disks/b.qcow2"]] {
            let new = home.machine("ubuntu", disks, &plan.folders);
            let all = [machines, std::slice::from_ref(&new)].concat();
            assert_eq!(machine(&new, &all, &dirs), Ok(()), "{folders:?}");
            image(plan.cds[0].as_ref().unwrap(), &written(&all)).unwrap();
        }
        let short = |text: &str| text.replace(&format!("{}/", home.0.display()), "").replace(&home.0.display().to_string(), "~");
        let notes = plan.notes.iter().filter(|note| note.code != vbox::NOTE_FOLDERS_MOUNT);
        (
            plan.folders.iter().map(|folder| (short(&folder.path.display().to_string()), folder.read_only)).collect(),
            notes.map(|note| (note.code.clone(), short(&note.detail))).collect(),
        )
    }

    #[test]
    fn a_folder_no_guest_may_write_in_is_imported_read_only() {
        let home = Home::new("import");
        let iso = "share/a.iso";
        let ro = |detail: &str| (vbox::NOTE_FOLDER_READ_ONLY.to_owned(), detail.to_owned());
        let folder = |path: &str, read_only: bool| (path.to_owned(), read_only);
        // One nothing lies in comes as it is.
        assert_eq!(imported(&home, iso, &[("share", true)], &[]), (vec![folder("share", false)], vec![]));
        // The user's home, with QVirt's machines in it; closed in VirtualBox, it needs no note.
        assert_eq!(imported(&home, iso, &[("", true)], &[]), (vec![folder("", true)], vec![ro("\n.qvirt")]));
        assert_eq!(imported(&home, iso, &[("", false)], &[]), (vec![folder("", true)], vec![]));
        // The machine's own disk in it, which is used where it is or copied.
        assert_eq!(imported(&home, iso, &[("disks", true)], &[]), (vec![folder("disks", true)], vec![ro("disks\ndisks/b.qcow2")]));
        // One in the other, in any order: the inner one stays open.
        for folders in [[("share", true), ("share/sub", true)], [("share/sub", true), ("share", true)]] {
            let (came, notes) = imported(&home, iso, &folders, &[]);
            assert_eq!(notes, [ro("share\nshare/sub")]);
            assert!(came.contains(&folder("share", true)) && came.contains(&folder("share/sub", false)), "{came:?}");
        }
        // Another machine's disk or folder in it.
        let other = home.machine("debian", &["share/a.qcow2"], &[]);
        assert_eq!(imported(&home, iso, &[("share", true)], &[other]).1, [ro("share\nshare/a.qcow2")]);
        // One the other machine has only in a snapshot of its.
        for (disks, folders, used) in [(&["share/b.qcow2"][..], vec![], "share/b.qcow2"), (&[], vec![home.folder("share/sub", true)], "share/sub")] {
            let other = home.left("fedora", disks, &folders);
            assert_eq!(imported(&home, iso, &[("share", true)], &[other]), (vec![folder("share", true)], vec![ro(&format!("share\n{used}"))]));
        }
        // An image a drive reads through a link in it, which would not open.
        symlink(home.0.join("secret"), home.0.join("share/link.iso")).unwrap();
        assert_eq!(imported(&home, "share/link.iso", &[("share", true)], &[]).1, [ro("share\nshare/link.iso")]);
    }

    #[test]
    fn a_folder_a_guest_can_replace_is_not_imported() {
        let home = Home::new("import-left");
        let left = (vbox::NOTE_FOLDER_REPLACEABLE.to_owned(), "share/sub\ndebian".to_owned());
        let debian = home.machine("debian", &[], &[home.folder("share", false)]);
        for writable in [true, false] {
            let (came, notes) = imported(&home, "secret", &[("share/sub", writable), ("disks", false)], std::slice::from_ref(&debian));
            assert_eq!((came, notes), (vec![("disks".to_owned(), true)], vec![left.clone()]));
        }
        // The one the other guest writes in itself comes, for writing too.
        assert_eq!(imported(&home, "secret", &[("share", true)], &[debian]), (vec![("share".to_owned(), false)], vec![]));
    }

    #[test]
    fn what_a_snapshot_has_is_not_opened_for_writing_either() {
        let home = Home::new("snapshot");
        let dirs = home.dirs();
        let machines = [home.left("fedora", &["disks/b.qcow2"], &[home.folder("share/sub", true)])];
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
