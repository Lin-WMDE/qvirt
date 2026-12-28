// SPDX-License-Identifier: GPL-3.0-only

//! `fun.wmde.QVirt.Manager1`: the machines of the user, what runs, and the way to a running
//! machine's screen. A machine is alive (running or paused) while the daemon holds a QMP
//! connection to it; the end of that connection is the machine stopping, or being saved when
//! its saved state is on disk. Paused or running is what QEMU's `STOP` and `RESUME` say. The
//! guest agent in a guest, if there is one, answers over a channel of its own; the virtio-win
//! image is downloaded once for every machine with the drivers drive.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qvirt_lib::folder::{self, Folder, FolderInfo, FolderState};
use qvirt_lib::hardware::{Arch, Board, Clock, Conflict, DiskBus, Firmware as Boot, Hardware, Nic, Usb, Video};
use qvirt_lib::network::{self, Forward, Mode, Network, NetworkInfo};
use qvirt_lib::boot;
use qvirt_lib::input::HeldInput;
use qvirt_lib::snapshot::{SnapshotSettings, Snapshots};
use qvirt_lib::stats::{DeviceActivity, MachineStats, device};
use qvirt_lib::storage::{self, Cd, CdInfo, Disk, DiskInfo, Format, GIB, Storage};
use qvirt_lib::swap::{self, Written};
use qvirt_lib::usb::{HostDevice, MachineDevice};
use qvirt_lib::windows::{GuestFolders, GuestFoldersState};
use qvirt_lib::{icons, template};
use qvirt_lib::{
    CreateOptions, DriversState, DriversStatus, GuestExecStatus, GuestInfo, ImportOptions, MachineChanges, MachineDetails,
    MachineInfo, OBJECT_PATH, State, vbox,
};
use serde_json::json;
use tokio::process::Command;
use tokio::sync::{Mutex, OwnedMutexGuard};
use zbus::fdo;
use zbus::message::Header;
use zbus::names::UniqueName;
use zbus::object_server::SignalEmitter;

use crate::input::{self, Down, Input, Point, Turn};
use crate::machine::{self, Dirs, Firmware, Machine};
use crate::qga::{self, Agent};
use crate::qmp::{self, Migration, Qmp};
use crate::windows::{self, Guest, Ran};
use crate::traffic::{self, Traffic};
use crate::usb::Refusal;
use crate::{appliance, drivers, firmware, folders, guard, hub, proc, qemu, raspi, snapshots, unit, winfsp};

mod usb;

/// How long a starting QEMU gets to open its monitor.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a QEMU that runs without the daemon holding it gets to answer on its monitor.
const TAKE_OVER_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the unit of a QEMU that has quit gets to go away.
const UNIT_END_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a QEMU told to quit gets: it writes to its disks what they have not taken yet.
const QUIT_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a program QEMU needs, swtpm or virtiofsd, gets to show that it runs: one that ended
/// is not waited for any longer.
const HELPER_START: Duration = Duration::from_secs(2);
/// How long a machine that lost a shared folder's virtiofsd gets to end itself: a QEMU that quits
/// takes its virtiofsd with it, and that is no loss.
const FOLDER_LOST_DELAY: Duration = Duration::from_secs(3);
/// How often a migration to or from the saved state is asked how it stands.
const MIGRATION_POLL: Duration = Duration::from_millis(200);
/// The most a guest file read or written by one call takes, and the piece of it one request to
/// the agent carries.
const MAX_GUEST_FILE: usize = 16 << 20;
const GUEST_FILE_PIECE: usize = 512 << 10;
/// The most input one `GuestExec` gives a program; more goes in a file.
const MAX_GUEST_INPUT: usize = 1 << 20;

/// How often a program of `ConnectFolders` is asked whether it has ended: soon at first, as most
/// end at once, then rarer.
const PROGRAM_POLL: (Duration, Duration) = (Duration::from_millis(50), Duration::from_secs(1));
/// How long the agent may be silent under such a program: a guest busy with an installation answers
/// late, and one that restarted or hangs does not.
const AGENT_SILENCE: Duration = Duration::from_secs(60);
/// How long the agent gets for one answer about such a program: starting one takes a guest that
/// installs something more than [`qga::DATA_TIMEOUT`]. A second question could start it twice.
const PROGRAM_ANSWER: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Manager {
    shared: Arc<Shared>,
}

/// A machine with a QEMU.
struct Live {
    qmp: Arc<Qmp>,
    paused: bool,
    /// Held for the length of a request to the guest agent: its channel takes one client.
    agent: Arc<Mutex<()>>,
    input: Arc<Input>,
    /// The shared folders whose virtiofsd ended under the machine, by their index.
    lost_folders: BTreeSet<usize>,
    traffic: Arc<Traffic>,
}

/// The virtio-win download, as `DriversStatus` reports it.
#[derive(Default)]
struct DriversProgress {
    downloading: bool,
    done: u64,
    total: u64,
    /// Why the last download failed; empty after a good one.
    error: String,
}

struct Shared {
    conn: zbus::Connection,
    dirs: Dirs,
    running: Mutex<HashMap<String, Live>>,
    /// Held while a machine's name is checked or its file written: two at once could both find
    /// the name free, or the later write undo the earlier one. Not held while a new machine's
    /// disks are made, which takes minutes: its name is in `making` meanwhile.
    creating: Mutex<()>,
    /// The names of machines whose disks are being made; no other machine takes one.
    making: std::sync::Mutex<HashSet<String>>,
    /// One lock a machine, held while it starts, is saved, resumed, changed, discards its state
    /// or is deleted: two of these at once would undo each other, and a second start would take
    /// the first one's sockets and unit.
    busy: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Numbers the descriptors handed to QEMU, so two displays opened at once do not mix.
    next_fd: AtomicU64,
    /// Numbers the files QEMU dumps a screen to, so two dumps at once do not mix.
    next_dump: AtomicU64,
    drivers: Mutex<DriversProgress>,
    /// Held while the installer of `WinFsp` is downloaded or read: two at once would write one file.
    winfsp: Mutex<()>,
    /// The machines whose folders `ConnectFolders` connects now.
    connecting: std::sync::Mutex<HashSet<String>>,
    /// The internal networks whose switch runs.
    hubs: Mutex<HashSet<String>>,
    /// The clients that hold keys for as long as they are on the bus, each followed there.
    clients: Mutex<HashSet<String>>,
    usb: usb::Devices,
}

impl Manager {
    pub fn new(conn: zbus::Connection, dirs: Dirs) -> Self {
        Self {
            shared: Arc::new(Shared {
                conn,
                dirs,
                running: Mutex::new(HashMap::new()),
                creating: Mutex::new(()),
                making: std::sync::Mutex::default(),
                busy: std::sync::Mutex::default(),
                next_fd: AtomicU64::new(1),
                next_dump: AtomicU64::new(1),
                drivers: Mutex::new(DriversProgress::default()),
                winfsp: Mutex::new(()),
                connecting: std::sync::Mutex::default(),
                hubs: Mutex::new(HashSet::new()),
                clients: Mutex::default(),
                usb: usb::Devices::default(),
            }),
        }
    }

    /// Follows the USB devices of the host from now on.
    pub fn watch_usb(&self) {
        tokio::spawn(self.shared.clone().watch_usb());
        tokio::spawn(self.shared.clone().watch_mounts());
    }

    /// Lets go of what is held down in the machines: they run on without a daemon who knows of it.
    pub async fn let_go(&self) {
        let inputs = self.shared.running.lock().await.values().map(|live| live.input.clone()).collect();
        input::let_go_at_end(inputs).await;
    }

    /// Takes over machines started before this daemon: every one whose monitor answers.
    pub async fn reattach(&self) {
        for machine in self.shared.dirs.load_all() {
            let path = self.shared.dirs.qmp(&machine.uuid);
            if !path.exists() {
                continue;
            }
            if let Ok(Ok(qmp)) = tokio::time::timeout(TAKE_OVER_TIMEOUT, Qmp::connect(&path)).await {
                let _ = self.shared.take_over(&machine, qmp).await;
            } else {
                // A QEMU that did not answer in time is taken over by the next Start.
                tracing::debug!("stale monitor of {}", machine.name);
            }
        }
    }
}

/// A name held in `Shared::making` for a machine being made, let go when the machine is written
/// or given up.
struct NameHeld<'a> {
    shared: &'a Shared,
    name: String,
}

impl Drop for NameHeld<'_> {
    fn drop(&mut self) {
        self.shared.making.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.name);
    }
}

/// A machine held in `Shared::connecting`, let go when its folders are connected or are not to be.
struct ConnectingHeld<'a> {
    shared: &'a Shared,
    uuid: &'a str,
}

impl Drop for ConnectingHeld<'_> {
    fn drop(&mut self) {
        self.shared.connecting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(self.uuid);
    }
}

/// The guest of a running machine, for [`windows`]. Every request to the agent is one of its own,
/// so others get their turn between them while a program runs.
struct AgentGuest<'a> {
    shared: &'a Shared,
    uuid: &'a str,
}

impl AgentGuest<'_> {
    /// Connects to the agent, waiting out [`AGENT_SILENCE`] of a busy guest.
    async fn agent(&self) -> Result<(OwnedMutexGuard<()>, Agent), String> {
        let deadline = tokio::time::Instant::now() + AGENT_SILENCE;
        loop {
            let (guard, agent) = self.shared.agent(self.uuid).await.map_err(said)?;
            match agent {
                Ok(agent) => return Ok((guard, agent)),
                Err(error) if tokio::time::Instant::now() >= deadline => return Err(error),
                Err(_) => drop(guard),
            }
            tokio::time::sleep(PROGRAM_POLL.1).await;
        }
    }
}

impl Guest for AgentGuest<'_> {
    async fn run(&self, program: &str, args: &[&str], patience: Duration) -> Result<Ran, String> {
        let deadline = tokio::time::Instant::now() + patience;
        let pid = {
            let (_guard, mut agent) = self.agent().await?;
            exec(&mut agent, json!({ "path": program, "arg": args, "capture-output": true }), PROGRAM_ANSWER).await?
        };
        let mut wait = PROGRAM_POLL.0;
        loop {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(PROGRAM_POLL.1);
            let status = {
                let (_guard, mut agent) = self.agent().await?;
                agent.program(pid, PROGRAM_ANSWER).await?
            };
            if status.exited {
                return Ok(Ran { code: status.exit_code, output: String::from_utf8_lossy(&status.stdout).into_owned() });
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("{program} did not end in the guest in {} s", patience.as_secs()));
            }
        }
    }

    async fn put(&self, path: &str, data: &[u8]) -> Result<(), String> {
        let (_guard, mut agent) = self.agent().await?;
        put_guest_file(&mut agent, path, "wb", data).await.map_err(said)
    }
}

impl Shared {
    /// The names machines have, but the machine `except`'s, and the names of machines being
    /// made. Asked under `creating`.
    fn taken_names(&self, except: Option<&str>) -> HashSet<String> {
        let mut names = self.making.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        names.extend(self.dirs.load_all().into_iter().filter(|machine| Some(machine.uuid.as_str()) != except).map(|machine| machine.name));
        names
    }

