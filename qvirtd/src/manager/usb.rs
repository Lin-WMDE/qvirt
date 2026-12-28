// SPDX-License-Identifier: GPL-3.0-only

//! Which machine has which USB device of the host, see `crate::usb` for how one gets there.
//!
//! A machine is given the devices of its `[[usb]]` whenever they are plugged in: when it starts,
//! when the daemon takes it over and when a device comes. One device is connected at a time, so
//! there is one password window at a time and no two machines go after one device.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use qvirt_lib::usb::{HostDevice, LinkState, MachineDevice, guest_ports};
use qvirt_usb::Device;
use tokio::sync::{Mutex, OwnedMutexGuard, watch};
use zbus::fdo;
use zbus::object_server::SignalEmitter;

use super::{Manager, OBJECT_PATH, Shared, UNIT_END_TIMEOUT, failed};
use crate::machine::Machine;
use crate::qmp::Qmp;
use crate::unit;
use crate::usb::{self, Mounts, Refusal, Watch, Way, Who, taken_away};

/// How often a machine whose QEMU is ending is looked at for the next one.
const NEXT_POLL: Duration = Duration::from_millis(100);

/// A device in a machine.
struct Link {
    who: Who,
    /// The daemon's copy of what QEMU was given, to let the host have the device back if QEMU does
    /// not. None for one a daemon before this one gave.
    descriptor: Option<OwnedFd>,
}

/// The device being connected: there is one at a time.
struct Connecting {
    uuid: String,
    device: Device,
    /// Why it is to stay with the host after all, once it is.
    stays: watch::Sender<Option<Refusal>>,
}

impl Connecting {
    /// Has the device stay with the host, and the question about it taken back. The first reason
    /// counts.
    fn stop(&self, why: Refusal) {
        self.stays.send_if_modified(|stays| {
            let first = stays.is_none();
            stays.get_or_insert(why);
            first
        });
    }

    fn stays(&self) -> Option<Refusal> {
        self.stays.borrow().clone()
    }
}

/// A device a machine does not get until it is plugged in anew or asked for by the user.
struct Failure {
    who: Who,
    reason: String,
}

#[derive(Default)]
struct State {
    /// By the machine's uuid.
    links: HashMap<String, Vec<Link>>,
    failures: HashMap<String, Vec<Failure>>,
    connecting: Option<Connecting>,
}

/// The USB devices of the host the machines have.
#[derive(Default)]
pub struct Devices {
    way: Way,
    /// Held while a device is connected, a password window and all.
    turn: Mutex<()>,
    state: std::sync::Mutex<State>,
}

impl Devices {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The uuid of the machine that has the device.
    fn holder(&self, who: &Who) -> Option<String> {
        let state = self.state();
        state.links.iter().find(|(_, links)| links.iter().any(|link| link.who == *who)).map(|(uuid, _)| uuid.clone())
    }

    fn fail(&self, uuid: &str, who: Who, reason: String) {
        let mut state = self.state();
        let failures = state.failures.entry(uuid.to_owned()).or_default();
        failures.retain(|failure| failure.who != who);
        failures.push(Failure { who, reason });
    }

    fn has_failed(&self, uuid: &str, who: &Who) -> bool {
        self.state().failures.get(uuid).is_some_and(|failures| failures.iter().any(|failure| failure.who == *who))
    }

    fn forgive(&self, uuid: &str, who: &Who) {
        if let Some(failures) = self.state().failures.get_mut(uuid) {
            failures.retain(|failure| failure.who != *who);
        }
    }

    /// The device being connected to the machine.
    fn connecting_to(&self, uuid: &str) -> Option<Device> {
        self.state().connecting.as_ref().filter(|connecting| connecting.uuid == uuid && connecting.stays().is_none()).map(|connecting| connecting.device.clone())
    }

