// SPDX-License-Identifier: GPL-3.0-only

//! A daemon that has made-up machines and no QEMU, for looking at the page: one in each state,
//! which do what they are told and have a load and a screen. It takes the daemon's name on the
//! session bus it is started on, so start it on a bus of its own (`dbus-run-session`), never
//! where the real one has machines.
//!
//! `cargo run -p qvirt-web-session --example stand-in`

mod screen;
mod usb;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use qvirt_lib::bridge::{BridgeInfo, Bridges, HELPERS, helper};
use qvirt_lib::folder::FolderInfo;
use qvirt_lib::network::{Forward, NetworkInfo};
use qvirt_lib::snapshot::{SnapshotInfo, SnapshotSettings, Snapshots};
use qvirt_lib::stats::{DeviceActivity, MachineStats};
use qvirt_lib::storage::{CdInfo, DiskInfo, Storage};
use qvirt_lib::usb::{HostDevice, MachineDevice};
use qvirt_lib::vbox::{ImportDisk, ImportNote, ImportPlan, NOTE_FOLDERS_MOUNT, NOTE_SNAPSHOTS};
use qvirt_lib::windows::{FolderDrive, GuestFolders, GuestFoldersState};
use qvirt_lib::{BUILD, BUS_NAME, CreateOptions, DriversStatus, GuestInfo, ImportOptions, MachineChanges, MachineDetails, MachineInfo, OBJECT_PATH, State, template};
use zbus::fdo::{Error, Result};
use zbus::object_server::SignalEmitter;

use screen::Screen;
use usb::Usb;

const GIB: u64 = 1024 * 1024 * 1024;

/// A machine as the bus tells of it.
struct Machine {
    info: MachineInfo,
    details: MachineDetails,
    networks: Vec<NetworkInfo>,
    storage: Storage,
    folders: Vec<FolderInfo>,
    snapshots: Snapshots,
    /// What each snapshot has of disks, by its id.
    then: HashMap<String, Storage>,
    /// How the shared folders stand in the guest.
    guest: GuestFoldersState,
    screen: Arc<Screen>,
}

impl Machine {
    fn new(name: &str, state: State, group: &str, os: &str, icon: &str) -> Self {
        let uuid = format!("00000000-0000-4000-8000-{:012x}", name.bytes().fold(0_u64, |sum, byte| sum * 31 % 0xffff_ffff + u64::from(byte)));
        let iso = "/home/olha/iso/archlinux-2026.12.01-x86_64.iso";
        Self {
            info: MachineInfo { uuid, name: name.into(), state: state.as_str().into(), group: group.into(), os: os.into(), icon: icon.into() },
            details: MachineDetails {
                group: group.into(),
                cpus: 4,
                memory_mib: 4096,
                disk_bytes: 64 * GIB,
                disk_used_bytes: 12 * GIB,
                iso: iso.into(),
                machine_type: "pc-q35-11.1".into(),
                firmware: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                arch: "x86_64".into(),
                os: os.into(),
                boot: "uefi".into(),
                disk_bus: "virtio".into(),
                nic: "virtio".into(),
                video: "virtio".into(),
                usb: "xhci".into(),
                tpm: os.starts_with("windows"),
                drivers: false,
                clock: "utc".into(),
                hyperv: false,
                sync_time: true,
                agent_shutdown: true,
                fit_screen: true,
            },
            networks: vec![NetworkInfo {
                mode: "nat".into(),
                nic: "virtio".into(),
                nat_net: "10.0.2.0/24".into(),
                forwards: vec![Forward { protocol: "tcp".into(), host_addr: "127.0.0.1".into(), host_port: 2222, guest_port: 22 }],
                mac: "52:54:00:12:34:56".into(),
                link: true,
                ..NetworkInfo::default()
            }],
            storage: Storage {
                disks: vec![DiskInfo { file: "/home/olha/.qvirt/disk.qcow2".into(), format: "qcow2".into(), bus: "virtio".into(), read_only: false, size: 64 * GIB, used: 12 * GIB, own: true, boot: 0 }],
                cds: vec![CdInfo { iso: iso.into(), drivers: false, boot: 0 }],
            },
            folders: vec![FolderInfo { path: "/home/olha/Документи".into(), tag: "docs".into(), read_only: true, state: "missing".into() }],
            snapshots: Snapshots::default(),
            then: HashMap::new(),
            guest: if os.starts_with("windows") { GuestFoldersState::Unconnected } else { GuestFoldersState::Other },
            screen: Screen::new(name),
        }
    }

