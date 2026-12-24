// SPDX-License-Identifier: GPL-3.0-only

//! A machine's snapshots on disk. The disks and the UEFI variables are kept as internal
//! snapshots of their qcow2 images, tagged with the snapshot's id: the name the user gave never
//! goes into an image, where `qemu-img` would take a name like "2" for a number. The rest lies in
//! `snapshots/<id>/` of the machine's directory: its settings, its TPM and, of a machine that was
//! not turned off, its saved state and screen.
//!
//! `snapshots.toml` lists them and is replaced whole. An entry is `unfinished` from before the
//! first image is touched until the snapshot is all there, and again from its deletion until the
//! last image is rid of it: what a failure or a daemon that died leaves behind has an entry to be
//! cleared by.

use std::ffi::OsStr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use qvirt_lib::snapshot::{Obstacle, SnapshotInfo, Snapshots, obstacle};
use qvirt_lib::swap::{self, Written};
use qvirt_lib::{folder, network, storage};
use serde::{Deserialize, Serialize};

use crate::guard;
use crate::machine::{self, Dirs, Machine};
use crate::manager::{run, said, which};

/// The list of a machine's snapshots, in the machine's directory.
const INDEX: &str = "snapshots.toml";
/// The directory with a directory for each snapshot.
const DIR: &str = "snapshots";

/// `snapshots.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// The snapshot the machine's present state goes on from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current: Option<String>,
    /// The snapshot the machine is half-way back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    going: Option<String>,
    /// In the order they were taken.
    #[serde(default, rename = "snapshot", skip_serializing_if = "Vec::is_empty")]
    list: Vec<Snapshot>,
}

/// An entry of `[[snapshot]]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Snapshot {
    /// A uuid; the tag in the images and the name of the directory.
    id: String,
    name: String,
    created: jiff::Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    /// The images that hold it, as `machine.toml` names disks: a file name in the machine's
    /// directory or an absolute path.
    images: Vec<PathBuf>,
    /// Not all there, or being deleted; nobody is told of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unfinished: bool,
}

impl Snapshot {
    /// Its directory, `dir` being the machine's.
    fn dir(&self, dir: &Path) -> PathBuf {
        dir.join(DIR).join(&self.id)
    }

    fn paths(&self, dir: &Path) -> impl Iterator<Item = PathBuf> {
        self.images.iter().map(|image| dir.join(image))
    }
}

impl Index {
    /// The snapshots of the machine whose directory is `dir`; none without the file.
    ///
    /// # Errors
    ///
    /// The file is there and cannot be read.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(INDEX);
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        }
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|error| format!("{INDEX}: {error}"))?;
        machine::replace(dir, INDEX, &text)
    }

    fn finished(&self) -> impl Iterator<Item = &Snapshot> {
        self.list.iter().filter(|snapshot| !snapshot.unfinished)
    }

    fn find(&self, id: &str) -> Result<&Snapshot, String> {
        self.finished().find(|snapshot| snapshot.id == id).ok_or_else(|| "the machine has no such snapshot".to_owned())
    }

    /// Whether a snapshot is kept in the file `name` of the machine's directory.
    pub fn keeps(&self, name: &str) -> bool {
        self.finished().any(|snapshot| snapshot.images.iter().any(|image| image == Path::new(name)))
    }

    /// Refuses a machine that is half-way back to a snapshot: some of its disks are the
    /// snapshot's already, the others are not yet.
    ///
    /// # Errors
    ///
    /// It is.
    pub fn settled(&self) -> Result<(), String> {
        let Some(id) = &self.going else {
            return Ok(());
        };
        let name = self.find(id).map_or(id.as_str(), |snapshot| &snapshot.name);
        Err(format!("going back to the snapshot {name} did not finish: go back to it again, or to another one"))
    }

    /// What `MachineSnapshots` returns, `dir` being the machine's directory.
    pub fn info(&self, dir: &Path) -> Snapshots {
        let list = self.finished().map(|snapshot| {
            let memory = std::fs::metadata(snapshot.dir(dir).join(machine::SAVED_STATE));
            SnapshotInfo {
                id: snapshot.id.clone(),
                name: snapshot.name.clone(),
                parent: snapshot.parent.clone().unwrap_or_default(),
                created: snapshot.created.as_second(),
                memory_bytes: memory.map_or(0, |meta| (meta.blocks() * 512).max(1)),
            }
        });
        Snapshots { current: self.current.clone().unwrap_or_default(), going: self.going.clone().unwrap_or_default(), list: list.collect() }
    }

    /// Takes the snapshot `id` out of the line: what goes on from it goes on from its parent. Its
    /// entry stays, unfinished, until it is cleared.
    fn forget(&mut self, id: &str) {
        let Some(snapshot) = self.list.iter_mut().find(|snapshot| snapshot.id == id) else {
            return;
        };
        snapshot.unfinished = true;
        let parent = snapshot.parent.clone();
        let children = self.list.iter_mut().map(|snapshot| &mut snapshot.parent);
        for from in children.chain([&mut self.current]).filter(|from| from.as_deref() == Some(id)) {
            from.clone_from(&parent);
        }
    }

    /// Clears what the operations before left unfinished. What does not go now is logged and
    /// waits for the next one.
    async fn sweep(&mut self, dir: &Path, written: &[Written]) -> Result<(), String> {
        let left: Vec<Snapshot> = self.list.iter().filter(|snapshot| snapshot.unfinished).cloned().collect();
        for snapshot in left {
            match clear(dir, &snapshot, written).await {
                Ok(()) => {
                    self.list.retain(|other| other.id != snapshot.id);
                    self.save(dir)?;
                }
                Err(error) => tracing::warn!("the unfinished snapshot {} of {} is still there: {error}", snapshot.name, dir.display()),
            }
        }
        Ok(())
    }
}