    /// Holds `name` for a machine whose disks are made outside `creating`. Asked under it.
    fn hold_name(&self, name: &str) -> NameHeld<'_> {
        self.making.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(name.to_owned());
        NameHeld { shared: self, name: name.to_owned() }
    }

    /// Holds the machine for one request that starts, saves, resumes, changes or deletes it; a
    /// second one meanwhile is refused rather than kept waiting.
    fn hold(&self, uuid: &str) -> fdo::Result<OwnedMutexGuard<()>> {
        let lock = self.busy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(uuid.to_owned()).or_default().clone();
        lock.try_lock_owned().map_err(|_| failed("the machine is busy with another request"))
    }

    /// Refuses when the machine's QEMU runs although the daemon does not hold it - its monitor
    /// did not answer when the daemon started: what is done to a stopped machine must not happen
    /// under a running one.
    async fn not_running_unheld(&self, uuid: &str) -> fdo::Result<()> {
        if !unit::ended_within(&self.conn, &unit::name(uuid), UNIT_END_TIMEOUT).await {
            return Err(failed("the machine's QEMU runs, though the daemon has lost hold of it: start the machine to take it over"));
        }
        Ok(())
    }

    /// Ends a machine's QEMU, as pulling the plug does.
    async fn quit(&self, uuid: &str, qmp: &Qmp) -> fdo::Result<()> {
        let unit = unit::name(uuid);
        match qmp.quit().await {
            Some(Ok(_)) => {}
            // It closed the monitor first and goes: it may still be writing to its disks.
            Some(Err(error)) => {
                if !unit::ended_within(&self.conn, &unit, UNIT_END_TIMEOUT).await {
                    tracing::warn!("QEMU of {uuid} did not quit ({error}): its unit is stopped");
                    unit::stop(&self.conn, &unit).await.map_err(|error| failed(format!("cannot stop {unit}: {error}")))?;
                }
            }
            // Its main loop is stuck. A SIGTERM would wait in that loop as `quit` does.
            None => {
                tracing::warn!("QEMU of {uuid} does not answer: it is killed");
                unit::kill(&self.conn, &unit).await.map_err(|error| failed(format!("cannot kill {unit}: {error}")))?;
            }
        }
        Ok(())
    }

    /// Ends a machine's QEMU and waits until the daemon counts the machine as stopped.
    async fn end(&self, uuid: &str, qmp: &Arc<Qmp>) -> fdo::Result<()> {
        self.quit(uuid, qmp).await?;
        let gone = async {
            while self.running.lock().await.get(uuid).is_some_and(|live| Arc::ptr_eq(&live.qmp, qmp)) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(QUIT_TIMEOUT, gone).await.map_err(|_| failed("the machine is being turned off, but its QEMU does not end"))
    }

    /// Refuses a machine whose state cannot be written: QEMU asks each virtiofsd for its part of
    /// it, and one that is gone has none.
    async fn has_folders(&self, machine: &Machine) -> fdo::Result<()> {
        let lost = self.running.lock().await.get(&machine.uuid).and_then(|live| live.lost_folders.first().copied());
        match lost.and_then(|index| machine.folders.get(index)) {
            Some(folder) => Err(failed(format!(
                "the shared folder {} is lost, and the machine cannot be saved without it: turn the machine off and start it again",
                folder.path.display()
            ))),
            None => Ok(()),
        }
    }

    /// The monitor of a machine whose snapshots are to change; none of one without a QEMU, once
    /// nothing else holds its disks and its TPM.
    async fn monitor_of(&self, machine: &Machine) -> fdo::Result<Option<Arc<Qmp>>> {
        let qmp = self.running.lock().await.get(&machine.uuid).map(|live| live.qmp.clone());
        if qmp.is_none() {
            self.without_qemu(machine).await?;
        }
        Ok(qmp)
    }

    /// Refuses to do with the disks and the TPM of a machine what its QEMU must not be there for,
    /// and waits until its swtpm has let go of them too: it leaves a moment after QEMU, and one
    /// whose QEMU never connected waits for ever.
    async fn without_qemu(&self, machine: &Machine) -> fdo::Result<()> {
        self.not_running_unheld(&machine.uuid).await?;
        let tpm = unit::tpm_name(&machine.uuid);
        if machine.hardware.tpm && !unit::ended_within(&self.conn, &tpm, UNIT_END_TIMEOUT).await {
            unit::stop(&self.conn, &tpm).await.map_err(|error| failed(format!("cannot stop {tpm}: {error}")))?;
            if !unit::ended_within(&self.conn, &tpm, UNIT_END_TIMEOUT).await {
                return Err(failed(format!("{tpm} does not stop")));
            }
        }
        Ok(())
    }

    /// Takes a QEMU that runs without the daemon holding it as the machine's own. One whose guest
    /// the daemon before had not let run yet is stopped instead, and the answer is false: it is
    /// not paused by the user, and its drives may still wait for their images. A saved state it
    /// was started from is still there.
    async fn take_over(self: &Arc<Self>, machine: &Machine, qmp: Arc<Qmp>) -> bool {
        if self.dirs.starting(&machine.uuid).exists() {
            if qmp.execute("query-status", None).await.map_or(true, |status| qmp::paused(&status)) {
                tracing::warn!("machine {} was left in the middle of its start, stopped", machine.name);
                self.stop_units(machine).await;
                return false;
            }
            self.started(&machine.uuid);
        }
        tracing::info!("machine {} runs, taken over", machine.name);
        // Its frames went to the switches of the daemon before; this one takes them now.
        for card in machine.networks.iter().filter(|card| card.mode == Mode::Internal) {
            if let Err(error) = self.start_hub(&card.internal).await {
                tracing::error!("{error}");
            }
        }
        traffic::clear(&qmp, machine).await;
        self.attach(machine.uuid.clone(), qmp).await;
        true
    }

    /// Notes that a machine's start is over, see [`Dirs::starting`].
    fn started(&self, uuid: &str) {
        let mark = self.dirs.starting(uuid);
        if let Err(error) = std::fs::remove_file(&mark)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("cannot remove {}: {error}", mark.display());
        }
    }

    /// Starts the switch of the internal network `name` unless it runs.
    async fn start_hub(&self, name: &str) -> Result<(), String> {
        let mut hubs = self.hubs.lock().await;
        if hubs.contains(name) {
            return Ok(());
        }
        let path = self.dirs.hub(name);
        hub::start(&path).map_err(|error| format!("the switch of network {name} did not start: {error}"))?;
        tracing::info!("switch of network {name} at {}", path.display());
        hubs.insert(name.to_owned());
        Ok(())
    }

    async fn attach(self: &Arc<Self>, uuid: String, qmp: Arc<Qmp>) {
        let paused = match qmp.execute("query-status", None).await {
            Ok(status) => qmp::paused(&status),
            Err(error) => {
                tracing::warn!("no status of {uuid}: {error}");
                false
            }
        };
        // A guest that runs has gone on from any saved state: loading it again would set the
        // guest back against a disk that has moved on. A paused one may have just been saved.
        let saved = self.dirs.saved_state(&uuid);
        if !paused && saved.is_file() {
            match std::fs::remove_file(&saved) {
                Ok(()) => tracing::warn!("{} removed: the machine runs on from it", saved.display()),
                Err(error) => tracing::error!("cannot remove {}: {error}", saved.display()),
            }
        }
        self.adopt_usb(&uuid, &qmp).await;
        let events = qmp.events();
        self.running.lock().await.insert(uuid.clone(), Live { qmp: qmp.clone(), paused, agent: Arc::default(), input: Arc::new(Input::new(qmp.clone())), lost_folders: BTreeSet::new(), traffic: Arc::default() });
        if let Some(events) = events {
            tokio::spawn(self.clone().follow(uuid.clone(), qmp.clone(), events));
        }
        // A machine's folders do not change while it runs.
        let folders = self.dirs.load(&uuid).map_or(0, |machine| machine.folders.len());
        for index in 0..folders {
            tokio::spawn(self.clone().watch_folder(uuid.clone(), qmp.clone(), index));
        }
        let shared = self.clone();
        let watched = uuid.clone();
        tokio::spawn(async move {
            qmp.closed().await;
            // Before the machine counts as stopped: the next start makes these files anew.
            shared.remove_folder_sockets(&watched, folders);
            let mut running = shared.running.lock().await;
            if running.get(&watched).is_some_and(|held| Arc::ptr_eq(&held.qmp, &qmp)) {
                running.remove(&watched);
                shared.end_usb(&watched);
            }
            drop(running);
            shared.emit_state(&watched, shared.at_rest(&watched)).await;
        });
        tokio::spawn(self.clone().settle_usb(uuid.clone()));
        self.emit_state(&uuid, if paused { State::Paused } else { State::Running }).await;
    }

    /// Keeps a machine's paused flag in step with QEMU's `STOP` and `RESUME`; ends with the
    /// connection.
    async fn follow(
        self: Arc<Self>,
        uuid: String,
        qmp: Arc<Qmp>,
        mut events: tokio::sync::mpsc::UnboundedReceiver<String>,
    ) {
        while let Some(event) = events.recv().await {
            let paused = match event.as_str() {
                "STOP" => true,
                "RESUME" => false,
                _ => continue,
            };
            // Before the machine counts as running and is given new input.
            if !paused && let Some(input) = self.input_of(&uuid).await {
                input.went_on().await;
            }
            let changed = match self.running.lock().await.get_mut(&uuid) {
                Some(live) if Arc::ptr_eq(&live.qmp, &qmp) && live.paused != paused => {
                    live.paused = paused;
                    true
                }
                _ => false,
            };
            if changed {
                self.emit_state(&uuid, if paused { State::Paused } else { State::Running }).await;
            }
        }
    }

    /// The state of a machine without a QEMU.
    fn at_rest(&self, uuid: &str) -> State {
        if self.dirs.saved_state(uuid).is_file() {
            State::Saved
        } else {
            State::Stopped
        }
    }

    /// Notes the loss of shared folder `index` of a machine when its virtiofsd ends before the
    /// machine does; ends with the machine.
    async fn watch_folder(self: Arc<Self>, uuid: String, qmp: Arc<Qmp>, index: usize) {
        let unit = unit::folder_name(&uuid, index);
        let gone = tokio::select! {
            () = qmp.closed() => return,
            gone = unit::gone(&self.conn, &unit) => gone,
        };
        if let Err(error) = gone {
            tracing::warn!("{unit} is not watched: {error}");
            return;
        }
        tokio::select! {
            () = qmp.closed() => return,
            () = tokio::time::sleep(FOLDER_LOST_DELAY) => {}
        }
        match self.running.lock().await.get_mut(&uuid) {
            Some(live) if Arc::ptr_eq(&live.qmp, &qmp) => live.lost_folders.insert(index),
            _ => return,
        };
        tracing::error!("shared folder {} of {uuid} is lost: {unit} ended under the machine", index + 1);
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::folders_changed(&emitter, &uuid).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("FoldersChanged not sent: {error}");
        }
    }

    /// Removes what the virtiofsd of a machine's first `folders` shared folders leave behind:
    /// each its socket and the file with its process id.
    fn remove_folder_sockets(&self, uuid: &str, folders: usize) {
        for index in 0..folders {
            let socket = self.dirs.folder_socket(uuid, index);
            for path in [folders::pidfile(&socket), socket] {
                if let Err(error) = std::fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!("cannot remove {}: {error}", path.display());
                }
            }
        }
    }

    /// Starts a virtiofsd for each of the machine's shared folders and waits for their sockets.
    /// Each leaves with QEMU, when its connection closes. On an error the ones that started are
    /// the caller's to stop.
    async fn start_folders(&self, machine: &Machine) -> fdo::Result<()> {
        if machine.folders.is_empty() {
            return Ok(());
        }
        let virtiofsd = folders::virtiofsd().map_err(failed)?;
        let ids = folders::ids().map_err(failed)?;
        // Those of a machine whose QEMU died without the daemon; there may have been more.
        self.remove_folder_sockets(&machine.uuid, folder::MAX_FOLDERS);
        for (index, folder) in machine.folders.iter().enumerate() {
            let socket = self.dirs.folder_socket(&machine.uuid, index);
            let argv = folders::command(&virtiofsd, folder, &socket, ids);
            let unit = unit::folder_name(&machine.uuid, index);
            self.start_helper("virtiofsd", &unit, &format!("QVirt folder {} of {}", folder.tag, machine.name), &argv, &socket)
                .await
                .map_err(|error| failed(format!("the shared folder {} is not served: {error}", folder.path.display())))?;
        }
        Ok(())
    }

    /// Starts `argv`, a program QEMU connects to, as the unit `unit` and waits until it listens
    /// on `socket`.
    async fn start_helper(&self, program: &str, unit: &str, description: &str, argv: &[String], socket: &Path) -> Result<(), String> {
        if unit::start(&self.conn, unit, description, argv).await.is_err() {
            // One whose QEMU never connected is still there: stop it and try once more.
            let _ = unit::stop(&self.conn, unit).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            unit::start(&self.conn, unit, description, argv)
                .await
                .map_err(|error| format!("systemd did not start {unit}: {error}"))?;
        }
        let started = tokio::time::Instant::now();
        while !socket.exists() {
            // A unit just handed over is not active yet, one that ended is not any more.
            let ended = started.elapsed() >= HELPER_START && !unit::active(&self.conn, unit).await;
            if ended || started.elapsed() >= START_TIMEOUT {
                let _ = unit::stop(&self.conn, unit).await;
                return Err(format!("{program} did not open its socket; see journalctl --user -u {unit}"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Starts the machine's swtpm and waits for its socket. swtpm leaves with QEMU
    /// (`--terminate`: when its control connection closes).
    async fn start_tpm(&self, machine: &Machine) -> fdo::Result<()> {
        let socket = self.dirs.swtpm_socket(&machine.uuid);
        let state = self.dirs.tpm_state(&machine.uuid);
        let (socket_text, state_text) = (socket.to_string_lossy(), state.to_string_lossy());
        // swtpm reads its options as comma lists and has no way to write a comma in a value.
        if socket_text.contains(',') || state_text.contains(',') {
            return Err(failed(format!("swtpm cannot take a path with a comma: {state_text}")));
        }
        // A socket left by a swtpm that died would be taken for the new one.
        let _ = std::fs::remove_file(&socket);
        let argv = vec![
            which("swtpm")?.to_string_lossy().into_owned(),
            "socket".to_owned(),
            "--tpm2".to_owned(),
            "--tpmstate".to_owned(),
            format!("dir={state_text}"),
            "--ctrl".to_owned(),
            format!("type=unixio,path={socket_text}"),
            "--terminate".to_owned(),
        ];
        let unit = unit::tpm_name(&machine.uuid);
        self.start_helper("swtpm", &unit, &format!("QVirt TPM of {}", machine.name), &argv, &socket).await.map_err(failed)
    }

    /// Stops what a failed start left: QEMU's unit and those of what it needs. A unit that is
    /// not there is what is wanted, so errors are of no interest.
    async fn stop_units(&self, machine: &Machine) {
        let _ = unit::stop(&self.conn, &unit::name(&machine.uuid)).await;
        self.stop_helpers(machine).await;
        self.started(&machine.uuid);
    }

    /// Stops the machine's swtpm and its folders' virtiofsd: one QEMU never connected to waits
    /// for it for ever.
    async fn stop_helpers(&self, machine: &Machine) {
        let _ = unit::stop(&self.conn, &unit::tpm_name(&machine.uuid)).await;
        for index in 0..machine.folders.len() {
            let _ = unit::stop(&self.conn, &unit::folder_name(&machine.uuid, index)).await;
        }
        self.remove_folder_sockets(&machine.uuid, machine.folders.len());
    }

    async fn qmp(&self, uuid: &str) -> fdo::Result<Arc<Qmp>> {
        Ok(self.live(uuid).await?.0)
    }

    /// The monitor of a machine with a QEMU, and whether it is paused.
    async fn live(&self, uuid: &str) -> fdo::Result<(Arc<Qmp>, bool)> {
        self.running
            .lock()
            .await
            .get(uuid)
            .map(|live| (live.qmp.clone(), live.paused))
            .ok_or_else(|| failed("the machine is not running"))
    }

    async fn input_of(&self, uuid: &str) -> Option<Arc<Input>> {
        self.running.lock().await.get(uuid).map(|live| live.input.clone())
    }

    /// The turn of one request at the keyboard and the mouse of a machine whose guest runs: a
    /// paused guest is given no input.
    async fn input(&self, uuid: &str) -> fdo::Result<Turn> {
        let turn = match self.input_of(uuid).await {
            Some(input) => input.turn().await,
            None => return Err(failed("the machine is not running")),
        };
        // Asked with the turn: the guest may have been paused while the request waited for it.
        if self.live(uuid).await?.1 {
            return Err(failed("the machine is paused"));
        }
        Ok(turn)
    }

    /// A client works this machine, though not its keyboard or mouse: what is held stays down.
    async fn heard(&self, uuid: &str) {
        if let Some(input) = self.input_of(uuid).await {
            input.heard();
        }
    }

    /// Follows a client of the bus, to let go of what it holds in any machine once it has left.
    /// Called within the turn the keys are pressed in: letting go waits for its end.
    async fn follow_client(self: &Arc<Self>, client: &UniqueName<'_>) -> zbus::Result<()> {
        let mut clients = self.clients.lock().await;
        if clients.contains(client.as_str()) {
            return Ok(());
        }
        let bus = fdo::DBusProxy::new(&self.conn).await?;
        let mut left = bus.receive_name_owner_changed_with_args(&[(0, client.as_str())]).await?;
        // Asked after the signal is awaited, so that one that leaves in between is not missed.
        if !bus.name_has_owner(client.clone().into()).await? {
            return Err(zbus::Error::Failure("the client has left the bus".to_owned()));
        }
        let client = client.to_string();
        clients.insert(client.clone());
        let shared = self.clone();
        tokio::spawn(async move {
            // The owner of a unique name changes once more, as it goes.
            unit::next(&mut left).await;
            shared.clients.lock().await.remove(&client);
            let inputs: Vec<_> = shared.running.lock().await.values().map(|live| live.input.clone()).collect();
            for input in inputs {
                let client = client.clone();
                tokio::spawn(async move { input.client_left(&client).await });
            }
        });
        Ok(())
    }

    /// Lets go of what is held down in a machine whose guest is about to stop or to start afresh.
    /// Nothing goes down in it while the guard is there. A guest that stands already hears no
    /// release: what was down as QEMU stopped it is let go of when it goes on.
    async fn let_go(&self, uuid: &str) -> Option<OwnedMutexGuard<Down>> {
        let input = self.running.lock().await.get(uuid).filter(|live| !live.paused).map(|live| live.input.clone())?;
        Some(input.let_go().await)
    }

    /// Where these pixels of a machine's screen are for its pointer. The size of the screen comes
    /// from a picture of it, the one its user points at.
    async fn points<const N: usize>(&self, uuid: &str, pixels: [(u32, u32); N]) -> fdo::Result<[Point; N]> {
        let qmp = self.qmp(uuid).await?;
        let png = self.screendump(uuid, &qmp).await?;
        let size = png_size(&png).ok_or_else(|| failed("the screen dump is no PNG"))?;
        let mut points = [Point::default(); N];
        for (point, pixel) in points.iter_mut().zip(pixels) {
            *point = Point::on_screen(pixel, size).map_err(failed)?;
        }
        Ok(points)
    }

    /// The machine's screen as it is now, in PNG: QEMU dumps it into a file of the machine's
    /// runtime directory, which goes once it is read, whatever happened.
    async fn screendump(&self, uuid: &str, qmp: &Qmp) -> fdo::Result<Vec<u8>> {
        let number = self.next_dump.fetch_add(1, Ordering::Relaxed);
        let path = self.dirs.runtime(uuid).join(format!("screendump-{number}.png"));
        let dumped = qmp
            .execute("screendump", Some(json!({ "filename": path.to_string_lossy(), "format": "png" })))
            .await
            .map_err(failed)
            .and_then(|_| std::fs::read(&path).map_err(|error| failed(format!("cannot read {}: {error}", path.display()))));
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("cannot remove {}: {error}", path.display());
        }
        dumped
    }

    async fn emit_state(&self, uuid: &str, state: State) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::state_changed(&emitter, uuid, state.as_str()).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("StateChanged not sent: {error}");
        }
    }

    /// Connects to the guest agent of a machine with a QEMU. The guard keeps every other request
    /// to the same agent out until it is dropped. The inner error is an agent that does not
    /// answer, which is no failure of the call.
    async fn agent(&self, uuid: &str) -> fdo::Result<(OwnedMutexGuard<()>, Result<Agent, String>)> {
        let lock = self
            .running
            .lock()
            .await
            .get(uuid)
            .map(|live| live.agent.clone())
            .ok_or_else(|| failed("the machine is not running"))?;
        let guard = lock.lock_owned().await;
        let agent = Agent::connect(&self.dirs.qga(uuid)).await;
        Ok((guard, agent))
    }

    /// Sets the guest's clock to the host's, by its agent, in the background: after a saved
    /// state or a pause the guest's clock is behind. A guest without an agent stays as it is.
    fn set_guest_time(self: &Arc<Self>, uuid: String) {
        // A machine whose file does not read keeps what every machine does by default.
        if !self.dirs.load(&uuid).map_or(true, |machine| machine.agent.sync_time) {
            return;
        }
        let shared = self.clone();
        tokio::spawn(async move {
            let Ok((_guard, Ok(mut agent))) = shared.agent(&uuid).await else {
                return;
            };
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
            let time = i64::try_from(nanos).unwrap_or(i64::MAX);
            match agent.execute("guest-set-time", Some(json!({ "time": time }))).await {
                Ok(_) => tracing::info!("guest clock of {uuid} set"),
                Err(error) => tracing::warn!("guest clock of {uuid} not set: {error}"),
            }
        });
    }

    /// Starts downloading the virtio-win image, unless it is there or on its way. Once whole, it
    /// goes into the drivers drive of every machine that runs with one.
    async fn fetch_drivers(self: &Arc<Self>) {
        {
            let mut progress = self.drivers.lock().await;
            if progress.downloading || self.dirs.drivers_image().is_file() {
                return;
            }
            *progress = DriversProgress { downloading: true, ..DriversProgress::default() };
        }
        self.emit_drivers().await;
        let shared = self.clone();
        tokio::spawn(async move {
            let result = shared.download_drivers().await;
            {
                let mut progress = shared.drivers.lock().await;
                progress.downloading = false;
                progress.error = result.as_ref().err().cloned().unwrap_or_default();
            }
            match result {
                Ok(()) => {
                    tracing::info!("virtio-win image downloaded");
                    shared.insert_drivers().await;
                }
                Err(error) => tracing::error!("virtio-win image not downloaded: {error}"),
            }
            shared.emit_drivers().await;
        });
    }

    async fn download_drivers(&self) -> Result<(), String> {
        let curl = which("curl").map_err(|_| "curl is not installed".to_owned())?;
        let source = drivers::probe(&curl).await;
        let total = source.as_ref().map_or(0, |source| source.size);
        self.drivers.lock().await.total = total;
        let url = source.as_ref().map_or(drivers::URL, |source| source.url.as_str());
        tracing::info!("downloading the virtio-win image, {total} bytes, from {url}");
        let mut download = drivers::Download::start(&curl, &self.dirs.drivers, source.as_ref())?;
        loop {
            if let Some(result) = download.poll(drivers::PROGRESS_INTERVAL).await {
                return result;
            }
            let done = download.done();
            let changed = {
                let mut progress = self.drivers.lock().await;
                let changed = progress.done != done;
                progress.done = done;
                changed
            };
            if changed {
                self.emit_drivers().await;
            }
        }
    }

    /// Puts the virtio-win image into the drivers drive of every running machine that has one.
    async fn insert_drivers(&self) {
        let image = self.dirs.drivers_image();
        let running: Vec<(String, Arc<Qmp>)> = self
            .running
            .lock()
            .await
            .iter()
            .map(|(uuid, live)| (uuid.clone(), live.qmp.clone()))
            .collect();
        for (uuid, qmp) in running {
            if !self.dirs.load(&uuid).is_ok_and(|machine| machine.hardware.drivers) {
                continue;
            }
            if let Err(error) = change_medium(&self.dirs, &qmp, qemu::DRIVERS, Some(&image)).await {
                tracing::warn!("virtio-win image not inserted into {uuid}: {error}");
            }
        }
    }

    /// Whether the guest whose agent answers is Windows. An agent kept from saying is one of
    /// another system: on Windows nothing is kept from it.
    async fn is_windows(&self, uuid: &str) -> fdo::Result<Option<bool>> {
        let (_guard, agent) = self.agent(uuid).await?;
        let Ok(mut agent) = agent else {
            return Ok(None);
        };
        let info = agent.execute("guest-get-osinfo", None).await;
        Ok(Some(info.is_ok_and(|info| info.get("id").and_then(serde_json::Value::as_str) == Some("mswindows"))))
    }

    /// Holds the machine for connecting its folders; `None` while another request does.
    fn hold_connecting<'a>(&'a self, uuid: &'a str) -> Option<ConnectingHeld<'a>> {
        let free = self.connecting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(uuid.to_owned());
        free.then_some(ConnectingHeld { shared: self, uuid })
    }

    fn is_connecting(&self, uuid: &str) -> bool {
        self.connecting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(uuid)
    }

    /// The installer of `WinFsp`, downloaded the first time.
    async fn winfsp(&self) -> Result<Vec<u8>, String> {
        let _held = self.winfsp.lock().await;
        let curl = which("curl").map_err(|_| "curl is not installed".to_owned())?;
        winfsp::installer(&curl, &self.dirs.drivers).await
    }

    async fn emit_guest_folders(&self, uuid: &str) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::guest_folders_changed(&emitter, uuid).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("GuestFoldersChanged not sent: {error}");
        }
    }

    async fn emit_snapshots(&self, uuid: &str) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::snapshots_changed(&emitter, uuid).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("SnapshotsChanged not sent: {error}");
        }
    }

    async fn emit_drivers(&self) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::drivers_changed(&emitter).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("DriversChanged not sent: {error}");
        }
    }

    async fn emit_machines(&self) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::machines_changed(&emitter).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("MachinesChanged not sent: {error}");
        }
    }

    /// Creates the machine's files, its first disk empty or of the system `image`, but
    /// `machine.toml`, which the caller writes; the caller removes the directory on failure.
    async fn build(
        &self,
        machine: &Machine,
        dir: &Path,
        disk_gib: u32,
        image: Option<&Path>,
        uefi: Option<&firmware::Uefi>,
    ) -> fdo::Result<()> {
        match (image, machine.disks.first()) {
            (Some(image), Some(first)) => import_image(image, &first.path(dir), first.format, u64::from(disk_gib)).await?,
            _ => make_disk(&dir.join(storage::FIRST_DISK), u64::from(disk_gib)).await?,
        }
        if machine.hardware.tpm {
            create_tpm_state(dir)?;
        }
        if let Some(uefi) = uefi {
            create_efivars(dir, uefi).await?;
        }
        Ok(())
    }
}

/// The machine's UEFI variables: its own copy of the firmware's template, in qcow2 from the
/// start, as savevm refuses a machine with any writable block device that is not qcow2.
async fn create_efivars(dir: &Path, uefi: &firmware::Uefi) -> fdo::Result<()> {
    let qemu_img = which("qemu-img")?;
    let vars = dir.join(machine::EFIVARS);
    run(&qemu_img, &[
        OsStr::new("convert"),
        OsStr::new("-q"),
        OsStr::new("-f"),
        OsStr::new(&uefi.vars_format),
        OsStr::new("-O"),
        OsStr::new("qcow2"),
        uefi.vars_template.as_os_str(),
        vars.as_os_str(),
    ])
    .await?;
    Ok(())
}

/// The TPM's directory; its keys are the machine's secrets, so nobody else reads it.
fn create_tpm_state(dir: &Path) -> fdo::Result<()> {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(dir.join(machine::TPM_STATE))
        .map_err(|error| failed(format!("cannot create the TPM directory: {error}")))
}

/// The UEFI firmware a machine of `arch` and `machine_type` boots with `boot`; none for BIOS.
fn find_firmware(arch: &str, machine_type: &str, boot: Boot) -> fdo::Result<Option<firmware::Uefi>> {
    if boot == Boot::Bios {
        return Ok(None);
    }
    let secure_boot = boot == Boot::UefiSecureBoot;
    let uefi = firmware::find_uefi(&firmware::search_dirs(), arch, machine_type, secure_boot);
    uefi.map(Some).ok_or_else(|| {
        let kind = if secure_boot { "Secure Boot UEFI" } else { "UEFI" };
        let package = if arch == Arch::Aarch64.as_str() { "edk2-aarch64" } else { "edk2-ovmf" };
        failed(format!("no {kind} firmware for {arch} {machine_type}; install {package}"))
    })
}

/// The versioned machine type of a chipset, from the emulator's `-machine help`.
async fn machine_type_of(arch: &str, chipset: qvirt_lib::hardware::Chipset) -> fdo::Result<String> {
    let emulator = which(&qemu::binary(arch))?;
    let help = run(&emulator, &[OsStr::new("-machine"), OsStr::new("help")]).await?;
    let alias = chipset.alias();
    // A board's type has no versions: QEMU has it or not.
    let found = if matches!(chipset, qvirt_lib::hardware::Chipset::Board(_)) {
        help.lines().any(|line| line.split_whitespace().next() == Some(alias)).then(|| alias.to_owned())
    } else {
        qemu::resolve_alias(&help, alias)
    };
    found.ok_or_else(|| failed(format!("this QEMU has no {alias} machine")))
}

#[zbus::interface(name = "fun.wmde.QVirt.Manager1")]
impl Manager {
    #[allow(clippy::unused_self)] // the macro needs a method, not an associated function
    fn version(&self) -> String {
        qvirt_lib::BUILD.to_owned()
    }

    async fn list_machines(&self) -> Vec<MachineInfo> {
        let running = self.shared.running.lock().await;
        self.shared
            .dirs
            .load_all()
            .into_iter()
            .map(|machine| MachineInfo {
                state: match running.get(&machine.uuid) {
                    Some(live) if live.paused => State::Paused,
                    Some(_) => State::Running,
                    None => self.shared.at_rest(&machine.uuid),
                }
                .as_str()
                .to_owned(),
                icon: icon_of(&machine),
                uuid: machine.uuid,
                name: machine.name,
                group: machine.group,
                os: machine.os,
            })
            .collect()
    }

    async fn machine_details(&self, uuid: String) -> fdo::Result<MachineDetails> {
        let machine = self.load(&uuid)?;
        let (disk_bytes, disk_used_bytes) = match machine.disks.first() {
            Some(disk) => disk_sizes(&disk.path(&self.shared.dirs.machine(&uuid)), disk.format).await,
            None => (0, 0),
        };
        Ok(MachineDetails {
            group: machine.group,
            cpus: machine.cpus,
            memory_mib: machine.memory_mib,
            disk_bytes,
            disk_used_bytes,
            iso: machine
                .cds
                .first()
                .and_then(|cd| cd.iso.as_ref())
                .map(|iso| iso.to_string_lossy().into_owned())
                .unwrap_or_default(),
            machine_type: machine.machine_type,
            firmware: machine
                .firmware
                .map(|firmware| firmware.code.to_string_lossy().into_owned())
                .unwrap_or_default(),
            arch: machine.arch,
            os: machine.os,
            boot: machine.hardware.firmware.as_str().to_owned(),
            disk_bus: machine.hardware.disk_bus.as_str().to_owned(),
            nic: machine.hardware.nic.as_str().to_owned(),
            video: machine.hardware.video.as_str().to_owned(),
            usb: machine.hardware.usb.as_str().to_owned(),
            tpm: machine.hardware.tpm,
            drivers: machine.hardware.drivers,
            clock: machine.hardware.clock.as_str().to_owned(),
            hyperv: machine.hardware.hyperv,
            sync_time: machine.agent.sync_time,
            agent_shutdown: machine.agent.shutdown,
            fit_screen: machine.screen.fit,
        })
    }

    async fn machine_stats(&self, uuid: String) -> fdo::Result<MachineStats> {
        let qmp = self.shared.qmp(&uuid).await?;
        let time_usec = proc::monotonic_usec();
        let pidfile = self.shared.dirs.pidfile(&uuid);
        let pid = std::fs::read_to_string(&pidfile)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .ok_or_else(|| failed(format!("no process id in {}", pidfile.display())))?;
        let read = |name: &str| {
            std::fs::read_to_string(format!("/proc/{pid}/{name}"))
                .map_err(|error| failed(format!("cannot read /proc/{pid}/{name}: {error}")))
        };
        let cpu_ticks = proc::cpu_ticks(&read("stat")?)
            .ok_or_else(|| failed(format!("/proc/{pid}/stat has no processor times")))?;
        let memory_bytes = proc::resident_bytes(&read("status")?).unwrap_or(0);
        let blockstats = qmp.execute("query-blockstats", None).await.map_err(failed)?;
        let (disk_read_bytes, disk_written_bytes) = proc::disk_totals(&blockstats);
        Ok(MachineStats {
            time_usec,
            cpu_usec: proc::ticks_to_usec(cpu_ticks),
            memory_bytes,
            disk_read_bytes,
            disk_written_bytes,
        })
    }

    fn machine_networks(&self, uuid: &str) -> fdo::Result<Vec<NetworkInfo>> {
        Ok(network_infos(&self.shared.dirs, &self.load(uuid)?))
    }

    async fn machine_storage(&self, uuid: String) -> fdo::Result<Storage> {
        let machine = self.load(&uuid)?;
        let dir = self.shared.dirs.machine(&uuid);
        let mut disks = Vec::new();
        for (index, disk) in machine.disks.iter().enumerate() {
            let sizes = disk_sizes(&disk.path(&dir), disk.format).await;
            disks.push(DiskInfo::of(disk, index, &machine.hardware, &dir, sizes));
        }
        Ok(Storage { disks, cds: machine.cds.iter().map(CdInfo::of).collect() })
    }

    async fn machine_folders(&self, uuid: String) -> fdo::Result<Vec<FolderInfo>> {
        let machine = self.load(&uuid)?;
        let lost = self.shared.running.lock().await.get(&uuid).map(|live| live.lost_folders.clone());
        let mut infos = Vec::new();
        for (index, folder) in machine.folders.iter().enumerate() {
            let state = match &lost {
                Some(lost) if lost.contains(&index) => FolderState::Lost,
                Some(_) => FolderState::Shared,
                None => folder_at_rest(folder).await,
            };
            infos.push(FolderInfo::of(folder, state));
        }
        Ok(infos)
    }

    async fn guest_folders(&self, uuid: String) -> fdo::Result<GuestFolders> {
        let machine = self.load(&uuid)?;
        let bare = |state| Ok(GuestFolders::of(state, Vec::new()));
        if self.shared.running.lock().await.get(&uuid).is_none_or(|live| live.paused) {
            return bare(GuestFoldersState::Off);
        }
        if self.shared.is_connecting(&uuid) {
            return bare(GuestFoldersState::Connecting);
        }
        match self.shared.is_windows(&uuid).await? {
            None => return bare(GuestFoldersState::Silent),
            Some(false) => return bare(GuestFoldersState::Other),
            Some(true) => {}
        }
        let guest = AgentGuest { shared: &self.shared, uuid: &uuid };
        let (state, drives) = windows::look(&guest, &machine.folders).await.map_err(failed)?;
        Ok(GuestFolders::of(state, drives))
    }