    /// Has the device being connected stay out, and the question about it taken back; whether it
    /// was that one.
    fn drop_connecting(&self, uuid: &str, port: &str, id: &str) -> bool {
        let state = self.state();
        let connecting = state.connecting.as_ref();
        let one = connecting.filter(|one| one.uuid == uuid && one.device.port.to_string() == port && usb::id(&one.device) == id);
        one.map(|one| one.stop(taken_away())).is_some()
    }

    fn cut(&self, uuid: &str, who: &Who) -> Option<Link> {
        let mut state = self.state();
        let links = state.links.get_mut(uuid)?;
        let index = links.iter().position(|link| link.who == *who)?;
        Some(links.remove(index))
    }

    async fn back(&self, link: Link) {
        if let Some(descriptor) = link.descriptor {
            self.way.give_back(link.who, descriptor).await;
        }
    }
}

/// Why a machine cannot be given a device at all.
fn has_room(machine: &Machine) -> Result<(), String> {
    match guest_ports(&machine.hardware).len() {
        0 => Err("a Raspberry Pi board is not given USB devices of the host".to_owned()),
        room if machine.usb.len() >= room => {
            Err(format!("the machine has room for {room} USB devices of the host and has them: take one away first"))
        }
        _ => Ok(()),
    }
}

impl Shared {
    /// Every device of the host but its hubs.
    pub(super) async fn host_usb(&self) -> fdo::Result<Vec<HostDevice>> {
        let devices = self.usb.way.devices().await.map_err(failed)?;
        let listed = devices.iter().map(|device| {
            let machine = self.usb.holder(&Who::of(device)).unwrap_or_default();
            HostDevice {
                port: device.port.to_string(),
                id: usb::id(device),
                name: device.name.clone(),
                kind: usb::kind(device).as_str().to_owned(),
                mounted: usb::mounted(device),
                held: machine.is_empty() && device.is_held(),
                machine,
            }
        });
        Ok(listed.collect())
    }

    /// The devices the machine is given, and how each stands.
    pub(super) async fn machine_usb(&self, machine: &Machine) -> fdo::Result<Vec<MachineDevice>> {
        if machine.usb.is_empty() && self.usb.connecting_to(&machine.uuid).is_none() {
            return Ok(Vec::new());
        }
        let runs = self.running.lock().await.contains_key(&machine.uuid);
        let devices = self.usb.way.devices().await.map_err(failed)?;
        let found = usb::find(&machine.usb, &devices);
        let state = self.usb.state();
        let links = state.links.get(&machine.uuid).map_or(&[][..], Vec::as_slice);
        let failures = state.failures.get(&machine.uuid).map_or(&[][..], Vec::as_slice);
        let connecting = state.connecting.as_ref().filter(|connecting| connecting.uuid == machine.uuid && connecting.stays().is_none());
        let connecting = connecting.map(|connecting| &connecting.device);
        let listed = machine.usb.iter().zip(found).map(|(entry, index)| {
            let device = index.map(|index| &devices[index]);
            let who = device.map(Who::of);
            let failure = failures.iter().find(|failure| Some(&failure.who) == who.as_ref());
            let connecting = connecting.is_some_and(|connecting| Some(Who::of(connecting)) == who);
            let now = match &who {
                None => LinkState::Absent,
                Some(who) if links.iter().any(|link| link.who == *who) => LinkState::Connected,
                Some(_) if connecting => LinkState::Connecting,
                Some(_) if runs && failure.is_some() => LinkState::Failed,
                Some(_) => LinkState::Ready,
            };
            MachineDevice {
                port: device.map_or_else(|| entry.port.clone(), |device| device.port.to_string()),
                id: entry.id(),
                name: device.map(|device| device.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| entry.name.clone()),
                state: now.as_str().to_owned(),
                reason: failure.filter(|_| now == LinkState::Failed).map(|failure| failure.reason.clone()).unwrap_or_default(),
            }
        });
        let mut listed: Vec<MachineDevice> = listed.collect();
        // One given for the first time is not among the machine's until the guest has it.
        if let Some(device) = connecting.filter(|device| !listed.iter().any(|entry| entry.port == device.port.to_string())) {
            listed.push(MachineDevice {
                port: device.port.to_string(),
                id: usb::id(device),
                name: device.name.clone(),
                state: LinkState::Connecting.as_str().to_owned(),
                reason: String::new(),
            });
        }
        Ok(listed)
    }