/// The settings a machine had in each of its snapshots, for the refusals of [`guard`]: going back
/// to one gives the machine its disks and folders again. What cannot be read is logged; going
/// back to it is refused.
pub fn settings(dir: &Path, uuid: &str) -> Vec<Machine> {
    let read = |snapshot: &Snapshot| machine::read(&snapshot.dir(dir).join(machine::CONFIG), uuid);
    let settings = Index::load(dir).map(|index| index.finished().map(read).collect::<Vec<_>>());
    settings
        .unwrap_or_else(|error| vec![Err(error)])
        .into_iter()
        .filter_map(|machine| machine.inspect_err(|error| tracing::warn!("snapshot left out: {error}")).ok())
        .collect()
}

/// Takes a snapshot of a machine without a QEMU, `dir` being its directory, and returns the
/// snapshot's id. `written` are the folders guests write in.
///
/// # Errors
///
/// The machine cannot have a snapshot, the name is not a new one, or an image is in use or does
/// not take it. Nothing is left of the snapshot then.
pub async fn create(dir: &Path, machine: &Machine, name: &str, written: &[Written]) -> Result<String, String> {
    let mut index = Index::load(dir)?;
    index.settled()?;
    let name = name.trim();
    if !machine::valid_name(name) {
        return Err("the snapshot's name is empty, too long or has a control character".into());
    }
    if index.finished().any(|snapshot| snapshot.name == name) {
        return Err(format!("a snapshot named {name} exists"));
    }
    match obstacle(&machine.hardware, machine.disks.iter().map(|disk| (disk.format, disk.read_only))) {
        None => {}
        Some(Obstacle::Board) => return Err("a board has no snapshots: its SD card is a raw image".into()),
        Some(Obstacle::Disk(number)) => {
            let disk = &machine.disks[number];
            return Err(format!(
                "disk {}, {}, is a {} image, and only qcow2 has snapshots: convert it, or make the disk read-only",
                number + 1,
                disk.path(dir).display(),
                disk.format.as_str()
            ));
        }
    }
    let disks = machine.disks.iter().filter(|disk| !disk.read_only).map(|disk| disk.file.clone());
    let vars = machine.firmware.as_ref().map(|_| PathBuf::from(machine::EFIVARS));
    let snapshot = Snapshot {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_owned(),
        created: jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).unwrap_or_default(),
        parent: index.current.clone(),
        images: disks.chain(vars).collect(),
        unfinished: true,
    };
    for image in snapshot.paths(dir) {
        guard::file(&image, written)?;
        // One in use is refused before anything is done.
        tags(&image).await?;
    }
    index.sweep(dir, written).await?;

    index.list.push(snapshot.clone());
    index.save(dir)?;
    let taken = match take(dir, machine, &snapshot).await {
        Ok(()) => {
            let mut done = index.clone();
            done.current = Some(snapshot.id.clone());
            for entry in done.list.iter_mut().filter(|entry| entry.id == snapshot.id) {
                entry.unfinished = false;
            }
            done.save(dir)
        }
        Err(error) => Err(error),
    };
    if let Err(error) = taken {
        // The caller is told of the step that failed; what stays is said in the log.
        if let Err(left) = index.sweep(dir, written).await {
            tracing::error!("{left}");
        }
        return Err(error);
    }
    Ok(snapshot.id)
}

