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
use std::time::Duration;

use qvirt_lib::snapshot::{Obstacle, SnapshotInfo, Snapshots, obstacle};
use qvirt_lib::swap::{self, Written};
use qvirt_lib::{folder, network, storage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::folders;
use crate::guard;
use crate::machine::{self, Dirs, Machine};
use crate::manager::{dump_screen, run, said, which, write_state};
use crate::qmp::{self, Qmp};
use crate::qemu;
use crate::usb;

/// The list of a machine's snapshots, in the machine's directory.
const INDEX: &str = "snapshots.toml";
/// The directory with a directory for each snapshot.
const DIR: &str = "snapshots";
/// How long QEMU gets to take or delete the snapshots of its images. It answers when it is done,
/// and a large image on a slow disk takes its time.
const PATIENCE: Duration = Duration::from_secs(300);

/// A machine's images, and what they are reached through.
#[derive(Clone, Copy)]
pub struct Images<'a> {
    /// The machine's directory.
    pub dir: &'a Path,
    /// The folders guests write in; no image there is touched.
    pub written: &'a [Written],
    /// The machine's QEMU, if it runs: no other program changes the images it has open.
    pub qemu: Option<Qemu<'a>>,
}

#[derive(Clone, Copy)]
pub struct Qemu<'a> {
    pub qmp: &'a Qmp,
    pub machine: &'a Machine,
}

impl Images<'_> {
    /// The node of an image the QEMU has open, and whether the guest only reads it.
    fn node(&self, image: &Path) -> Option<(&Qmp, String, bool)> {
        let Qemu { qmp, machine } = self.qemu?;
        if machine.firmware.is_some() && swap::same(&self.dir.join(machine::EFIVARS), image) {
            return Some((qmp, qemu::VARS_NODE.to_owned(), false));
        }
        let index = machine.disks.iter().position(|disk| swap::same(&disk.path(self.dir), image))?;
        Some((qmp, qemu::disk_node(index), machine.disks[index].read_only))
    }

    /// The tags of the snapshots in an image. One another program has open for writing is
    /// refused, and one that lies where a guest can replace it.
    async fn tags(&self, image: &Path) -> Result<Vec<String>, String> {
        guard::file(image, self.written)?;
        let Some((qmp, node, _)) = self.node(image) else {
            return tags(image).await;
        };
        let nodes = qmp.execute("query-named-block-nodes", Some(json!({ "flat": true }))).await?;
        let found = nodes.as_array().into_iter().flatten().find(|each| each.get("node-name").and_then(Value::as_str) == Some(&node));
        found
            .and_then(|node| node.get("image"))
            .map(tags_of)
            .ok_or_else(|| format!("the running machine does not have {} open", image.display()))
    }

    /// Refuses an image a snapshot could not be deleted from now: QEMU does not write in one it
    /// has read-only, and lets nobody else.
    fn changeable(&self, image: &Path) -> Result<(), String> {
        match self.node(image) {
            Some((_, _, true)) => Err(format!("{} is a read-only disk of the running machine: shut the machine down first", image.display())),
            _ => Ok(()),
        }
    }

    /// Deletes the snapshot `id` of an image.
    async fn delete(&self, image: &Path, id: &str) -> Result<(), String> {
        self.changeable(image)?;
        let Some((qmp, node, _)) = self.node(image) else {
            return change(image, "-d", id).await;
        };
        let arguments = json!({ "device": node, "name": id });
        let deleted = qmp.execute_within("blockdev-snapshot-delete-internal-sync", Some(arguments), PATIENCE).await;
        deleted.map(drop).map_err(|error| format!("{}: {error}", image.display()))
    }

    /// Readies the QEMU, if there is one, for its images to be changed. One whose daemon died
    /// while it wrote a state has let go of them until the guest runs again.
    async fn ready(&self) -> Result<(), String> {
        let Some(Qemu { qmp, .. }) = self.qemu else {
            return Ok(());
        };
        if self.dir.join(machine::SAVED_STATE).is_file() {
            return Err("the machine's state is saved, but its QEMU did not end: go on with the machine or turn it off first".into());
        }
        if qmp::migrating(&qmp.execute("query-migrate", None).await?) {
            return Err("QEMU still writes the machine's memory for a request that was cut short: try again when it is done".into());
        }
        go_on(qmp, true).await
    }
}