    /// Takes what the page sent, and knows of the rules only what the page has to show an error for.
    fn change(&mut self, changes: MachineChanges) -> Result<()> {
        fn put<T>(into: &mut T, new: Option<T>) {
            if let Some(new) = new {
                *into = new;
            }
        }
        if changes.needs_stopped() && self.info.state() != Some(State::Stopped) {
            return Err(Error::Failed("stop the machine first".into()));
        }
        if changes.name.as_deref() == Some("taken") {
            return Err(Error::Failed("there is a machine <taken> already".into()));
        }
        let had = |file: &str| self.storage.disks.iter().any(|disk| disk.file == file);
        let new = changes.disks.iter().flatten().filter(|disk| !disk.file.is_empty() && !had(&disk.file));
        if let Some(disk) = new.into_iter().find(|disk| disk.file.ends_with("broken.qcow2")) {
            return Err(Error::Failed(format!("{}: an image with a <backing file>", disk.file)));
        }
        if let Some(folder) = changes.folders.iter().flatten().find(|folder| folder.path.contains("/.qvirt/") && !folder.read_only) {
            return Err(Error::Failed(format!("{} cannot be shared for writing", folder.path)));
        }
        put(&mut self.info.name, changes.name);
        put(&mut self.info.icon, changes.icon);
        put(&mut self.info.group, changes.group);
        self.details.group.clone_from(&self.info.group);
        put(&mut self.details.memory_mib, changes.memory_mib);
        put(&mut self.details.cpus, changes.cpus);
        put(&mut self.details.boot, changes.firmware);
        put(&mut self.details.disk_bus, changes.disk_bus);
        put(&mut self.details.nic, changes.nic);
        put(&mut self.details.video, changes.video);
        put(&mut self.details.usb, changes.usb);
        put(&mut self.details.tpm, changes.tpm);
        put(&mut self.details.clock, changes.clock);
        put(&mut self.details.hyperv, changes.hyperv);
        put(&mut self.details.sync_time, changes.sync_time);
        put(&mut self.details.agent_shutdown, changes.agent_shutdown);
        put(&mut self.details.fit_screen, changes.fit_screen);
        put(&mut self.storage.disks, changes.disks);
        put(&mut self.storage.cds, changes.cds);
        put(&mut self.networks, changes.networks);
        put(&mut self.folders, changes.folders);
        for (index, disk) in self.storage.disks.iter_mut().enumerate().filter(|(_, disk)| disk.file.is_empty()) {
            disk.file = format!("/home/olha/.qvirt/disk-{index}.qcow2");
        }
        for disk in self.storage.disks.iter_mut().filter(|disk| disk.format.is_empty()) {
            disk.format = if disk.file.contains(".qcow2") { "qcow2" } else { "raw" }.into();
            disk.size = 8 * GIB;
        }
        for folder in self.folders.iter_mut().filter(|folder| folder.state.is_empty()) {
            folder.state = "ready".into();
        }
        self.details.disk_bytes = self.storage.disks.first().map_or(0, |disk| disk.size);
        self.details.iso = self.storage.cds.first().map(|cd| cd.iso.clone()).unwrap_or_default();
        Ok(())
    }
}

/// What an import of the file `path` would make; one called `broken` is refused, `far disk` has a disk
/// and `far cd` an image that did not come with it.
fn plan(path: &str) -> Result<ImportPlan> {
    let path = Path::new(path);
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if name == "broken" {
        return Err(Error::Failed(format!("{}: there is no <machine> in it", path.display())));
    }
    // Of a link the file it leads to, as the daemon does.
    let path = &path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let foreign = path.extension().is_some_and(|extension| extension == "vbox");
    let beside = |file: &str| path.with_file_name(file).display().to_string();
    let docs = "/home/olha/docs";
    let mut cds = vec![String::new()];
    let mut sources = if foreign { vec![docs.to_owned(), beside("disk.vdi")] } else { vec![path.display().to_string()] };
    if name == "far disk" {
        sources.push(beside("../../disks/other.qcow2"));
    }
    if name == "far cd" {
        cds.push("/etc/hostname".into());
        sources.push("/etc/hostname".into());
    }
    let note = |code: &str| ImportNote { code: code.into(), detail: String::new() };
    let disk = |file: &str| ImportDisk { source: format!("{}/{file}", path.display()), format: "vmdk".into(), bus: "sata".into(), size: 40 * GIB, used: 3 * GIB, reserved: 0 };
    Ok(ImportPlan {
        name,
        os: "windows10".into(),
        memory_mib: 8192,
        cpus: 4,
        firmware: "uefi".into(),
        disk_bus: "sata".into(),
        nic: "e1000".into(),
        video: "vga".into(),
        usb: "xhci".into(),
        clock: "localtime".into(),
        disks: vec![disk("disk001.vmdk"), disk("a disk with a long name of its own <2>.vmdk")],
        cds,
        networks: vec![NetworkInfo { mode: "nat".into(), nic: "e1000".into(), nat_net: "10.0.2.0/24".into(), link: true, ..NetworkInfo::default() }],
        folders: if foreign { vec![FolderInfo { path: docs.into(), tag: "docs".into(), read_only: false, state: "ready".into() }] } else { Vec::new() },
        sources,
        notes: if foreign { vec![note(NOTE_SNAPSHOTS), note(NOTE_FOLDERS_MOUNT)] } else { Vec::new() },
        ..ImportPlan::default()
    })
}