/// Puts the snapshot into the images and fills its directory.
async fn take(dir: &Path, machine: &Machine, snapshot: &Snapshot) -> Result<(), String> {
    let settings = machine.to_toml().map_err(|error| error.to_string())?;
    let into = snapshot.dir(dir);
    // The TPM's keys and the guest's memory are nobody else's to read.
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&into)
        .map_err(|error| format!("cannot create {}: {error}", into.display()))?;
    for image in snapshot.paths(dir) {
        change(&image, "-c", &snapshot.id).await?;
    }
    let from = dir.to_path_buf();
    blocking(move || {
        copy_tpm(&from.join(machine::TPM_STATE), &into.join(machine::TPM_STATE))?;
        copy_state(&from, &into)?;
        // Last: writing it takes the names of the files before it to the disk.
        machine::replace(&into, machine::CONFIG, &settings)
    })
    .await
}

/// Goes back to the snapshot `id` of the machine `uuid`, which has no QEMU. The machine keeps the
/// name, the group and the icon it has now.
///
/// # Errors
///
/// The machine could not be what it was then - refused before anything is done - or a step
/// failed: until going back is done again, to this snapshot or another, the machine is
/// not [`Index::settled`].
pub async fn restore(dirs: &Dirs, uuid: &str, id: &str) -> Result<(), String> {
    let dir = dirs.machine(uuid);
    let mut index = Index::load(&dir)?;
    let snapshot = index.find(id)?.clone();
    let present = dirs.load(uuid)?;
    let then = machine::read(&snapshot.dir(&dir).join(machine::CONFIG), uuid)?;
    let machine = Machine { name: present.name, group: present.group, icon: present.icon, ..then };
    let mut machines = dirs.load_all();
    for this in machines.iter_mut().filter(|other| other.uuid == uuid) {
        this.clone_from(&machine);
    }
    possible(dirs, &machine, &machines).map_err(|error| format!("the snapshot {} cannot be gone back to: {error}", snapshot.name))?;
    for image in snapshot.paths(&dir) {
        if !tags(&image).await?.contains(&snapshot.id) {
            return Err(format!("{} does not hold the snapshot {} any more", image.display(), snapshot.name));
        }
    }
    index.sweep(&dir, &guard::written(&machines)).await?;

    index.going = Some(snapshot.id.clone());
    index.save(&dir)?;
    let done = async {
        for image in snapshot.paths(&dir) {
            change(&image, "-a", &snapshot.id).await?;
        }
        let (from, into) = (snapshot.dir(&dir), dir.clone());
        blocking(move || {
            put_tpm(&from, &into)?;
            for name in [machine::SAVED_STATE, machine::SCREENSHOT] {
                remove(&into.join(name))?;
            }
            copy_state(&from, &into)
        })
        .await?;
        // Writing it takes the names of the files before it to the disk.
        dirs.save(&machine)?;
        index.current = Some(snapshot.id.clone());
        index.going = None;
        index.save(&dir)
    };
    done.await.map_err(|error| format!("going back to the snapshot {} did not finish: {error}. Until it is done again, to it or to another one, the machine does not start", snapshot.name))
}

/// Checks a machine as a snapshot has it: what a start checks, and that its disks are there and
/// are still its own. `machines` are all of them, this one as it is to be.
fn possible(dirs: &Dirs, machine: &Machine, machines: &[Machine]) -> Result<(), String> {
    storage::check(&machine.hardware, &machine.disks, &machine.cds)?;
    network::check_cards(&machine.networks, &machine.uuid)?;
    folder::check(&machine.hardware, &machine.folders)?;
    guard::machine(machine, machines, dirs)?;
    let dir = dirs.machine(&machine.uuid);
    for (index, disk) in machine.disks.iter().enumerate() {
        let path = disk.path(&dir);
        if !path.is_file() {
            return Err(format!("its disk {}, {}, is not there", index + 1, path.display()));
        }
        let holds = |other: &&Machine| {
            let other_dir = dirs.machine(&other.uuid);
            other.uuid != machine.uuid && other.disks.iter().any(|disk| swap::same(&disk.path(&other_dir), &path))
        };
        if let Some(other) = machines.iter().find(holds) {
            return Err(format!("its disk {}, {}, is a disk of {} now", index + 1, path.display(), other.name));
        }
    }
    Ok(())
}