    async fn connect_folders(&self, uuid: String) -> fdo::Result<GuestFolders> {
        let machine = self.load(&uuid)?;
        if self.shared.live(&uuid).await?.1 {
            return Err(failed("the machine is paused"));
        }
        let already = || failed("the folders are being connected already");
        if self.shared.is_connecting(&uuid) {
            return Err(already());
        }
        match self.shared.is_windows(&uuid).await? {
            None => return Err(failed("the guest agent does not answer: Windows is still starting, or has no guest tools; install them from the drivers drive")),
            Some(false) => return Err(failed("the guest is not Windows: it mounts the folders itself")),
            Some(true) => {}
        }
        // Not before the refusals: they have no signal, and `connecting` is to end with one.
        let held = self.shared.hold_connecting(&uuid).ok_or_else(already)?;
        self.shared.emit_guest_folders(&uuid).await;
        let guest = AgentGuest { shared: &self.shared, uuid: &uuid };
        let result = windows::connect(&guest, &machine.folders, self.shared.winfsp()).await;
        drop(held);
        self.shared.emit_guest_folders(&uuid).await;
        match result {
            Ok((state, drives)) => {
                tracing::info!("shared folders of {uuid} connected in Windows: {}", state.as_str());
                Ok(GuestFolders::of(state, drives))
            }
            Err(error) => {
                tracing::error!("shared folders of {uuid} not connected in Windows: {error}");
                Err(failed(error))
            }
        }
    }

    async fn device_activity(&self, uuid: String) -> fdo::Result<Vec<DeviceActivity>> {
        let (qmp, traffic) = self
            .shared
            .running
            .lock()
            .await
            .get(&uuid)
            .map(|live| (live.qmp.clone(), live.traffic.clone()))
            .ok_or_else(|| failed("the machine is not running"))?;
        let blockstats = qmp.execute("query-blockstats", None).await.map_err(failed)?;
        let mut devices = proc::drive_activity(&blockstats);
        if let Some(mark) = traffic.look(&qmp, || self.load(&uuid)).await? {
            devices.push(DeviceActivity { device: device::NETWORK.to_owned(), reads: mark, writes: 0 });
        }
        Ok(devices)
    }

    #[allow(clippy::too_many_lines)] // every kind of change, checked before anything is done
    async fn update_machine(&self, uuid: String, changes: MachineChanges) -> fdo::Result<()> {
        // Held as creating holds it: a new name must still be free when it is written.
        let _creating = self.shared.creating.lock().await;
        let mut machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        let live = self.shared.running.lock().await.get(&uuid).map(|live| live.qmp.clone());
        if live.is_none() {
            self.shared.not_running_unheld(&uuid).await?;
        }
        let state = if live.is_some() { State::Running } else { self.shared.at_rest(&uuid) };
        allowed(state, &changes).map_err(failed)?;
        let dir = self.shared.dirs.machine(&uuid);
        let snapshots = snapshots::Index::load(&dir).map_err(failed)?;
        snapshots.settled().map_err(failed)?;

        // Everything is checked first; nothing on disk changes until it all holds.
        if let Some(name) = &changes.name {
            let name = name.trim().to_owned();
            if !machine::valid_name(&name) {
                return Err(failed("the name is empty, too long or has a control character"));
            }
            if self.shared.taken_names(Some(&uuid)).contains(&name) {
                return Err(failed(format!("a machine named {name} exists")));
            }
            machine.name = name;
        }
        let group_changed = match &changes.group {
            Some(group) => {
                let group = normalize_group(group)?;
                let moved = group != machine.group;
                machine.group = group;
                moved
            }
            None => false,
        };
        if let Some(icon) = &changes.icon {
            if !icons::known(icon) {
                return Err(failed(format!("there is no machine icon {icon}")));
            }
            machine.icon.clone_from(icon);
        }
        if let Some(on) = changes.sync_time {
            machine.agent.sync_time = on;
        }
        if let Some(on) = changes.agent_shutdown {
            machine.agent.shutdown = on;
        }
        if let Some(on) = changes.fit_screen {
            machine.screen.fit = on;
        }
        if let Some(memory_mib) = changes.memory_mib {
            if !(64..=1_048_576).contains(&memory_mib) {
                return Err(failed("memory out of range"));
            }
            machine.memory_mib = memory_mib;
        }
        if let Some(cpus) = changes.cpus {
            if !(1..=256).contains(&cpus) {
                return Err(failed("processors out of range"));
            }
            machine.cpus = cpus;
        }
        let board = machine.hardware.board;
        if board.size().is_some_and(|size| size != (machine.memory_mib, machine.cpus)) {
            return Err(failed(board_size(board)));
        }
        // The machine's folders as they are to be, among those of every other machine.
        let folders: Option<Vec<_>> = changes.folders.as_ref().map(|infos| infos.iter().map(FolderInfo::to_folder).collect());
        let mut machines = self.shared.dirs.load_all();
        if let Some(now) = &folders
            && let Some(this) = machines.iter_mut().find(|other| other.uuid == uuid)
        {
            this.folders.clone_from(now);
        }
        let written = guard::written(&machines);
        // The disks as they are to be; nothing is done to the images yet. The first disk's bus
        // is the machine's.
        let planned = match &changes.disks {
            Some(infos) => Some(plan_disks(&self.shared.dirs, &machine, infos, &machines).await?),
            None => None,
        };
        let mut fields: HardwareFields<'_> = (&changes).into();
        if let Some(first) = changes.disks.as_ref().and_then(|disks| disks.first()) {
            fields.disk_bus = Some(&first.bus);
        }
        let before = machine.hardware;
        let mut hardware = hardware_of(machine.hardware, fields)?;
        let mut disks: Vec<Disk> = match &planned {
            Some(planned) => planned.iter().map(|disk| disk.disk.clone()).collect(),
            None => machine.disks.clone(),
        };
        storage::settle_buses(&mut disks, &before, &hardware);
        let mut cds = match &changes.cds {
            Some(infos) => infos.iter().map(CdInfo::to_cd).collect::<Result<Vec<_>, _>>().map_err(failed)?,
            None => machine.cds.clone(),
        };
        for (index, cd) in cds.iter().enumerate() {
            let fresh = machine.cds.get(index).is_none_or(|was| was.iso != cd.iso);
            if let Some(iso) = &cd.iso
                && fresh
            {
                if !iso.is_file() {
                    return Err(failed(format!("{} is not a file", iso.display())));
                }
                guard::image(iso, &written).map_err(failed)?;
            }
        }
        if cds != machine.cds {
            match state {
                State::Stopped => {}
                State::Saved => return Err(failed("the machine has a saved state: start it or discard the state first")),
                _ => only_media_changes(&machine.cds, &cds).map_err(failed)?,
            }
        }
        hardware.drivers = cds.iter().any(|cd| cd.drivers);
        storage::check(&hardware, &disks, &cds).map_err(failed)?;
        if let Some(now) = folders {
            folder::check(&hardware, &now).map_err(failed)?;
            // A folder the machine has may be away for now, on a disk that is not plugged in.
            for folder in now.iter().filter(|folder| machine.folders.iter().all(|was| was.path != folder.path)) {
                if let Err(error) = folders::there(folder).await {
                    return Err(failed(format!("{} cannot be shared: {error}", folder.path.display())));
                }
            }
            if let Some(this) = machines.iter_mut().find(|other| other.uuid == uuid) {
                this.disks.clone_from(&disks);
            }
            // One the machine has as it is keeps nothing else from being changed.
            for folder in &now {
                let kept = machine.folders.iter().any(|was| was.path == folder.path && (folder.read_only || !was.read_only));
                if !kept {
                    guard::folder(folder, &machines, &self.shared.dirs).map_err(failed)?;
                }
            }
            if !now.is_empty() {
                folders::virtiofsd().map_err(failed)?;
            }
            machine.folders = now;
        }
        let mut new_vars = None;
        let mut drop_vars = false;
        if hardware != machine.hardware {
            if hardware.tpm && !machine.hardware.tpm {
                which("swtpm")?;
            }
            if hardware.chipset() != machine.hardware.chipset() {
                machine.machine_type = machine_type_of(&machine.arch, hardware.chipset()).await?;
            }
            // A board starts the kernel on its card: it has no firmware to find, whatever its
            // hardware says.
            let generic = hardware.board == Board::Generic;
            if generic && (hardware.firmware != machine.hardware.firmware || machine.firmware.is_none()) {
                let uefi = find_firmware(&machine.arch, &machine.machine_type, hardware.firmware)?;
                // The variables of snapshots are in the same file: it stays while there are any,
                // and is the machine's again when it goes back to UEFI.
                let kept = snapshots.keeps(machine::EFIVARS);
                drop_vars = uefi.is_none() && machine.firmware.is_some() && !kept;
                if uefi.is_some() && machine.firmware.is_none() && !(kept && dir.join(machine::EFIVARS).is_file()) {
                    new_vars.clone_from(&uefi);
                }
                machine.firmware = uefi.map(|uefi| Firmware {
                    code: uefi.code,
                    code_format: uefi.code_format,
                });
            }
        }

        // The cards are checked with the rest, before anything is done to an image.
        let mut cards = match &changes.networks {
            Some(infos) => {
                let mut cards = cards_of(infos, &uuid)?;
                follow_machine_model(&mut cards, machine.hardware.nic, hardware.nic);
                board_cards(hardware.board, &cards)?;
                if cards != machine.networks && state != State::Stopped {
                    only_live_changes(&machine.networks, &cards).map_err(failed)?;
                }
                Some(cards)
            }
            None => None,
        };
        // The boot places as one order gives them: closed up, none at all for the default order.
        if changes.disks.is_some() || changes.cds.is_some() || cards.is_some() {
            let mut all = cards.clone().unwrap_or_else(|| machine.networks.clone());
            boot::Places::settle(&mut disks, &mut cds, &mut all);
            if cards.is_some() || all != machine.networks {
                cards = Some(all);
            }
        }

        // From here on, a step that fails undoes the ones before it: no image is left that the
        // file does not name, and a running QEMU is left as the file still says.
        let mut undo = Undo::default();
        let applied = self.apply(&mut machine, &uuid, Applied { planned: planned.as_deref(), new_vars: new_vars.as_ref(), hardware, disks, cds, cards }, live.as_deref(), &mut undo).await;
        if let Err(error) = applied {
            undo.run(live.as_deref(), &self.shared.dirs, &uuid).await;
            return Err(error);
        }
        if drop_vars {
            let vars = dir.join(machine::EFIVARS);
            if let Err(error) = std::fs::remove_file(&vars) {
                tracing::error!("cannot remove {}: {error}", vars.display());
            }
        }
        if group_changed {
            tracing::info!("machine {} moved to group '{}'", machine.name, machine.group);
        }
        tracing::info!("machine {} changed", machine.name);
        if machine.hardware.drivers {
            self.shared.fetch_drivers().await;
        }
        self.shared.emit_machines().await;
        Ok(())
    }

    async fn set_group(&self, uuid: String, group: String) -> fdo::Result<()> {
        // Held as UpdateMachine holds it: the later of two writes must not undo the earlier.
        let _creating = self.shared.creating.lock().await;
        let mut machine = self.load(&uuid)?;
        let group = normalize_group(&group)?;
        if group == machine.group {
            return Ok(());
        }
        machine.group = group;
        self.shared.dirs.save(&machine).map_err(failed)?;
        tracing::info!("machine {} moved to group '{}'", machine.name, machine.group);
        self.shared.emit_machines().await;
        Ok(())
    }

    async fn log(&self, uuid: String, lines: u32) -> fdo::Result<Vec<String>> {
        self.load(&uuid)?;
        let journalctl = which("journalctl")?;
        let count = lines.clamp(1, 10_000).to_string();
        let unit = unit::name(&uuid);
        let output = run(&journalctl, &[
            OsStr::new("--user"),
            OsStr::new("--unit"),
            OsStr::new(&unit),
            OsStr::new("--lines"),
            OsStr::new(&count),
            OsStr::new("--output"),
            OsStr::new("short-iso"),
            OsStr::new("--no-pager"),
            // No "-- No entries --" line: an empty log is an empty list.
            OsStr::new("--quiet"),
        ])
        .await?;
        Ok(output.lines().map(str::to_owned).collect())
    }

    async fn inspect_import(&self, path: String) -> fdo::Result<vbox::ImportPlan> {
        let path = PathBuf::from(path);
        let import = read_import(&path, true, &self.shared.dirs.load_all(), &self.shared.dirs)?;
        if let Some(check) = &import.descriptor {
            appliance::verify(&which(check.digest.program())?, check, |_| {}).await.map_err(failed)?;
        }
        let mut info = import.plan.info();
        for (disk, source) in info.disks.iter_mut().zip(&import.plan.disks) {
            if let (Some(archive), Some(member)) = (&import.archive, &source.within) {
                member_format(archive, member).await?;
            }
            let name = import.qemu_name(source);
            (disk.size, disk.used) = disk_sizes(&name, source.format).await;
            // An appliance's disk is compressed: its copy takes what qemu-img reckons.
            if import.appliance {
                disk.used = copy_size(&name, source.format).await.unwrap_or(0);
            }
        }
        Ok(info)
    }