    /// `AttachUsb`.
    pub(super) async fn attach_usb(self: &Arc<Self>, uuid: &str, port: &str) -> Result<(), Refusal> {
        let devices = self.usb.way.devices().await?;
        let device = devices.iter().find(|device| device.port.to_string() == port);
        let device = device.ok_or_else(|| format!("there is no USB device in the host's port {port}"))?;
        let machine = self.dirs.load(uuid)?;
        if entry_of(&machine, &devices, device).is_none() {
            has_room(&machine)?;
        }
        if self.running.lock().await.contains_key(uuid) {
            self.connect_usb(uuid, device, true).await?;
        }
        Ok(self.remember_usb(uuid, &devices, device, true).await?)
    }

    /// `DetachUsb`: forgets the device first, so that nothing connects it again meanwhile. One
    /// that is being connected stays out, and its password window goes away.
    pub(super) async fn detach_usb(&self, uuid: &str, port: &str, id: &str) -> Result<(), String> {
        let devices = self.usb.way.devices().await?;
        let dropped = self.usb.drop_connecting(uuid, port, id);
        let who = {
            let _creating = self.creating.lock().await;
            let mut machine = self.dirs.load(uuid)?;
            let found = usb::find(&machine.usb, &devices);
            let mut entries = machine.usb.iter().zip(&found);
            let index = entries.position(|(entry, index)| {
                // As `machine_usb` tells it: where it is now, and where it was if it is nowhere.
                let place = index.map_or_else(|| entry.port.clone(), |index| devices[index].port.to_string());
                entry.id() == id && place == port
            });
            let Some(index) = index else {
                if dropped {
                    self.emit_usb().await;
                    return Ok(());
                }
                return Err(format!("the machine is not given a USB device {id} in port {port}"));
            };
            machine.usb.remove(index);
            self.dirs.save(&machine)?;
            tracing::info!("USB device {id} in {port} is no more given to machine {}", machine.name);
            found[index].map(|index| Who::of(&devices[index]))
        };
        let cut = match &who {
            Some(who) => {
                self.usb.forgive(uuid, who);
                self.disconnect_usb(uuid, who).await
            }
            None => Ok(()),
        };
        self.emit_usb().await;
        cut
    }

    /// Takes a device out of the machine's guest, if it is there; the host has it again.
    async fn disconnect_usb(&self, uuid: &str, who: &Who) -> Result<(), String> {
        let _busy = self.wait(uuid).await;
        let Some(link) = self.usb.cut(uuid, who) else { return Ok(()) };
        let qmp = self.running.lock().await.get(uuid).map(|live| live.qmp.clone());
        let unplugged = match qmp {
            Some(qmp) => usb::unplug(&qmp, who).await,
            None => Ok(()),
        };
        self.usb.back(link).await;
        unplugged
    }

