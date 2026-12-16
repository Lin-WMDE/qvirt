// SPDX-License-Identifier: GPL-3.0-only

//! `fun.wmde.QVirt.Manager1`: the machines of the user, what runs, and the way to a running
//! machine's screen. A machine is alive (running or paused) while the daemon holds a QMP
//! connection to it; the end of that connection is the machine stopping, or being saved when
//! its saved state is on disk. Paused or running is what QEMU's `STOP` and `RESUME` say. The
//! guest agent in a guest, if there is one, answers over a channel of its own; the virtio-win
//! image is downloaded once for every machine with the drivers drive.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::fd::AsFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qvirt_lib::hardware::{Clock, Conflict, DiskBus, Firmware as Boot, Hardware, Nic, Usb, Video};
use qvirt_lib::network::{self, Forward, Mode, Network, NetworkInfo};
use qvirt_lib::boot;
use qvirt_lib::stats::{DriveActivity, MachineStats};
use qvirt_lib::storage::{self, Cd, CdInfo, Disk, DiskInfo, Format, GIB, Storage};
use qvirt_lib::{icons, template};
use qvirt_lib::{
    CreateOptions, DriversState, DriversStatus, GuestInfo, MachineChanges, MachineDetails, MachineInfo, OBJECT_PATH,
    State,
};
use serde_json::json;
use tokio::process::Command;
use tokio::sync::{Mutex, OwnedMutexGuard};
use zbus::fdo;
use zbus::object_server::SignalEmitter;

use crate::machine::{self, Dirs, Firmware, Machine};
use crate::qga::{self, Agent};
use crate::qmp::{self, Migration, Qmp};
use crate::{drivers, firmware, hub, proc, qemu, unit};

/// The only guest architecture so far.
const ARCH: &str = "x86_64";
/// How long a starting QEMU gets to open its monitor.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a migration to or from the saved state is asked how it stands.
const MIGRATION_POLL: Duration = Duration::from_millis(200);

pub struct Manager {
    shared: Arc<Shared>,
}

/// A machine with a QEMU.
struct Live {
    qmp: Arc<Qmp>,
    paused: bool,
    /// Held for the length of a request to the guest agent: its channel takes one client.
    agent: Arc<Mutex<()>>,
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
    /// Held while a machine is created: two at once could both find the name free.
    creating: Mutex<()>,
    /// Numbers the descriptors handed to QEMU, so two displays opened at once do not mix.
    next_fd: AtomicU64,
    drivers: Mutex<DriversProgress>,
    /// The internal networks whose switch runs.
    hubs: Mutex<HashSet<String>>,
}

impl Manager {
    pub fn new(conn: zbus::Connection, dirs: Dirs) -> Self {
        Self {
            shared: Arc::new(Shared {
                conn,
                dirs,
                running: Mutex::new(HashMap::new()),
                creating: Mutex::new(()),
                next_fd: AtomicU64::new(1),
                drivers: Mutex::new(DriversProgress::default()),
                hubs: Mutex::new(HashSet::new()),
            }),
        }
    }

    /// Takes over machines started before this daemon: every one whose monitor answers.
    pub async fn reattach(&self) {
        for machine in self.shared.dirs.load_all() {
            let path = self.shared.dirs.qmp(&machine.uuid);
            if !path.exists() {
                continue;
            }
            if let Ok(Ok(qmp)) =
                tokio::time::timeout(Duration::from_secs(2), Qmp::connect(&path)).await
            {
                tracing::info!("machine {} runs, taken over", machine.name);
                // Its frames went to the switches of the daemon before; this one takes them now.
                for card in machine.networks.iter().filter(|card| card.mode == Mode::Internal) {
                    if let Err(error) = self.shared.start_hub(&card.internal).await {
                        tracing::error!("{error}");
                    }
                }
                self.shared.attach(machine.uuid, qmp).await;
            } else {
                tracing::debug!("stale monitor of {}", machine.name);
            }
        }
    }
}