/// Deletes the snapshot `id` of a machine without a QEMU, `dir` being its directory.
///
/// # Errors
///
/// The machine is half-way back to it, an image is in use - refused before anything is done - or
/// an image did not let go of it: the snapshot is no longer listed then, and the next operation
/// clears the rest.
pub async fn delete(dir: &Path, id: &str, written: &[Written]) -> Result<(), String> {
    let mut index = Index::load(dir)?;
    let snapshot = index.find(id)?.clone();
    if index.going.as_deref() == Some(id) {
        return Err(format!("the machine is half-way back to the snapshot {}: go back to it again, or to another one, first", snapshot.name));
    }
    for image in snapshot.paths(dir).filter(|image| image.exists()) {
        guard::file(&image, written)?;
        tags(&image).await?;
    }
    index.sweep(dir, written).await?;
    index.forget(id);
    index.save(dir)?;
    clear(dir, &snapshot, written)
        .await
        .map_err(|error| format!("the snapshot {} is deleted, but not all of it is gone: {error}. The rest goes when the snapshots change next", snapshot.name))?;
    index.list.retain(|other| other.id != snapshot.id);
    index.save(dir)
}

/// Takes the snapshots of a machine being deleted, `dir` being its directory, out of the images
/// outside it: those stay, and nobody would clear them.
///
/// # Errors
///
/// An image is in use, lies where a guest can replace it, or did not let go of a snapshot. The
/// first two are found before any image is touched.
pub async fn leave(dir: &Path, written: &[Written]) -> Result<(), String> {
    let mut held = Vec::new();
    for snapshot in Index::load(dir)?.list {
        for image in snapshot.images.iter().filter(|image| image.is_absolute()) {
            if there(image, &snapshot) {
                guard::file(image, written)?;
                if tags(image).await?.contains(&snapshot.id) {
                    held.push((image.clone(), snapshot.id.clone()));
                }
            }
        }
    }
    for (image, id) in held {
        change(&image, "-d", &id).await?;
    }
    Ok(())
}

/// Removes what there is of a snapshot: from its images, those that hold it, and its directory.
/// One image that fails does not keep the snapshot in the others.
async fn clear(dir: &Path, snapshot: &Snapshot, written: &[Written]) -> Result<(), String> {
    let mut result = Ok(());
    for image in snapshot.paths(dir).filter(|image| there(image, snapshot)) {
        let cleared = async {
            guard::file(&image, written)?;
            if tags(&image).await?.contains(&snapshot.id) {
                change(&image, "-d", &snapshot.id).await?;
            }
            Ok(())
        };
        result = result.and(cleared.await);
    }
    result.and(remove_dir(&snapshot.dir(dir)))
}

/// Whether an image a snapshot is to go from is there; one that is not took the snapshot along.
fn there(image: &Path, snapshot: &Snapshot) -> bool {
    let there = image.exists();
    if !there {
        tracing::warn!("{}, which held the snapshot {}, is not there", image.display(), snapshot.name);
    }
    there
}

/// The tags of the snapshots in an image. An image another program has open for writing is
/// refused.
async fn tags(image: &Path) -> Result<Vec<String>, String> {
    let info = qemu_img(&["info", "-f", "qcow2", "--output=json"], image).await?;
    let info: serde_json::Value = serde_json::from_str(&info).map_err(|error| format!("{}: qemu-img said no JSON: {error}", image.display()))?;
    let snapshots = info.get("snapshots").and_then(serde_json::Value::as_array);
    Ok(snapshots.into_iter().flatten().filter_map(|snapshot| snapshot.get("name")?.as_str().map(str::to_owned)).collect())
}

/// Takes (`-c`), applies (`-a`) or deletes (`-d`) the snapshot `id` of an image. The format is not
/// named, as `qemu-img snapshot` did not take one before QEMU 10.1; no raw image gets here.
async fn change(image: &Path, option: &str, id: &str) -> Result<(), String> {
    qemu_img(&["snapshot", "-q", option, id], image).await.map(drop)
}

async fn qemu_img(args: &[&str], image: &Path) -> Result<String, String> {
    let program = which("qemu-img").map_err(said)?;
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).chain([image.as_os_str()]).collect();
    run(&program, &args).await.map_err(|error| format!("{}: {}", image.display(), said(error)))
}