    /// Connects a device to a machine that runs. `asked`: the user asked for it now, so a failure
    /// before does not count. Returns whether the guest has the device: one that failed before
    /// stays out without a word.
    async fn connect_usb(&self, uuid: &str, device: &Device, asked: bool) -> Result<bool, Refusal> {
        let _turn = self.usb.turn.lock().await;
        let who = Who::of(device);
        match self.usb.holder(&who) {
            Some(holder) if holder == uuid => return Ok(true),
            Some(_) if !asked && self.usb.has_failed(uuid, &who) => return Ok(false),
            Some(holder) => {
                let name = self.dirs.load(&holder).map_or(holder, |machine| machine.name);
                let reason = format!("the machine {name} has the device");
                self.usb.fail(uuid, who, reason.clone());
                return Err(reason.into());
            }
            None => {}
        }
        if !asked && self.usb.has_failed(uuid, &who) {
            return Ok(false);
        }
        let (sender, stays) = watch::channel(None);
        self.usb.state().connecting = Some(Connecting { uuid: uuid.to_owned(), device: device.clone(), stays: sender });
        self.emit_usb().await;
        let mut connected = self.hand_over(uuid, device, &who, stays).await;
        let stays = self.usb.state().connecting.take().and_then(|connecting| connecting.stays());
        if let Some(why) = stays {
            let out = if connected.is_ok() { self.disconnect_usb(uuid, &who).await } else { Ok(()) };
            connected = out.map_err(Refusal::from).and(Err(why));
        }
        match &connected {
            Ok(()) => self.usb.forgive(uuid, &who),
            Err(Refusal::TurnedOff) => {}
            Err(refusal) => self.usb.fail(uuid, who, refusal.to_string()),
        }
        self.emit_usb().await;
        connected.map(|()| true)
    }

    async fn hand_over(&self, uuid: &str, device: &Device, who: &Who, stays: watch::Receiver<Option<Refusal>>) -> Result<(), Refusal> {
        // Nobody is asked for a password for nothing.
        free_port(&self.dirs.load(uuid)?, &*self.monitor(uuid).await?).await?;
        let descriptor = self.usb.way.take(device, stays.clone()).await?;
        // The password window may have been open for long: whatever goes on with the machine now is
        // waited for, and the machine is what it is after that.
        let _busy = self.wait(uuid).await;
        let plugged = async {
            if let Some(why) = stays.borrow().clone() {
                return Err(why);
            }
            let machine = self.dirs.load(uuid)?;
            let qmp = self.monitor(uuid).await?;
            let port = free_port(&machine, &qmp).await?;
            usb::plug(&qmp, who, port, &descriptor).await.map_err(|error| too_fast(&machine, device, error))?;
            Ok((machine, qmp))
        };
        let (machine, qmp) = match plugged.await {
            Ok(done) => done,
            Err(error) => {
                self.usb.way.give_back(who.clone(), descriptor).await;
                return Err(error);
            }
        };
        let running = self.running.lock().await;
        if !running.get(uuid).is_some_and(|live| Arc::ptr_eq(&live.qmp, &qmp)) {
            drop(running);
            self.usb.way.give_back(who.clone(), descriptor).await;
            return Err(Refusal::TurnedOff);
        }
        // Under the lock of `running`: the machine's end finds the link.
        let link = Link { who: who.clone(), descriptor: Some(descriptor) };
        self.usb.state().links.entry(uuid.to_owned()).or_default().push(link);
        tracing::info!("USB device {} in {} is given to machine {}", usb::id(device), device.port, machine.name);
        Ok(())
    }

    /// Writes where a device the machine is given is now, and with `new` also one it was not given
    /// before.
    async fn remember_usb(&self, uuid: &str, devices: &[Device], device: &Device, new: bool) -> Result<(), String> {
        let _creating = self.creating.lock().await;
        let mut machine = self.dirs.load(uuid)?;
        let entry = usb::remembered(device);
        match entry_of(&machine, devices, device) {
            Some(index) if machine.usb[index] == entry => return Ok(()),
            Some(index) => machine.usb[index] = entry,
            None if !new => return Ok(()),
            None => {
                has_room(&machine)?;
                machine.usb.push(entry);
            }
        }
        self.dirs.save(&machine)?;
        self.emit_usb().await;
        Ok(())
    }

