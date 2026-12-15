// SPDX-License-Identifier: GPL-3.0-only

//! `fun.wmde.QVirt.Manager1`: the machines of the user, what runs, and the way to a running
//! machine's screen. A machine is alive (running or paused) while the daemon holds a QMP
//! connection to it; the end of that connection is the machine stopping, or being saved when
//! its saved state is on disk. Paused or running is what QEMU's `STOP` and `RESUME` say.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use qvirt_lib::stats::MachineStats;
use qvirt_lib::{MachineDetails, MachineInfo, OBJECT_PATH, State};
use serde_json::json;
use tokio::process::Command;
use tokio::sync::Mutex;
use zbus::fdo;
use zbus::object_server::SignalEmitter;

use crate::machine::{self, Dirs, Firmware, Machine};
use crate::qmp::{self, Migration, Qmp};
use crate::{firmware, proc, qemu, unit};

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
}

struct Shared {
    conn: zbus::Connection,
    dirs: Dirs,
    running: Mutex<HashMap<String, Live>>,
    /// Held while a machine is created: two at once could both find the name free.
    creating: Mutex<()>,
    /// Numbers the descriptors handed to QEMU, so two displays opened at once do not mix.
    next_fd: AtomicU64,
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
                self.shared.attach(machine.uuid, qmp).await;
            } else {
                tracing::debug!("stale monitor of {}", machine.name);
            }
        }
    }
}