/// Runs work with files off the daemon's one thread: a saved state is as large as the guest's
/// memory where it has to be copied.
async fn blocking(work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    tokio::task::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

/// Gives `into` the saved state of `from`, if there is one, and its screen. The state is the same
/// file under a second name: it is as large as the guest's memory, and nothing writes in it once
/// it is there. The screen is a copy, as QEMU writes the next one into the same file.
fn copy_state(from: &Path, into: &Path) -> Result<(), String> {
    let saved = from.join(machine::SAVED_STATE);
    if !saved.is_file() {
        return Ok(());
    }
    let to = into.join(machine::SAVED_STATE);
    // A file system may have no second names.
    if std::fs::hard_link(&saved, &to).is_err() {
        copy(&saved, &to)?;
    }
    let screenshot = from.join(machine::SCREENSHOT);
    if screenshot.is_file() { copy(&screenshot, &into.join(machine::SCREENSHOT)) } else { Ok(()) }
}

/// Copies the TPM of the directory `from` to `to`, which is not there; a machine may have none.
/// The lock swtpm holds the directory by is not part of the TPM.
fn copy_tpm(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return Ok(());
    }
    let cannot = |error: std::io::Error| format!("cannot copy {} to {}: {error}", from.display(), to.display());
    std::fs::DirBuilder::new().mode(0o700).create(to).map_err(cannot)?;
    for entry in std::fs::read_dir(from).map_err(cannot)? {
        let entry = entry.map_err(cannot)?;
        if entry.file_name() != ".lock" {
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

/// Puts the TPM of the snapshot in `from` in the place of the machine's in `into`. A snapshot
/// without one leaves the machine's where it is, as turning the TPM off does.
fn put_tpm(from: &Path, into: &Path) -> Result<(), String> {
    let (from, to, fresh) = (from.join(machine::TPM_STATE), into.join(machine::TPM_STATE), into.join(".tpm.new"));
    if !from.is_dir() {
        return Ok(());
    }
    remove_dir(&fresh)?;
    copy_tpm(&from, &fresh)?;
    remove_dir(&to)?;
    std::fs::rename(&fresh, &to).map_err(|error| format!("cannot rename {}: {error}", fresh.display()))
}

/// Copies a file; it is on the disk when this returns.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to)
        .and_then(|_| std::fs::File::open(to)?.sync_all())
        .map_err(|error| format!("cannot copy {} to {}: {error}", from.display(), to.display()))
}

/// Removes a file that may not be there.
fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot remove {}: {error}", path.display())),
        _ => Ok(()),
    }
}