    /// Gives a machine that runs what it is to have of what is plugged in, and takes out of its
    /// guest what is plugged in no more.
    pub(super) async fn settle_usb(self: Arc<Self>, uuid: String) {
        let devices = match self.usb.way.devices().await {
            Ok(devices) => devices,
            Err(error) => return tracing::warn!("{error}"),
        };
        let gone: Vec<Who> = {
            let state = self.usb.state();
            let links = state.links.get(&uuid).into_iter().flatten();
            links.map(|link| link.who.clone()).filter(|who| !devices.iter().any(|device| Who::of(device) == *who)).collect()
        };
        for who in gone {
            tracing::info!("the USB device in {} was unplugged from under {uuid}", who.port);
            if let Err(error) = self.disconnect_usb(&uuid, &who).await {
                tracing::warn!("the USB device of {} stays in the guest: {error}", who.port);
            }
        }
        let Ok(machine) = self.dirs.load(&uuid) else { return };
        for index in usb::find(&machine.usb, &devices).into_iter().flatten() {
            let device = &devices[index];
            let connected = match self.connect_usb(&uuid, device, false).await {
                Ok(true) => self.remember_usb(&uuid, &devices, device, false).await.map_err(Refusal::from),
                Ok(false) => Ok(()),
                // The machine's next start begins anew.
                Err(Refusal::TurnedOff) => break,
                Err(error) => Err(error),
            };
            let not_given = format!("the USB device in {} is not given to machine {}", device.port, machine.name);
            match connected {
                Ok(()) => {}
                Err(Refusal::User(reason)) => tracing::info!("{not_given}: {reason}"),
                Err(error) => tracing::warn!("{not_given}: {error}"),
            }
        }
        self.emit_usb().await;
    }

    /// Finds in a QEMU the daemon takes over what a daemon before it put there.
    pub(super) async fn adopt_usb(&self, uuid: &str, qmp: &Qmp) {
        match usb::in_qemu(qmp).await {
            Ok(devices) => {
                let links = devices.into_iter().map(|(who, _)| Link { who, descriptor: None }).collect();
                self.usb.state().links.insert(uuid.to_owned(), links);
            }
            Err(error) => tracing::warn!("the USB devices of {uuid} are not known: {error}"),
        }
    }

    /// Lets the host have back what a machine had whose QEMU is ending. QEMU does so itself, but
    /// one that was killed does not. The device it was about to get stays, and the user is asked
    /// for a password for it no more. Called whichever way QEMU ends.
    pub(super) fn end_usb(self: &Arc<Self>, uuid: &str) {
        let links = {
            let mut state = self.usb.state();
            state.failures.remove(uuid);
            if let Some(connecting) = state.connecting.as_ref().filter(|connecting| connecting.uuid == uuid) {
                connecting.stop(Refusal::TurnedOff);
            }
            state.links.remove(uuid).unwrap_or_default()
        };
        if links.is_empty() {
            return;
        }
        let (shared, uuid) = (self.clone(), uuid.to_owned());
        tokio::spawn(async move {
            // The next to connect a device waits until these are back.
            let _turn = shared.usb.turn.lock().await;
            let unit = unit::name(&uuid);
            // The machine's next QEMU is a unit of the same name, which starts only after this one.
            let next = async {
                while !shared.running.lock().await.contains_key(&uuid) {
                    tokio::time::sleep(NEXT_POLL).await;
                }
                true
            };
            let ended = tokio::select! {
                ended = unit::ended_within(&shared.conn, &unit, UNIT_END_TIMEOUT) => ended,
                next = next => next,
            };
            if !ended {
                tracing::warn!("{unit} does not end: its USB devices stay with it");
                return;
            }
            for link in links {
                shared.usb.back(link).await;
            }
            shared.emit_usb().await;
        });
    }

    /// Follows what is plugged into the host for as long as the daemon runs.
    pub(super) async fn watch_usb(self: Arc<Self>) {
        let watch = match Watch::new("/dev/bus/usb".into()) {
            Ok(watch) => watch,
            Err(error) => return tracing::info!("the host's USB devices are not followed: {error}"),
        };
        while let Ok(()) = watch.changed().await {
            if let Ok(devices) = self.usb.way.devices().await {
                for failures in self.usb.state().failures.values_mut() {
                    failures.retain(|failure| devices.iter().any(|device| Who::of(device) == failure.who));
                }
            }
            for uuid in self.running.lock().await.keys() {
                tokio::spawn(self.clone().settle_usb(uuid.clone()));
            }
            self.emit_usb().await;
        }
        tracing::error!("the host's USB devices are not followed any more");
    }