    /// Imports a VirtualBox machine or an appliance: reads its settings file or its descriptor
    /// again, checks what it reads against `sources` when given, refuses a disk another program
    /// has open (VirtualBox running the machine) or of another format than the file says, checks
    /// an appliance's sums, copies the disks into qcow2 unless `link` (which an appliance has
    /// not), and writes the machine as `CreateMachine` does.
    #[allow(clippy::too_many_lines)] // one sequence: the plan, the checks, the disks, the machine
    async fn import_machine(&self, path: String, options: ImportOptions) -> fdo::Result<String> {
        let creating = self.shared.creating.lock().await;
        let mut machines = self.shared.dirs.load_all();
        let mut import = read_import(Path::new(&path), options.bridges != Some(false), &machines, &self.shared.dirs)?;
        if options.folders == Some(false) {
            vbox::leave_folders(&mut import.plan);
        }
        if import.appliance && options.link == Some(true) {
            return Err(failed("an appliance's disks are copied: it is not imported with link"));
        }
        let plan = &import.plan;
        if let Some(allowed) = &options.sources {
            let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            let allowed: Vec<PathBuf> = allowed.iter().map(|path| canonical(Path::new(path))).collect();
            if let Some(other) = plan.sources().iter().find(|source| !allowed.contains(&canonical(source))) {
                return Err(failed(format!("the import would take {}, which is not among the sources given", other.display())));
            }
        }
        for disk in &plan.disks {
            if let (Some(archive), Some(member)) = (&import.archive, &disk.within) {
                member_format(archive, member).await?;
                continue;
            }
            if !disk.path.is_file() {
                return Err(failed(format!("{} is not there", disk.path.display())));
            }
            if let Some(pid) = opened_by(&disk.path) {
                return Err(failed(format!(
                    "{} is open in process {pid}: power the VirtualBox machine off first",
                    disk.path.display()
                )));
            }
            let found = image_format(&disk.path).await?;
            if found != disk.format {
                return Err(failed(format!("{} is a {} image, not {} as the machine says", disk.path.display(), found.as_str(), disk.format.as_str())));
            }
        }
        let names = self.shared.taken_names(None);
        let taken = |name: &str| names.contains(name);
        let name = match options.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) if taken(name) => return Err(failed(format!("a machine named {name} exists"))),
            Some(name) => name.to_owned(),
            // VirtualBox's name, numbered while it is taken.
            None => (1..1000)
                .map(|number| if number == 1 { plan.name.clone() } else { format!("{} ({number})", plan.name) })
                .find(|name| !taken(name))
                .unwrap_or_else(|| plan.name.clone()),
        };
        if !machine::valid_name(&name) {
            return Err(failed("the name is empty, too long or has a control character"));
        }
        let group = normalize_group(options.group.as_deref().unwrap_or(&plan.group))?;
        let link = options.link.unwrap_or(false);
        let hardware = plan.hardware;
        if hardware.conflict().is_some() {
            return Err(failed("the VirtualBox machine's hardware makes no QVirt machine"));
        }
        if hardware.tpm {
            which("swtpm")?;
        }
        folder::check(&hardware, &plan.folders).map_err(failed)?;
        if !plan.folders.is_empty() {
            folders::virtiofsd().map_err(failed)?;
        }
        let uuid = uuid::Uuid::new_v4().to_string();
        let dir = self.shared.dirs.machine(&uuid);
        if !link {
            let mut need = 0;
            for disk in &plan.disks {
                need += if import.appliance {
                    copy_size(&import.qemu_name(disk), disk.format).await?
                } else {
                    disk_sizes(&disk.path, disk.format).await.1
                };
            }
            let root = self.shared.dirs.machine("");
            let free = free_space(&root);
            if need > free {
                let link = if import.appliance { "" } else { "; import with link to use VirtualBox's disks" };
                return Err(failed(format!(
                    "the copies of the disks take about {} GiB, and {} has {} GiB free{link}",
                    need.div_ceil(GIB),
                    root.display(),
                    free / GIB
                )));
            }
        }
        let arch = hardware.arch.as_str();
        let machine_type = machine_type_of(arch, hardware.chipset()).await?;
        let uefi = find_firmware(arch, &machine_type, hardware.firmware)?;
        let disks: Vec<Disk> = plan
            .disks
            .iter()
            .enumerate()
            .map(|(index, disk)| {
                let bus = (index > 0).then_some(disk.bus);
                if link {
                    Disk { file: disk.path.clone(), format: disk.format, bus, read_only: false, boot: 0 }
                } else {
                    let file = if index == 0 { PathBuf::from(storage::FIRST_DISK) } else { PathBuf::from(format!("disk-{}.qcow2", index + 1)) };
                    Disk { file, format: Format::Qcow2, bus, read_only: false, boot: 0 }
                }
            })
            .collect();
        let cds: Vec<Cd> = plan.cds.iter().map(|iso| Cd { iso: iso.clone(), drivers: false, boot: 0 }).collect();
        storage::check(&hardware, &disks, &cds).map_err(failed)?;
        let mut networks = plan.networks.clone();
        if let Some(addr) = options.forward_addr.as_deref().map(str::trim) {
            for forward in networks.iter_mut().flat_map(|card| card.forwards.iter_mut()) {
                addr.clone_into(&mut forward.host_addr);
            }
        }
        network::check_cards(&networks, &uuid).map_err(failed)?;
        let machine = Machine {
            name,
            group,
            uuid: uuid.clone(),
            arch: arch.to_owned(),
            machine_type,
            cpus: plan.cpus,
            memory_mib: plan.memory_mib,
            os: plan.template.id.to_owned(),
            icon: plan.template.icon.to_owned(),
            disks,
            cds,
            hardware,
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: crate::machine::ScreenUse::default(),
            networks,
            folders: plan.folders.clone(),
            usb: Vec::new(),
            firmware: uefi.as_ref().map(|uefi| Firmware { code: uefi.code.clone(), code_format: uefi.code_format.clone() }),
        };
        machines.push(machine.clone());
        guard::machine(&machine, &machines, &self.shared.dirs).map_err(failed)?;
        open_images(&machine.cds, None, &guard::written(&machines)).map_err(failed)?;
        std::fs::create_dir_all(&dir).map_err(|error| failed(format!("cannot create {}: {error}", dir.display())))?;
        // The sums and the copies take minutes; other machines change meanwhile.
        let _name = self.shared.hold_name(&machine.name);
        drop(creating);
        let made = async {
            if !link {
                let qemu_img = which("qemu-img")?;
                let names: Vec<PathBuf> = plan.disks.iter().map(|source| import.qemu_name(source)).collect();
                let mut sizes = Vec::new();
                for (source, name) in plan.disks.iter().zip(&names) {
                    sizes.push(disk_sizes(name, source.format).await.1.max(1));
                }
                // An appliance's sums are checked first, on the same bar: reading the disks
                // counts as copying them does.
                let checked: u64 = import.disks.iter().map(appliance::Check::size).sum();
                let total: u64 = checked + sizes.iter().sum::<u64>();
                // The copy reports through a watch, the reporter sends at most a few signals a
                // second, whatever qemu-img prints.
                let (progress, mut seen) = tokio::sync::watch::channel(0u64);
                let (conn, key) = (self.shared.conn.clone(), path.clone());
                let reporter = tokio::spawn(async move {
                    loop {
                        let done = *seen.borrow_and_update();
                        let sent = match SignalEmitter::new(&conn, OBJECT_PATH) {
                            Ok(emitter) => Manager::import_progress(&emitter, &key, done, total).await,
                            Err(error) => Err(error),
                        };
                        if let Err(error) = sent {
                            tracing::warn!("ImportProgress not sent: {error}");
                        }
                        if done >= total || seen.changed().await.is_err() {
                            break;
                        }
                        tokio::time::sleep(PROGRESS_STEP).await;
                    }
                });
                let mut before = 0;
                for check in &import.disks {
                    let program = which(check.digest.program())?;
                    if let Err(error) = appliance::verify(&program, check, |done| {
                        progress.send_replace(before + done);
                    })
                    .await
                    {
                        drop(progress);
                        let _ = reporter.await;
                        return Err(failed(error));
                    }
                    before += check.size();
                }
                for (((disk, source), size), name) in machine.disks.iter().zip(&plan.disks).zip(&sizes).zip(&names) {
                    let copied = convert_progress(&qemu_img, source, name, &disk.path(&dir), |fraction| {
                        // reason: a fraction of a size in bytes, far below the precision lost.
                        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let part = (fraction.clamp(0.0, 1.0) * *size as f64) as u64;
                        progress.send_replace(before + part);
                    })
                    .await;
                    if let Err(error) = copied {
                        drop(progress);
                        let _ = reporter.await;
                        return Err(error);
                    }
                    before += size;
                }
                progress.send_replace(total);
                drop(progress);
                let _ = reporter.await;
            }
            if machine.hardware.tpm {
                create_tpm_state(&dir)?;
            }
            if let Some(uefi) = &uefi {
                create_efivars(&dir, uefi).await?;
            }
            let _creating = self.shared.creating.lock().await;
            self.shared.dirs.save(&machine).map_err(failed)
        };
        if let Err(error) = made.await {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        tracing::info!("machine {} imported from {path} as {uuid}, link {link}", machine.name);
        self.shared.emit_machines().await;
        Ok(uuid)
    }

    #[allow(clippy::too_many_lines)] // one sequence: the checks, the machine, its files
    async fn create_machine(&self, name: String, os: String, options: CreateOptions) -> fdo::Result<String> {
        let creating = self.shared.creating.lock().await;
        let name = name.trim().to_owned();
        if !machine::valid_name(&name) {
            return Err(failed("the name is empty, too long or has a control character"));
        }
        let template = template::find(&os).ok_or_else(|| failed(format!("there is no template {os}")))?;
        let group = normalize_group(options.group.as_deref().unwrap_or_default())?;
        if self.shared.taken_names(None).contains(&name) {
            return Err(failed(format!("a machine named {name} exists")));
        }
        let disk_gib = options.disk_gib.unwrap_or(template.disk_gib);
        let memory_mib = options.memory_mib.unwrap_or(template.memory_mib);
        let cpus = options.cpus.unwrap_or(template.cpus);
        if !(1..=65536).contains(&disk_gib) || !(64..=1_048_576).contains(&memory_mib) || !(1..=256).contains(&cpus) {
            return Err(failed("disk, memory or processors out of range"));
        }
        let hardware = hardware_of(template.hardware, (&options).into())?;
        let file = |path: Option<String>| -> fdo::Result<Option<PathBuf>> {
            match path.filter(|path| !path.is_empty()) {
                None => Ok(None),
                Some(path) => {
                    let path = PathBuf::from(path);
                    if !path.is_absolute() || !path.is_file() {
                        return Err(failed(format!("{} is not a file", path.display())));
                    }
                    Ok(Some(path))
                }
            }
        };
        let iso = file(options.iso)?;
        let image = file(options.image)?;
        let written = guard::written(&self.shared.dirs.load_all());
        if let Some(iso) = &iso {
            guard::image(iso, &written).map_err(failed)?;
        }
        if let Some(image) = &image {
            guard::file(image, &written).map_err(failed)?;
        }
        let board = hardware.board;
        if let Some((board_memory, board_cpus)) = board.size() {
            if image.is_none() {
                return Err(failed("a board starts from an image of its system: give one"));
            }
            if iso.is_some() {
                return Err(failed("a board has no CD drive"));
            }
            if memory_mib != board_memory || cpus != board_cpus {
                return Err(failed(board_size(board)));
            }
            // The card is at least this large; the image's own size is known once it is unpacked.
            let machines = &self.shared.dirs.machines;
            sd_room(storage::sd_size(u64::from(disk_gib) * GIB), 0, free_space(machines), machines)?;
        }
        if hardware.tpm {
            // Found now rather than at the first start.
            which("swtpm")?;
        }

        // The template's architecture: an ARM template makes an ARM machine.
        let arch = hardware.arch.as_str();
        let machine_type = machine_type_of(arch, hardware.chipset()).await?;
        // A board starts the kernel on its card, not a firmware of QVirt's choosing.
        let uefi = if board == Board::Generic { find_firmware(arch, &machine_type, hardware.firmware)? } else { None };
        if image.as_deref().is_some_and(|image| image.extension() == Some(OsStr::new("xz"))) {
            which("xz")?;
        }

        let machine = Machine {
            name,
            group,
            uuid: uuid::Uuid::new_v4().to_string(),
            arch: arch.to_owned(),
            machine_type,
            cpus,
            memory_mib,
            os: template.id.to_owned(),
            icon: template.icon.to_owned(),
            disks: vec![if board == Board::Generic {
                Disk::first()
            } else {
                Disk { file: storage::SD_CARD.into(), format: Format::Raw, ..Disk::first() }
            }],
            // The installation image first, the drivers after it; a board has no drive.
            cds: if board == Board::Generic {
                std::iter::once(Cd { iso, drivers: false, boot: 0 })
                    .chain(hardware.drivers.then_some(Cd { iso: None, drivers: true, boot: 0 }))
                    .collect()
            } else {
                Vec::new()
            },
            hardware,
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: crate::machine::ScreenUse::default(),
            networks: vec![qvirt_lib::network::Network::default()],
            folders: Vec::new(),
            usb: Vec::new(),
            firmware: uefi.as_ref().map(|uefi| Firmware {
                code: uefi.code.clone(),
                code_format: uefi.code_format.clone(),
            }),
        };
        let dir = self.shared.dirs.machine(&machine.uuid);
        std::fs::create_dir_all(&dir)
            .map_err(|error| failed(format!("cannot create {}: {error}", dir.display())))?;
        // An image is unpacked and copied for minutes; other machines change meanwhile.
        let _name = self.shared.hold_name(&machine.name);
        drop(creating);
        let built = async {
            self.shared.build(&machine, &dir, disk_gib, image.as_deref(), uefi.as_ref()).await?;
            let _creating = self.shared.creating.lock().await;
            self.shared.dirs.save(&machine).map_err(failed)
        };
        if let Err(error) = built.await {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        tracing::info!("machine {} created as {} from template {}", machine.name, machine.uuid, machine.os);
        // The image is wanted only once the system is installed, so it is fetched now.
        if machine.hardware.drivers {
            self.shared.fetch_drivers().await;
        }
        self.shared.emit_machines().await;
        Ok(machine.uuid)
    }

    async fn delete_machine(&self, uuid: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        self.shared.not_running_unheld(&uuid).await?;
        let dir = self.shared.dirs.machine(&uuid);
        // The images it was given stay, without its snapshots.
        snapshots::leave(&dir, &guard::written(&self.shared.dirs.load_all()))
            .await
            .map_err(|error| failed(format!("the machine is not deleted, as its snapshots stay in a disk image it was given: {error}")))?;
        std::fs::remove_dir_all(&dir)
            .map_err(|error| failed(format!("cannot delete {}: {error}", dir.display())))?;
        // What a stopped machine left at runtime, if anything: a stale monitor socket.
        let _ = std::fs::remove_dir_all(self.shared.dirs.runtime(&uuid));
        tracing::info!("machine {} deleted", machine.name);
        self.shared.emit_machines().await;
        Ok(())
    }

    async fn start(&self, uuid: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        self.start_held(machine).await
    }

    async fn pause(&self, uuid: String) -> fdo::Result<()> {
        let (qmp, paused) = self.shared.live(&uuid).await?;
        if paused {
            return Err(failed("the machine is paused"));
        }
        let _input = self.shared.let_go(&uuid).await;
        // The state follows from QEMU's STOP event.
        qmp.execute("stop", None).await.map_err(failed)?;
        Ok(())
    }

    /// Resets a running or paused machine, as its reset button would: the guest boots afresh,
    /// what it had not written to its disk is lost.
    async fn reset(&self, uuid: String) -> fdo::Result<()> {
        // Held against SaveState, as resume is.
        let _busy = self.shared.hold(&uuid)?;
        let (qmp, _) = self.shared.live(&uuid).await?;
        let _input = self.shared.let_go(&uuid).await;
        qmp.execute("system_reset", None).await.map_err(failed)?;
        Ok(())
    }

    async fn resume(&self, uuid: String) -> fdo::Result<()> {
        // Held against SaveState, which renames its state into place before it stops QEMU.
        let _busy = self.shared.hold(&uuid)?;
        let (qmp, paused) = self.shared.live(&uuid).await?;
        if !paused {
            return Err(failed("the machine is not paused"));
        }
        // A state beside a paused QEMU is one whose QEMU did not quit after the save; the guest
        // going on would leave it behind the disk.
        let saved = self.shared.dirs.saved_state(&uuid);
        if saved.is_file() {
            std::fs::remove_file(&saved)
                .map_err(|error| failed(format!("cannot remove {}: {error}", saved.display())))?;
            remove_beside_state(&self.shared.dirs, &uuid);
            tracing::warn!("{} removed: the machine goes on from it", saved.display());
        }
        qmp.execute("cont", None).await.map_err(failed)?;
        self.shared.set_guest_time(uuid);
        Ok(())
    }

    async fn save_state(&self, uuid: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        let (qmp, paused) = self.shared.live(&uuid).await?;
        self.shared.has_folders(&machine).await?;
        let saved = self.shared.dirs.saved_state(&uuid);
        // Written under another name and renamed when complete: a half-written state must
        // never be taken for a saved machine.
        let part = saved.with_extension("sav.part");
        let _input = self.shared.let_go(&uuid).await;
        qmp.execute("stop", None).await.map_err(failed)?;
        let screenshot = self.shared.dirs.screenshot(&uuid);
        dump_screen(&qmp, &screenshot, &machine.name).await;
        let written = async {
            write_state(&qmp, &part).await?;
            crate::usb::note_ports(&qmp, &self.shared.dirs.machine(&uuid)).await.map_err(failed)?;
            let (part, saved) = (part.clone(), saved.clone());
            let renamed = snapshots::blocking(move || {
                // First: after a power cut the name must not lead to less than the whole state.
                snapshots::sync(&part)?;
                std::fs::rename(&part, &saved).map_err(|error| format!("cannot rename {}: {error}", part.display()))
            });
            renamed.await.map_err(failed)
        };
        if let Err(error) = written.await {
            let _ = std::fs::remove_file(&part);
            remove_beside_state(&self.shared.dirs, &uuid);
            if !paused {
                let _ = qmp.execute("cont", None).await;
            }
            return Err(error);
        }
        tracing::info!("machine {} saved", machine.name);
        // QEMU may close the monitor before it answers; the end of the connection reports the
        // machine saved.
        let _ = qmp.execute("quit", None).await;
        Ok(())
    }

    async fn discard_state(&self, uuid: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        self.shared.not_running_unheld(&uuid).await?;
        let saved = self.shared.dirs.saved_state(&uuid);
        if !saved.is_file() {
            return Err(failed("the machine has no saved state"));
        }
        std::fs::remove_file(&saved)
            .map_err(|error| failed(format!("cannot remove {}: {error}", saved.display())))?;
        remove_beside_state(&self.shared.dirs, &uuid);
        tracing::info!("machine {} discarded its saved state", machine.name);
        self.shared.emit_state(&uuid, State::Stopped).await;
        Ok(())
    }

    fn machine_snapshots(&self, uuid: &str) -> fdo::Result<Snapshots> {
        self.load(uuid)?;
        let dir = self.shared.dirs.machine(uuid);
        Ok(snapshots::Index::load(&dir).map_err(failed)?.info(&dir))
    }

    async fn snapshot_settings(&self, uuid: String, id: String) -> fdo::Result<SnapshotSettings> {
        self.load(&uuid)?;
        let dirs = &self.shared.dirs;
        let then = snapshots::settings_of(&dirs.machine(&uuid), &uuid, &id).map_err(failed)?;
        Ok(snapshot_info(dirs, &then).await)
    }

    async fn create_snapshot(&self, uuid: String, name: String) -> fdo::Result<String> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        let qmp = self.shared.monitor_of(&machine).await?;
        self.shared.has_folders(&machine).await?;
        let runs = self.shared.live(&uuid).await.is_ok_and(|(_, paused)| !paused);
        let _input = self.shared.let_go(&uuid).await;
        let dirs = &self.shared.dirs;
        let (dir, written) = (dirs.machine(&uuid), guard::written(&dirs.load_all()));
        let qemu = qmp.as_deref().map(|qmp| snapshots::Qemu { qmp, machine: &machine });
        let taken = snapshots::create(snapshots::Images { dir: &dir, written: &written, qemu }, &machine, &name).await;
        if runs {
            // The guest stood for as long as its memory was written.
            self.shared.set_guest_time(uuid.clone());
        }
        let id = taken.map_err(failed)?;
        tracing::info!("snapshot {id} of machine {} taken", machine.name);
        self.shared.emit_snapshots(&uuid).await;
        Ok(id)
    }

    async fn restore_snapshot(&self, uuid: String, id: String) -> fdo::Result<()> {
        // Held as UpdateMachine holds it: machine.toml is written, and no other machine is given
        // one of the disks meanwhile.
        let creating = self.shared.creating.lock().await;
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        let dirs = &self.shared.dirs;
        let qmp = self.shared.monitor_of(&machine).await?;
        if let Some(qmp) = &qmp {
            // What can be refused is refused while the guest still runs.
            snapshots::check(dirs, &uuid, &id, Some(snapshots::Qemu { qmp, machine: &machine })).await.map_err(failed)?;
            tracing::info!("machine {} is turned off to go back to snapshot {id}", machine.name);
            self.shared.end(&uuid, qmp).await?;
            self.shared.without_qemu(&machine).await?;
        }
        let restored = snapshots::restore(dirs, &uuid, &id).await;
        if restored.is_ok() {
            tracing::info!("machine {} went back to snapshot {id}", machine.name);
        }
        // One that failed half-way has changed the machine too.
        self.shared.emit_snapshots(&uuid).await;
        self.shared.emit_machines().await;
        self.shared.emit_state(&uuid, self.shared.at_rest(&uuid)).await;
        restored.map_err(failed)?;
        drop(creating);
        // A guest that ran goes on from what it was; one with nothing to go on from stays off.
        if qmp.is_some() && dirs.saved_state(&uuid).is_file() {
            let started = self.start_held(self.load(&uuid)?).await;
            started.map_err(|error| failed(format!("the machine went back to the snapshot, but did not start: {}", said(error))))?;
        }
        Ok(())
    }

    async fn host_usb(&self) -> fdo::Result<Vec<HostDevice>> {
        self.shared.host_usb().await
    }

    async fn machine_usb(&self, uuid: String) -> fdo::Result<Vec<MachineDevice>> {
        self.shared.machine_usb(&self.load(&uuid)?).await
    }

    async fn attach_usb(&self, uuid: String, port: String) -> fdo::Result<()> {
        self.load(&uuid)?;
        self.shared.attach_usb(&uuid, &port).await.map_err(|refusal| match refusal {
            // The user did it or sees it: a window has nothing to say.
            Refusal::User(_) | Refusal::TurnedOff => fdo::Error::AccessDenied(refusal.to_string()),
            Refusal::Other(reason) => failed(reason),
        })
    }

    async fn detach_usb(&self, uuid: String, port: String, id: String) -> fdo::Result<()> {
        self.load(&uuid)?;
        self.shared.detach_usb(&uuid, &port, &id).await.map_err(failed)
    }

    async fn delete_snapshot(&self, uuid: String, id: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let _busy = self.shared.hold(&uuid)?;
        let qmp = self.shared.monitor_of(&machine).await?;
        let dirs = &self.shared.dirs;
        let (dir, written) = (dirs.machine(&uuid), guard::written(&dirs.load_all()));
        let qemu = qmp.as_deref().map(|qmp| snapshots::Qemu { qmp, machine: &machine });
        let deleted = snapshots::delete(snapshots::Images { dir: &dir, written: &written, qemu }, &id).await;
        if deleted.is_ok() {
            tracing::info!("snapshot {id} of machine {} deleted", machine.name);
        }
        self.shared.emit_snapshots(&uuid).await;
        deleted.map_err(failed)
    }

    async fn shutdown(&self, uuid: String) -> fdo::Result<()> {
        let (qmp, paused) = self.shared.live(&uuid).await?;
        // A paused guest would only see the button when it goes on.
        if paused {
            return Err(failed("the machine is paused"));
        }
        // The guest agent powers off a guest that does not listen to ACPI; without one, or for a
        // machine that keeps the agent out of it, the power button is all there is. A board has
        // neither.
        let machine = self.shared.dirs.load(&uuid).ok();
        if machine.as_ref().is_some_and(|machine| machine.hardware.board != Board::Generic) {
            return Err(failed("a board has no power button: shut its system down from inside, or turn the machine off"));
        }
        drop(self.shared.let_go(&uuid).await);
        if machine.is_none_or(|machine| machine.agent.shutdown) {
            let (_guard, agent) = self.shared.agent(&uuid).await?;
            if let Ok(mut agent) = agent {
                match agent.send_only("guest-shutdown", Some(json!({ "mode": "powerdown" }))).await {
                    Ok(()) => {
                        tracing::info!("guest agent of {uuid} asked to power off");
                        return Ok(());
                    }
                    Err(error) => tracing::warn!("guest agent of {uuid} did not take the shutdown: {error}"),
                }
            }
        }
        qmp.execute("system_powerdown", None).await.map_err(failed)?;
        Ok(())
    }

    async fn power_off(&self, uuid: String) -> fdo::Result<()> {
        let qmp = self.shared.qmp(&uuid).await?;
        self.shared.quit(&uuid, &qmp).await
    }

    async fn open_display(&self, uuid: String) -> fdo::Result<zbus::OwnedFd> {
        let qmp = self.shared.qmp(&uuid).await?;
        let (ours, theirs) = std::os::unix::net::UnixStream::pair()
            .map_err(|error| failed(format!("cannot create a socket pair: {error}")))?;
        let name = format!("qvirt-display-{}", self.shared.next_fd.fetch_add(1, Ordering::Relaxed));
        qmp.execute_with_fd("getfd", Some(json!({ "fdname": name })), ours.as_fd())
            .await
            .map_err(failed)?;
        // QEMU has its own copy now.
        drop(ours);
        qmp.execute(
            "add_client",
            Some(json!({ "protocol": "@dbus-display", "fdname": name })),
        )
        .await
        .map_err(failed)?;
        Ok(std::os::fd::OwnedFd::from(theirs).into())
    }

    fn machine_screenshot(&self, uuid: &str) -> fdo::Result<Vec<u8>> {
        self.load(uuid)?;
        let path = self.shared.dirs.screenshot(uuid);
        match std::fs::read(&path) {
            Ok(png) => Ok(png),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(failed(format!("cannot read {}: {error}", path.display()))),
        }
    }

    async fn guest_info(&self, uuid: String) -> fdo::Result<GuestInfo> {
        let (_guard, agent) = self.shared.agent(&uuid).await?;
        let mut agent = match agent {
            Ok(agent) => agent,
            Err(error) => {
                tracing::debug!("{uuid}: {error}");
                return Ok(GuestInfo::default());
            }
        };
        let hostname = match agent.execute("guest-get-host-name", None).await {
            Ok(answer) => qga::printable(answer.get("host-name").and_then(serde_json::Value::as_str).unwrap_or_default(), 255),
            Err(error) => {
                tracing::debug!("{uuid}: {error}");
                String::new()
            }
        };
        let addresses = match agent.execute("guest-network-get-interfaces", None).await {
            Ok(interfaces) => qga::addresses(&interfaces),
            Err(error) => {
                tracing::debug!("{uuid}: {error}");
                Vec::new()
            }
        };
        Ok(GuestInfo { agent: true, hostname, addresses })
    }

    async fn capture_screen(&self, uuid: String) -> fdo::Result<Vec<u8>> {
        self.load(&uuid)?;
        let qmp = self.shared.qmp(&uuid).await?;
        self.shared.screendump(&uuid, &qmp).await
    }

    async fn send_keys(&self, uuid: String, chords: Vec<Vec<String>>) -> fdo::Result<()> {
        self.load(&uuid)?;
        let chords = input::key_numbers(&chords).map_err(failed)?;
        self.shared.input(&uuid).await?.chords(&chords).await.map_err(failed)
    }

    async fn click(&self, uuid: String, x: u32, y: u32, button: String, count: u32) -> fdo::Result<()> {
        self.load(&uuid)?;
        let button = input::button(&button).map_err(failed)?;
        if !(1..=3).contains(&count) {
            return Err(failed("a click is 1 to 3 presses"));
        }
        let input = self.shared.input(&uuid).await?;
        let [at] = self.shared.points(&uuid, [(x, y)]).await?;
        input.click(at, button, count).await.map_err(failed)
    }

    async fn move_pointer(&self, uuid: String, x: u32, y: u32) -> fdo::Result<()> {
        self.load(&uuid)?;
        let input = self.shared.input(&uuid).await?;
        let [to] = self.shared.points(&uuid, [(x, y)]).await?;
        input.hover(to).await.map_err(failed)
    }

    async fn drag(&self, uuid: String, from: (u32, u32), to: (u32, u32), button: String, duration: u32) -> fdo::Result<()> {
        self.load(&uuid)?;
        let button = input::button(&button).map_err(failed)?;
        input::drag_time(duration).map_err(failed)?;
        let input = self.shared.input(&uuid).await?;
        let [from, to] = self.shared.points(&uuid, [from, to]).await?;
        input.drag(from, to, button, duration).await.map_err(failed)
    }

    async fn scroll(&self, uuid: String, x: u32, y: u32, direction: String, count: u32) -> fdo::Result<()> {
        self.load(&uuid)?;
        let wheel = input::wheel(&direction, count).map_err(failed)?;
        let input = self.shared.input(&uuid).await?;
        let [at] = self.shared.points(&uuid, [(x, y)]).await?;
        input.scroll(at, wheel, count).await.map_err(failed)
    }

    async fn hold(&self, uuid: String, keys: Vec<String>, buttons: Vec<String>, tied: bool, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.load(&uuid)?;
        let controls = input::controls(&keys, &buttons).map_err(failed)?;
        let input = self.shared.input(&uuid).await?;
        let client = header.sender().filter(|_| tied);
        if let Some(client) = client {
            self.shared.follow_client(client).await?;
        }
        input.hold(&controls, client.map(UniqueName::as_str)).await.map_err(failed)
    }

    async fn release(&self, uuid: String, keys: Vec<String>, buttons: Vec<String>) -> fdo::Result<()> {
        self.load(&uuid)?;
        let controls = input::controls(&keys, &buttons).map_err(failed)?;
        self.shared.input(&uuid).await?.release(&controls).await.map_err(failed)
    }

    async fn release_all(&self, uuid: String) -> fdo::Result<()> {
        self.load(&uuid)?;
        self.shared.input(&uuid).await?.release_all().await.map_err(failed)
    }

    async fn held_input(&self, uuid: String) -> fdo::Result<HeldInput> {
        self.load(&uuid)?;
        let input = self.shared.input_of(&uuid).await.ok_or_else(|| failed("the machine is not running"))?;
        Ok(input.held().await)
    }

    async fn guest_exec(&self, uuid: String, path: String, args: Vec<String>, input: Vec<u8>) -> fdo::Result<i64> {
        self.load(&uuid)?;
        if input.len() > MAX_GUEST_INPUT {
            return Err(failed(format!("the input is over {} MiB: write it to a file in the guest", MAX_GUEST_INPUT >> 20)));
        }
        self.shared.heard(&uuid).await;
        let (_guard, agent) = self.shared.agent(&uuid).await?;
        let mut agent = agent.map_err(failed)?;
        let mut arguments = json!({ "path": path, "arg": args, "capture-output": true });
        if !input.is_empty() {
            arguments["input-data"] = json!(qga::encode(&input));
        }
        exec(&mut agent, arguments, qga::DATA_TIMEOUT).await.map_err(failed)
    }

    async fn guest_exec_status(&self, uuid: String, pid: i64) -> fdo::Result<GuestExecStatus> {
        self.load(&uuid)?;
        self.shared.heard(&uuid).await;
        let (_guard, agent) = self.shared.agent(&uuid).await?;
        let mut agent = agent.map_err(failed)?;
        agent.program(pid, qga::DATA_TIMEOUT).await.map_err(failed)
    }

    async fn guest_read_file(&self, uuid: String, path: String, offset: u64, length: u32) -> fdo::Result<(Vec<u8>, bool)> {
        self.load(&uuid)?;
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if length > MAX_GUEST_FILE {
            return Err(failed(format!("a read takes {} MiB at most", MAX_GUEST_FILE >> 20)));
        }
        self.shared.heard(&uuid).await;
        let (_guard, agent) = self.shared.agent(&uuid).await?;
        let mut agent = agent.map_err(failed)?;
        let handle = open_guest_file(&mut agent, &path, "r").await?;
        let read = read_guest_file(&mut agent, handle, offset, length).await;
        close_guest_file(&mut agent, handle, &path).await;
        read
    }

    async fn guest_write_file(&self, uuid: String, path: String, data: Vec<u8>, append: bool) -> fdo::Result<()> {
        self.load(&uuid)?;
        if data.len() > MAX_GUEST_FILE {
            return Err(failed(format!("a write takes {} MiB at most", MAX_GUEST_FILE >> 20)));
        }
        self.shared.heard(&uuid).await;
        let (_guard, agent) = self.shared.agent(&uuid).await?;
        let mut agent = agent.map_err(failed)?;
        put_guest_file(&mut agent, &path, if append { "a" } else { "w" }, &data).await
    }

    /// The host's bridges a card can join, QEMU's helper and what its ACL file allows.
    #[allow(clippy::unused_self)] // a method of the bus, which reads the host and nothing of the daemon
    fn host_bridges(&self) -> qvirt_lib::bridge::Bridges {
        crate::bridge::host_bridges()
    }

    async fn drivers_status(&self) -> DriversStatus {
        let image = self.shared.dirs.drivers_image();
        let progress = self.shared.drivers.lock().await;
        let state = if progress.downloading {
            DriversState::Downloading
        } else if image.is_file() {
            DriversState::Ready
        } else if !progress.error.is_empty() {
            DriversState::Failed
        } else {
            DriversState::Absent
        };
        DriversStatus {
            state: state.as_str().to_owned(),
            done: progress.done,
            total: progress.total,
            label: if state == DriversState::Ready {
                qvirt_lib::iso::volume_label(&image).unwrap_or_default()
            } else {
                String::new()
            },
            error: progress.error.clone(),
        }
    }

    async fn download_drivers(&self) {
        self.shared.fetch_drivers().await;
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, uuid: &str, state: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn machines_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn folders_changed(emitter: &SignalEmitter<'_>, uuid: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn guest_folders_changed(emitter: &SignalEmitter<'_>, uuid: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn snapshots_changed(emitter: &SignalEmitter<'_>, uuid: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn usb_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn drivers_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// How far `ImportMachine` of the settings file `path` has copied the disks: `done` bytes of
    /// `total`, what the images take; a few times a second, 0 first and `total` last.
    #[zbus(signal)]
    async fn import_progress(emitter: &SignalEmitter<'_>, path: &str, done: u64, total: u64) -> zbus::Result<()>;
}

impl Manager {
    /// Starts a machine whose lock the caller holds.
    #[allow(clippy::too_many_lines)] // one sequence: checks, the unit, the monitor, the state
    async fn start_held(&self, machine: Machine) -> fdo::Result<()> {
        let uuid = machine.uuid.clone();
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        let dirs = &self.shared.dirs;
        let qmp_path = dirs.qmp(&uuid);
        // A QEMU the daemon lost hold of is taken over, not started a second time: the second
        // would take the first one's sockets, and its failure would stop the first one's unit.
        if unit::active(&self.shared.conn, &unit::name(&uuid)).await {
            if let Ok(Ok(qmp)) = tokio::time::timeout(TAKE_OVER_TIMEOUT, Qmp::connect(&qmp_path)).await
                && self.shared.take_over(&machine, qmp).await
            {
                return Ok(());
            }
            if !unit::ended_within(&self.shared.conn, &unit::name(&uuid), UNIT_END_TIMEOUT).await {
                return Err(failed(format!(
                    "the machine's QEMU runs but its monitor does not answer; stop it with systemctl --user stop {}",
                    unit::name(&uuid)
                )));
            }
        }
        snapshots::Index::load(&dirs.machine(&uuid)).and_then(|index| index.settled()).map_err(failed)?;
        // A hand-edited machine.toml gets the checks a change gets; QEMU would say less.
        storage::check(&machine.hardware, &machine.disks, &machine.cds).map_err(failed)?;
        network::check_cards(&machine.networks, &uuid).map_err(failed)?;
        board_cards(machine.hardware.board, &machine.networks)?;
        let saved = dirs.saved_state(&uuid);
        folder::check(&machine.hardware, &machine.folders).map_err(failed)?;
        folders::present(&machine.folders, saved.is_file()).await.map_err(failed)?;
        // What the machine has was checked when it was given, but the folders of the other machines
        // may have changed since.
        let machines = dirs.load_all();
        guard::machine(&machine, &machines, dirs).map_err(failed)?;
        lone_images(&machine, &dirs.machine(&uuid)).await?;
        let mut bridge_helper = None;
        for card in &machine.networks {
            match card.mode {
                Mode::Nat => {
                    for forward in &card.forwards {
                        port_free(&forward.protocol, &forward.host_addr, forward.host_port).map_err(failed)?;
                    }
                }
                Mode::Internal => self.shared.start_hub(&card.internal).await.map_err(failed)?,
                Mode::Tunnel => port_free("udp", "0.0.0.0", card.tunnel_port).map_err(failed)?,
                Mode::Bridge => bridge_helper = Some(crate::bridge::check(&card.bridge).map_err(failed)?),
                Mode::None => {}
            }
        }
        // The machine does not wait for the image: its drivers drive stays empty until the
        // download puts the image in.
        let image = dirs.drivers_image();
        let drivers_image = machine.hardware.drivers.then_some(image.as_path()).filter(|image| image.is_file());
        if machine.hardware.drivers && drivers_image.is_none() {
            self.shared.fetch_drivers().await;
        }
        let opened = open_images(&machine.cds, drivers_image, &guard::written(&machines)).map_err(failed)?;
        std::fs::create_dir_all(dirs.runtime(&uuid))
            .map_err(|error| failed(format!("cannot create the runtime directory: {error}")))?;
        let mark = dirs.starting(&uuid);
        std::fs::write(&mark, "").map_err(|error| failed(format!("cannot write {}: {error}", mark.display())))?;
        // A socket left by a QEMU that died would be taken for the new one. No QEMU of this
        // machine runs: its unit is not active.
        let _ = std::fs::remove_file(&qmp_path);
        let qga_path = dirs.qga(&uuid);
        let _ = std::fs::remove_file(&qga_path);
        for index in 0..network::MAX_CARDS {
            let _ = std::fs::remove_file(dirs.network_socket(&uuid, index));
        }

        let dir = dirs.machine(&uuid);
        let pidfile = dirs.pidfile(&uuid);
        let swtpm = dirs.swtpm_socket(&uuid);
        // A board starts what its card's boot partition names, read afresh each time.
        let board = machine.hardware.board;
        let boot = match machine.disks.first() {
            Some(card) if board != Board::Generic => {
                let (card, into) = (card.path(&dir), dirs.runtime(&uuid).join("boot"));
                let (size, used) = std::fs::metadata(&card).map_or((0, 0), |meta| (meta.len(), meta.blocks() * 512));
                sd_room(size, used, free_space(&card), &dir)?;
                let prepared = tokio::task::spawn_blocking(move || raspi::prepare(&card, board, &into))
                    .await
                    .map_err(|error| failed(format!("the start of the board failed: {error}")))?;
                Some(prepared.map_err(failed)?)
            }
            _ => None,
        };
        let usb_ports = if saved.is_file() { crate::usb::noted_ports(&dir) } else { Vec::new() };
        let host = qemu::Host {
            dir: &dir,
            qmp: &qmp_path,
            pidfile: &pidfile,
            // KVM runs a guest of the host's own architecture only; another one is emulated.
            kvm: machine.arch == std::env::consts::ARCH && qemu::kvm_usable(),
            incoming: saved.is_file(),
            swtpm: &swtpm,
            qga: &qga_path,
            drivers: drivers_image,
            handed: &opened.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            runtime: &dirs.runtime(&uuid),
            hubs: &dirs.hubs(),
            boot: boot.as_ref(),
            bridge_helper: bridge_helper.as_deref(),
            usb_ports: &usb_ports,
        };
        let mut argv = vec![which(&qemu::binary(&machine.arch))?.to_string_lossy().into_owned()];
        argv.extend(qemu::args(&machine, &host));
        if machine.hardware.tpm {
            self.shared.start_tpm(&machine).await?;
        }
        if let Err(error) = self.shared.start_folders(&machine).await {
            self.shared.stop_helpers(&machine).await;
            return Err(error);
        }
        if let Err(error) = unit::start(&self.shared.conn, &unit::name(&uuid), &format!("QVirt machine {}", machine.name), &argv).await {
            // The unit was not there a moment ago, so it is not some other start's: only what was
            // started for it is left to stop.
            self.shared.stop_helpers(&machine).await;
            return Err(failed(format!("systemd did not start {}: {error}", unit::name(&uuid))));
        }

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        let qmp = loop {
            let error = match tokio::time::timeout_at(deadline, Qmp::connect(&qmp_path)).await {
                Ok(Ok(qmp)) => break qmp,
                Ok(Err(error)) if tokio::time::Instant::now() < deadline => {
                    tracing::trace!("{error}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                Ok(Err(error)) => error,
                Err(_) => "no answer".to_owned(),
            };
            // A QEMU that is still starting would hold the unit and refuse the next Start; a
            // dead one has left it already.
            self.shared.stop_units(&machine).await;
            return Err(failed(format!(
                "QEMU did not open its monitor ({error}); see journalctl --user -u {}",
                unit::name(&uuid)
            )));
        };
        // The guest waits: it finds each drive as it would with an image QEMU opened itself, and
        // a saved state goes on reading the image it had.
        for (index, image) in opened {
            let id = qemu::cd_id(&machine.cds, index);
            if let Err(error) = insert_image(&qmp, &id, Medium::Opened(image)).await {
                self.shared.stop_units(&machine).await;
                return Err(failed(format!("the image of CD drive {} did not go in: {error}", index + 1)));
            }
        }
        if host.incoming {
            if let Err(error) = load_state(&qmp, &saved).await {
                self.shared.stop_units(&machine).await;
                // The state holds what virtiofsd keeps of each folder, in a form of its own.
                let hint = if machine.folders.is_empty() { "" } else { ". virtiofsd may have been updated since: a state with shared folders does not load in every other version of it" };
                return Err(failed(format!(
                    "the saved state did not load ({error}) and is kept; see journalctl --user -u {}; discard it to boot the machine afresh{hint}",
                    unit::name(&uuid)
                )));
            }
            // The state is in QEMU whole: from here on a daemon that finds it takes it over.
            self.shared.started(&uuid);
            // The guest goes on from the state, so the state becomes history: loading it again
            // would set the guest back against a disk that has moved on. It goes before the
            // guest runs; a state that cannot go keeps the guest from running.
            if let Err(error) = std::fs::remove_file(&saved) {
                self.shared.stop_units(&machine).await;
                return Err(failed(format!("cannot remove {}: {error}", saved.display())));
            }
            remove_beside_state(dirs, &uuid);
            // Starting a machine means it runs, whether or not it was paused when saved.
            if let Err(error) = qmp.execute("cont", None).await {
                tracing::warn!("machine {} restored, but stays paused: {error}", machine.name);
            }
            crate::usb::remove_stand_ins(&qmp, &usb_ports).await;
            tracing::info!("machine {} restored, kvm {}", machine.name, host.kvm);
        } else {
            if !host.handed.is_empty()
                && let Err(error) = qmp.execute("cont", None).await
            {
                self.shared.stop_units(&machine).await;
                return Err(failed(format!("the machine did not begin to run: {error}")));
            }
            self.shared.started(&uuid);
            tracing::info!("machine {} started, kvm {}", machine.name, host.kvm);
        }
        // QEMU has no option for a card without its cable; the cable comes out at once. A
        // restored card has the cable it was saved with, which may have changed since: every
        // card of a restored machine gets the one it has now.
        for (index, card) in machine.networks.iter().enumerate().filter(|(_, card)| host.incoming || !card.link) {
            let set = qmp.execute("set_link", Some(json!({ "name": qemu::netdev_id(index), "up": card.link }))).await;
            if let Err(error) = set {
                tracing::warn!("the cable of card {} of {} is not set: {error}", index + 1, machine.name);
            }
        }
        self.shared.attach(uuid.clone(), qmp).await;
        if host.incoming {
            self.shared.set_guest_time(uuid);
        }
        Ok(())
    }

    fn load(&self, uuid: &str) -> fdo::Result<Machine> {
        // A uuid and nothing else, so it cannot point outside the machines directory.
        uuid::Uuid::parse_str(uuid).map_err(|_| failed("not a machine uuid"))?;
        self.shared.dirs.load(uuid).map_err(failed)
    }

    /// Does what `UpdateMachine` checked: to the images, the machine's files and a running QEMU,
    /// then writes `machine.toml`. Every step goes into `undo` as it is taken.
    async fn apply(&self, machine: &mut Machine, uuid: &str, applied: Applied<'_>, live: Option<&Qmp>, undo: &mut Undo) -> fdo::Result<()> {
        let dir = self.shared.dirs.machine(uuid);
        for disk in applied.planned.into_iter().flatten() {
            let path = disk.disk.path(&dir);
            if let Some(gib) = disk.make {
                // A new name never names a file that is there, so whatever is there is this one's.
                undo.made.push(path.clone());
                make_disk(&path, gib).await?;
                tracing::info!("disk {} made for {} with {gib} GiB", path.display(), machine.name);
            }
            // A grown image stays grown: its size is not in the file.
            if let Some(size) = disk.grow {
                let size = size.to_string();
                run(&which("qemu-img")?, &[
                    OsStr::new("resize"),
                    OsStr::new("-q"),
                    OsStr::new("-f"),
                    OsStr::new(disk.disk.format.as_str()),
                    path.as_os_str(),
                    OsStr::new(&size),
                ])
                .await?;
            }
        }
        if let Some(uefi) = applied.new_vars {
            undo.made.push(dir.join(machine::EFIVARS));
            create_efivars(&dir, uefi).await?;
        }
        // Turning the TPM off leaves its directory: the keys in it are the guest's.
        if applied.hardware.tpm && !dir.join(machine::TPM_STATE).exists() {
            create_tpm_state(&dir)?;
        }
        machine.hardware = applied.hardware;
        if let Some(qmp) = live {
            for (index, (was, cd)) in machine.cds.iter().zip(&applied.cds).enumerate() {
                if was.iso != cd.iso && !cd.drivers {
                    let id = qemu::cd_id(&applied.cds, index);
                    change_medium(&self.shared.dirs, qmp, &id, cd.iso.as_deref()).await.map_err(failed)?;
                    undo.media.push((id, was.iso.clone()));
                }
            }
        }
        machine.disks = applied.disks;
        machine.cds = applied.cds;
        if let Some(cards) = applied.cards
            && cards != machine.networks
        {
            let before = std::mem::replace(&mut machine.networks, cards);
            machine.to_toml().map_err(|error| failed(format!("the machine cannot be written: {error}")))?;
            if let Some(qmp) = live {
                for (index, (old, new)) in before.iter().zip(&machine.networks).enumerate() {
                    let capture = self.shared.dirs.capture(uuid, index);
                    // A card that fails half-way sets itself back; the cards before it are undone.
                    apply_network(qmp, index, old, new, &capture).await.map_err(failed)?;
                    undo.cards.push((index, old.clone(), new.clone()));
                }
            }
        }
        self.shared.dirs.save(machine).map_err(failed)
    }
}

/// What `UpdateMachine` applies once everything is checked.
struct Applied<'a> {
    planned: Option<&'a [PlannedDisk]>,
    /// The UEFI variables to make, for a machine that boots UEFI from now on.
    new_vars: Option<&'a firmware::Uefi>,
    hardware: Hardware,
    disks: Vec<Disk>,
    cds: Vec<Cd>,
    cards: Option<Vec<Network>>,
}

/// What `UpdateMachine` did before a later step failed: the file still says the machine as it
/// was, so the images it made go and a running QEMU is set back.
#[derive(Default)]
struct Undo {
    /// Files made for the machine: new disks, the UEFI variables.
    made: Vec<PathBuf>,
    /// The CD drives of a running QEMU given another image, with the image each held.
    media: Vec<(String, Option<PathBuf>)>,
    /// The cards a running QEMU took changes of: index, as the card was, as it is now.
    cards: Vec<(usize, Network, Network)>,
}

impl Undo {
    /// Undoes what it holds, last first. What cannot be undone is logged: the error the caller
    /// returns is the step that failed.
    async fn run(self, live: Option<&Qmp>, dirs: &Dirs, uuid: &str) {
        if let Some(qmp) = live {
            for (index, was, now) in self.cards.into_iter().rev() {
                if let Err(error) = apply_network(qmp, index, &now, &was, &dirs.capture(uuid, index)).await {
                    tracing::error!("card {} of {uuid} not set back: {error}", index + 1);
                }
            }
            for (id, iso) in self.media.into_iter().rev() {
                if let Err(error) = change_medium(dirs, qmp, &id, iso.as_deref()).await {
                    tracing::error!("drive {id} of {uuid} not set back: {error}");
                }
            }
        }
        for path in self.made {
            if let Err(error) = std::fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::error!("cannot remove {}: {error}", path.display());
            }
        }
    }
}

/// The hardware values of a request as the bus carries them: the strings of
/// `qvirt_lib::hardware`.
#[derive(Clone, Copy)]
struct HardwareFields<'a> {
    firmware: Option<&'a String>,
    disk_bus: Option<&'a String>,
    nic: Option<&'a String>,
    video: Option<&'a String>,
    usb: Option<&'a String>,
    tpm: Option<bool>,
    drivers: Option<bool>,
    clock: Option<&'a String>,
    hyperv: Option<bool>,
}

impl<'a> From<&'a CreateOptions> for HardwareFields<'a> {
    fn from(options: &'a CreateOptions) -> Self {
        Self {
            firmware: options.firmware.as_ref(),
            disk_bus: options.disk_bus.as_ref(),
            nic: options.nic.as_ref(),
            video: options.video.as_ref(),
            usb: options.usb.as_ref(),
            tpm: options.tpm,
            drivers: options.drivers,
            clock: None,
            hyperv: None,
        }
    }
}

impl<'a> From<&'a MachineChanges> for HardwareFields<'a> {
    fn from(changes: &'a MachineChanges) -> Self {
        Self {
            firmware: changes.firmware.as_ref(),
            disk_bus: changes.disk_bus.as_ref(),
            nic: changes.nic.as_ref(),
            video: changes.video.as_ref(),
            usb: changes.usb.as_ref(),
            tpm: changes.tpm,
            // The CD drives say it.
            drivers: None,
            clock: changes.clock.as_ref(),
            hyperv: changes.hyperv,
        }
    }
}