/// Removes a directory that may not be there.
fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot delete {}: {error}", path.display())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use qvirt_lib::storage::{Disk, Format};
    use qvirt_lib::swap::Written;

    use super::{Index, Snapshot, create, delete, leave, restore, settings, tags};
    use crate::machine::{self, Dirs, Machine};

    /// A home for a test with one machine: a disk of its own, one it was given, UEFI variables, a
    /// TPM. Gone with it.
    struct Home {
        root: PathBuf,
        dirs: Dirs,
        machine: Machine,
    }

    impl Home {
        /// None on a host without the programs the images are made and read with.
        fn new(name: &str) -> Option<Self> {
            let found = |program: &str| Command::new(program).arg("--version").stdout(Stdio::null()).status().is_ok_and(|status| status.success());
            if !found("qemu-img") || !found("qemu-io") {
                eprintln!("skipped: qemu-img and qemu-io are not installed");
                return None;
            }
            let root = std::env::temp_dir().join(format!("qvirt-snapshots-{name}-{}", std::process::id()));
            let own = root.join(".qvirt");
            let dirs = Dirs { machines: own.join("machines"), runtime: root.join("run"), drivers: own.join("drivers") };
            let given = Disk { file: root.join("given.qcow2"), ..Disk::first() };
            let machine = Machine { disks: vec![Disk::first(), given], ..machine::tests::machine(None) };
            let dir = dirs.machine(&machine.uuid);
            std::fs::create_dir_all(dir.join(machine::TPM_STATE)).unwrap();
            dirs.save(&machine).unwrap();
            let home = Self { root, dirs, machine };
            for image in home.images() {
                let made = Command::new("qemu-img").args(["create", "-q", "-f", "qcow2"]).arg(image).arg("1M").status().unwrap();
                assert!(made.success());
            }
            home.write(1);
            Some(home)
        }

        fn dir(&self) -> PathBuf {
            self.dirs.machine(&self.machine.uuid)
        }

        fn images(&self) -> [PathBuf; 3] {
            [self.dir().join("disk.qcow2"), self.root.join("given.qcow2"), self.dir().join(machine::EFIVARS)]
        }

        /// The machine goes on: its images and its TPM hold `pattern` from now on.
        fn write(&self, pattern: u8) {
            for image in self.images() {
                let written = Command::new("qemu-io").args(["-f", "qcow2", "-c", &format!("write -q -P {pattern} 0 64k")]).arg(image).status().unwrap();
                assert!(written.success());
            }
            let tpm = self.dir().join(machine::TPM_STATE);
            std::fs::write(tpm.join("tpm2-00.permall"), [pattern]).unwrap();
            std::fs::write(tpm.join(".lock"), "").unwrap();
        }

        /// Whether the images and the TPM hold `pattern`.
        fn holds(&self, pattern: u8) -> bool {
            let read = |image: &PathBuf| {
                let read = Command::new("qemu-io").args(["-r", "-f", "qcow2", "-c", &format!("read -P {pattern} 0 64k")]).arg(image).output().unwrap();
                read.status.success() && !String::from_utf8_lossy(&read.stdout).contains("failed")
            };
            self.images().iter().all(read) && std::fs::read(self.dir().join("tpm/tpm2-00.permall")).unwrap() == [pattern]
        }

        /// The machine is saved, its memory `memory`.
        fn save_state(&self, memory: &str) {
            std::fs::write(self.dir().join(machine::SAVED_STATE), memory).unwrap();
            std::fs::write(self.dir().join(machine::SCREENSHOT), memory).unwrap();
        }

        fn saved(&self) -> Option<String> {
            let state = std::fs::read_to_string(self.dir().join(machine::SAVED_STATE)).ok();
            assert_eq!(state, std::fs::read_to_string(self.dir().join(machine::SCREENSHOT)).ok());
            state
        }

        async fn create(&self, name: &str) -> Result<String, String> {
            create(&self.dir(), &self.dirs.load(&self.machine.uuid)?, name, &[]).await
        }

        async fn restore(&self, id: &str) -> Result<(), String> {
            restore(&self.dirs, &self.machine.uuid, id).await
        }

        fn index(&self) -> Index {
            Index::load(&self.dir()).unwrap()
        }

        /// The name of each snapshot and of its parent, and the one the machine goes on from.
        fn line(&self) -> (Vec<(String, String)>, String) {
            let info = self.index().info(&self.dir());
            let name = |id: &str| info.with_id(id).map(|snapshot| snapshot.name.clone()).unwrap_or_default();
            (info.list.iter().map(|snapshot| (snapshot.name.clone(), name(&snapshot.parent))).collect(), name(&info.current))
        }

        async fn tags(&self) -> Vec<Vec<String>> {
            let mut all = Vec::new();
            for image in self.images() {
                all.push(tags(&image).await.unwrap());
            }
            all
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn line(list: &[(&str, &str)], current: &str) -> (Vec<(String, String)>, String) {
        (list.iter().map(|(name, parent)| ((*name).to_owned(), (*parent).to_owned())).collect(), current.to_owned())
    }

    fn entry(id: &str, parent: Option<&str>) -> Snapshot {
        Snapshot {
            id: id.into(),
            name: format!("snapshot {id}"),
            created: "2026-12-24T12:31:07Z".parse().unwrap(),
            parent: parent.map(Into::into),
            images: vec!["disk.qcow2".into(), "/data/x.qcow2".into()],
            unfinished: false,
        }
    }

    #[test]
    fn the_list_reads_as_documented() {
        let index = Index { current: Some("b".into()), going: None, list: vec![entry("a", None), Snapshot { unfinished: true, ..entry("b", Some("a")) }] };
        let text = toml::to_string(&index).unwrap();
        assert!(text.starts_with("current = \"b\"\n\n[[snapshot]]\nid = \"a\"\nname = \"snapshot a\"\ncreated = \"2026-12-24T12:31:07Z\"\nimages = [\"disk.qcow2\", \"/data/x.qcow2\"]\n"), "{text}");
        assert!(text.contains("parent = \"a\"\n") && text.ends_with("unfinished = true\n"), "{text}");
        assert_eq!(toml::from_str::<Index>(&text).unwrap(), index);
    }

    #[test]
    fn what_goes_on_from_a_deleted_snapshot_goes_on_from_its_parent() {
        let list = vec![entry("a", None), entry("b", Some("a")), entry("c", Some("b")), entry("d", Some("b"))];
        let mut index = Index { current: Some("b".into()), going: None, list };
        index.forget("b");
        let parents: Vec<_> = index.finished().map(|snapshot| (snapshot.id.as_str(), snapshot.parent.as_deref())).collect();
        assert_eq!(parents, [("a", None), ("c", Some("a")), ("d", Some("a"))]);
        assert_eq!(index.current.as_deref(), Some("a"));
        index.forget("a");
        assert_eq!(index.current, None);
        assert!(index.finished().all(|snapshot| snapshot.parent.is_none()));
    }

    #[tokio::test]
    async fn a_machine_goes_back_and_on_from_there() {
        let Some(home) = Home::new("line") else { return };
        let first = home.create(" clean ").await.unwrap();
        assert!(home.create("clean").await.unwrap_err().contains("exists"));
        home.write(2);
        home.save_state("memory of 2");
        let second = home.create("updated").await.unwrap();
        assert_eq!(home.line(), line(&[("clean", ""), ("updated", "clean")], "updated"));
        let info = home.index().info(&home.dir());
        assert_eq!(info.list[0].memory_bytes, 0);
        assert!(info.list[1].memory_bytes > 0);

        // What the machine is called is not what it was then.
        home.write(3);
        assert!(home.holds(3) && !home.holds(1));
        let now = Machine { name: "renamed".into(), group: "Lab".into(), memory_mib: 4096, ..home.machine.clone() };
        home.dirs.save(&now).unwrap();
        home.restore(&first).await.unwrap();
        assert!(home.holds(1));
        assert_eq!(home.saved(), None);
        assert_eq!(home.dirs.load(&now.uuid).unwrap(), Machine { memory_mib: home.machine.memory_mib, ..now });
        assert!(!home.dir().join("tpm/.lock").exists());

        // A second line from the first snapshot; the other one is whole.
        home.write(4);
        home.create("other way").await.unwrap();
        assert_eq!(home.line(), line(&[("clean", ""), ("updated", "clean"), ("other way", "clean")], "other way"));
        for _ in 0..2 {
            home.restore(&second).await.unwrap();
            assert!(home.holds(2));
            assert_eq!(home.saved().as_deref(), Some("memory of 2"));
            // The next state saved, and the next screen, are not the snapshot's.
            std::fs::write(home.dir().join(machine::SCREENSHOT), "3").unwrap();
        }

        delete(&home.dir(), &first, &[]).await.unwrap();
        assert_eq!(home.line(), line(&[("updated", ""), ("other way", "")], "updated"));
        assert!(!home.dir().join("snapshots").join(&first).exists());
        assert!(home.tags().await.iter().all(|tags| tags.len() == 2 && !tags.contains(&first)));
        assert!(home.holds(2));
        assert_eq!(settings(&home.dir(), &home.machine.uuid).len(), 2);

        // The machine goes: only the image it was given is left, and without the snapshots.
        leave(&home.dir(), &[]).await.unwrap();
        let tags: Vec<usize> = home.tags().await.iter().map(Vec::len).collect();
        assert_eq!(tags, [2, 0, 2]);
    }

    #[tokio::test]
    async fn an_image_in_use_is_refused_before_anything_is_done() {
        let Some(home) = Home::new("busy") else { return };
        let id = home.create("one").await.unwrap();
        let before = (home.index(), home.tags().await);
        let mut holder = Command::new("qemu-io").args(["-f", "qcow2"]).arg(home.root.join("given.qcow2")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        // It asks for a command once the image is open.
        std::io::Read::read_exact(holder.stdout.as_mut().unwrap(), &mut [0; 8]).unwrap();
        for error in [
            home.create("two").await.unwrap_err(),
            home.restore(&id).await.unwrap_err(),
            delete(&home.dir(), &id, &[]).await.unwrap_err(),
            leave(&home.dir(), &[]).await.unwrap_err(),
        ] {
            assert!(error.contains("given.qcow2") && error.contains("lock"), "{error}");
        }
        drop(holder.stdin.take());
        holder.wait().unwrap();
        assert_eq!((home.index(), home.tags().await), before);
    }

    #[tokio::test]
    async fn what_cannot_be_gone_back_to_is_said_before_anything_is_done() {
        let Some(home) = Home::new("refused") else { return };
        let id = home.create("one").await.unwrap();
        home.write(2);
        assert!(home.restore("two").await.unwrap_err().contains("no such snapshot"));
        // The image it was given is another machine's now.
        let other = Machine { name: "other".into(), uuid: "1f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90".into(), disks: vec![home.machine.disks[1].clone()], ..home.machine.clone() };
        std::fs::create_dir_all(home.dirs.machine(&other.uuid)).unwrap();
        home.dirs.save(&other).unwrap();
        assert!(home.restore(&id).await.unwrap_err().contains("is a disk of other now"));
        std::fs::remove_dir_all(home.dirs.machine(&other.uuid)).unwrap();
        // It lies where a guest writes.
        let open = [Written { path: home.root.clone(), machine: "other".into() }];
        for error in [delete(&home.dir(), &id, &open).await.unwrap_err(), leave(&home.dir(), &open).await.unwrap_err()] {
            assert!(error.contains("the guest of other writes in"), "{error}");
        }
        // It is gone, and then there again without the snapshot.
        let given = home.root.join("given.qcow2");
        std::fs::rename(&given, home.root.join("away")).unwrap();
        assert!(home.restore(&id).await.unwrap_err().contains("given.qcow2, is not there"));
        std::fs::copy(home.dir().join("disk.qcow2"), &given).unwrap();
        super::change(&given, "-d", &id).await.unwrap();
        assert!(home.restore(&id).await.unwrap_err().contains("does not hold the snapshot one"));
        std::fs::rename(home.root.join("away"), &given).unwrap();
        assert!(home.holds(2));
        assert_eq!(home.index().settled(), Ok(()));
        // A snapshot whose image is gone for good is deleted all the same.
        std::fs::remove_file(&given).unwrap();
        delete(&home.dir(), &id, &[]).await.unwrap();
        assert_eq!(home.index(), Index::default());
    }

    #[tokio::test]
    async fn only_a_machine_of_qcow2_disks_has_snapshots() {
        let Some(home) = Home::new("format") else { return };
        let raw = Disk { file: "raw.img".into(), format: Format::Raw, ..Disk::first() };
        let machine = |read_only| Machine { disks: vec![Disk::first(), Disk { read_only, ..raw.clone() }], ..home.machine.clone() };
        let error = create(&home.dir(), &machine(false), "one", &[]).await.unwrap_err();
        assert!(error.contains("disk 2") && error.contains("raw.img") && error.contains("raw image"), "{error}");
        assert!(create(&home.dir(), &home.machine, " ", &[]).await.is_err());
        assert_eq!(home.index(), Index::default());
        // One the guest does not write is no part of it, whatever it is.
        create(&home.dir(), &machine(true), "one", &[]).await.unwrap();
        assert_eq!(home.index().list[0].images, [Path::new("disk.qcow2"), Path::new(machine::EFIVARS)]);
        assert!(home.index().keeps(machine::EFIVARS));
    }

    #[tokio::test]
    async fn the_next_operation_clears_what_one_before_left() {
        let Some(home) = Home::new("left") else { return };
        let id = home.create("one").await.unwrap();
        // The daemon died while it took a second one, and before while it deleted a third.
        let mut index = home.index();
        for (left, images) in [("half", &["disk.qcow2"][..]), ("gone", &[])] {
            index.list.push(Snapshot { images: vec!["disk.qcow2".into(), "none.qcow2".into()], unfinished: true, ..entry(left, Some(&id)) });
            std::fs::create_dir(home.dir().join("snapshots").join(left)).unwrap();
            for image in images {
                super::change(&home.dir().join(image), "-c", left).await.unwrap();
            }
        }
        index.save(&home.dir()).unwrap();
        assert_eq!(home.line(), line(&[("one", "")], "one"));
        assert!(home.restore("half").await.is_err());
        home.create("two").await.unwrap();
        assert_eq!(home.index().list.len(), 2);
        assert!(home.tags().await.iter().all(|tags| tags.len() == 2));
        assert_eq!(std::fs::read_dir(home.dir().join("snapshots")).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn a_machine_half_way_back_goes_back_first() {
        let Some(home) = Home::new("going") else { return };
        let first = home.create("one").await.unwrap();
        home.write(2);
        let second = home.create("two").await.unwrap();
        home.write(3);
        // The daemon died with one disk of three gone back.
        let mut index = home.index();
        index.going = Some(first.clone());
        index.save(&home.dir()).unwrap();
        super::change(&home.dir().join("disk.qcow2"), "-a", &first).await.unwrap();
        for error in [home.index().settled().unwrap_err(), home.create("three").await.unwrap_err()] {
            assert!(error.contains("going back to the snapshot one did not finish"), "{error}");
        }
        assert!(delete(&home.dir(), &first, &[]).await.unwrap_err().contains("half-way back"));
        assert_eq!(home.index().info(&home.dir()).going, first);
        // To another one as well as to the same.
        home.restore(&second).await.unwrap();
        assert!(home.holds(2));
        assert_eq!(home.index().settled(), Ok(()));
        assert_eq!(home.line().1, "two");
    }
}