struct StandIn {
    machines: Mutex<Vec<Machine>>,
    usb: Arc<Usb>,
    since: Instant,
}

impl StandIn {
    fn new() -> Self {
        let machines = vec![
            Machine::new("arch", State::Running, "", "arch", "distributor-logo-archlinux"),
            Machine::new("<b>Довга & \"незвична\" назва</b> машини, що не вміщається", State::Stopped, "", "", "computer"),
            Machine::new("db", State::Paused, "Сервери", "debian", "distributor-logo-debian"),
            Machine::new("web", State::Saved, "Сервери", "ubuntu", "distributor-logo-ubuntu"),
            Machine::new("windows", State::Stopped, "Робота", "windows11", "windows"),
        ];
        let usb = Usb::new(&machines[3].info.uuid, machines.iter().filter(|machine| machine.info.state().is_some_and(State::alive)).map(|machine| machine.info.uuid.clone()).collect());
        Self { machines: Mutex::new(machines), usb, since: Instant::now() }
    }

    fn with<T>(&self, uuid: &str, read: impl FnOnce(&mut Machine) -> T) -> Result<T> {
        let mut machines = self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?;
        machines.iter_mut().find(|machine| machine.info.uuid == uuid).map(read).ok_or_else(|| Error::Failed(format!("there is no machine {uuid}")))
    }

    async fn turn(&self, uuid: &str, state: State, signals: &SignalEmitter<'_>) -> Result<()> {
        // A real one takes a moment too.
        tokio::time::sleep(Duration::from_millis(400)).await;
        let ran = self.with(uuid, |machine| {
            let ran = machine.info.state().is_some_and(State::alive);
            state.as_str().clone_into(&mut machine.info.state);
            if !state.alive() {
                machine.screen.close();
            }
            ran
        })?;
        if !state.alive() {
            self.usb.stop(uuid);
        } else if !ran {
            // After the answer, as the daemon does.
            tokio::spawn(Arc::clone(&self.usb).settle(uuid.to_owned(), signals.to_owned()));
        }
        Ok(Self::state_changed(signals, uuid, state.as_str()).await?)
    }
}