/// `base` with the request's hardware laid over it: a template's for a new machine, the
/// machine's own for a change.
fn hardware_of(base: Hardware, fields: HardwareFields<'_>) -> fdo::Result<Hardware> {
    fn pick<T>(text: Option<&String>, parse: fn(&str) -> Option<T>, what: &str, default: T) -> fdo::Result<T> {
        match text {
            None => Ok(default),
            Some(text) => parse(text).ok_or_else(|| failed(format!("unknown {what} '{text}'"))),
        }
    }
    let hardware = Hardware {
        arch: base.arch,
        board: base.board,
        firmware: pick(fields.firmware, Boot::parse, "firmware", base.firmware)?,
        disk_bus: pick(fields.disk_bus, DiskBus::parse, "disk bus", base.disk_bus)?,
        nic: pick(fields.nic, Nic::parse, "network card", base.nic)?,
        video: pick(fields.video, Video::parse, "video", base.video)?,
        usb: pick(fields.usb, Usb::parse, "USB controller", base.usb)?,
        tpm: fields.tpm.unwrap_or(base.tpm),
        drivers: fields.drivers.unwrap_or(base.drivers),
        clock: pick(fields.clock, Clock::parse, "clock", base.clock)?,
        hyperv: fields.hyperv.unwrap_or(base.hyperv),
    };
    match hardware.conflict() {
        Some(Conflict::UefiWithIde) => Err(failed(
            "UEFI needs a SATA or VirtIO disk: an IDE disk makes an i440FX machine, which boots BIOS",
        )),
        Some(Conflict::NotOnArm) => Err(failed(
            "an ARM machine boots UEFI without Secure Boot and takes VirtIO disks and video, USB 3, no TPM and no Hyper-V",
        )),
        Some(Conflict::Board) => Err(failed(
            "a board has its own hardware, an SD card, its screen, USB and USB Ethernet: of it only the clock changes, and an SD card is a board's alone",
        )),
        None => Ok(hardware),
    }
}

/// Whether a machine in `state` takes `changes`: a stopped one takes everything, one with a QEMU
/// its name, group, icon and what changes on the fly in its CD drives and network cards, a saved
/// one less still - its state belongs to its hardware and to the images in its drives. What
/// changes in the drives and the cards is decided once they are read.
fn allowed(state: State, changes: &MachineChanges) -> Result<(), &'static str> {
    match state {
        State::Running | State::Paused if changes.needs_stopped() => {
            Err("the machine is running: stop it to change its memory, processors, disks, hardware or shared folders")
        }
        State::Saved if changes.needs_stopped() => {
            Err("the machine has a saved state: start it or discard the state first")
        }
        _ => Ok(()),
    }
}

/// The machine's own model stays unnamed in a card, so the card follows `[hardware]`. A card
/// named the model the machine had before this change because it followed it: it follows the
/// new one, as it would without the card in the change.
fn follow_machine_model(cards: &mut [Network], before: Nic, now: Nic) {
    for card in cards {
        if card.nic == Some(before) || card.nic == Some(now) {
            card.nic = None;
        }
    }
}

/// The cards `UpdateMachine` was given, as `machine.toml` keeps them, checked one by one and
/// together.
fn cards_of(infos: &[NetworkInfo], uuid: &str) -> fdo::Result<Vec<Network>> {
    let cards = infos
        .iter()
        .enumerate()
        .map(|(index, info)| info.to_card(uuid, index).map_err(|error| failed(format!("card {}: {error}", index + 1))))
        .collect::<fdo::Result<Vec<Network>>>()?;
    network::check_cards(&cards, uuid).map_err(failed)?;
    Ok(cards)
}

/// Whether a machine with a QEMU, or with a saved state, takes the cards `after`: the same cards,
/// differing only in what QEMU takes while it runs - the forwards, the cable, the recording.
fn only_live_changes(before: &[Network], after: &[Network]) -> Result<(), &'static str> {
    let fixed = |card: &Network| Network {
        forwards: Vec::new(),
        link: true,
        capture: false,
        ..card.clone()
    };
    if before.len() == after.len() && before.iter().zip(after).all(|(old, new)| fixed(old) == fixed(new)) {
        Ok(())
    } else {
        Err("stop the machine to add or remove a network card or to change its mode, addresses, MAC address, model or boot place")
    }
}