impl Shared {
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
        let events = qmp.events();
        self.running.lock().await.insert(uuid.clone(), Live { qmp: qmp.clone(), paused, agent: Arc::default() });
        if let Some(events) = events {
            tokio::spawn(self.clone().follow(uuid.clone(), qmp.clone(), events));
        }
        let shared = self.clone();
        let watched = uuid.clone();
        tokio::spawn(async move {
            qmp.closed().await;
            let mut running = shared.running.lock().await;
            if running.get(&watched).is_some_and(|held| Arc::ptr_eq(&held.qmp, &qmp)) {
                running.remove(&watched);
            }
            drop(running);
            shared.emit_state(&watched, shared.at_rest(&watched)).await;
        });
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
        let description = format!("QVirt TPM of {}", machine.name);
        if unit::start(&self.conn, &unit, &description, &argv).await.is_err() {
            // A swtpm whose QEMU never connected is still there: stop it and try once more.
            let _ = unit::stop(&self.conn, &unit).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            unit::start(&self.conn, &unit, &description, &argv)
                .await
                .map_err(|error| failed(format!("systemd did not start {unit}: {error}")))?;
        }
        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        while !socket.exists() {
            if tokio::time::Instant::now() >= deadline {
                let _ = unit::stop(&self.conn, &unit).await;
                return Err(failed(format!(
                    "swtpm did not open its socket; see journalctl --user -u {unit}"
                )));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Stops what a failed start left: QEMU's unit and the swtpm's. A unit that is not there
    /// is what is wanted, so errors are of no interest.
    async fn stop_units(&self, uuid: &str) {
        let _ = unit::stop(&self.conn, &unit::name(uuid)).await;
        let _ = unit::stop(&self.conn, &unit::tpm_name(uuid)).await;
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
        let total = drivers::size(&curl).await.unwrap_or(0);
        self.drivers.lock().await.total = total;
        tracing::info!("downloading the virtio-win image, {total} bytes, from {}", drivers::URL);
        let mut download = drivers::Download::start(&curl, &self.dirs.drivers)?;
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
            let inserted = qmp
                .execute(
                    "blockdev-change-medium",
                    Some(json!({
                        "id": qemu::DRIVERS,
                        "filename": image.to_string_lossy(),
                        "format": "raw",
                        "read-only-mode": "read-only",
                    })),
                )
                .await;
            if let Err(error) = inserted {
                tracing::warn!("virtio-win image not inserted into {uuid}: {error}");
            }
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

    /// Creates the machine's files; the caller removes the directory on failure.
    async fn build(
        &self,
        machine: &Machine,
        dir: &Path,
        disk_gib: u32,
        uefi: Option<&firmware::Uefi>,
    ) -> fdo::Result<()> {
        make_disk(&dir.join(storage::FIRST_DISK), u64::from(disk_gib)).await?;
        if machine.hardware.tpm {
            create_tpm_state(dir)?;
        }
        if let Some(uefi) = uefi {
            create_efivars(dir, uefi).await?;
        }
        self.dirs.save(machine).map_err(failed)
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

/// The UEFI firmware a machine of `machine_type` boots with `boot`; none for BIOS.
fn find_firmware(machine_type: &str, boot: Boot) -> fdo::Result<Option<firmware::Uefi>> {
    if boot == Boot::Bios {
        return Ok(None);
    }
    let secure_boot = boot == Boot::UefiSecureBoot;
    let uefi = firmware::find_uefi(&firmware::search_dirs(), ARCH, machine_type, secure_boot);
    uefi.map(Some).ok_or_else(|| {
        let kind = if secure_boot { "Secure Boot UEFI" } else { "UEFI" };
        failed(format!("no {kind} firmware for {ARCH} {machine_type}; install edk2-ovmf"))
    })
}

/// The versioned machine type of a chipset, from the emulator's `-machine help`.
async fn machine_type_of(arch: &str, chipset: qvirt_lib::hardware::Chipset) -> fdo::Result<String> {
    let emulator = which(&qemu::binary(arch))?;
    let help = run(&emulator, &[OsStr::new("-machine"), OsStr::new("help")]).await?;
    let alias = chipset.alias();
    qemu::resolve_alias(&help, alias).ok_or_else(|| failed(format!("this QEMU has no {alias} machine")))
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
            Some(disk) => disk_sizes(&disk.path(&self.shared.dirs.machine(&uuid))).await,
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
        let machine = self.load(uuid)?;
        Ok(machine
            .networks
            .iter()
            .enumerate()
            .map(|(index, card)| {
                let capture_file = self.shared.dirs.capture(uuid, index).to_string_lossy().into_owned();
                NetworkInfo::of(card, uuid, index, machine.hardware.nic, capture_file)
            })
            .collect())
    }

    async fn machine_storage(&self, uuid: String) -> fdo::Result<Storage> {
        let machine = self.load(&uuid)?;
        let dir = self.shared.dirs.machine(&uuid);
        let mut disks = Vec::new();
        for (index, disk) in machine.disks.iter().enumerate() {
            let sizes = disk_sizes(&disk.path(&dir)).await;
            disks.push(DiskInfo::of(disk, index, &machine.hardware, &dir, sizes));
        }
        Ok(Storage { disks, cds: machine.cds.iter().map(CdInfo::of).collect() })
    }

    async fn drive_activity(&self, uuid: String) -> fdo::Result<Vec<DriveActivity>> {
        let qmp = self.shared.qmp(&uuid).await?;
        let blockstats = qmp.execute("query-blockstats", None).await.map_err(failed)?;
        Ok(proc::drive_activity(&blockstats))
    }

    #[allow(clippy::too_many_lines)] // every kind of change, checked before anything is done
    async fn update_machine(&self, uuid: String, changes: MachineChanges) -> fdo::Result<()> {
        // Held as creating holds it: a new name must still be free when it is written.
        let _creating = self.shared.creating.lock().await;
        let mut machine = self.load(&uuid)?;
        let live = self.shared.running.lock().await.get(&uuid).map(|live| live.qmp.clone());
        let state = if live.is_some() { State::Running } else { self.shared.at_rest(&uuid) };
        allowed(state, &changes).map_err(failed)?;
        let dir = self.shared.dirs.machine(&uuid);

        // Everything is checked first; nothing on disk changes until it all holds.
        if let Some(name) = &changes.name {
            let name = name.trim().to_owned();
            if !machine::valid_name(&name) {
                return Err(failed("the name is empty, too long or has a control character"));
            }
            if self.shared.dirs.load_all().iter().any(|other| other.name == name && other.uuid != uuid) {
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
        // The disks as they are to be; nothing is done to the images yet. The first disk's bus
        // is the machine's.
        let planned = match &changes.disks {
            Some(infos) => Some(plan_disks(&self.shared.dirs, &machine, infos).await?),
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
                && !iso.is_file()
            {
                return Err(failed(format!("{} is not a file", iso.display())));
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
        let mut new_vars = None;
        let mut drop_vars = false;
        if hardware != machine.hardware {
            if hardware.tpm && !machine.hardware.tpm {
                which("swtpm")?;
            }
            if hardware.chipset() != machine.hardware.chipset() {
                machine.machine_type = machine_type_of(&machine.arch, hardware.chipset()).await?;
            }
            if hardware.firmware != machine.hardware.firmware || machine.firmware.is_none() {
                let uefi = find_firmware(&machine.machine_type, hardware.firmware)?;
                drop_vars = uefi.is_none() && machine.firmware.is_some();
                if uefi.is_some() && machine.firmware.is_none() {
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

        for disk in planned.iter().flatten() {
            let path = disk.disk.path(&dir);
            if let Some(gib) = disk.make {
                make_disk(&path, gib).await?;
                tracing::info!("disk {} made for {} with {gib} GiB", path.display(), machine.name);
            }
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
        if let Some(uefi) = &new_vars {
            create_efivars(&dir, uefi).await?;
        }
        // Turning the TPM off leaves its directory: the keys in it are the guest's.
        if hardware.tpm && !dir.join(machine::TPM_STATE).exists() {
            create_tpm_state(&dir)?;
        }
        machine.hardware = hardware;
        if let Some(qmp) = &live {
            for (index, (was, cd)) in machine.cds.iter().zip(&cds).enumerate() {
                if was.iso != cd.iso && !cd.drivers {
                    change_medium(qmp, &qemu::cd_id(&cds, index), cd.iso.as_deref()).await.map_err(failed)?;
                }
            }
        }
        machine.disks = disks;
        machine.cds = cds;
        if let Some(cards) = cards
            && cards != machine.networks
        {
            let before = std::mem::replace(&mut machine.networks, cards);
            // A running QEMU takes the change only once the file surely takes it too: the two
            // must not part.
            machine.to_toml().map_err(|error| failed(format!("the machine cannot be written: {error}")))?;
            if let Some(qmp) = &live {
                for (index, (old, new)) in before.iter().zip(&machine.networks).enumerate() {
                    let capture = self.shared.dirs.capture(&uuid, index);
                    apply_network(qmp, index, old, new, &capture).await.map_err(failed)?;
                }
            }
        }
        self.shared.dirs.save(&machine).map_err(failed)?;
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

    async fn create_machine(&self, name: String, os: String, options: CreateOptions) -> fdo::Result<String> {
        let _creating = self.shared.creating.lock().await;
        let name = name.trim().to_owned();
        if !machine::valid_name(&name) {
            return Err(failed("the name is empty, too long or has a control character"));
        }
        let template = template::find(&os).ok_or_else(|| failed(format!("there is no template {os}")))?;
        let group = normalize_group(options.group.as_deref().unwrap_or_default())?;
        if self.shared.dirs.load_all().iter().any(|machine| machine.name == name) {
            return Err(failed(format!("a machine named {name} exists")));
        }
        let disk_gib = options.disk_gib.unwrap_or(template.disk_gib);
        let memory_mib = options.memory_mib.unwrap_or(template.memory_mib);
        let cpus = options.cpus.unwrap_or(template.cpus);
        if !(1..=65536).contains(&disk_gib) || !(64..=1_048_576).contains(&memory_mib) || !(1..=256).contains(&cpus) {
            return Err(failed("disk, memory or processors out of range"));
        }
        let hardware = hardware_of(template.hardware, (&options).into())?;
        let iso = match options.iso.filter(|iso| !iso.is_empty()) {
            None => None,
            Some(iso) => {
                let iso = PathBuf::from(iso);
                if !iso.is_absolute() || !iso.is_file() {
                    return Err(failed(format!("{} is not a file", iso.display())));
                }
                Some(iso)
            }
        };
        if hardware.tpm {
            // Found now rather than at the first start.
            which("swtpm")?;
        }

        let machine_type = machine_type_of(ARCH, hardware.chipset()).await?;
        let uefi = find_firmware(&machine_type, hardware.firmware)?;

        let machine = Machine {
            name,
            group,
            uuid: uuid::Uuid::new_v4().to_string(),
            arch: ARCH.to_owned(),
            machine_type,
            cpus,
            memory_mib,
            os: template.id.to_owned(),
            icon: template.icon.to_owned(),
            disks: vec![Disk::first()],
            // The installation image first, the drivers after it.
            cds: std::iter::once(Cd { iso, drivers: false, boot: 0 })
                .chain(hardware.drivers.then_some(Cd { iso: None, drivers: true, boot: 0 }))
                .collect(),
            hardware,
            networks: vec![qvirt_lib::network::Network::default()],
            firmware: uefi.as_ref().map(|uefi| Firmware {
                code: uefi.code.clone(),
                code_format: uefi.code_format.clone(),
            }),
        };
        let dir = self.shared.dirs.machine(&machine.uuid);
        std::fs::create_dir_all(&dir)
            .map_err(|error| failed(format!("cannot create {}: {error}", dir.display())))?;
        if let Err(error) = self.shared.build(&machine, &dir, disk_gib, uefi.as_ref()).await {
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
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        let dir = self.shared.dirs.machine(&uuid);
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
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        let dirs = &self.shared.dirs;
        let qmp_path = dirs.qmp(&uuid);
        std::fs::create_dir_all(dirs.runtime(&uuid))
            .map_err(|error| failed(format!("cannot create the runtime directory: {error}")))?;
        // A socket left by a QEMU that died would be taken for the new one.
        let _ = std::fs::remove_file(&qmp_path);
        let qga_path = dirs.qga(&uuid);
        let _ = std::fs::remove_file(&qga_path);
        for index in 0..network::MAX_CARDS {
            let _ = std::fs::remove_file(dirs.network_socket(&uuid, index));
        }
        // A hand-edited machine.toml gets the checks a change gets; QEMU would say less.
        storage::check(&machine.hardware, &machine.disks, &machine.cds).map_err(failed)?;
        network::check_cards(&machine.networks, &uuid).map_err(failed)?;
        for card in &machine.networks {
            match card.mode {
                Mode::Nat => {
                    for forward in &card.forwards {
                        port_free(&forward.protocol, &forward.host_addr, forward.host_port).map_err(failed)?;
                    }
                }
                Mode::Internal => self.shared.start_hub(&card.internal).await.map_err(failed)?,
                Mode::Tunnel => port_free("udp", "0.0.0.0", card.tunnel_port).map_err(failed)?,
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

        let dir = dirs.machine(&uuid);
        let pidfile = dirs.pidfile(&uuid);
        let saved = dirs.saved_state(&uuid);
        let swtpm = dirs.swtpm_socket(&uuid);
        let host = qemu::Host {
            dir: &dir,
            qmp: &qmp_path,
            pidfile: &pidfile,
            kvm: qemu::kvm_usable(),
            incoming: saved.is_file(),
            swtpm: &swtpm,
            qga: &qga_path,
            drivers: drivers_image,
            runtime: &dirs.runtime(&uuid),
            hubs: &dirs.hubs(),
        };
        let mut argv = vec![which(&qemu::binary(&machine.arch))?.to_string_lossy().into_owned()];
        argv.extend(qemu::args(&machine, &host));
        if machine.hardware.tpm {
            self.shared.start_tpm(&machine).await?;
        }
        if let Err(error) = unit::start(&self.shared.conn, &unit::name(&uuid), &format!("QVirt machine {}", machine.name), &argv).await {
            self.shared.stop_units(&uuid).await;
            return Err(failed(format!("systemd did not start {}: {error}", unit::name(&uuid))));
        }

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        let qmp = loop {
            match Qmp::connect(&qmp_path).await {
                Ok(qmp) => break qmp,
                Err(error) if tokio::time::Instant::now() >= deadline => {
                    // A QEMU that is still starting would hold the unit and refuse the next
                    // Start; a dead one has left it already.
                    self.shared.stop_units(&uuid).await;
                    return Err(failed(format!(
                        "QEMU did not open its monitor ({error}); see journalctl --user -u {}",
                        unit::name(&uuid)
                    )));
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        };
        if host.incoming {
            if let Err(error) = restore(&qmp, &saved).await {
                self.shared.stop_units(&uuid).await;
                return Err(failed(format!(
                    "the saved state did not load ({error}); discard it to boot the machine afresh"
                )));
            }
            // The guest went on from the state, so the state is history: loading it again
            // would set the guest back against a disk that has moved on.
            if let Err(error) = std::fs::remove_file(&saved) {
                tracing::error!("cannot remove {}: {error}", saved.display());
            }
            remove_screenshot(&dirs.screenshot(&uuid));
            tracing::info!("machine {} restored, kvm {}", machine.name, host.kvm);
        } else {
            tracing::info!("machine {} started, kvm {}", machine.name, host.kvm);
        }
        // QEMU has no option for a card without its cable; the cable comes out at once.
        for (index, _) in machine.networks.iter().enumerate().filter(|(_, card)| !card.link) {
            let unplugged = qmp.execute("set_link", Some(json!({ "name": qemu::netdev_id(index), "up": false }))).await;
            if let Err(error) = unplugged {
                tracing::warn!("the cable of card {} of {} stays in: {error}", index + 1, machine.name);
            }
        }
        self.shared.attach(uuid.clone(), qmp).await;
        if host.incoming {
            self.shared.set_guest_time(uuid);
        }
        Ok(())
    }

    async fn pause(&self, uuid: String) -> fdo::Result<()> {
        let (qmp, paused) = self.shared.live(&uuid).await?;
        if paused {
            return Err(failed("the machine is paused"));
        }
        // The state follows from QEMU's STOP event.
        qmp.execute("stop", None).await.map_err(failed)?;
        Ok(())
    }

    async fn resume(&self, uuid: String) -> fdo::Result<()> {
        let (qmp, paused) = self.shared.live(&uuid).await?;
        if !paused {
            return Err(failed("the machine is not paused"));
        }
        qmp.execute("cont", None).await.map_err(failed)?;
        self.shared.set_guest_time(uuid);
        Ok(())
    }

    async fn save_state(&self, uuid: String) -> fdo::Result<()> {
        let machine = self.load(&uuid)?;
        let (qmp, paused) = self.shared.live(&uuid).await?;
        let saved = self.shared.dirs.saved_state(&uuid);
        // Written under another name and renamed when complete: a half-written state must
        // never be taken for a saved machine.
        let part = saved.with_extension("sav.part");
        qmp.execute("stop", None).await.map_err(failed)?;
        // The screen as the guest is left, for the saved machine's Overview; the state is saved
        // without it as well.
        let screenshot = self.shared.dirs.screenshot(&uuid);
        let dumped = qmp
            .execute(
                "screendump",
                Some(json!({ "filename": screenshot.to_string_lossy(), "format": "png" })),
            )
            .await;
        if let Err(error) = dumped {
            tracing::warn!("no screenshot of {}: {error}", machine.name);
        }
        let written = async {
            set_mapped_ram(&qmp).await?;
            qmp.execute("migrate", Some(json!({ "channels": [file_channel(&part)] })))
                .await
                .map_err(failed)?;
            wait_migration(&qmp).await?;
            std::fs::rename(&part, &saved)
                .map_err(|error| failed(format!("cannot rename {}: {error}", part.display())))
        };
        if let Err(error) = written.await {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&screenshot);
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
        if self.shared.running.lock().await.contains_key(&uuid) {
            return Err(failed("the machine is running"));
        }
        let saved = self.shared.dirs.saved_state(&uuid);
        if !saved.is_file() {
            return Err(failed("the machine has no saved state"));
        }
        std::fs::remove_file(&saved)
            .map_err(|error| failed(format!("cannot remove {}: {error}", saved.display())))?;
        remove_screenshot(&self.shared.dirs.screenshot(&uuid));
        tracing::info!("machine {} discarded its saved state", machine.name);
        self.shared.emit_state(&uuid, State::Stopped).await;
        Ok(())
    }

    async fn shutdown(&self, uuid: String) -> fdo::Result<()> {
        let (qmp, paused) = self.shared.live(&uuid).await?;
        // A paused guest would only see the button when it goes on.
        if paused {
            return Err(failed("the machine is paused"));
        }
        // The guest agent powers off a guest that does not listen to ACPI; without one the
        // power button is all there is.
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
        qmp.execute("system_powerdown", None).await.map_err(failed)?;
        Ok(())
    }

    async fn power_off(&self, uuid: String) -> fdo::Result<()> {
        let qmp = self.shared.qmp(&uuid).await?;
        // QEMU may close the monitor before it answers; either way it is gone.
        let _ = qmp.execute("quit", None).await;
        Ok(())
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
            Ok(answer) => answer.get("host-name").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned(),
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
    async fn drivers_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl Manager {
    fn load(&self, uuid: &str) -> fdo::Result<Machine> {
        // A uuid and nothing else, so it cannot point outside the machines directory.
        uuid::Uuid::parse_str(uuid).map_err(|_| failed("not a machine uuid"))?;
        self.shared.dirs.load(uuid).map_err(failed)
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
            Err("the machine is running: stop it to change its memory, processors, disk or hardware")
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
/// the recording. The rest only changes with the machine stopped (`only_live_changes`).
async fn apply_network(qmp: &Qmp, index: usize, before: &Network, after: &Network, capture: &Path) -> Result<(), String> {
    let netdev = qemu::netdev_id(index);
    if after.mode == Mode::Nat && after.forwards != before.forwards {
        let gone = before.forwards.iter().filter(|forward| !after.forwards.contains(forward));
        let new: Vec<&Forward> = after.forwards.iter().filter(|forward| !before.forwards.contains(forward)).collect();
        // Away first: a rule that only changes its guest port keeps its host port.
        for forward in gone {
            let said = monitor(qmp, &format!("hostfwd_remove {netdev} {}", forward.host_side())).await?;
            if said.contains("not found") {
                tracing::warn!("{}", said.trim());
            }
        }
        for forward in new {
            port_free(&forward.protocol, &forward.host_addr, forward.host_port)?;
            let said = monitor(qmp, &format!("hostfwd_add {netdev} {}", forward.hostfwd())).await?;
            if !said.trim().is_empty() {
                return Err(said.trim().to_owned());
            }
        }
    }
    if after.link != before.link {
        qmp.execute("set_link", Some(json!({ "name": netdev, "up": after.link }))).await?;
    }
    if after.capture != before.capture {
        if after.capture {
            qmp.execute(
                "object-add",
                Some(json!({
                    "qom-type": "filter-dump",
                    "id": qemu::capture_id(index),
                    "netdev": netdev,
                    "file": capture.to_string_lossy(),
                })),
            )
            .await?;
        } else {
            qmp.execute("object-del", Some(json!({ "id": qemu::capture_id(index) }))).await?;
        }
    }
    Ok(())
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
/// icons, or a computer.
fn icon_of(machine: &Machine) -> String {
    if !machine.icon.is_empty() {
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
/// images the machine is given, whose format `qemu-img` finds. Nothing is done to an image yet.
async fn plan_disks(dirs: &Dirs, machine: &Machine, infos: &[DiskInfo]) -> fdo::Result<Vec<PlannedDisk>> {
    const MAX_GIB: u64 = 65536;
    let dir = dirs.machine(&machine.uuid);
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
            let (now, _) = disk_sizes(&path).await;
            let grow = if now > 0 && info.size > now {
                if !kept.format.grows() {
                    return Err(failed(format!("disk {number}: a {} image does not grow", kept.format.as_str())));
                }
                if info.size > MAX_GIB * GIB {
                    return Err(failed(format!("disk {number}: a disk has {MAX_GIB} GiB at most")));
                }
                Some(info.size)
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
        for other in dirs.load_all().iter().filter(|other| other.uuid != machine.uuid) {
            let other_dir = dirs.machine(&other.uuid);
            if other.disks.iter().any(|disk| disk.path(&other_dir) == path) {
                return Err(failed(format!("{} is a disk of {}", path.display(), other.name)));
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

/// The format `qemu-img info` finds an image in. Without `-U`: an image another program holds
/// open for writing is refused here rather than at the start.
async fn image_format(path: &Path) -> fdo::Result<Format> {
    let info = run(&which("qemu-img")?, &[OsStr::new("info"), OsStr::new("--output=json"), path.as_os_str()]).await?;
    let format = serde_json::from_str::<serde_json::Value>(&info)
        .ok()
        .and_then(|info| info.get("format").and_then(serde_json::Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    Format::parse(&format).ok_or_else(|| {
        failed(format!("{}: an image in {format} format, which a machine does not take", path.display()))
    })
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

/// Puts `iso` into the running machine's CD drive `id`, or takes the image out.
async fn change_medium(qmp: &Qmp, id: &str, iso: Option<&Path>) -> Result<serde_json::Value, String> {
    match iso {
        Some(path) => {
            qmp.execute(
                "blockdev-change-medium",
                Some(json!({
                    "id": id,
                    "filename": path.to_string_lossy(),
                    "format": "raw",
                    "read-only-mode": "read-only",
                })),
            )
            .await
        }
        // The guest may hold the tray locked; the drive is emptied all the same.
        None => qmp.execute("eject", Some(json!({ "id": id, "force": true }))).await,
    }
}

/// A machine with a QEMU changes the images in its CD drives and nothing else of them.
fn only_media_changes(was: &[Cd], now: &[Cd]) -> Result<(), &'static str> {
    if was.len() == now.len() && was.iter().zip(now).all(|(was, now)| was.drivers == now.drivers && was.boot == now.boot) {
        Ok(())
    } else {
        Err("stop the machine to add or remove a CD drive, to make one the drivers drive or to change the boot order")
    }
}

/// The disk's size for the guest and what it takes on the host, from `qemu-img info`; zeros
/// when it cannot be read. `-U`: a running machine holds a lock on its disk.
async fn disk_sizes(disk: &Path) -> (u64, u64) {
    let Ok(qemu_img) = which("qemu-img") else {
        return (0, 0);
    };
    let info = run(&qemu_img, &[
        OsStr::new("info"),
        OsStr::new("-U"),
        OsStr::new("--output=json"),
        disk.as_os_str(),
    ])
    .await;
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

/// Loads a saved state into a QEMU started with `-incoming defer` and lets the guest go on.
/// The state carries the stop `SaveState` began with, so the loaded guest stands until `cont`:
/// starting a machine means it runs, whether or not it was paused when saved.
async fn restore(qmp: &Qmp, saved: &Path) -> fdo::Result<()> {
    set_mapped_ram(qmp).await?;
    qmp.execute("migrate-incoming", Some(json!({ "channels": [file_channel(saved)] })))
        .await
        .map_err(failed)?;
    wait_migration(qmp).await?;
    qmp.execute("cont", None).await.map_err(failed)?;
    Ok(())
}

/// Removes the screenshot of a machine that is no longer saved; there may be none.
fn remove_screenshot(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::error!("cannot remove {}: {error}", path.display());
    }
}

fn failed(message: impl Into<String>) -> fdo::Error {
    fdo::Error::Failed(message.into())
}

/// The absolute path of `program` on `PATH`: systemd wants one for `ExecStart`.
fn which(program: &str) -> fdo::Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin".into());
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| failed(format!("{program} is not installed")))
}

/// Runs a program to its end and returns what it printed.
async fn run(program: &Path, args: &[&OsStr]) -> fdo::Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .await
        .map_err(|error| failed(format!("cannot run {}: {error}", program.display())))?;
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
    use qvirt_lib::hardware::Nic;
    use qvirt_lib::network::Network;
    use qvirt_lib::storage::Cd;
    use qvirt_lib::{MachineChanges, State};

    use super::{allowed, follow_machine_model, only_media_changes};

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
        for changes in [&name, &cds, &memory, &bus, &disks] {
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
    fn a_running_machine_changes_only_the_images_in_its_drives() {
        let cd = |iso: Option<&str>, drivers| Cd { iso: iso.map(Into::into), drivers, boot: 0 };
        let was = [cd(None, false), cd(None, true)];
        assert!(only_media_changes(&was, &[cd(Some("/a.iso"), false), cd(None, true)]).is_ok());
        assert!(only_media_changes(&was, &[cd(None, false)]).is_err());
        assert!(only_media_changes(&was, &[Cd { boot: 1, ..cd(None, false) }, cd(None, true)]).is_err());
        assert!(only_media_changes(&was, &[cd(None, false), cd(None, false)]).is_err());
    }
}