// reason: the bus's methods as the real daemon has them, asked or not for what they take.
#[allow(clippy::unused_self, clippy::needless_pass_by_value)]
#[zbus::interface(name = "fun.wmde.QVirt.Manager1")]
impl StandIn {
    fn version(&self) -> &'static str {
        BUILD
    }

    fn list_machines(&self) -> Result<Vec<MachineInfo>> {
        let machines = self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?;
        Ok(machines.iter().map(|machine| machine.info.clone()).collect())
    }

    fn machine_details(&self, uuid: &str) -> Result<MachineDetails> {
        self.with(uuid, |machine| machine.details.clone())
    }

    fn machine_networks(&self, uuid: &str) -> Result<Vec<NetworkInfo>> {
        self.with(uuid, |machine| machine.networks.clone())
    }

    fn machine_storage(&self, uuid: &str) -> Result<Storage> {
        self.with(uuid, |machine| machine.storage.clone())
    }

    fn machine_folders(&self, uuid: &str) -> Result<Vec<FolderInfo>> {
        self.with(uuid, |machine| machine.folders.clone())
    }

    fn host_usb(&self) -> Vec<HostDevice> {
        self.usb.host()
    }

    fn machine_usb(&self, uuid: &str) -> Result<Vec<MachineDevice>> {
        self.with(uuid, |_| self.usb.machine(uuid))
    }

    async fn attach_usb(&self, uuid: &str, port: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.with(uuid, |_| ())?;
        self.usb.attach(uuid, port, &signals).await
    }

    async fn detach_usb(&self, uuid: &str, port: &str, id: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.usb.detach(uuid, port, id, &signals).await
    }

    fn host_bridges(&self) -> Bridges {
        let bridge = |name: &str, allowed, wireless| BridgeInfo { name: name.into(), allowed, wireless, ports: true };
        Bridges { helper: helper::OK.into(), helper_path: HELPERS[0].into(), acl_read: true, bridges: vec![bridge("br0", true, false), bridge("br1", false, false)] }
    }

    fn machine_stats(&self, uuid: &str) -> Result<MachineStats> {
        let time = self.since.elapsed();
        let time_usec = u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        // reason: a curve to look at.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let wave = |period: f64, height: f64| ((1.0 + (time.as_secs_f64() / period).sin()) * height) as u64;
        self.with(uuid, |_| MachineStats {
            time_usec,
            cpu_usec: time_usec + wave(3.0, 3_000_000.0),
            memory_bytes: 2 * GIB + wave(20.0, 5e8),
            disk_read_bytes: time_usec * 6 + wave(5.0, 2e7),
            disk_written_bytes: time_usec * 3 + wave(2.0, 4e6),
        })
    }

    fn guest_info(&self, uuid: &str) -> Result<GuestInfo> {
        self.with(uuid, |machine| GuestInfo { agent: true, hostname: machine.info.name.clone(), addresses: vec!["10.0.2.15".into(), "fec0::5054:ff:fe12:3456".into()] })
    }

    fn drivers_status(&self) -> DriversStatus {
        DriversStatus { state: "absent".into(), ..DriversStatus::default() }
    }

    fn log(&self, uuid: &str, lines: u32) -> Result<Vec<String>> {
        self.with(uuid, |machine| {
            (1..=lines.min(80)).map(|line| format!("Dec 26 12:00:{:02} server qemu-system-x86_64[4242]: {line}: <{}>", line % 60, machine.info.name)).collect()
        })
    }

    /// A machine without a system refuses to start, to have an error to look at.
    async fn start(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        if self.with(uuid, |machine| machine.info.os.is_empty())? {
            return Err(Error::Failed("QEMU did not start: <no bootable device>\nqemu-system-x86_64: exit status 1".into()));
        }
        self.turn(uuid, State::Running, &signals).await
    }

    async fn resume(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Running, &signals).await
    }

    async fn pause(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Paused, &signals).await
    }

    fn reset(&self, uuid: &str) -> Result<()> {
        self.with(uuid, |machine| screen::write(&machine.info.name, "reset"))
    }

    fn open_display(&self, uuid: &str) -> Result<zbus::OwnedFd> {
        let screen = self.with(uuid, |machine| machine.info.state().is_some_and(State::alive).then(|| Arc::clone(&machine.screen)))?;
        let screen = screen.ok_or_else(|| Error::Failed("the machine is not running".into()))?;
        Ok(screen.open()?.into())
    }

    /// The disk works every other second, the network each time it is asked.
    fn device_activity(&self, uuid: &str) -> Result<Vec<DeviceActivity>> {
        let time = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        let device = |device: &str, reads| DeviceActivity { device: device.into(), reads, writes: 0 };
        self.with(uuid, |_| vec![device("disk", time / 2000 * 1000 + (time % 2000).min(1000)), device("cd", 1), device("network", time)])
    }

    async fn save_state(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Saved, &signals).await
    }

    async fn shutdown(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Stopped, &signals).await
    }

    async fn power_off(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Stopped, &signals).await
    }

    async fn discard_state(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.turn(uuid, State::Stopped, &signals).await
    }

    async fn delete_machine(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        self.with(uuid, |_| ())?;
        self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?.retain(|machine| machine.info.uuid != uuid);
        Ok(Self::machines_changed(&signals).await?)
    }

    /// Knows of the rules only the taken name, for the page to have an error to show.
    async fn create_machine(&self, name: &str, os: &str, options: CreateOptions, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<String> {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let template = template::find(os).ok_or_else(|| Error::Failed(format!("there is no template {os}")))?;
        let mut machine = Machine::new(name, State::Stopped, options.group.as_deref().unwrap_or_default(), os, template.icon);
        machine.folders.clear();
        machine.change(MachineChanges {
            name: Some(name.to_owned()),
            memory_mib: Some(options.memory_mib.unwrap_or(template.memory_mib)),
            cpus: Some(options.cpus.unwrap_or(template.cpus)),
            cds: Some(vec![CdInfo { iso: options.iso.unwrap_or_default(), drivers: false, boot: 0 }]),
            ..MachineChanges::default()
        })?;
        let uuid = machine.info.uuid.clone();
        self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?.push(machine);
        Self::machines_changed(&signals).await?;
        Ok(uuid)
    }

    fn inspect_import(&self, path: &str) -> Result<ImportPlan> {
        plan(path)
    }

    /// Takes a few seconds, as a copy of disks does.
    async fn import_machine(&self, path: &str, options: ImportOptions, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<String> {
        let plan = plan(path)?;
        let left = |source: &str| options.folders == Some(false) && plan.folders.iter().any(|folder| folder.path == source);
        if let Some(other) = plan.sources.iter().filter(|source| !left(source)).find(|source| options.sources.as_ref().is_some_and(|sources| !sources.contains(source))) {
            return Err(Error::Failed(format!("the import would take {other}")));
        }
        let total: u64 = plan.disks.iter().map(|disk| disk.used).sum();
        for step in 0..=10 {
            Self::import_progress(&signals, path, total / 10 * step, total).await?;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let name = options.name.unwrap_or(plan.name);
        let mut machine = Machine::new(&name, State::Stopped, options.group.as_deref().unwrap_or_default(), &plan.os, "windows");
        machine.folders = if options.folders == Some(false) { Vec::new() } else { plan.folders };
        machine.change(MachineChanges { name: Some(name), ..MachineChanges::default() })?;
        let uuid = machine.info.uuid.clone();
        self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?.push(machine);
        Self::machines_changed(&signals).await?;
        Ok(uuid)
    }

    fn machine_snapshots(&self, uuid: &str) -> Result<Snapshots> {
        self.with(uuid, |machine| machine.snapshots.clone())
    }

    fn snapshot_settings(&self, uuid: &str, id: &str) -> Result<SnapshotSettings> {
        self.with(uuid, |machine| SnapshotSettings { storage: machine.then.get(id).cloned().unwrap_or_default(), ..SnapshotSettings::default() })
    }

    fn guest_folders(&self, uuid: &str) -> Result<GuestFolders> {
        self.with(uuid, |machine| {
            let drive = |(place, folder): (usize, &FolderInfo)| FolderDrive { tag: folder.tag.clone(), drive: format!("{}:", char::from(b'Z'.saturating_sub(u8::try_from(place).unwrap_or(0)))), connected: true };
            let connected = machine.guest == GuestFoldersState::Connected;
            GuestFolders::of(machine.guest, if connected { machine.folders.iter().enumerate().map(drive).collect() } else { Vec::new() })
        })
    }

    /// Refuses when one of the folders is called `refused`.
    async fn connect_folders(&self, uuid: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<GuestFolders> {
        let refused = self.with(uuid, |machine| {
            let refused = machine.folders.iter().any(|folder| folder.tag == "refused");
            if !refused {
                machine.guest = GuestFoldersState::Connecting;
            }
            refused
        })?;
        if refused {
            return Err(Error::Failed("Windows did not install <WinFsp>".into()));
        }
        Self::guest_folders_changed(&signals, uuid).await?;
        tokio::time::sleep(Duration::from_secs(2)).await;
        self.with(uuid, |machine| machine.guest = GuestFoldersState::Connected)?;
        Self::guest_folders_changed(&signals, uuid).await?;
        self.guest_folders(uuid)
    }

    /// Refuses the name `refused`, for the page to have an error to show.
    async fn create_snapshot(&self, uuid: &str, name: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<String> {
        tokio::time::sleep(Duration::from_millis(600)).await;
        if name == "refused" {
            return Err(Error::Failed("there is no room for the <snapshot>".into()));
        }
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        let id = self.with(uuid, |machine| {
            let snapshots = &mut machine.snapshots;
            let id = (1..=u32::MAX).map(|number| number.to_string()).find(|id| snapshots.with_id(id).is_none()).unwrap_or_default();
            let memory_bytes = if machine.info.state().is_some_and(State::alive) { GIB } else { 0 };
            let parent = std::mem::replace(&mut snapshots.current, id.clone());
            machine.then.insert(id.clone(), machine.storage.clone());
            snapshots.list.push(SnapshotInfo { id: id.clone(), name: name.into(), parent, created: i64::try_from(created).unwrap_or_default(), memory_bytes });
            id
        })?;
        Self::snapshots_changed(&signals, uuid).await?;
        Ok(id)
    }

    async fn restore_snapshot(&self, uuid: &str, id: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        let memory = self.with(uuid, |machine| {
            let memory = machine.snapshots.with_id(id).map(|snapshot| snapshot.memory_bytes > 0);
            id.clone_into(&mut machine.snapshots.current);
            // It is another QEMU afterwards.
            machine.screen.close();
            memory
        })?;
        let memory = memory.ok_or_else(|| Error::Failed(format!("there is no snapshot {id}")))?;
        self.turn(uuid, if memory { State::Running } else { State::Stopped }, &signals).await?;
        Ok(Self::snapshots_changed(&signals, uuid).await?)
    }

    async fn delete_snapshot(&self, uuid: &str, id: &str, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        tokio::time::sleep(Duration::from_millis(400)).await;
        self.with(uuid, |machine| {
            let snapshots = &mut machine.snapshots;
            snapshots.list.retain(|snapshot| snapshot.id != id);
            if snapshots.current == id {
                snapshots.current.clear();
            }
        })?;
        Ok(Self::snapshots_changed(&signals, uuid).await?)
    }

    async fn update_machine(&self, uuid: &str, changes: MachineChanges, #[zbus(signal_emitter)] signals: SignalEmitter<'_>) -> Result<()> {
        tokio::time::sleep(Duration::from_millis(400)).await;
        self.with(uuid, |machine| machine.change(changes))??;
        Ok(Self::machines_changed(&signals).await?)
    }

    fn capture_screen(&self, uuid: &str) -> Result<Vec<u8>> {
        self.with(uuid, |_| picture(self.since.elapsed().as_secs()))
    }

    fn machine_screenshot(&self, uuid: &str) -> Result<Vec<u8>> {
        self.with(uuid, |_| picture(0))
    }

    #[zbus(signal)]
    async fn state_changed(signals: &SignalEmitter<'_>, uuid: &str, state: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn machines_changed(signals: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn guest_folders_changed(signals: &SignalEmitter<'_>, uuid: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn snapshots_changed(signals: &SignalEmitter<'_>, uuid: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn usb_changed(signals: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn import_progress(signals: &SignalEmitter<'_>, path: &str, done: u64, total: u64) -> zbus::Result<()>;
}

/// A screen of 160 x 100 in PNG: a gradient with a bar that moves a step a second.
fn picture(second: u64) -> Vec<u8> {
    const WIDTH: u8 = 160;
    const HEIGHT: u8 = 100;
    let mut lines = Vec::new();
    for y in 0..HEIGHT {
        lines.push(0);
        for x in 0..WIDTH {
            let bar = u64::from(x / 8) == second % u64::from(WIDTH / 8);
            lines.extend(if bar { [255, 255, 255] } else { [0, y, 60 + x] });
        }
    }
    let crc = |bytes: &[u8]| !bytes.iter().fold(u32::MAX, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())));
    let (a, b) = lines.iter().fold((1_u32, 0_u32), |(a, b), byte| ((a + u32::from(*byte)) % 65521, (b + a + u32::from(*byte)) % 65521));
    // One stored block of deflate: the picture is less than 64 KiB.
    let length = u16::try_from(lines.len()).expect("a small picture");
    let mut data = vec![0x78, 0x01, 0x01];
    data.extend(length.to_le_bytes());
    data.extend((!length).to_le_bytes());
    data.extend(&lines);
    data.extend(((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, body) in [(b"IHDR", vec![0, 0, 0, WIDTH, 0, 0, 0, HEIGHT, 8, 2, 0, 0, 0]), (b"IDAT", data), (b"IEND", Vec::new())] {
        let chunk = [kind.as_slice(), &body].concat();
        png.extend(u32::try_from(body.len()).expect("a small picture").to_be_bytes());
        png.extend(&chunk);
        png.extend(crc(&chunk).to_be_bytes());
    }
    png
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> zbus::Result<()> {
    let _connection = zbus::connection::Builder::session().name(BUS_NAME).serve_at(OBJECT_PATH, StandIn::new()).build().await?;
    std::future::pending().await
}