/// Gives a running QEMU what of card `index` may change while it runs: the forwards, the cable and
/// the recording. The rest only changes with the machine stopped (`only_live_changes`). A step that
/// fails takes back the ones before it, so the card is either changed or as it was.
async fn apply_network(qmp: &Qmp, index: usize, before: &Network, after: &Network, capture: &Path) -> Result<(), String> {
    let mut taken = Vec::new();
    let result = change_card(qmp, index, before, after, capture, &mut taken).await;
    if result.is_err() {
        let netdev = qemu::netdev_id(index);
        for step in taken.into_iter().rev() {
            let undone = match step {
                CardStep::Removed(forward) => add_forward(qmp, &netdev, &forward).await,
                CardStep::Added(forward) => remove_forward(qmp, &netdev, &forward).await,
                CardStep::Link(up) => set_link(qmp, &netdev, !up).await,
                CardStep::Capture(on) => set_capture(qmp, index, capture, !on).await,
            };
            if let Err(error) = undone {
                tracing::error!("card {} not set back: {error}", index + 1);
            }
        }
    }
    result
}

/// A step `change_card` took, to be taken back.
enum CardStep {
    Removed(Forward),
    Added(Forward),
    /// The cable put in (true) or taken out.
    Link(bool),
    /// The recording begun (true) or ended.
    Capture(bool),
}

async fn change_card(
    qmp: &Qmp,
    index: usize,
    before: &Network,
    after: &Network,
    capture: &Path,
    taken: &mut Vec<CardStep>,
) -> Result<(), String> {
    let netdev = qemu::netdev_id(index);
    if after.mode == Mode::Nat && after.forwards != before.forwards {
        let gone: Vec<&Forward> = before.forwards.iter().filter(|forward| !after.forwards.contains(forward)).collect();
        let new: Vec<&Forward> = after.forwards.iter().filter(|forward| !before.forwards.contains(forward)).collect();
        // Every new host port is tried before any rule goes, save one a going rule holds.
        for forward in new.iter().filter(|forward| !gone.iter().any(|old| old.clashes(forward))) {
            port_free(&forward.protocol, &forward.host_addr, forward.host_port)?;
        }
        // Away first: a rule that only changes its guest port keeps its host port.
        for forward in gone {
            remove_forward(qmp, &netdev, forward).await?;
            taken.push(CardStep::Removed(forward.clone()));
        }
        for forward in new {
            add_forward(qmp, &netdev, forward).await?;
            taken.push(CardStep::Added(forward.clone()));
        }
    }
    if after.link != before.link {
        set_link(qmp, &netdev, after.link).await?;
        taken.push(CardStep::Link(after.link));
    }
    if after.capture != before.capture {
        set_capture(qmp, index, capture, after.capture).await?;
        taken.push(CardStep::Capture(after.capture));
    }
    Ok(())
}

async fn add_forward(qmp: &Qmp, netdev: &str, forward: &Forward) -> Result<(), String> {
    port_free(&forward.protocol, &forward.host_addr, forward.host_port)?;
    let said = monitor(qmp, &format!("hostfwd_add {netdev} {}", forward.hostfwd())).await?;
    if said.trim().is_empty() { Ok(()) } else { Err(said.trim().to_owned()) }
}

/// Removes a rule; one that is not there is what is wanted, and only logged.
async fn remove_forward(qmp: &Qmp, netdev: &str, forward: &Forward) -> Result<(), String> {
    let said = monitor(qmp, &format!("hostfwd_remove {netdev} {}", forward.host_side())).await?;
    if said.contains("not found") {
        tracing::warn!("{}", said.trim());
    }
    Ok(())
}

async fn set_link(qmp: &Qmp, netdev: &str, up: bool) -> Result<(), String> {
    qmp.execute("set_link", Some(json!({ "name": netdev, "up": up }))).await.map(drop)
}

async fn set_capture(qmp: &Qmp, index: usize, capture: &Path, on: bool) -> Result<(), String> {
    let id = qemu::capture_id(index);
    let done = if on {
        qmp.execute(
            "object-add",
            Some(json!({
                "qom-type": "filter-dump",
                "id": id,
                "netdev": qemu::netdev_id(index),
                "file": capture.to_string_lossy(),
            })),
        )
        .await
    } else {
        qmp.execute("object-del", Some(json!({ "id": id }))).await
    };
    done.map(drop)
}

/// A command of QEMU's human monitor, for what QMP has no command of its own; its output is what
/// the monitor would print.
async fn monitor(qmp: &Qmp, line: &str) -> Result<String, String> {
    let said = qmp.execute("human-monitor-command", Some(json!({ "command-line": line }))).await?;
    Ok(said.as_str().unwrap_or_default().to_owned())
}

/// Whether a host port can be listened on: a taken one, or a privileged one, would leave QEMU
/// refusing the rule with no more than a line in its journal.
fn port_free(protocol: &str, addr: &str, port: u16) -> Result<(), String> {
    let address = (addr, port);
    let bound = if protocol == "udp" {
        std::net::UdpSocket::bind(address).map(drop)
    } else {
        std::net::TcpListener::bind(address).map(drop)
    };
    bound.map_err(|error| format!("cannot listen on {protocol} port {port} of {addr}: {error}"))
}

/// The icon a machine wears: its own, or its template's for a machine made before there were
/// icons or whose icon has left the list (`distributor-logo`, the host's logo, which Alpine,
/// Armbian and other Linux machines wore), or a computer.
fn icon_of(machine: &Machine) -> String {
    if icons::known(&machine.icon) {
        return machine.icon.clone();
    }
    template::find(&machine.os).map_or(icons::FALLBACK, |template| template.icon).to_owned()
}

fn normalize_group(group: &str) -> fdo::Result<String> {
    qvirt_lib::group::normalize(group).map_err(|error| match error {
        qvirt_lib::group::Error::Control => failed("the group has a control character"),
        qvirt_lib::group::Error::TooLong => failed(format!(
            "the group name is longer than {} characters",
            qvirt_lib::group::MAX_LENGTH
        )),
    })
}

/// A disk as `UpdateMachine` is to leave it, and what is done to its image first.
struct PlannedDisk {
    disk: Disk,
    /// A new image is made with this many GiB.
    make: Option<u64>,
    /// The image grows to this many bytes.
    grow: Option<u64>,
}

/// The disks `UpdateMachine` was given: the machine's own by their paths, new ones to make,
/// images the machine is given, whose format `qemu-img` finds. `machines` are all of them, with
/// the folders they are to have. Nothing is done to an image yet.
async fn plan_disks(dirs: &Dirs, machine: &Machine, infos: &[DiskInfo], machines: &[Machine]) -> fdo::Result<Vec<PlannedDisk>> {
    const MAX_GIB: u64 = 65536;
    let dir = dirs.machine(&machine.uuid);
    let written = guard::written(machines);
    let mut planned: Vec<PlannedDisk> = Vec::new();
    for (index, info) in infos.iter().enumerate() {
        let number = index + 1;
        let bus = DiskBus::parse(&info.bus).ok_or_else(|| failed(format!("unknown disk bus '{}'", info.bus)))?;
        if info.file.is_empty() {
            let gib = info.size.div_ceil(GIB);
            if !(1..=MAX_GIB).contains(&gib) {
                return Err(failed(format!("disk {number}: a new disk has 1 to {MAX_GIB} GiB")));
            }
            let taken: Vec<Disk> = machine.disks.iter().cloned().chain(planned.iter().map(|disk| disk.disk.clone())).collect();
            let disk = Disk { file: machine::new_disk_file(&dir, &taken), format: Format::Qcow2, bus: Some(bus), read_only: info.read_only, boot: info.boot };
            planned.push(PlannedDisk { disk, make: Some(gib), grow: None });
            continue;
        }
        let path = PathBuf::from(&info.file);
        if let Some(kept) = machine.disks.iter().find(|disk| disk.path(&dir) == path) {
            // A size that cannot be read is no size to compare with, and a size of 0 none to
            // change to: the disk stays as it is.
            let (now, _) = disk_sizes(&path, kept.format).await;
            let grow = if now > 0 && info.size > now {
                if !kept.format.grows() {
                    return Err(failed(format!("disk {number}: a {} image does not grow", kept.format.as_str())));
                }
                if info.size > MAX_GIB * GIB {
                    return Err(failed(format!("disk {number}: a disk has {MAX_GIB} GiB at most")));
                }
                Some(if bus == DiskBus::Sd { storage::sd_size(info.size) } else { info.size })
            } else if now > 0 && info.size > 0 && info.size < now {
                return Err(failed(format!("disk {number} only grows: it has {} GiB", now / GIB)));
            } else {
                None
            };
            let disk = Disk { bus: Some(bus), read_only: info.read_only, boot: info.boot, ..kept.clone() };
            planned.push(PlannedDisk { disk, make: None, grow });
            continue;
        }
        if !path.is_absolute() || !path.is_file() {
            return Err(failed(format!("{} is not a file", path.display())));
        }
        guard::file(&path, &written).map_err(failed)?;
        // Any file in another machine's directory is that machine's, a disk it left out too:
        // deleting that machine deletes its directory.
        let real = path.canonicalize().map_err(|error| failed(format!("cannot read {}: {error}", path.display())))?;
        for other in machines {
            let other_dir = dirs.machine(&other.uuid);
            if other.disks.iter().any(|disk| swap::same(&disk.path(&other_dir), &path)) {
                return Err(failed(format!("{} is a disk of {}", path.display(), other.name)));
            }
            if other.uuid != machine.uuid && other_dir.canonicalize().is_ok_and(|other_dir| real.starts_with(other_dir)) {
                return Err(failed(format!("{} lies in the directory of {}, which goes with that machine", path.display(), other.name)));
            }
        }
        // A guest could write an installation image given as a disk; it goes into a CD drive.
        if qvirt_lib::iso::volume_label(&path).is_some() {
            return Err(failed(format!("{} is an ISO image: put it into a CD drive", path.display())));
        }
        let format = image_format(&path).await?;
        // An image in the machine's own directory, one of its disks left out before, is its own.
        let file = match path.file_name() {
            Some(name) if path.parent() == Some(dir.as_path()) => PathBuf::from(name),
            _ => path,
        };
        planned.push(PlannedDisk { disk: Disk { file, format, bus: Some(bus), read_only: info.read_only, boot: info.boot }, make: None, grow: None });
    }
    Ok(planned)
}

/// The format `qemu-img info` finds an image in, for an image that stands alone. Without `-U`:
/// an image another program holds open for writing is refused here rather than at the start.
async fn image_format(path: &Path) -> fdo::Result<Format> {
    lone_image(path, &[]).await
}

/// Refuses a disk of `machine` whose image reads another file: each was checked when it was given,
/// and its file may have been replaced since. An image QVirt made is not asked about, nor a raw
/// one: it is the guest's from end to end and names nothing. `-U`: whether another program has the
/// image open is QEMU's to say.
async fn lone_images(machine: &Machine, dir: &Path) -> fdo::Result<()> {
    for disk in machine.disks.iter().filter(|disk| !disk.own() && disk.format != Format::Raw) {
        lone_image(&disk.path(dir), &["-U", "-f", disk.format.as_str()]).await?;
    }
    Ok(())
}

/// The format `qemu-img info`, with `options`, finds the image `path` in; refused when the image
/// reads another file.
async fn lone_image(path: &Path, options: &[&str]) -> fdo::Result<Format> {
    let mut args = vec![OsStr::new("info"), OsStr::new("--output=json")];
    args.extend(options.iter().map(OsStr::new));
    args.push(path.as_os_str());
    let info = ask(&which("qemu-img")?, &args, IMAGE_ANSWER).await?;
    let info = serde_json::from_str::<serde_json::Value>(&info)
        .map_err(|error| failed(format!("{}: qemu-img said no JSON: {error}", path.display())))?;
    let (format, extents) = image_of(&info).map_err(|error| failed(format!("{}: {error}", path.display())))?;
    // A VMware disk in several files keeps them beside its descriptor; one anywhere else is a
    // file of the host the guest would read.
    let home = path.canonicalize().ok().and_then(|path| path.parent().map(Path::to_path_buf));
    for extent in extents {
        let at = Path::new(&extent).canonicalize().ok().and_then(|extent| extent.parent().map(Path::to_path_buf));
        if at.is_none() || at != home {
            return Err(failed(format!("{}: its part {extent} is not beside it", path.display())));
        }
    }
    Ok(format)
}

/// The format of an image from what `qemu-img info` says of it, and the files of its parts (a
/// `VMware` disk's extents). An image that reads another file - a backing file, a data file - is
/// refused: a guest given it would read whatever file of the host its header names.
fn image_of(info: &serde_json::Value) -> Result<(Format, Vec<String>), String> {
    let text = |value: Option<&serde_json::Value>| value.and_then(serde_json::Value::as_str).map(str::to_owned);
    let format = text(info.get("format")).unwrap_or_default();
    let format = Format::parse(&format).ok_or_else(|| format!("an image in {format} format, which a machine does not take"))?;
    if let Some(backing) = text(info.get("full-backing-filename")).or_else(|| text(info.get("backing-filename"))) {
        return Err(format!("it reads another file, {backing}: a machine takes an image that stands alone"));
    }
    let data = info.get("format-specific").and_then(|specific| specific.get("data"));
    if let Some(file) = text(data.and_then(|data| data.get("data-file"))) {
        return Err(format!("its data is in another file, {file}: a machine takes an image that stands alone"));
    }
    let extents = data
        .and_then(|data| data.get("extents"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|extent| text(extent.get("filename")))
        .collect();
    Ok((format, extents))
}

/// The format of the disk `member` of `archive`: a sparse VMDK (VirtualBox's and `VMware`'s
/// appliances have streamOptimized ones) of one extent, itself, which reads no other file.
async fn member_format(archive: &appliance::Archive, member: &qvirt_lib::ova::Member) -> fdo::Result<Format> {
    archive.sparse_vmdk(member).map_err(failed)?;
    let name = appliance::qemu_name(&archive.path(), member);
    let args = [OsStr::new("info"), OsStr::new("--output=json"), OsStr::new("-f"), OsStr::new("vmdk"), name.as_os_str()];
    let info = ask(&which("qemu-img")?, &args, IMAGE_ANSWER).await.map_err(|error| failed(format!("{}: {}", member.name, said(error))))?;
    let info = serde_json::from_str::<serde_json::Value>(&info).map_err(|error| failed(format!("{}: qemu-img said no JSON: {error}", member.name)))?;
    let (format, extents) = image_of(&info).map_err(|error| failed(format!("{}: {error}", member.name)))?;
    if extents.len() != 1 || !extents[0].starts_with("json:") {
        return Err(failed(appliance::not_alone(&member.name)));
    }
    Ok(format)
}

/// What the qcow2 copy of the image `name` of `format` takes, as `qemu-img measure` reckons it.
async fn copy_size(name: &Path, format: Format) -> fdo::Result<u64> {
    let args = [
        OsStr::new("measure"),
        OsStr::new("--output=json"),
        OsStr::new("-f"),
        OsStr::new(format.as_str()),
        OsStr::new("-O"),
        OsStr::new("qcow2"),
        name.as_os_str(),
    ];
    let measure = ask(&which("qemu-img")?, &args, MEASURE_ANSWER).await?;
    serde_json::from_str::<serde_json::Value>(&measure)
        .ok()
        .and_then(|info| info.get("required").and_then(serde_json::Value::as_u64))
        .ok_or_else(|| failed(format!("qemu-img did not say what the copy of {} takes", name.display())))
}

/// Makes an empty qcow2 disk of `gib` GiB.
async fn make_disk(path: &Path, gib: u64) -> fdo::Result<()> {
    let size = format!("{gib}G");
    run(&which("qemu-img")?, &[
        OsStr::new("create"),
        OsStr::new("-q"),
        OsStr::new("-f"),
        OsStr::new("qcow2"),
        path.as_os_str(),
        OsStr::new(&size),
    ])
    .await
    .map(|_| ())
}

/// A board's network cards are its USB Ethernet adapters: none has a model of its own.
fn board_cards(board: Board, cards: &[Network]) -> fdo::Result<()> {
    if board != Board::Generic && cards.iter().any(|card| card.nic.is_some()) {
        return Err(failed("a board's network cards are USB Ethernet adapters, of no model to choose"));
    }
    Ok(())
}

/// What importing `path`, an absolute path, makes: the plan of a VirtualBox machine of its
/// settings file, or of an appliance (`.ova`, `.ovf`) with its manifest's sums. With `bridges`
/// false its bridged cards come on NAT instead of joining the host's bridges. Neither the file
/// nor a disk of it may lie in a folder a guest of `machines` writes in: the file says what else
/// is read. Its shared folders are what [`guard::import`] lets come beside those machines.
pub(crate) fn read_import(path: &Path, bridges: bool, machines: &[Machine], dirs: &Dirs) -> fdo::Result<appliance::Import> {
    // Far more than any machine's settings file.
    const MAX_SIZE: u64 = 16 << 20;
    if !path.is_absolute() || !path.is_file() {
        return Err(failed(format!("{} is not a file", path.display())));
    }
    let written = guard::written(machines);
    guard::file(path, &written).map_err(failed)?;
    // The files it names are beside it, not beside a link to it.
    let real = path.canonicalize().map_err(|error| failed(format!("cannot read {}: {error}", path.display())))?;
    let path = if real.extension() == path.extension() { &real } else { path };
    let mut import = if qvirt_lib::ova::is_appliance(path) {
        appliance::read(path).map_err(failed)?
    } else {
        if std::fs::metadata(path).map_or(0, |meta| meta.len()) > MAX_SIZE {
            return Err(failed(format!("{} is no VirtualBox machine: it is too large", path.display())));
        }
        let xml = std::fs::read_to_string(path).map_err(|error| failed(format!("cannot read {}: {error}", path.display())))?;
        let dir = path.parent().unwrap_or(Path::new("/"));
        let plan = vbox::plan(&xml, dir).map_err(failed)?;
        appliance::Import { plan, appliance: false, archive: None, descriptor: None, disks: Vec::new() }
    };
    let plan = &mut import.plan;
    for disk in &plan.disks {
        guard::file(&disk.path, &written).map_err(failed)?;
    }
    guard::import(plan, machines, dirs);
    if !bridges {
        vbox::drop_bridges(plan);
        return Ok(import);
    }
    // A card bridged to a device of the host joins the bridge that device is, or is a port of,
    // when the ACL file allows it; an ACL file this user cannot read is left to the helper.
    let bridges = crate::bridge::host_bridges();
    vbox::resolve_bridges(plan, |device| {
        crate::bridge::bridge_for(device).filter(|bridge| {
            !bridges.acl_read || bridges.bridges.iter().any(|known| &known.name == bridge && known.allowed)
        })
    });
    Ok(import)
}

/// A process of this user that has `path` open, by its descriptors in `/proc`: VirtualBox runs
/// a machine in a process of the user who owns it.
fn opened_by(path: &Path) -> Option<u32> {
    let target = path.canonicalize().ok()?;
    let own = std::process::id();
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        if pid == own {
            return None;
        }
        let fds = std::fs::read_dir(entry.path().join("fd")).ok()?;
        fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|link| link == target)).then_some(pid)
    })
}

/// What a board has and nothing else, for a refusal.
fn board_size(board: Board) -> String {
    let (memory_mib, cpus) = board.size().unwrap_or_default();
    format!("a {} has {} GiB of memory and {cpus} processors, and no other", board.as_str(), memory_mib / 1024)
}

