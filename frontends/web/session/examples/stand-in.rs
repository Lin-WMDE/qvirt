// SPDX-License-Identifier: GPL-3.0-only

//! A daemon that has made-up machines and no QEMU, for looking at the page: one in each state,
//! which do what they are told and have a load and a screen. It takes the daemon's name on the
//! session bus it is started on, so start it on a bus of its own (`dbus-run-session`), never
//! where the real one has machines.
//!
//! `cargo run -p qvirt-web-session --example stand-in`

use std::sync::Mutex;
use std::time::{Duration, Instant};

use qvirt_lib::bridge::{BridgeInfo, Bridges, HELPERS, helper};
use qvirt_lib::folder::FolderInfo;
use qvirt_lib::network::{Forward, NetworkInfo};
use qvirt_lib::stats::MachineStats;
use qvirt_lib::storage::{CdInfo, DiskInfo, Storage};
use qvirt_lib::{BUILD, BUS_NAME, CreateOptions, DriversStatus, GuestInfo, MachineChanges, MachineDetails, MachineInfo, OBJECT_PATH, State, template};
use zbus::fdo::{Error, Result};
use zbus::object_server::SignalEmitter;

const GIB: u64 = 1024 * 1024 * 1024;

/// A machine as the bus tells of it.
struct Machine {
    info: MachineInfo,
    details: MachineDetails,
    networks: Vec<NetworkInfo>,
    storage: Storage,
    folders: Vec<FolderInfo>,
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
        put(&mut self.storage.disks, changes.disks);
        put(&mut self.storage.cds, changes.cds);
        put(&mut self.networks, changes.networks);
        put(&mut self.folders, changes.folders);
        for (index, disk) in self.storage.disks.iter_mut().enumerate().filter(|(_, disk)| disk.file.is_empty()) {
            disk.file = format!("/home/olha/.qvirt/disk-{index}.qcow2");
        }
        self.details.disk_bytes = self.storage.disks.first().map_or(0, |disk| disk.size);
        self.details.iso = self.storage.cds.first().map(|cd| cd.iso.clone()).unwrap_or_default();
        Ok(())
    }
}

struct StandIn {
    machines: Mutex<Vec<Machine>>,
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
        Self { machines: Mutex::new(machines), since: Instant::now() }
    }

    fn with<T>(&self, uuid: &str, read: impl FnOnce(&mut Machine) -> T) -> Result<T> {
        let mut machines = self.machines.lock().map_err(|_| Error::Failed("the machines are lost".into()))?;
        machines.iter_mut().find(|machine| machine.info.uuid == uuid).map(read).ok_or_else(|| Error::Failed(format!("there is no machine {uuid}")))
    }

    async fn turn(&self, uuid: &str, state: State, signals: &SignalEmitter<'_>) -> Result<()> {
        // A real one takes a moment too.
        tokio::time::sleep(Duration::from_millis(400)).await;
        self.with(uuid, |machine| state.as_str().clone_into(&mut machine.info.state))?;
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