/// Lets a guest whose memory was being written go on, or stand if it stood before. A QEMU that
/// has written a state holds its images no more and writes no other one until the guest has run,
/// so a guest that is to stand runs for a moment.
async fn go_on(qmp: &Qmp, stands: bool) -> Result<(), String> {
    let status = qmp.execute("query-status", None).await?;
    let written = status.get("status").and_then(Value::as_str) == Some("postmigrate");
    if !stands || written {
        qmp.execute("cont", None).await?;
    }
    if stands && written {
        qmp.execute("stop", None).await?;
    }
    Ok(())
}

/// Refuses a guest that sleeps (S3): a QEMU that has written a state ends itself when such a guest is
/// to go on. One that stands does not show its sleep until it runs, so it runs for a moment.
async fn awake(qmp: &Qmp) -> Result<(), String> {
    let is = |answer: &Value, status: &str| answer.get("status").and_then(Value::as_str) == Some(status);
    let mut answer = qmp.execute("query-status", None).await?;
    if is(&answer, "paused") {
        qmp.execute("cont", None).await?;
        let runs = qmp.execute("query-status", None).await;
        qmp.execute("stop", None).await?;
        answer = runs?;
    }
    if is(&answer, "suspended") {
        return Err("the guest is asleep, and QEMU cannot go on with a sleeping guest once its memory is written: wake it up first".into());
    }
    Ok(())
}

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

    /// The machine `uuid` as it was then.
    fn settings(&self, dir: &Path, uuid: &str) -> Result<Machine, String> {
        machine::read(&self.dir(dir).join(machine::CONFIG), uuid)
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
    async fn sweep(&mut self, images: Images<'_>) -> Result<(), String> {
        let dir = images.dir;
        let left: Vec<Snapshot> = self.list.iter().filter(|snapshot| snapshot.unfinished).cloned().collect();
        for snapshot in left {
            match clear(images, &snapshot).await {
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
    let settings = Index::load(dir).map(|index| index.finished().map(|snapshot| snapshot.settings(dir, uuid)).collect::<Vec<_>>());
    settings
        .unwrap_or_else(|error| vec![Err(error)])
        .into_iter()
        .filter_map(|machine| machine.inspect_err(|error| tracing::warn!("snapshot left out: {error}")).ok())
        .collect()
}

/// The settings the machine `uuid` had in its snapshot `id`.
///
/// # Errors
///
/// There is no such snapshot, or its settings cannot be read.
pub fn settings_of(dir: &Path, uuid: &str, id: &str) -> Result<Machine, String> {
    Index::load(dir)?.find(id)?.settings(dir, uuid)
}

/// Takes a snapshot of a machine and returns its id. A guest that runs stands while its disks and
/// its memory are taken, and goes on.
///
/// # Errors
///
/// The machine cannot have a snapshot, the name is not a new one, or an image is in use or does
/// not take it. Nothing is left of the snapshot then.
pub async fn create(images: Images<'_>, machine: &Machine, name: &str) -> Result<String, String> {
    let dir = images.dir;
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
    images.ready().await?;
    for image in snapshot.paths(dir) {
        // One in use is refused before anything is done.
        images.tags(&image).await?;
    }
    if let Some(Qemu { qmp, .. }) = images.qemu {
        awake(qmp).await?;
    }
    index.sweep(images).await?;

    index.list.push(snapshot.clone());
    index.save(dir)?;
    let taken = match take(images, machine, &snapshot).await {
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
        if let Err(left) = index.sweep(images).await {
            tracing::error!("{left}");
        }
        return Err(error);
    }
    Ok(snapshot.id)
}

/// Puts the snapshot into the images and fills its directory.
async fn take(images: Images<'_>, machine: &Machine, snapshot: &Snapshot) -> Result<(), String> {
    let dir = images.dir;
    let settings = machine.to_toml().map_err(|error| error.to_string())?;
    let into = snapshot.dir(dir);
    // The TPM's keys and the guest's memory are nobody else's to read.
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&into)
        .map_err(|error| format!("cannot create {}: {error}", into.display()))?;
    if let Some(Qemu { qmp, .. }) = images.qemu {
        take_running(images, machine, snapshot, qmp).await?;
    } else {
        for image in snapshot.paths(dir) {
            change(&image, "-c", &snapshot.id).await?;
        }
        let (from, into) = (dir.to_path_buf(), into.clone());
        blocking(move || {
            copy_tpm(&from.join(machine::TPM_STATE), &into.join(machine::TPM_STATE))?;
            copy_state(&from, &into)
        })
        .await?;
    }
    blocking(move || {
        let state = into.join(machine::SAVED_STATE);
        if state.is_file() {
            sync(&state)?;
        }
        // Last: writing it takes the names of the files before it to the disk.
        machine::replace(&into, machine::CONFIG, &settings)
    })
    .await
}

/// Takes the disks, the memory and the TPM of a machine through its QEMU while the guest stands,
/// all of them at one moment of it. The guest goes on whether or not they were taken: images are
/// rid of what was not only in a QEMU that holds them again.
async fn take_running(images: Images<'_>, machine: &Machine, snapshot: &Snapshot, qmp: &Qmp) -> Result<(), String> {
    let into = snapshot.dir(images.dir);
    let stands = qmp::paused(&qmp.execute("query-status", None).await?);
    qmp.execute("stop", None).await?;
    let taken = async {
        dump_screen(qmp, &into.join(machine::SCREENSHOT), &machine.name).await;
        let nodes = snapshot.paths(images.dir).filter_map(|image| images.node(&image));
        let actions: Vec<Value> = nodes
            .map(|(_, node, _)| json!({ "type": "blockdev-snapshot-internal-sync", "data": { "device": node, "name": snapshot.id } }))
            .collect();
        // Of all the images or of none.
        qmp.execute_within("transaction", Some(json!({ "actions": actions })), PATIENCE).await?;
        write_state(qmp, &into.join(machine::SAVED_STATE)).await.map_err(said)?;
        usb::note_ports(qmp, &into).await?;
        // Now, and not before the memory: QEMU waits for what the guest last asked of the TPM.
        let from = images.dir.join(machine::TPM_STATE);
        blocking(move || copy_tpm(&from, &into.join(machine::TPM_STATE))).await
    }
    .await;
    if let Err(error) = go_on(qmp, stands).await {
        tracing::error!("machine {} stays paused after its snapshot: {error}", machine.name);
    }
    taken
}

/// Whether the machine `uuid` could go back to the snapshot `id`, `qemu` being the QEMU that is to
/// end for it: what [`restore`] refuses before it does anything.
///
/// # Errors
///
/// The machine could not be what it was then.
pub async fn check(dirs: &Dirs, uuid: &str, id: &str, qemu: Option<Qemu<'_>>) -> Result<(), String> {
    let (_, snapshot, machine, _) = way(dirs, uuid, id, qemu).await?;
    // With memory the machine starts again, and virtiofsd needs the folders.
    if snapshot.dir(&dirs.machine(uuid)).join(machine::SAVED_STATE).is_file() {
        for folder in &machine.folders {
            folders::there(folder).await.map_err(|error| {
                let path = folder.path.display();
                format!("the snapshot {} cannot be gone back to: the shared folder {path} is missing or cannot be read ({error}), put it back first", snapshot.name)
            })?;
        }
    }
    Ok(())
}

/// The way back to a snapshot, checked: the list, the snapshot, the machine as it is to be and the
/// folders guests write in.
async fn way(dirs: &Dirs, uuid: &str, id: &str, qemu: Option<Qemu<'_>>) -> Result<(Index, Snapshot, Machine, Vec<Written>), String> {
    let dir = dirs.machine(uuid);
    let index = Index::load(&dir)?;
    let snapshot = index.find(id)?.clone();
    let present = dirs.load(uuid)?;
    let then = snapshot.settings(&dir, uuid)?;
    let machine = Machine { name: present.name, group: present.group, icon: present.icon, usb: present.usb, ..then };
    let mut machines = dirs.load_all();
    for this in machines.iter_mut().filter(|other| other.uuid == uuid) {
        this.clone_from(&machine);
    }
    possible(dirs, &machine, &machines).map_err(|error| format!("the snapshot {} cannot be gone back to: {error}", snapshot.name))?;
    let written = guard::written(&machines);
    let images = Images { dir: &dir, written: &written, qemu };
    for image in snapshot.paths(&dir) {
        if !images.tags(&image).await?.contains(&snapshot.id) {
            return Err(format!("{} does not hold the snapshot {} any more", image.display(), snapshot.name));
        }
    }
    Ok((index, snapshot, machine, written))
}

/// Goes back to the snapshot `id` of the machine `uuid`, which has no QEMU. The machine keeps the
/// name, the group, the icon and the USB devices it has now: which device of the host it is given
/// the user decides now, not the snapshot.
///
/// # Errors
///
/// The machine could not be what it was then - refused before anything is done - or a step
/// failed: until going back is done again, to this snapshot or another, the machine is
/// not [`Index::settled`].
pub async fn restore(dirs: &Dirs, uuid: &str, id: &str) -> Result<(), String> {
    let dir = dirs.machine(uuid);
    let (mut index, snapshot, machine, written) = way(dirs, uuid, id, None).await?;
    index.sweep(Images { dir: &dir, written: &written, qemu: None }).await?;

    index.going = Some(snapshot.id.clone());
    index.save(&dir)?;
    let done = async {
        for image in snapshot.paths(&dir) {
            change(&image, "-a", &snapshot.id).await?;
        }
        let (from, into) = (snapshot.dir(&dir), dir.clone());
        blocking(move || {
            put_tpm(&from, &into)?;
            for name in [machine::SAVED_STATE, machine::SAVED_USB, machine::SCREENSHOT] {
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

/// Deletes the snapshot `id` of a machine.
///
/// # Errors
///
/// The machine is half-way back to it, an image is in use - refused before anything is done - or
/// an image did not let go of it: the snapshot is no longer listed then, and the next operation
/// clears the rest.
pub async fn delete(images: Images<'_>, id: &str) -> Result<(), String> {
    let dir = images.dir;
    let mut index = Index::load(dir)?;
    let snapshot = index.find(id)?.clone();
    if index.going.as_deref() == Some(id) {
        return Err(format!("the machine is half-way back to the snapshot {}: go back to it again, or to another one, first", snapshot.name));
    }
    images.ready().await?;
    for image in snapshot.paths(dir).filter(|image| image.exists()) {
        images.changeable(&image)?;
        images.tags(&image).await?;
    }
    index.sweep(images).await?;
    index.forget(id);
    index.save(dir)?;
    clear(images, &snapshot)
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
    let images = Images { dir, written, qemu: None };
    let mut held = Vec::new();
    for snapshot in Index::load(dir)?.list {
        for image in snapshot.images.iter().filter(|image| image.is_absolute()) {
            if there(image, &snapshot) && images.tags(image).await?.contains(&snapshot.id) {
                held.push((image.clone(), snapshot.id.clone()));
            }
        }
    }
    for (image, id) in held {
        images.delete(&image, &id).await?;
    }
    Ok(())
}

/// Removes what there is of a snapshot: from its images, those that hold it, and its directory.
/// One image that fails does not keep the snapshot in the others.
async fn clear(images: Images<'_>, snapshot: &Snapshot) -> Result<(), String> {
    let mut result = Ok(());
    for image in snapshot.paths(images.dir).filter(|image| there(image, snapshot)) {
        let cleared = async {
            if images.tags(&image).await?.contains(&snapshot.id) {
                images.delete(&image, &snapshot.id).await?;
            }
            Ok(())
        };
        result = result.and(cleared.await);
    }
    result.and(remove_dir(&snapshot.dir(images.dir)))
}

/// Whether an image a snapshot is to go from is there; one that is not took the snapshot along.
fn there(image: &Path, snapshot: &Snapshot) -> bool {
    let there = image.exists();
    if !there {
        tracing::warn!("{}, which held the snapshot {}, is not there", image.display(), snapshot.name);
    }
    there
}

/// The tags of the snapshots in an image `qemu-img` reads; one another program has open for
/// writing is refused.
async fn tags(image: &Path) -> Result<Vec<String>, String> {
    let info = qemu_img(&["info", "-f", "qcow2", "--output=json"], image).await?;
    let info: Value = serde_json::from_str(&info).map_err(|error| format!("{}: qemu-img said no JSON: {error}", image.display()))?;
    Ok(tags_of(&info))
}

/// The tags in what `qemu-img info` and QEMU say of an image; without snapshots it has no list.
fn tags_of(info: &Value) -> Vec<String> {
    let snapshots = info.get("snapshots").and_then(Value::as_array);
    snapshots.into_iter().flatten().filter_map(|snapshot| snapshot.get("name")?.as_str().map(str::to_owned)).collect()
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
/// memory where it has to be copied, and as slow to flush.
///
/// # Errors
///
/// The work's own.
pub async fn blocking(work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    tokio::task::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

/// Gives `into` the saved state of `from`, if there is one, its USB ports and its screen. The state
/// is the same file under a second name: it is as large as the guest's memory, and nothing writes
/// in it once it is there. The others are copies, as the next save writes into the same files.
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
    for name in [machine::SAVED_USB, machine::SCREENSHOT] {
        if from.join(name).is_file() {
            copy(&from.join(name), &into.join(name))?;
        }
    }
    Ok(())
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
    std::fs::copy(from, to).map_err(|error| format!("cannot copy {} to {}: {error}", from.display(), to.display()))?;
    sync(to)
}

/// Waits until what was written in a file is on the disk.
///
/// # Errors
///
/// It cannot be opened, or the disk did not take it.
pub fn sync(path: &Path) -> Result<(), String> {
    std::fs::File::open(path).and_then(|file| file.sync_all()).map_err(|error| format!("cannot write {}: {error}", path.display()))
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
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use qvirt_lib::folder::Folder;
    use qvirt_lib::storage::{Disk, Format};
    use qvirt_lib::swap::Written;
    use qvirt_lib::usb::Remembered;
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    use super::{Images, Index, Qemu, Snapshot, check, create, delete, leave, restore, settings, settings_of, tags};
    use crate::machine::{self, Dirs, Machine};
    use crate::qmp::Qmp;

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
            for name in [machine::SAVED_USB, machine::SCREENSHOT] {
                std::fs::write(self.dir().join(name), memory).unwrap();
            }
        }

        fn saved(&self) -> Option<String> {
            let read = |name| std::fs::read_to_string(self.dir().join(name)).ok();
            let state = read(machine::SAVED_STATE);
            assert_eq!(state, read(machine::SCREENSHOT));
            assert_eq!(state.is_some(), read(machine::SAVED_USB).is_some());
            state
        }

        async fn create(&self, name: &str) -> Result<String, String> {
            create(Images { dir: &self.dir(), written: &[], qemu: None }, &self.dirs.load(&self.machine.uuid)?, name).await
        }

        async fn delete(&self, id: &str) -> Result<(), String> {
            delete(Images { dir: &self.dir(), written: &[], qemu: None }, id).await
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

    /// A QEMU of the home's machine without a guest: `qemu-storage-daemon` holds the images and
    /// does what is asked of them, the test does the rest as QEMU would. Ends with the test.
    struct Guest {
        storage: std::process::Child,
        qmp: Arc<Qmp>,
        said: Arc<Mutex<Said>>,
    }

    #[derive(Default)]
    struct Said {
        status: String,
        /// The guest is in S3, which only shows while it runs.
        asleep: bool,
        /// The commands that change something, in their order.
        commands: Vec<String>,
        /// The answer to `query-migrate` once there was a `migrate`.
        ends: &'static str,
        migration: Option<&'static str>,
    }

    impl Guest {
        async fn new(home: &Home) -> Option<Self> {
            let socket = home.root.join("storage.sock");
            let mut command = Command::new("qemu-storage-daemon");
            for (node, image) in ["disk", "disk1", "fw-vars"].iter().zip(home.images()) {
                command.args(["--blockdev", &format!("driver=file,node-name={node}-file,filename={},discard=unmap", image.display())]);
                command.args(["--blockdev", &format!("driver=qcow2,node-name={node},file={node}-file")]);
            }
            command.args(["--chardev", &format!("socket,id=m,path={},server=on,wait=off", socket.display()), "--monitor", "chardev=m"]);
            let Ok(storage) = command.spawn() else {
                eprintln!("skipped: qemu-storage-daemon is not installed");
                return None;
            };
            while !socket.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let images = Qmp::connect(&socket).await.unwrap();
            let said = Arc::new(Mutex::new(Said { status: "running".into(), ends: "completed", ..Said::default() }));
            let path = home.root.join("qmp.sock");
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            tokio::spawn(answer(listener, images, said.clone()));
            Some(Self { storage, qmp: Qmp::connect(&path).await.unwrap(), said })
        }

        fn status(&self) -> String {
            self.said.lock().unwrap().status.clone()
        }

        /// The commands since the last call.
        fn commands(&self) -> String {
            std::mem::take(&mut self.said.lock().unwrap().commands).join(" ")
        }

        async fn tags(&self, home: &Home) -> Vec<Vec<String>> {
            let dir = home.dir();
            let images = Images { dir: &dir, written: &[], qemu: Some(Qemu { qmp: &self.qmp, machine: &home.machine }) };
            let mut all = Vec::new();
            for image in home.images() {
                all.push(images.tags(&image).await.unwrap());
            }
            all
        }

        async fn create(&self, home: &Home, name: &str) -> Result<String, String> {
            let qemu = Some(Qemu { qmp: &self.qmp, machine: &home.machine });
            create(Images { dir: &home.dir(), written: &[], qemu }, &home.machine, name).await
        }
    }

    impl Drop for Guest {
        fn drop(&mut self) {
            let _ = self.storage.kill();
            let _ = self.storage.wait();
        }
    }

    async fn answer(listener: tokio::net::UnixListener, images: Arc<Qmp>, said: Arc<Mutex<Said>>) {
        let (stream, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = stream.into_split();
        writer.write_all(b"{\"QMP\": {}}\n").await.unwrap();
        let mut lines = tokio::io::BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let asked: Value = serde_json::from_str(&line).unwrap();
            let command = asked["execute"].as_str().unwrap();
            let arguments = asked.get("arguments").cloned();
            let of_images = command == "transaction" || command.contains("block");
            let answer = if of_images && said.lock().unwrap().status == "postmigrate" && command != "query-named-block-nodes" {
                // It has let go of them.
                Err("Block format 'qcow2' does not support internal snapshots".to_owned())
            } else if of_images {
                images.execute(command, arguments.clone()).await
            } else {
                Ok(said.lock().unwrap().answer(command, arguments.as_ref()))
            };
            if !command.starts_with("query") && !command.contains("migrate-set") && !command.contains("capabilities") && !command.starts_with("qom") {
                said.lock().unwrap().commands.push(command.to_owned());
            }
            let answer = match answer {
                Ok(value) => json!({ "return": value, "id": asked["id"] }),
                Err(error) => json!({ "error": { "class": "GenericError", "desc": error }, "id": asked["id"] }),
            };
            writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
        }
    }

    impl Said {
        fn answer(&mut self, command: &str, arguments: Option<&Value>) -> Value {
            let file = |pointer: &str| arguments.and_then(|arguments| arguments.pointer(pointer)?.as_str()).unwrap();
            match command {
                "stop" => self.status = "paused".into(),
                "cont" => self.status = if self.asleep { "suspended" } else { "running" }.into(),
                "screendump" => std::fs::write(file("/filename"), "memory of a guest").unwrap(),
                "migrate" => {
                    std::fs::write(file("/channels/0/addr/filename"), "memory of a guest").unwrap();
                    self.migration = Some(self.ends);
                    if self.ends == "completed" {
                        self.status = "postmigrate".into();
                    }
                }
                "query-migrate" => return self.migration.map_or(json!({}), |status| json!({ "status": status, "error-desc": "No space left on device" })),
                "qom-list" => return json!([{ "name": "host-1-6-8564-4000-12" }]),
                "qom-get" => return json!("2"),
                "query-status" => return json!({ "status": self.status, "running": self.status == "running" }),
                _ => {}
            }
            json!({})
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

    #[test]
    fn the_settings_of_a_snapshot_are_its_own_or_an_error() {
        let dir = std::env::temp_dir().join(format!("qvirt-snapshots-settings-{}", std::process::id()));
        let now = machine::tests::machine(None);
        let then = Machine { folders: vec![Folder { path: "/data".into(), tag: "data".into(), read_only: false }], ..now.clone() };
        let list = vec![entry("a", None), Snapshot { unfinished: true, ..entry("b", None) }, entry("c", None), entry("d", None)];
        for snapshot in &list {
            std::fs::create_dir_all(snapshot.dir(&dir)).unwrap();
        }
        let write = |id: usize, text: &str| std::fs::write(list[id].dir(&dir).join(machine::CONFIG), text).unwrap();
        write(0, &then.to_toml().unwrap());
        write(1, &then.to_toml().unwrap());
        write(2, "not a machine");
        std::fs::write(dir.join(machine::CONFIG), now.to_toml().unwrap()).unwrap();
        Index { list: list.clone(), ..Index::default() }.save(&dir).unwrap();

        assert_eq!(settings_of(&dir, &now.uuid, "a").unwrap(), then);
        // One not finished, one there is not, and a way to another file.
        for id in ["b", "x", "", "../..", "../snapshots/a"] {
            assert_eq!(settings_of(&dir, &now.uuid, id).unwrap_err(), "the machine has no such snapshot", "{id}");
        }
        for id in ["c", "d"] {
            assert!(settings_of(&dir, &now.uuid, id).unwrap_err().contains(&format!("{id}/machine.toml")), "{id}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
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
        let stick = Remembered { vendor: "8564".into(), product: "4000".into(), name: "Stick".into(), port: "1-6".into() };
        let now = Machine { name: "renamed".into(), group: "Lab".into(), memory_mib: 4096, usb: vec![stick], ..home.machine.clone() };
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
            // The next state saved, and what is beside it, are not the snapshot's.
            for name in [machine::SAVED_USB, machine::SCREENSHOT] {
                std::fs::write(home.dir().join(name), "3").unwrap();
            }
        }

        home.delete(&first).await.unwrap();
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
    async fn a_guest_that_runs_stands_for_its_snapshot_and_goes_on() {
        let Some(home) = Home::new("runs") else { return };
        let first = home.create("off").await.unwrap();
        home.write(2);
        let Some(guest) = Guest::new(&home).await else { return };
        let second = guest.create(&home, "running").await.unwrap();
        assert_eq!(guest.commands(), "stop screendump transaction migrate cont");
        assert_eq!(guest.status(), "running");
        // One that stood stands again, though a QEMU that wrote a state has to run in between.
        guest.qmp.execute("stop", None).await.unwrap();
        guest.commands();
        guest.create(&home, "paused").await.unwrap();
        assert_eq!(guest.commands(), "cont stop stop screendump transaction migrate cont stop");
        assert_eq!(guest.status(), "paused");
        assert_eq!(home.line(), line(&[("off", ""), ("running", "off"), ("paused", "running")], "paused"));
        assert!(guest.tags(&home).await.iter().all(|tags| tags.len() == 3));

        // Deleted under the guest, it is in no image. After a daemon that died while it wrote the
        // memory, QEMU takes its images back first.
        guest.said.lock().unwrap().status = "postmigrate".into();
        let qemu = Some(Qemu { qmp: &guest.qmp, machine: &home.machine });
        check(&home.dirs, &home.machine.uuid, &second, qemu).await.unwrap();
        delete(Images { dir: &home.dir(), written: &[], qemu }, &first).await.unwrap();
        assert!(guest.commands().starts_with("cont stop blockdev-snapshot-delete-internal-sync"));
        assert_eq!(guest.status(), "paused");
        assert!(guest.tags(&home).await.iter().all(|tags| tags.len() == 2 && !tags.contains(&first)));

        // An image it only reads is not QEMU's to change, nor anyone's meanwhile.
        let reads = Machine { disks: vec![home.machine.disks[0].clone(), Disk { read_only: true, ..home.machine.disks[1].clone() }], ..home.machine.clone() };
        let qemu = Some(Qemu { qmp: &guest.qmp, machine: &reads });
        let error = delete(Images { dir: &home.dir(), written: &[], qemu }, &second).await.unwrap_err();
        assert!(error.contains("given.qcow2 is a read-only disk"), "{error}");
        drop(guest);

        home.write(3);
        home.restore(&second).await.unwrap();
        assert!(home.holds(2));
        assert_eq!(home.saved().as_deref(), Some("memory of a guest"));
    }

    #[tokio::test]
    async fn a_guest_goes_on_when_its_snapshot_fails_and_nothing_is_left_of_it() {
        let Some(home) = Home::new("fails") else { return };
        let Some(guest) = Guest::new(&home).await else { return };
        let clean = || home.index() == Index::default() && std::fs::read_dir(home.dir().join("snapshots")).unwrap().count() == 0;
        // The memory did not go into the file: QEMU holds its images still.
        guest.said.lock().unwrap().ends = "failed";
        assert_eq!(guest.create(&home, "one").await.unwrap_err(), "No space left on device");
        assert!(guest.commands().starts_with("stop screendump transaction migrate cont blockdev-snapshot-delete"));
        assert!(clean() && guest.tags(&home).await.iter().all(Vec::is_empty));
        // It did, and then the TPM was not to be copied: QEMU has to take them back first.
        guest.said.lock().unwrap().ends = "completed";
        std::fs::create_dir(home.dir().join("tpm/odd")).unwrap();
        for (stands, commands) in [(false, "stop screendump transaction migrate cont blockdev"), (true, "cont stop stop screendump transaction migrate cont stop blockdev")] {
            guest.qmp.execute(if stands { "stop" } else { "cont" }, None).await.unwrap();
            guest.commands();
            assert!(guest.create(&home, "one").await.unwrap_err().contains("tpm/odd"));
            assert!(guest.commands().starts_with(commands));
            assert_eq!(guest.status(), if stands { "paused" } else { "running" });
            assert!(clean() && guest.tags(&home).await.iter().all(Vec::is_empty));
        }
        // A QEMU that did not end after the state was saved, and one still writing.
        home.save_state("saved");
        assert!(guest.create(&home, "one").await.unwrap_err().contains("its QEMU did not end"));
        std::fs::remove_file(home.dir().join(machine::SAVED_STATE)).unwrap();
        guest.said.lock().unwrap().migration = Some("active");
        assert!(guest.create(&home, "one").await.unwrap_err().contains("still writes"));
        assert_eq!(guest.commands(), "");
    }

    #[tokio::test]
    async fn a_guest_that_sleeps_is_refused_and_sleeps_on() {
        let Some(home) = Home::new("sleeps") else { return };
        let Some(guest) = Guest::new(&home).await else { return };
        guest.said.lock().unwrap().asleep = true;
        for (left, status, commands) in [("cont", "suspended", ""), ("stop", "paused", "cont stop")] {
            guest.qmp.execute(left, None).await.unwrap();
            guest.commands();
            let error = guest.create(&home, "one").await.unwrap_err();
            assert!(error.contains("the guest is asleep"), "{error}");
            assert_eq!((guest.commands().as_str(), guest.status().as_str()), (commands, status));
        }
        assert_eq!(home.index(), Index::default());
        assert!(guest.tags(&home).await.iter().all(Vec::is_empty));
    }

    #[tokio::test]
    async fn a_guest_does_not_go_back_to_folders_that_are_not_there() {
        let Some(home) = Home::new("folders") else { return };
        let docs = home.root.join("docs");
        std::fs::create_dir(&docs).unwrap();
        let folder = Folder { path: docs.clone(), tag: "docs".into(), read_only: false };
        home.dirs.save(&Machine { folders: vec![folder], ..home.machine.clone() }).unwrap();
        let off = home.create("off").await.unwrap();
        home.save_state("memory");
        let saved = home.create("saved").await.unwrap();
        let check = async |id: &str| check(&home.dirs, &home.machine.uuid, id, None).await;
        check(&saved).await.unwrap();
        std::fs::remove_dir(&docs).unwrap();
        let error = check(&saved).await.unwrap_err();
        assert!(error.contains("the snapshot saved cannot be gone back to: the shared folder") && error.contains("docs"), "{error}");
        // Without memory the machine stays off, and the folder may come back until it starts.
        check(&off).await.unwrap();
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
            home.delete(&id).await.unwrap_err(),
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
        for error in [delete(Images { dir: &home.dir(), written: &open, qemu: None }, &id).await.unwrap_err(), leave(&home.dir(), &open).await.unwrap_err()] {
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
        home.delete(&id).await.unwrap();
        assert_eq!(home.index(), Index::default());
    }

    #[tokio::test]
    async fn only_a_machine_of_qcow2_disks_has_snapshots() {
        let Some(home) = Home::new("format") else { return };
        let raw = Disk { file: "raw.img".into(), format: Format::Raw, ..Disk::first() };
        let machine = |read_only| Machine { disks: vec![Disk::first(), Disk { read_only, ..raw.clone() }], ..home.machine.clone() };
        let dir = home.dir();
        let images = Images { dir: &dir, written: &[], qemu: None };
        let error = create(images, &machine(false), "one").await.unwrap_err();
        assert!(error.contains("disk 2") && error.contains("raw.img") && error.contains("raw image"), "{error}");
        assert!(create(images, &home.machine, " ").await.is_err());
        assert_eq!(home.index(), Index::default());
        // One the guest does not write is no part of it, whatever it is.
        create(images, &machine(true), "one").await.unwrap();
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
        assert!(home.delete(&first).await.unwrap_err().contains("half-way back"));
        assert_eq!(home.index().info(&home.dir()).going, first);
        // To another one as well as to the same.
        home.restore(&second).await.unwrap();
        assert!(home.holds(2));
        assert_eq!(home.index().settled(), Ok(()));
        assert_eq!(home.line().1, "two");
    }
}