/// What the file system holding `path`, or its nearest ancestor there is, has free for this
/// user, in bytes; none to be read is no limit.
fn free_space(path: &Path) -> u64 {
    path.ancestors()
        .find_map(|path| rustix::fs::statvfs(path).ok())
        .map_or(u64::MAX, |stat| stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// A board's SD card of `size` bytes, `used` of them taken on the host, grows to its whole size
/// as its guest writes it: QEMU writes every block the guest erases. The rest must be free in
/// `dir`, which has `free` bytes, or the host's disk fills up under the guest.
fn sd_room(size: u64, used: u64, free: u64, dir: &Path) -> fdo::Result<()> {
    let need = size.saturating_sub(used);
    if need > free {
        return Err(failed(format!(
            "the SD card of {} GiB takes {} GiB more on the host as its guest writes it, and {} has {} GiB free",
            size.div_ceil(GIB),
            need.div_ceil(GIB),
            dir.display(),
            free / GIB
        )));
    }
    Ok(())
}

/// What making a disk of an image leaves free where the disk goes: running guests and the user's
/// other programs write there too.
const SPARE: u64 = GIB;
/// How often the room for a conversion is looked at. No disk takes [`SPARE`] in this time.
const ROOM_LOOK: Duration = Duration::from_millis(100);

/// Whether [`SPARE`] stays free of what was free `before`, `written` bytes later, when the file
/// system says `free`: it may count the last writes only later.
fn roomy(before: u64, written: u64, free: u64) -> bool {
    before.saturating_sub(written).min(free) >= SPARE
}

/// The refusal of the system image `image`, whose disk `to` has no room.
fn no_room(image: &Path, to: &Path) -> fdo::Error {
    let dir = to.parent().unwrap_or(to);
    failed(format!("the disk made of {} does not fit: {} would have less than {} GiB free", image.display(), dir.display(), SPARE / GIB))
}

/// Unpacks the `.xz` file `image` into `part`. Its size unpacked is known only once it is, and a
/// small file may hold terabytes of zeros: it stops when the disk, which has `free` bytes free, is
/// not [`roomy`] any more.
async fn unpack(image: &Path, part: &Path, free: impl Fn() -> u64) -> fdo::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let cannot = |error: std::io::Error| failed(format!("cannot write {}: {error}", part.display()));
    let before = free();
    let mut target = tokio::fs::File::create(part).await.map_err(cannot)?;
    let mut child = Command::new(which("xz")?)
        .args([OsStr::new("-dc"), OsStr::new("--"), image.as_os_str()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| failed(format!("cannot run xz: {error}")))?;
    let mut stdout = child.stdout.take().ok_or_else(|| failed("no output of xz"))?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut written = 0;
    loop {
        let read = stdout.read(&mut buffer).await.map_err(|error| failed(format!("cannot read what xz unpacks: {error}")))?;
        if read == 0 {
            break;
        }
        written += read as u64;
        if !roomy(before, written, free()) {
            return Err(no_room(image, part));
        }
        target.write_all(&buffer[..read]).await.map_err(cannot)?;
    }
    target.flush().await.map_err(cannot)?;
    let output = child.wait_with_output().await.map_err(|error| failed(format!("xz did not end: {error}")))?;
    if !output.status.success() {
        return Err(failed(format!("xz did not unpack {}: {}", image.display(), String::from_utf8_lossy(&output.stderr).trim())));
    }
    Ok(())
}

/// Makes the disk `to` of `format` out of the system image `image`, a disk image as `.img` or
/// `.img.xz`, at least `gib` GiB large: a board's SD card raw and a power of two in size, as
/// QEMU takes it, another disk qcow2.
async fn import_image(image: &Path, to: &Path, format: Format, gib: u64) -> fdo::Result<()> {
    let part = to.with_extension("part");
    let made = async {
        if image.extension() == Some(OsStr::new("xz")) {
            unpack(image, &part, || free_space(&part)).await?;
        } else {
            let (from, into) = (image.to_path_buf(), part.clone());
            tokio::task::spawn_blocking(move || std::fs::copy(from, into))
                .await
                .map_err(|error| failed(format!("cannot copy {}: {error}", image.display())))?
                .map_err(|error| failed(format!("cannot copy {}: {error}", image.display())))?;
        }
        if std::fs::metadata(&part).map_or(0, |meta| meta.len()) == 0 {
            return Err(failed(format!("{} holds no image", image.display())));
        }
        if qvirt_lib::iso::volume_label(&part).is_some() {
            return Err(failed(format!("{} is an ISO image: give it as the installation image", image.display())));
        }
        let source = image_format(&part).await?;
        let qemu_img = which("qemu-img")?;
        let size = gib * GIB;
        if format == Format::Raw {
            if source == Format::Raw {
                std::fs::rename(&part, to).map_err(|error| failed(format!("cannot rename {}: {error}", part.display())))?;
            } else {
                convert((image, &part), source, to, Format::Raw, || free_space(to)).await?;
            }
            let file = std::fs::OpenOptions::new().write(true).open(to).map_err(|error| failed(format!("cannot open {}: {error}", to.display())))?;
            let meta = file.metadata().map_err(|error| failed(format!("cannot read {}: {error}", to.display())))?;
            let card = storage::sd_size(meta.len().max(size));
            sd_room(card, meta.blocks() * 512, free_space(to), to.parent().unwrap_or(to))?;
            file.set_len(card).map_err(|error| failed(format!("cannot grow {}: {error}", to.display())))?;
        } else {
            convert((image, &part), source, to, Format::Qcow2, || free_space(to)).await?;
            let (now, _) = disk_sizes(to, Format::Qcow2).await;
            if now > 0 && size > now {
                let size = format!("{gib}G");
                run(&qemu_img, &[OsStr::new("resize"), OsStr::new("-q"), OsStr::new("-f"), OsStr::new("qcow2"), to.as_os_str(), OsStr::new(&size)]).await?;
            }
        }
        Ok(())
    }
    .await;
    let _ = std::fs::remove_file(&part);
    made
}

/// How long `qemu-img` gets to read an image's header: the disk may be slow or still asleep, but
/// a pipe among the parts the image names is never read.
const IMAGE_ANSWER: Duration = Duration::from_secs(30);
/// How long it gets to reckon a copy: it looks up where every piece of the disk lies.
const MEASURE_ANSWER: Duration = Duration::from_secs(300);
/// The least time between two `ImportProgress` signals.
const PROGRESS_STEP: Duration = Duration::from_millis(400);

/// Converts the disk `source` of an import, which QEMU reads by the name `from`, into a qcow2
/// image `to`, telling `report` how far it is, 0 to 1, as `qemu-img convert -p` prints it:
/// `(12.34/100%)` and a carriage return.
async fn convert_progress(qemu_img: &Path, source: &vbox::SourceDisk, from: &Path, to: &Path, mut report: impl FnMut(f64)) -> fdo::Result<()> {
    use tokio::io::AsyncReadExt;
    let mut child = Command::new(qemu_img)
        .args([OsStr::new("convert"), OsStr::new("-p"), OsStr::new("-f"), OsStr::new(source.format.as_str()), OsStr::new("-O"), OsStr::new("qcow2")])
        .args([from.as_os_str(), to.as_os_str()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| failed(format!("cannot run {}: {error}", qemu_img.display())))?;
    if let Some(mut stdout) = child.stdout.take() {
        let mut buffer = [0u8; 256];
        let mut line = Vec::new();
        while let Ok(read) = stdout.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            for byte in &buffer[..read] {
                if matches!(byte, b'\r' | b'\n') {
                    if let Some(fraction) = progress_of(&String::from_utf8_lossy(&line)) {
                        report(fraction);
                    }
                    line.clear();
                } else {
                    line.push(*byte);
                }
            }
        }
    }
    let output = child.wait_with_output().await.map_err(|error| failed(format!("qemu-img did not end: {error}")))?;
    if !output.status.success() {
        return Err(failed(format!(
            "qemu-img did not copy {}: {}",
            source.shown().display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

/// The fraction `qemu-img convert -p` prints in a line, `    (12.34/100%)`.
fn progress_of(line: &str) -> Option<f64> {
    let inner = line.trim().strip_prefix('(')?.strip_suffix("/100%)")?;
    inner.trim().parse::<f64>().ok().map(|percent| percent / 100.0)
}

/// Converts the system image `image`, copied or unpacked into `from`, of format `source` into `to`
/// of format `target`. What `to` takes may be many times what `from` does: the conversion stops as
/// [`unpack`] does.
async fn convert((image, from): (&Path, &Path), source: Format, to: &Path, target: Format, free: impl Fn() -> u64) -> fdo::Result<()> {
    let qemu_img = which("qemu-img")?;
    let before = free();
    let converted = Command::new(&qemu_img)
        .args(["convert", "-q", "-f", source.as_str(), "-O", target.as_str()])
        .args([from, to])
        .kill_on_drop(true)
        .output();
    let mut converted = std::pin::pin!(converted);
    loop {
        if let Ok(output) = tokio::time::timeout(ROOM_LOOK, &mut converted).await {
            return printed(&qemu_img, output).map(drop);
        }
        let written = std::fs::metadata(to).map_or(0, |meta| meta.blocks() * 512);
        if !roomy(before, written, free()) {
            return Err(no_room(image, to));
        }
    }
}

/// Puts `iso` into the running machine's CD drive `id`, or takes the image out.
async fn change_medium(dirs: &Dirs, qmp: &Qmp, id: &str, iso: Option<&Path>) -> Result<(), String> {
    let medium = match iso {
        None => Medium::None,
        Some(path) => match guard::image(path, &guard::written(&dirs.load_all()))? {
            Some(image) => Medium::Opened(image),
            None => Medium::Path(path),
        },
    };
    insert_image(qmp, id, medium).await
}

/// What goes into a CD drive.
enum Medium<'a> {
    None,
    /// An image QEMU opens.
    Path(&'a Path),
    /// An image opened here, of a folder a guest writes in: see [`guard::image`].
    Opened(OwnedFd),
}

/// Puts `medium` into CD drive `id` of a QEMU. A descriptor is named by the drive in QEMU, and
/// goes from it once the drive reads another image: QEMU keeps one it is given for good.
async fn insert_image(qmp: &Qmp, id: &str, medium: Medium<'_>) -> Result<(), String> {
    let (set, filename) = match medium {
        Medium::None => (None, None),
        Medium::Path(path) => (None, Some(path.to_string_lossy().into_owned())),
        Medium::Opened(image) => {
            let added = qmp.execute_with_fd("add-fd", Some(json!({ "opaque": id })), image.as_fd()).await?;
            let set = added.get("fdset-id").and_then(serde_json::Value::as_u64).ok_or("QEMU took the image's descriptor and did not name it")?;
            (Some(set), Some(format!("/dev/fdset/{set}")))
        }
    };
    // `force`: the guest holds the tray locked while the disc is mounted, and the image goes all the same.
    let changed = match filename {
        Some(filename) => {
            qmp.execute(
                "blockdev-change-medium",
                Some(json!({ "id": id, "filename": filename, "format": "raw", "read-only-mode": "read-only", "force": true })),
            )
            .await
        }
        None => qmp.execute("eject", Some(json!({ "id": id, "force": true }))).await,
    };
    let unread = match &changed {
        Ok(_) => match qmp.execute("query-fdsets", None).await {
            Ok(sets) => qmp::fdsets(&sets, id).into_iter().filter(|other| Some(*other) != set).collect(),
            Err(error) => {
                tracing::warn!("the descriptors of drive {id} are not known: {error}");
                Vec::new()
            }
        },
        Err(_) => set.into_iter().collect(),
    };
    for set in unread {
        if let Err(error) = qmp.execute("remove-fd", Some(json!({ "fdset-id": set }))).await {
            tracing::warn!("a descriptor of drive {id} stays in QEMU: {error}");
        }
    }
    changed.map(|_| ())
}

/// The images of `cds` that lie in the `written` folders, opened, by their drive's index.
fn open_images(cds: &[Cd], drivers: Option<&Path>, written: &[Written]) -> Result<Vec<(usize, OwnedFd)>, String> {
    let mut opened = Vec::new();
    for (index, cd) in cds.iter().enumerate() {
        if let Some(path) = qemu::cd_image(cd, drivers)
            && let Some(image) = guard::image(path, written)?
        {
            opened.push((index, image));
        }
    }
    Ok(opened)
}

/// A machine with a QEMU changes the images in its CD drives and nothing else of them.
fn only_media_changes(was: &[Cd], now: &[Cd]) -> Result<(), &'static str> {
    if was.len() == now.len() && was.iter().zip(now).all(|(was, now)| was.drivers == now.drivers && was.boot == now.boot) {
        Ok(())
    } else {
        Err("stop the machine to add or remove a CD drive, to make one the drivers drive or to change the boot order")
    }
}

/// The machine's network cards, in order.
fn network_infos(dirs: &Dirs, machine: &Machine) -> Vec<NetworkInfo> {
    let info = |(index, card)| {
        let capture_file = dirs.capture(&machine.uuid, index).to_string_lossy().into_owned();
        NetworkInfo::of(card, &machine.uuid, index, machine.hardware.nic, capture_file)
    };
    machine.networks.iter().enumerate().map(info).collect()
}

/// What `SnapshotSettings` tells of the machine as a snapshot has it. The disks go without their
/// sizes: qemu-img is not run, and an image in use is no hindrance.
async fn snapshot_info(dirs: &Dirs, then: &Machine) -> SnapshotSettings {
    let mut folders = Vec::new();
    for folder in &then.folders {
        folders.push(FolderInfo::of(folder, folder_at_rest(folder).await));
    }
    let dir = dirs.machine(&then.uuid);
    let disk = |(index, disk)| DiskInfo::of(disk, index, &then.hardware, &dir, (0, 0));
    let storage = Storage { disks: then.disks.iter().enumerate().map(disk).collect(), cds: then.cds.iter().map(CdInfo::of).collect() };
    SnapshotSettings { networks: network_infos(dirs, then), folders, storage }
}

/// How a folder stands that no QEMU has.
async fn folder_at_rest(folder: &Folder) -> FolderState {
    if folders::there(folder).await.is_ok() { FolderState::Ready } else { FolderState::Missing }
}

/// The disk's size for the guest and what it takes on the host, from `qemu-img info`; zeros
/// when it cannot be read. `-U`: a running machine holds a lock on its disk. `-f`: a raw disk
/// is the guest's to write, and a header it wrote must not be read as the image's.
async fn disk_sizes(disk: &Path, format: Format) -> (u64, u64) {
    let Ok(qemu_img) = which("qemu-img") else {
        return (0, 0);
    };
    let args = [
        OsStr::new("info"),
        OsStr::new("-U"),
        OsStr::new("-f"),
        OsStr::new(format.as_str()),
        OsStr::new("--output=json"),
        disk.as_os_str(),
    ];
    let info = ask(&qemu_img, &args, IMAGE_ANSWER).await;
    let Some(info) = info.ok().and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else {
        return (0, 0);
    };
    let size = |key: &str| info.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
    (size("virtual-size"), size("actual-size"))
}

/// Turns on QEMU's fixed-offset layout of a migration file: every page has its place, so the
/// file is as large as the guest's memory at most and pages written twice are not repeated.
/// Both ends must have it.
async fn set_mapped_ram(qmp: &Qmp) -> fdo::Result<()> {
    qmp.execute(
        "migrate-set-capabilities",
        Some(json!({ "capabilities": [{ "capability": "mapped-ram", "state": true }] })),
    )
    .await
    .map_err(failed)?;
    Ok(())
}

/// Dumps the screen as the guest is left, for the Overview of a saved machine. A state is good
/// without it as well.
pub async fn dump_screen(qmp: &Qmp, path: &Path, machine: &str) {
    let dumped = qmp.execute("screendump", Some(json!({ "filename": path.to_string_lossy(), "format": "png" }))).await;
    if let Err(error) = dumped {
        tracing::warn!("no screenshot of {machine}: {error}");
    }
}

/// Writes the memory and the devices of a guest that stands into a file, for [`load_state`].
pub async fn write_state(qmp: &Qmp, path: &Path) -> fdo::Result<()> {
    set_mapped_ram(qmp).await?;
    // QEMU keeps to 128 MiB a second unless told otherwise, for the sake of a network.
    qmp.execute("migrate-set-parameters", Some(json!({ "max-bandwidth": 0 }))).await.map_err(failed)?;
    qmp.execute("migrate", Some(json!({ "channels": [file_channel(path)] }))).await.map_err(failed)?;
    wait_migration(qmp).await?;
    // QEMU calls it completed a moment before it is done, and takes no `cont` until then.
    while qmp.execute("query-status", None).await.map_err(failed)?.get("status").is_some_and(|status| status == "finish-migrate") {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(())
}

/// A migration channel to or from a file, by path: no URI, so a comma or a space in the path
/// means nothing.
fn file_channel(path: &Path) -> serde_json::Value {
    json!({
        "channel-type": "main",
        "addr": { "transport": "file", "filename": path.to_string_lossy(), "offset": 0 },
    })
}

/// Waits for the migration under way to end.
async fn wait_migration(qmp: &Qmp) -> fdo::Result<()> {
    loop {
        let answer = qmp.execute("query-migrate", None).await.map_err(failed)?;
        match qmp::migration(&answer) {
            Migration::Completed => return Ok(()),
            Migration::Failed(reason) => return Err(failed(reason)),
            Migration::Active => tokio::time::sleep(MIGRATION_POLL).await,
        }
    }
}

/// Loads a saved state into a QEMU started with `-incoming defer`. The state carries the stop
/// `SaveState` began with, so the loaded guest stands until `cont`.
async fn load_state(qmp: &Qmp, saved: &Path) -> fdo::Result<()> {
    set_mapped_ram(qmp).await?;
    qmp.execute("migrate-incoming", Some(json!({ "channels": [file_channel(saved)] })))
        .await
        .map_err(failed)?;
    wait_migration(qmp).await
}

/// Removes the screenshot and the USB ports of a machine that is no longer saved; there may be
/// none.
fn remove_beside_state(dirs: &Dirs, uuid: &str) {
    for name in [machine::SAVED_USB, machine::SCREENSHOT] {
        let path = dirs.machine(uuid).join(name);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!("cannot remove {}: {error}", path.display());
        }
    }
}

/// The width and height a PNG's header gives.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let number = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    let (width, height) = (number(16), number(20));
    (width > 0 && height > 0).then_some((width, height))
}

/// Starts a program in the guest, by the arguments of `guest-exec`; its process id there.
async fn exec(agent: &mut Agent, arguments: serde_json::Value, timeout: Duration) -> Result<i64, String> {
    let answer = agent.request("guest-exec", Some(arguments), qga::MAX_LINE, timeout).await?;
    answer.get("pid").and_then(serde_json::Value::as_i64).ok_or_else(|| "the guest agent gave no process id".to_owned())
}

/// Opens a file in the guest; the agent's handle to it.
async fn open_guest_file(agent: &mut Agent, path: &str, mode: &str) -> fdo::Result<i64> {
    let answer = agent.execute("guest-file-open", Some(json!({ "path": path, "mode": mode }))).await.map_err(failed)?;
    answer.as_i64().ok_or_else(|| failed("the guest agent gave no file handle"))
}

/// Closes a file the agent opened. A file that does not close after its read or write is only
/// logged: the data went or came already.
async fn close_guest_file(agent: &mut Agent, handle: i64, path: &str) {
    if let Err(error) = agent.execute("guest-file-close", Some(json!({ "handle": handle }))).await {
        tracing::warn!("{path} in the guest did not close: {error}");
    }
}

/// Up to `length` bytes of an open guest file from `offset` on, piece by piece, and whether they
/// reach its end.
async fn read_guest_file(agent: &mut Agent, handle: i64, offset: u64, length: usize) -> fdo::Result<(Vec<u8>, bool)> {
    if offset > 0 {
        let offset = i64::try_from(offset).map_err(|_| failed("the offset is too large"))?;
        agent
            .execute("guest-file-seek", Some(json!({ "handle": handle, "offset": offset, "whence": "set" })))
            .await
            .map_err(failed)?;
    }
    let mut data = Vec::new();
    while data.len() < length {
        let count = (length - data.len()).min(GUEST_FILE_PIECE);
        let answer = agent
            .request("guest-file-read", Some(json!({ "handle": handle, "count": count })), qga::MAX_LINE, qga::DATA_TIMEOUT)
            .await
            .map_err(failed)?;
        let piece = qga::decode(answer.get("buf-b64").and_then(serde_json::Value::as_str).unwrap_or_default()).map_err(failed)?;
        let eof = answer.get("eof").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let empty = piece.is_empty();
        data.extend(piece);
        if eof {
            return Ok((data, true));
        }
        // An agent that gives nothing and no end would keep this loop going.
        if empty {
            break;
        }
    }
    Ok((data, false))
}

/// Writes `data` to a file in the guest, opened in `mode`.
async fn put_guest_file(agent: &mut Agent, path: &str, mode: &str, data: &[u8]) -> fdo::Result<()> {
    let handle = open_guest_file(agent, path, mode).await?;
    let written = write_guest_file(agent, handle, data).await;
    close_guest_file(agent, handle, path).await;
    written
}

/// Writes `data` to an open guest file piece by piece.
async fn write_guest_file(agent: &mut Agent, handle: i64, data: &[u8]) -> fdo::Result<()> {
    for piece in data.chunks(GUEST_FILE_PIECE) {
        let answer = agent
            .request(
                "guest-file-write",
                Some(json!({ "handle": handle, "buf-b64": qga::encode(piece) })),
                qga::MAX_LINE,
                qga::DATA_TIMEOUT,
            )
            .await
            .map_err(failed)?;
        let count = answer.get("count").and_then(serde_json::Value::as_u64).unwrap_or(0);
        if usize::try_from(count).ok() != Some(piece.len()) {
            return Err(failed(format!("the guest took {count} of {} bytes", piece.len())));
        }
    }
    Ok(())
}

fn failed(message: impl Into<String>) -> fdo::Error {
    fdo::Error::Failed(message.into())
}

/// The words of a refusal made by [`failed`].
pub fn said(error: fdo::Error) -> String {
    match error {
        fdo::Error::Failed(message) => message,
        other => other.to_string(),
    }
}

/// The absolute path of `program` on `PATH`: systemd wants one for `ExecStart`.
pub fn which(program: &str) -> fdo::Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin".into());
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| failed(format!("{program} is not installed")))
}

/// Runs a program to its end and returns what it printed.
pub async fn run(program: &Path, args: &[&OsStr]) -> fdo::Result<String> {
    printed(program, Command::new(program).args(args).output().await)
}

/// [`run`] for a program that only tells something: one that is not done within `limit` is ended,
/// and nothing is left half-made.
async fn ask(program: &Path, args: &[&OsStr], limit: Duration) -> fdo::Result<String> {
    let output = Command::new(program).args(args).kill_on_drop(true).output();
    match tokio::time::timeout(limit, output).await {
        Ok(output) => printed(program, output),
        Err(_) => Err(failed(format!("{} did not answer in {} s", program.display(), limit.as_secs()))),
    }
}

/// What `program` printed, if it ended well.
fn printed(program: &Path, output: std::io::Result<std::process::Output>) -> fdo::Result<String> {
    let output = output.map_err(|error| failed(format!("cannot run {}: {error}", program.display())))?;
    if !output.status.success() {
        return Err(failed(format!(
            "{} failed: {}",
            program.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use qvirt_lib::hardware::Nic;
    use qvirt_lib::network::Network;
    use qvirt_lib::storage::{Cd, Format};
    use qvirt_lib::{MachineChanges, State};
    use serde_json::json;

    use super::{
        Manager, SPARE, allowed, ask, convert, convert_progress, copy_size, disk_sizes, follow_machine_model, icon_of, image_format, image_of,
        member_format, only_media_changes, png_size, read_import, said, snapshot_info, unpack,
    };
    use crate::appliance::tests::{descriptor, ova, vmdk_of};
    use crate::machine::Dirs;

    /// A directory for a test; gone with it.
    pub(super) struct Home(PathBuf);

    impl Home {
        pub(super) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qvirt-manager-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        pub(super) fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        pub(super) fn dirs(&self) -> Dirs {
            Dirs { machines: self.at("machines"), runtime: self.at("run"), drivers: self.at("drivers") }
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Whether `program` is installed; a test that needs it is skipped otherwise.
    fn found(program: &str) -> bool {
        let found = Command::new(program).arg("--version").stdout(Stdio::null()).status().is_ok_and(|status| status.success());
        if !found {
            eprintln!("skipped: {program} is not installed");
        }
        found
    }

    fn qemu_img(args: &[&str], files: &[&Path]) {
        assert!(Command::new("qemu-img").args(args).args(files).status().unwrap().success(), "qemu-img {args:?} {files:?}");
    }

    struct Nobody;

    #[zbus::interface(name = "fun.wmde.QVirt.Nobody")]
    impl Nobody {}

    /// The daemon of `dirs` on a bus with no systemd: no program is started there. The other end of
    /// its connection is returned to be kept.
    pub(super) async fn manager(dirs: Dirs) -> (Manager, zbus::Connection) {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let nobody = zbus::connection::Builder::unix_stream(theirs).server(zbus::Guid::generate()).p2p().serve_at("/nobody", Nobody);
        let (nobody, ours) = tokio::try_join!(nobody.build(), zbus::connection::Builder::unix_stream(ours).p2p().build()).unwrap();
        (Manager::new(ours, dirs), nobody)
    }

    #[tokio::test]
    async fn what_is_copied_of_an_archive_is_what_was_checked() {
        if !found("qemu-img") {
            return;
        }
        let home = Home::new("archive");
        std::fs::write(home.at("secret"), vec![b'S'; 1 << 16]).unwrap();
        std::fs::write(home.at("good.raw"), vec![b'G'; 1 << 16]).unwrap();
        qemu_img(&["convert", "-f", "raw", "-O", "vmdk", "-o", "subformat=streamOptimized"], &[&home.at("good.raw"), &home.at("good.vmdk")]);
        let good = std::fs::read(home.at("good.vmdk")).unwrap();
        let archive = home.at("t.ova");
        std::fs::write(&archive, ova(&home.0, &good)).unwrap();
        let read = || read_import(&archive, true, &[], &home.dirs()).unwrap();
        let import = read();
        let disk = &import.plan.disks[0];
        assert_eq!(member_format(import.archive.as_ref().unwrap(), disk.within.as_ref().unwrap()).await.unwrap(), Format::Vmdk);

        // While the disks before it are copied, the archive gives way to one with a descriptor in
        // the disk's place, which names a file of the user's.
        std::fs::write(home.at("bad.ova"), ova(&home.0, &vmdk_of(&home.at("secret"), good.len()))).unwrap();
        std::fs::rename(home.at("bad.ova"), &archive).unwrap();
        assert_eq!(read().plan.disks[0].within, disk.within);

        let name = import.qemu_name(disk);
        assert_eq!(disk_sizes(&name, disk.format).await.0, 1 << 16);
        assert!(copy_size(&name, disk.format).await.unwrap() > 1 << 16);
        convert_progress(Path::new("qemu-img"), disk, &name, &home.at("copy.qcow2"), |_| {}).await.unwrap();
        qemu_img(&["convert", "-f", "qcow2", "-O", "raw"], &[&home.at("copy.qcow2"), &home.at("copy.raw")]);
        assert!(std::fs::read(home.at("copy.raw")).unwrap() == vec![b'G'; 1 << 16]);
    }

    /// A VirtualBox machine of the disk `disk`, beside its settings file.
    fn vbox_of(disk: &str) -> String {
        format!(
            r#"<VirtualBox xmlns="http://www.virtualbox.org/" version="1.18-linux"><Machine uuid="{{2}}" name="v" OSType="Ubuntu_64">
            <MediaRegistry><HardDisks><HardDisk uuid="{{d}}" location="{disk}" format="VDI" type="Normal"/></HardDisks></MediaRegistry>
            <Hardware><CPU count="1"/><Memory RAMSize="512"/><StorageControllers><StorageController name="IDE" type="PIIX4" PortCount="2">
            <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{{d}}"/></AttachedDevice>
            </StorageController></StorageControllers></Hardware></Machine></VirtualBox>"#
        )
    }

    #[tokio::test]
    async fn appliances_and_virtualbox_machines_come_with_their_disks() {
        use qvirt_lib::ImportOptions;
        // QEMU is only asked for its machine types.
        if !found("qemu-img") || !found("qemu-system-x86_64") {
            return;
        }
        let home = Home::new("import");
        let (manager, _bus) = manager(home.dirs()).await;
        std::fs::write(home.at("good.raw"), vec![b'G'; 1 << 16]).unwrap();
        qemu_img(&["convert", "-f", "raw", "-O", "vmdk", "-o", "subformat=streamOptimized"], &[&home.at("good.raw"), &home.at("t-disk1.vmdk")]);
        qemu_img(&["convert", "-f", "raw", "-O", "vdi"], &[&home.at("good.raw"), &home.at("v.vdi")]);
        let disk = std::fs::read(home.at("t-disk1.vmdk")).unwrap();
        std::fs::write(home.at("t.ova"), ova(&home.0, &disk)).unwrap();
        std::fs::write(home.at("t.ovf"), descriptor("t-disk1.vmdk")).unwrap();
        std::fs::write(home.at("v.vbox"), vbox_of("v.vdi")).unwrap();
        for (file, link) in [("t.ova", false), ("t.ovf", false), ("v.vbox", false), ("v.vbox", true)] {
            let path = home.at(file).to_string_lossy().into_owned();
            let plan = manager.inspect_import(path.clone()).await.unwrap();
            assert!(plan.disks[0].size == 1 << 16 && plan.disks[0].used > 0, "{file}: {:?}", plan.disks);
            let options = ImportOptions { name: Some(format!("{file} {link}")), link: Some(link), sources: Some(plan.sources), ..ImportOptions::default() };
            let uuid = manager.import_machine(path, options).await.unwrap();
            let made = home.dirs().load(&uuid).unwrap();
            assert_eq!((made.disks.len(), made.disks[0].own()), (1, !link), "{file}");
            let (disk, raw) = (made.disks[0].path(&home.dirs().machine(&uuid)), home.at("out.raw"));
            qemu_img(&["convert", "-f", made.disks[0].format.as_str(), "-O", "raw"], &[&disk, &raw]);
            assert!(std::fs::read(&raw).unwrap() == vec![b'G'; 1 << 16], "{file}");
        }
        // A disk that is refused leaves no machine.
        std::fs::write(home.at("t.ova"), ova(&home.0, &vmdk_of(&home.at("good.raw"), 1 << 16))).unwrap();
        let refused = manager.import_machine(home.at("t.ova").to_string_lossy().into_owned(), ImportOptions::default()).await;
        assert!(said(refused.unwrap_err()).contains("its parts are other files"));
        assert_eq!(home.dirs().load_all().len(), 4);
        assert_eq!(std::fs::read_dir(home.dirs().machines).unwrap().count(), 4);
    }

    #[tokio::test]
    async fn a_file_a_disk_of_an_archive_names_is_not_looked_for() {
        let home = Home::new("named");
        std::fs::write(home.at("secret"), vec![b'S'; 1 << 16]).unwrap();
        let (manager, _bus) = manager(home.dirs()).await;
        let archive = home.at("t.ova");
        // The refusal is the same whether the file is there or not, and says nothing of it.
        for named in ["secret", "none"] {
            std::fs::write(&archive, ova(&home.0, &vmdk_of(&home.at(named), 1 << 16))).unwrap();
            let refused = manager.inspect_import(archive.to_string_lossy().into_owned()).await.err().map(said);
            assert_eq!(refused.as_deref(), Some("t-disk1.vmdk: its parts are other files: a disk in an archive stands alone"), "{named}");
        }
        // Nor is anything that does not even begin as a VMDK read by QEMU.
        for disk in [&b"QFI\xfb"[..], b"KD", b"KDMV"] {
            std::fs::write(&archive, ova(&home.0, disk)).unwrap();
            let refused = manager.inspect_import(archive.to_string_lossy().into_owned()).await.err().map(said);
            assert_eq!(refused.as_deref(), Some("t-disk1.vmdk in the archive is no VMDK image QVirt takes"));
        }
    }

    #[tokio::test]
    async fn a_machine_does_not_start_with_a_disk_that_reads_another_file() {
        use qvirt_lib::storage::Disk;
        if !found("qemu-img") {
            return;
        }
        let home = Home::new("given");
        let (dirs, image) = (home.dirs(), home.at("given.qcow2"));
        std::fs::write(home.at("secret"), vec![b'S'; 1 << 16]).unwrap();
        let given = |format| crate::machine::Machine {
            disks: vec![Disk::first(), Disk { file: image.clone(), format, ..Disk::first() }],
            networks: Vec::new(),
            ..crate::machine::tests::machine(None)
        };
        let machine = given(Format::Qcow2);
        std::fs::create_dir_all(dirs.machine(&machine.uuid)).unwrap();
        dirs.save(&machine).unwrap();
        let (manager, _bus) = manager(dirs).await;
        let start = async |machine| said(manager.start_held(machine).await.unwrap_err());

        // The start goes on past an image that stands alone, to where it needs QEMU or systemd.
        qemu_img(&["create", "-q", "-f", "qcow2"], &[&image, Path::new("1M")]);
        let error = start(machine.clone()).await;
        assert!(error.contains("is not installed") || error.starts_with("systemd did not start"), "{error}");
        // The file gives way to an image that reads a file of the user's.
        std::fs::remove_file(&image).unwrap();
        qemu_img(&["create", "-q", "-f", "qcow2", "-F", "raw", "-b"], &[&home.at("secret"), &image]);
        let error = start(machine).await;
        assert!(error.contains("given.qcow2: it reads another file"), "{error}");
        // A raw disk's bytes are its guest's, whatever they look like.
        let error = start(given(Format::Raw)).await;
        assert!(error.contains("is not installed") || error.starts_with("systemd did not start"), "{error}");
    }

    #[tokio::test]
    async fn an_image_is_unpacked_while_the_disk_has_room() {
        if !found("xz") {
            return;
        }
        let home = Home::new("unpack");
        let (image, part) = (home.at("system.img"), home.at("disk.part"));
        std::fs::write(&image, vec![0u8; 8 << 20]).unwrap();
        assert!(Command::new("xz").arg(&image).status().unwrap().success());
        let image = home.at("system.img.xz");
        let unpacked = || std::fs::metadata(&part).map_or(0, |meta| meta.len());

        unpack(&image, &part, || SPARE + (8 << 20)).await.unwrap();
        assert_eq!(unpacked(), 8 << 20);
        // A file system that has not counted yet what was written, and one another program fills.
        let falling = std::cell::Cell::new(SPARE + (4 << 20));
        let falls = || falling.replace(falling.get().saturating_sub(1 << 20));
        for free in [&(|| SPARE + (2 << 20)) as &dyn Fn() -> u64, &falls] {
            let refused = said(unpack(&image, &part, free).await.unwrap_err());
            assert!(refused.ends_with(&format!("system.img.xz does not fit: {} would have less than 1 GiB free", home.0.display())), "{refused}");
            assert!(unpacked() <= 4 << 20, "{} bytes", unpacked());
        }
        std::fs::write(&image, "no archive").unwrap();
        assert!(said(unpack(&image, &part, || u64::MAX).await.unwrap_err()).contains("xz did not unpack"));
    }

    /// The clock goes on by itself while the test only waits: the room is looked at all the time.
    #[tokio::test(start_paused = true)]
    async fn an_image_is_converted_while_the_disk_has_room() {
        if !found("qemu-img") {
            return;
        }
        let home = Home::new("convert");
        let (image, to) = (home.at("system.img"), home.at("disk.qcow2"));
        std::fs::write(&image, vec![b'G'; 8 << 20]).unwrap();
        let refused = convert((&image, &image), Format::Raw, &home.at("none.qcow2"), Format::Qcow2, || SPARE - 1).await.map_err(said);
        assert_eq!(refused, Err(format!("the disk made of {} does not fit: {} would have less than 1 GiB free", image.display(), home.0.display())));
        convert((&image, &image), Format::Raw, &to, Format::Qcow2, || SPARE + (64 << 20)).await.unwrap();
        qemu_img(&["convert", "-f", "qcow2", "-O", "raw"], &[&to, &home.at("back.img")]);
        assert!(std::fs::read(home.at("back.img")).unwrap() == std::fs::read(&image).unwrap());
        // What a file system has not counted yet is counted here.
        assert!(super::roomy(SPARE + 5, 5, SPARE + 5) && !super::roomy(SPARE + 5, 6, SPARE + 5) && !super::roomy(SPARE + 5, 0, SPARE - 1));
    }

    #[tokio::test]
    async fn a_program_that_does_not_answer_is_ended() {
        let home = Home::new("silent");
        let script = format!("echo $$ > {}; exec sleep 60", home.at("pid").display());
        let silent = ask(Path::new("/bin/sh"), &["-c".as_ref(), script.as_ref()], Duration::from_secs(1)).await;
        assert_eq!(silent.map_err(said), Err("/bin/sh did not answer in 1 s".to_owned()));
        let pid = std::fs::read_to_string(home.at("pid")).unwrap();
        let runs = || std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).is_ok_and(|stat| !stat.contains(") Z "));
        for _ in 0..100 {
            if !runs() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the program {pid} runs on");
    }

    /// The clock goes on by itself while the test only waits: any limit there is, is over at once.
    #[tokio::test(start_paused = true)]
    async fn qemu_img_is_not_waited_for_without_end() {
        if !found("qemu-img") {
            return;
        }
        let home = Home::new("limits");
        // A part nobody writes to: qemu-img waits for it.
        let (image, pipe) = (home.at("a.vmdk"), home.at("a-f001.vmdk"));
        std::fs::write(&image, &vmdk_of(&pipe, 1 << 16)[512..]).unwrap();
        rustix::fs::mknodat(rustix::fs::CWD, &pipe, rustix::fs::FileType::Fifo, rustix::fs::Mode::RUSR, 0).unwrap();
        let long = Duration::from_secs(3600);
        let format = tokio::time::timeout(long, image_format(&image)).await.unwrap();
        assert!(said(format.unwrap_err()).ends_with("qemu-img did not answer in 30 s"));
        assert_eq!(tokio::time::timeout(long, disk_sizes(&image, Format::Vmdk)).await, Ok((0, 0)));
        let copy = tokio::time::timeout(long, copy_size(&image, Format::Vmdk)).await.unwrap();
        assert!(said(copy.unwrap_err()).ends_with("qemu-img did not answer in 300 s"));
    }

    #[test]
    fn an_icon_off_the_list_gives_way_to_the_template_s() {
        let machine = |os: &str, icon: &str| {
            let text = format!(
                "name = \"m\"\nuuid = \"0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90\"\narch = \"x86_64\"\nmachine = \"pc-q35-11.1\"\ncpus = 1\nmemory_mib = 512\nos = \"{os}\"\nicon = \"{icon}\"\n"
            );
            crate::machine::Machine::from_toml(&text).unwrap()
        };
        // Alpine, Armbian and other Linux machines wore the host's distributor-logo.
        assert_eq!(icon_of(&machine("alpine", "distributor-logo")), "distributor-logo-alpine");
        assert_eq!(icon_of(&machine("armbian-arm64", "distributor-logo")), "distributor-logo-armbian");
        assert_eq!(icon_of(&machine("linux", "distributor-logo")), "tux");
        assert_eq!(icon_of(&machine("alpine", "")), "distributor-logo-alpine");
        // An icon the user picked stays; an unknown template wears a computer.
        assert_eq!(icon_of(&machine("alpine", "printer")), "printer");
        assert_eq!(icon_of(&machine("gone", "distributor-logo")), "computer");
    }

    #[test]
    fn a_screen_dump_tells_the_size_of_the_screen() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(1280_u32.to_be_bytes());
        png.extend(800_u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((1280, 800)));
        assert_eq!(png_size(&png[..20]), None);
        assert_eq!(png_size(b"GIF89a.................."), None);
    }

    #[test]
    fn an_image_that_reads_another_file_is_refused() {
        let alone = json!({ "format": "qcow2", "format-specific": { "type": "qcow2", "data": { "compat": "1.1" } } });
        assert_eq!(image_of(&alone), Ok((Format::Qcow2, Vec::new())));
        let backed = json!({
            "format": "qcow2",
            "backing-filename": "id_ed25519",
            "full-backing-filename": "/home/user/.ssh/id_ed25519",
        });
        assert!(image_of(&backed).unwrap_err().contains("/home/user/.ssh/id_ed25519"));
        let data_file = json!({ "format": "qcow2", "format-specific": { "type": "qcow2", "data": { "data-file": "/etc/passwd" } } });
        assert!(image_of(&data_file).unwrap_err().contains("/etc/passwd"));
        // The extents are returned for the caller to find beside the image.
        let vmdk = json!({
            "format": "vmdk",
            "format-specific": { "type": "vmdk", "data": { "extents": [{ "filename": "/vm/a.vmdk" }, { "filename": "/vm/a-s001.vmdk" }] } },
        });
        assert_eq!(image_of(&vmdk), Ok((Format::Vmdk, vec!["/vm/a.vmdk".to_owned(), "/vm/a-s001.vmdk".to_owned()])));
        assert!(image_of(&json!({ "format": "qed" })).is_err());
    }

    #[test]
    fn a_card_on_the_machine_model_follows_it_when_it_changes() {
        let card = |nic| Network { nic, ..Network::default() };
        let mut cards = [card(Some(Nic::Virtio)), card(Some(Nic::E1000)), card(Some(Nic::Rtl8139))];
        // --nic e1000 with a card edit: the first followed virtio, the third has its own model.
        follow_machine_model(&mut cards, Nic::Virtio, Nic::E1000);
        assert_eq!(cards.map(|card| card.nic), [None, None, Some(Nic::Rtl8139)]);
    }

    #[test]
    fn what_a_machine_takes_in_each_state() {
        let name = MachineChanges { name: Some("b".into()), icon: Some("windows".into()), ..MachineChanges::default() };
        // The drives are decided once they are read.
        let cds = MachineChanges { cds: Some(Vec::new()), ..MachineChanges::default() };
        let memory = MachineChanges { memory_mib: Some(1024), ..MachineChanges::default() };
        let bus = MachineChanges { disk_bus: Some("sata".into()), ..MachineChanges::default() };
        let disks = MachineChanges { disks: Some(Vec::new()), ..MachineChanges::default() };
        let folders = MachineChanges { folders: Some(Vec::new()), ..MachineChanges::default() };
        for state in [State::Running, State::Paused, State::Saved] {
            assert!(allowed(state, &folders).is_err());
        }
        for changes in [&name, &cds, &memory, &bus, &disks, &folders] {
            assert_eq!(allowed(State::Stopped, changes), Ok(()));
        }
        for state in [State::Running, State::Paused] {
            assert!(allowed(state, &name).is_ok() && allowed(state, &cds).is_ok());
            assert!(allowed(state, &memory).is_err() && allowed(state, &bus).is_err() && allowed(state, &disks).is_err());
        }
        assert!(allowed(State::Saved, &name).is_ok() && allowed(State::Saved, &cds).is_ok());
        assert!(allowed(State::Saved, &memory).is_err() && allowed(State::Saved, &disks).is_err());
    }

    #[test]
    fn qemu_img_s_progress_reads_as_a_fraction() {
        assert_eq!(super::progress_of("    (12.50/100%)"), Some(0.125));
        assert_eq!(super::progress_of("(100.00/100%)"), Some(1.0));
        assert_eq!(super::progress_of("(0.00/100%)"), Some(0.0));
        assert_eq!(super::progress_of(""), None);
        assert_eq!(super::progress_of("qemu-img: error"), None);
    }

    #[test]
    fn a_board_s_card_needs_the_room_it_grows_into() {
        use qvirt_lib::storage::GIB;
        let dir = std::path::Path::new("/home/u/.qvirt/machines");
        assert!(super::sd_room(8 * GIB, 0, 8 * GIB, dir).is_ok());
        assert!(super::sd_room(8 * GIB, 6 * GIB, 2 * GIB, dir).is_ok());
        let refused = super::sd_room(8 * GIB, GIB, 3 * GIB, dir).err().map(|error| error.to_string());
        assert!(
            refused.as_deref().is_some_and(|error| error.ends_with("the SD card of 8 GiB takes 7 GiB more on the host as its guest writes it, and /home/u/.qvirt/machines has 3 GiB free")),
            "{refused:?}"
        );
        // A directory not made yet is measured on the file system it would be made on.
        assert!(super::free_space(std::path::Path::new("/nonexistent/qvirt/machines")) > 0);
    }

    #[tokio::test]
    async fn a_snapshot_tells_what_the_machine_has_again_without_its_images() {
        use qvirt_lib::folder::Folder;
        use qvirt_lib::network::Mode;
        use qvirt_lib::storage::Disk;
        use crate::machine::{Dirs, Machine};
        let root = std::path::PathBuf::from("/nowhere");
        let dirs = Dirs { machines: root.join("machines"), runtime: root.join("run"), drivers: root.join("drivers") };
        let given = Disk { file: "/data/given.qcow2".into(), read_only: true, ..Disk::first() };
        let then = Machine {
            disks: vec![Disk::first(), given],
            cds: vec![Cd { iso: Some("/data/tools.iso".into()), ..Cd::default() }, Cd { drivers: true, ..Cd::default() }],
            networks: vec![Network { mode: Mode::Bridge, bridge: "br0".into(), ..Network::default() }],
            folders: vec![Folder { path: "/data/none".into(), tag: "data".into(), read_only: false }],
            ..crate::machine::tests::machine(None)
        };
        let told = snapshot_info(&dirs, &then).await;
        let disks: Vec<_> = told.storage.disks.iter().map(|disk| (disk.file.clone(), disk.read_only, disk.own, disk.size, disk.used)).collect();
        let own = dirs.machine(&then.uuid).join("disk.qcow2").to_string_lossy().into_owned();
        assert_eq!(disks, [(own, false, true, 0, 0), ("/data/given.qcow2".into(), true, false, 0, 0)]);
        let cds: Vec<_> = told.storage.cds.iter().map(|cd| (cd.iso.as_str(), cd.drivers)).collect();
        assert_eq!(cds, [("/data/tools.iso", false), ("", true)]);
        assert_eq!((told.networks[0].mode.as_str(), told.networks[0].bridge.as_str()), ("bridge", "br0"));
        assert_eq!((told.folders[0].path.as_str(), told.folders[0].read_only, told.folders[0].state.as_str()), ("/data/none", false, "missing"));
    }

    #[tokio::test]
    async fn a_file_in_another_machine_s_directory_is_that_machine_s() {
        use crate::machine::{Dirs, Machine};
        let root = std::env::temp_dir().join(format!("qvirt-foreign-{}", std::process::id()));
        let dirs = Dirs { machines: root.join("machines"), runtime: root.join("run"), drivers: root.join("drivers") };
        let machine = |name: &str, uuid: &str| Machine {
            name: name.into(),
            group: String::new(),
            uuid: uuid.into(),
            arch: "x86_64".into(),
            machine_type: "pc-q35-11.1".into(),
            cpus: 1,
            memory_mib: 512,
            os: String::new(),
            icon: String::new(),
            disks: vec![qvirt_lib::storage::Disk::first()],
            cds: Vec::new(),
            hardware: qvirt_lib::hardware::Hardware::default(),
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: crate::machine::ScreenUse::default(),
            networks: Vec::new(),
            folders: Vec::new(),
            usb: Vec::new(),
            firmware: None,
        };
        let (mut a, b) = (machine("a", "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90"), machine("b", "1f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90"));
        a.folders = vec![qvirt_lib::folder::Folder { path: root.join("share"), tag: "share".into(), read_only: false }];
        for machine in [&a, &b] {
            std::fs::create_dir_all(dirs.machine(&machine.uuid)).unwrap();
            dirs.save(machine).unwrap();
        }
        // A disk `a` left out, and the same file by a way round through `b`'s directory.
        std::fs::write(dirs.machine(&a.uuid).join("disk-2.qcow2"), b"").unwrap();
        let roundabout = dirs.machine(&b.uuid).join("..").join(&a.uuid).join("disk-2.qcow2");
        // A disk it has, by a link, and an image where its guest writes.
        let link = root.join("link.qcow2");
        std::fs::write(a.disks[0].path(&dirs.machine(&a.uuid)), b"").unwrap();
        std::os::unix::fs::symlink(a.disks[0].path(&dirs.machine(&a.uuid)), &link).unwrap();
        std::fs::create_dir(root.join("share")).unwrap();
        std::fs::write(root.join("share/c.qcow2"), b"").unwrap();
        let foreign = "lies in the directory of a, which goes with that machine";
        for (file, reason) in [
            (dirs.machine(&a.uuid).join("disk-2.qcow2"), foreign),
            (roundabout, foreign),
            (link, "is a disk of a"),
            (root.join("share/c.qcow2"), "make the folder read-only"),
        ] {
            let info = qvirt_lib::storage::DiskInfo {
                file: file.to_string_lossy().into_owned(),
                format: "qcow2".into(),
                bus: "virtio".into(),
                read_only: false,
                size: 0,
                used: 0,
                own: false,
                boot: 0,
            };
            let refused = super::plan_disks(&dirs, &b, &[info], &[a.clone(), b.clone()]).await.err().map(|error| error.to_string());
            assert!(refused.as_deref().is_some_and(|error| error.ends_with(reason)), "{refused:?}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_running_machine_changes_only_the_images_in_its_drives() {
        let cd = |iso: Option<&str>, drivers| Cd { iso: iso.map(Into::into), drivers, boot: 0 };
        let was = [cd(None, false), cd(None, true)];
        assert!(only_media_changes(&was, &[cd(Some("/a.iso"), false), cd(None, true)]).is_ok());
        assert!(only_media_changes(&was, &[cd(None, false)]).is_err());
        assert!(only_media_changes(&was, &[Cd { boot: 1, ..cd(None, false) }, cd(None, true)]).is_err());
        assert!(only_media_changes(&was, &[cd(None, false), cd(None, false)]).is_err());
    }
}