    /// Tells the front ends when the host mounts or unmounts a USB disk, for as long as the daemon
    /// runs.
    pub(super) async fn watch_mounts(self: Arc<Self>) {
        let mounts = match Mounts::new() {
            Ok(mounts) => mounts,
            Err(error) => return tracing::info!("the host's mounts are not followed: {error}"),
        };
        let mounted = async || -> Option<Vec<String>> {
            let devices = self.usb.way.devices().await.ok()?;
            Some(devices.iter().flat_map(usb::mounted).collect())
        };
        let mut before = mounted().await;
        while let Ok(()) = mounts.changed().await {
            let now = mounted().await;
            if now != before {
                before = now;
                self.emit_usb().await;
            }
        }
        tracing::error!("the host's mounts are not followed any more");
    }

    async fn monitor(&self, uuid: &str) -> Result<Arc<Qmp>, Refusal> {
        let qmp = self.running.lock().await.get(uuid).map(|live| live.qmp.clone());
        qmp.ok_or(Refusal::TurnedOff)
    }

    /// Holds the machine as `hold` does, after whoever holds it now.
    async fn wait(&self, uuid: &str) -> OwnedMutexGuard<()> {
        let lock = self.busy.lock().unwrap_or_else(PoisonError::into_inner).entry(uuid.to_owned()).or_default().clone();
        lock.lock_owned().await
    }

    async fn emit_usb(&self) {
        let sent = match SignalEmitter::new(&self.conn, OBJECT_PATH) {
            Ok(emitter) => Manager::usb_changed(&emitter).await,
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            tracing::warn!("UsbChanged not sent: {error}");
        }
    }
}

/// The entry of the machine's devices that `device` is.
fn entry_of(machine: &Machine, devices: &[Device], device: &Device) -> Option<usize> {
    usb::find(&machine.usb, devices).iter().position(|index| index.is_some_and(|index| devices[index] == *device))
}

/// The guest's port the next device goes into.
async fn free_port(machine: &Machine, qmp: &Qmp) -> Result<u8, String> {
    let taken = usb::in_qemu(qmp).await?;
    let mut ports = guest_ports(&machine.hardware).iter().copied();
    let free = ports.find(|port| !taken.iter().any(|(_, other)| other == port));
    free.ok_or_else(|| "every USB port of the guest that is free for devices of the host has one".to_owned())
}