impl Shared {
    async fn attach(self: &Arc<Self>, uuid: String, qmp: Arc<Qmp>) {
        let paused = match qmp.execute("query-status", None).await {
            Ok(status) => qmp::paused(&status),
            Err(error) => {
                tracing::warn!("no status of {uuid}: {error}");
                false
            }
        };
        let events = qmp.events();
        self.running.lock().await.insert(uuid.clone(), Live { qmp: qmp.clone(), paused });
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
    async fn build(&self, machine: &Machine, dir: &Path, disk_gib: u32, uefi: &firmware::Uefi) -> fdo::Result<()> {
        let qemu_img = which("qemu-img")?;
        let disk = dir.join(machine::DISK);
        let size = format!("{disk_gib}G");
        run(&qemu_img, &[
            OsStr::new("create"),
            OsStr::new("-q"),
            OsStr::new("-f"),
            OsStr::new("qcow2"),
            disk.as_os_str(),
            OsStr::new(&size),
        ])
        .await?;
        // The variables are the machine's own copy of the template, in qcow2 from the start:
        // savevm refuses a machine with any writable block device that is not qcow2.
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
        self.dirs.save(machine).map_err(failed)
    }
}

#[zbus::interface(name = "fun.wmde.QVirt.Manager1")]
impl Manager {
    #[allow(clippy::unused_self)] // the macro needs a method, not an associated function
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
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
                uuid: machine.uuid,
                name: machine.name,
                group: machine.group,
            })
            .collect()
    }

    async fn machine_details(&self, uuid: String) -> fdo::Result<MachineDetails> {
        let machine = self.load(&uuid)?;
        let (disk_bytes, disk_used_bytes) = disk_sizes(&self.shared.dirs.machine(&uuid).join(machine::DISK)).await;
        Ok(MachineDetails {
            group: machine.group,
            cpus: machine.cpus,
            memory_mib: machine.memory_mib,
            disk_bytes,
            disk_used_bytes,
            iso: machine
                .iso
                .map(|iso| iso.to_string_lossy().into_owned())
                .unwrap_or_default(),
            machine_type: machine.machine_type,
            firmware: machine.firmware.code.to_string_lossy().into_owned(),
            arch: machine.arch,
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

    async fn create_machine(
        &self,
        name: String,
        group: String,
        iso: String,
        disk_gib: u32,
        memory_mib: u32,
        cpus: u32,
    ) -> fdo::Result<String> {
        let _creating = self.shared.creating.lock().await;
        let name = name.trim().to_owned();
        if !machine::valid_name(&name) {
            return Err(failed("the name is empty, too long or has a control character"));
        }
        let group = normalize_group(&group)?;
        if self.shared.dirs.load_all().iter().any(|machine| machine.name == name) {
            return Err(failed(format!("a machine named {name} exists")));
        }
        if !(1..=65536).contains(&disk_gib) || !(64..=1_048_576).contains(&memory_mib) || !(1..=256).contains(&cpus) {
            return Err(failed("disk, memory or processors out of range"));
        }
        let iso = if iso.is_empty() {
            None
        } else {
            let iso = PathBuf::from(iso);
            if !iso.is_absolute() || !iso.is_file() {
                return Err(failed(format!("{} is not a file", iso.display())));
            }
            Some(iso)
        };

        let emulator = which(&qemu::binary(ARCH))?;
        let help = run(&emulator, &[OsStr::new("-machine"), OsStr::new("help")]).await?;
        let machine_type = qemu::resolve_alias(&help, "q35")
            .ok_or_else(|| failed("this QEMU has no q35 machine"))?;
        let uefi = firmware::find_uefi(&firmware::search_dirs(), ARCH, &machine_type)
            .ok_or_else(|| failed(format!("no UEFI firmware for {ARCH} {machine_type}; install edk2-ovmf")))?;

        let machine = Machine {
            name,
            group,
            uuid: uuid::Uuid::new_v4().to_string(),
            arch: ARCH.to_owned(),
            machine_type,
            cpus,
            memory_mib,
            iso,
            firmware: Firmware {
                code: uefi.code.clone(),
                code_format: uefi.code_format.clone(),
            },
        };
        let dir = self.shared.dirs.machine(&machine.uuid);
        std::fs::create_dir_all(&dir)
            .map_err(|error| failed(format!("cannot create {}: {error}", dir.display())))?;
        if let Err(error) = self.shared.build(&machine, &dir, disk_gib, &uefi).await {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        tracing::info!("machine {} created as {}", machine.name, machine.uuid);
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

        let dir = dirs.machine(&uuid);
        let pidfile = dirs.pidfile(&uuid);
        let saved = dirs.saved_state(&uuid);
        let host = qemu::Host {
            dir: &dir,
            qmp: &qmp_path,
            pidfile: &pidfile,
            kvm: qemu::kvm_usable(),
            incoming: saved.is_file(),
        };
        let mut argv = vec![which(&qemu::binary(&machine.arch))?.to_string_lossy().into_owned()];
        argv.extend(qemu::args(&machine, &host));
        unit::start(&self.shared.conn, &uuid, &format!("QVirt machine {}", machine.name), &argv)
            .await
            .map_err(|error| failed(format!("systemd did not start {}: {error}", unit::name(&uuid))))?;

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        let qmp = loop {
            match Qmp::connect(&qmp_path).await {
                Ok(qmp) => break qmp,
                Err(error) if tokio::time::Instant::now() >= deadline => {
                    // A QEMU that is still starting would hold the unit and refuse the next
                    // Start; a dead one has left it already.
                    let _ = unit::stop(&self.shared.conn, &uuid).await;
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
                let _ = unit::stop(&self.shared.conn, &uuid).await;
                return Err(failed(format!(
                    "the saved state did not load ({error}); discard it to boot the machine afresh"
                )));
            }
            // The guest went on from the state, so the state is history: loading it again
            // would set the guest back against a disk that has moved on.
            if let Err(error) = std::fs::remove_file(&saved) {
                tracing::error!("cannot remove {}: {error}", saved.display());
            }
            tracing::info!("machine {} restored, kvm {}", machine.name, host.kvm);
        } else {
            tracing::info!("machine {} started, kvm {}", machine.name, host.kvm);
        }
        self.shared.attach(uuid, qmp).await;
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

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, uuid: &str, state: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn machines_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl Manager {
    fn load(&self, uuid: &str) -> fdo::Result<Machine> {
        // A uuid and nothing else, so it cannot point outside the machines directory.
        uuid::Uuid::parse_str(uuid).map_err(|_| failed("not a machine uuid"))?;
        self.shared.dirs.load(uuid).map_err(failed)
    }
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