/// QEMU says only that the device did not open; on a USB 1.1 controller there is a likely reason.
fn too_fast(machine: &Machine, device: &Device, error: String) -> String {
    const FULL_SPEED: u32 = 12;
    if machine.hardware.usb == qvirt_lib::hardware::Usb::Uhci && device.speed > FULL_SPEED {
        return format!("{error}: the device is too fast for the machine's USB 1.1 controller");
    }
    error
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use qvirt_lib::{describe, is_by_user};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    use super::super::tests::{Home, manager};
    use crate::machine;
    use crate::qmp::Qmp;
    use crate::usb::remembered;
    use crate::usb::tests::{Window, way};

    const SOON: Duration = Duration::from_secs(5);

    /// A QEMU whose guest runs, with no device of the host in it. It ends with the task.
    async fn qemu(path: &Path) -> (Arc<Qmp>, tokio::task::JoinHandle<()>) {
        let _ = std::fs::remove_file(path);
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        let runs = tokio::spawn(async move {
            let (reader, mut writer) = listener.accept().await.unwrap().0.into_split();
            let mut lines = BufReader::new(reader).lines();
            writer.write_all(b"{\"QMP\": {}}\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                let command: Value = serde_json::from_str(&line).unwrap();
                let answer = match command["execute"].as_str().unwrap() {
                    "qom-list" => json!([]),
                    _ => json!({ "running": true, "status": "running" }),
                };
                let answer = json!({ "return": answer, "id": command["id"] });
                writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
            }
        });
        (Qmp::connect(path).await.unwrap(), runs)
    }

    #[tokio::test]
    async fn a_machine_that_ends_takes_the_password_window_of_its_device_along() {
        let home = Home::new("usb-end");
        let window = Window::default();
        let (way, _helper) = way(home.at("usb"), window.clone()).await;
        let devices = way.devices().await.unwrap();
        let (mut manager, _bus) = manager(home.dirs()).await;
        Arc::get_mut(&mut manager.shared).unwrap().usb.way = way;
        let shared = &manager.shared;
        let machine = machine::Machine { usb: devices.iter().map(remembered).collect(), ..machine::tests::machine(None) };
        std::fs::create_dir_all(shared.dirs.machine(&machine.uuid)).unwrap();
        shared.dirs.save(&machine).unwrap();
        let states = async || {
            let listed = shared.machine_usb(&machine).await.unwrap();
            listed.into_iter().map(|device| device.state).collect::<Vec<_>>()
        };
        // Twice: the next start asks again, for a device that nobody took away.
        for _ in 0..2 {
            let (qmp, runs) = qemu(&home.at("qmp")).await;
            shared.attach(machine.uuid.clone(), qmp).await;
            tokio::time::timeout(SOON, window.opened.notified()).await.expect("the password is asked for");
            assert_eq!(states().await, ["connecting", "ready"]);
            // QEMU is gone, whatever ended it, with the window open and a second device to go.
            runs.abort();
            let free = async {
                while shared.running.lock().await.contains_key(&machine.uuid) || shared.usb.state().connecting.is_some() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                drop(shared.usb.turn.lock().await);
            };
            tokio::time::timeout(SOON, free).await.expect("the next device can be connected");
            assert_eq!(states().await, ["ready", "ready"]);
            assert!(!shared.usb.state().failures.contains_key(&machine.uuid), "neither has failed");
            assert!(tokio::time::timeout(Duration::from_millis(50), window.opened.notified()).await.is_err(), "the second is not asked for");
            assert_eq!(shared.dirs.load(&machine.uuid).unwrap().usb, machine.usb);
        }
    }

    #[tokio::test]
    async fn a_machine_turned_off_under_the_password_window_is_no_error_to_show() {
        let home = Home::new("usb-turned-off");
        let window = Window::default();
        let (way, _helper) = way(home.at("usb"), window.clone()).await;
        let port = way.devices().await.unwrap()[0].port.to_string();
        let (mut manager, _bus) = manager(home.dirs()).await;
        Arc::get_mut(&mut manager.shared).unwrap().usb.way = way;
        let machine = machine::tests::machine(None);
        std::fs::create_dir_all(manager.shared.dirs.machine(&machine.uuid)).unwrap();
        manager.shared.dirs.save(&machine).unwrap();
        let (qmp, runs) = qemu(&home.at("qmp")).await;
        manager.shared.attach(machine.uuid.clone(), qmp).await;
        let turned_off = async {
            window.opened.notified().await;
            runs.abort();
        };
        let both = async { tokio::join!(manager.attach_usb(machine.uuid.clone(), port), turned_off) };
        let (attached, ()) = tokio::time::timeout(SOON, both).await.expect("the call ends with the machine");
        let refused = zbus::Error::FDO(Box::new(attached.unwrap_err()));
        assert!(is_by_user(&refused), "{refused:?}");
        assert_eq!(describe(&refused), "the machine was turned off meanwhile");
        assert!(manager.shared.dirs.load(&machine.uuid).unwrap().usb.is_empty(), "it is not remembered");
    }
}
