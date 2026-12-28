// SPDX-License-Identifier: GPL-3.0-only

//! Made-up USB devices of the host, each of which takes the password a real one takes: polkit of
//! the computer is asked about this process, as `qvirt-usb` asks about the daemon. Without polkit,
//! or without QVirt's policy there, nothing is given to a machine that runs.
//!
//! `qvirt-usb` asks as root. For another user polkit takes the name of the device only when the
//! action names them its owner, with `org.freedesktop.policykit.owner` in a copy of the policy.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use qvirt_lib::usb::{HostDevice, Kind, LinkState, MachineDevice};
use zbus::Variant;
use zbus::fdo::{Error, Result};
use zbus::object_server::SignalEmitter;

use crate::StandIn;

pub struct Usb {
    host: Vec<HostDevice>,
    /// What each machine is given, by its uuid; how a device stands is so while the machine runs.
    given: Mutex<HashMap<String, Vec<MachineDevice>>>,
    running: Mutex<HashSet<String>>,
    /// One device is connected at a time, as in the daemon.
    turn: tokio::sync::Mutex<()>,
}

fn entry(device: &HostDevice, state: LinkState) -> MachineDevice {
    MachineDevice { port: device.port.clone(), id: device.id.clone(), name: device.name.clone(), state: state.as_str().into(), reason: String::new() }
}

impl Usb {
    /// The machine `owner` is given the last two devices.
    pub fn new(owner: &str, running: HashSet<String>) -> Arc<Self> {
        let device = |port: &str, id: &str, name: &str, kind: Kind| HostDevice { port: port.into(), id: id.into(), name: name.into(), kind: kind.as_str().into(), ..HostDevice::default() };
        let host = vec![
            device("1-2", "046d:c077", "", Kind::Input),
            HostDevice { held: true, ..device("1-3", "046d:0825", "Webcam C270", Kind::Other) },
            HostDevice { mounted: vec!["/run/media/olha/KINGSTON".into()], ..device("1-6", "0951:1666", "<b>DataTraveler</b> & \"3.0\"", Kind::Storage) },
            device("1-7", "12d1:155e", "HUAWEI_MOBILE", Kind::Other),
            device("1-8", "12d1:155e", "HUAWEI_MOBILE", Kind::Other),
        ];
        let given = HashMap::from([(owner.to_owned(), host.iter().skip(3).map(|device| entry(device, LinkState::Ready)).collect())]);
        Arc::new(Self { host, given: Mutex::new(given), running: Mutex::new(running), turn: tokio::sync::Mutex::default() })
    }

    fn given(&self) -> MutexGuard<'_, HashMap<String, Vec<MachineDevice>>> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn running(&self) -> MutexGuard<'_, HashSet<String>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn host(&self) -> Vec<HostDevice> {
        let given = self.given();
        let has = |devices: &[MachineDevice], port: &str| devices.iter().any(|device| device.port == port && device.state() == Some(LinkState::Connected));
        let holder = |port: &str| given.iter().find(|(_, devices)| has(devices, port)).map(|(uuid, _)| uuid.clone()).unwrap_or_default();
        self.host.iter().map(|device| HostDevice { machine: holder(&device.port), ..device.clone() }).collect()
    }

    pub fn machine(&self, uuid: &str) -> Vec<MachineDevice> {
        self.given().get(uuid).cloned().unwrap_or_default()
    }

    fn stands(&self, uuid: &str, port: &str, state: LinkState) -> bool {
        self.machine(uuid).iter().any(|device| device.port == port && device.state() == Some(state))
    }

    /// The machine stopped: the host has its devices again.
    pub fn stop(&self, uuid: &str) {
        self.running().remove(uuid);
        for device in self.given().get_mut(uuid).into_iter().flatten() {
            LinkState::Ready.as_str().clone_into(&mut device.state);
            device.reason.clear();
        }
    }

    /// How the device in `port` stands with the machine from now on; it is given it if it was not.
    async fn set(&self, uuid: &str, port: &str, state: LinkState, reason: &str, signals: &SignalEmitter<'_>) -> Result<()> {
        if let Some(device) = self.host.iter().find(|device| device.port == port) {
            let mut given = self.given();
            let devices = given.entry(uuid.to_owned()).or_default();
            devices.retain(|device| device.port != port);
            devices.push(MachineDevice { reason: reason.to_owned(), ..entry(device, state) });
            devices.sort_by(|a, b| a.port.cmp(&b.port));
        }
        Ok(StandIn::usb_changed(signals).await?)
    }

    pub async fn attach(&self, uuid: &str, port: &str, signals: &SignalEmitter<'_>) -> Result<()> {
        let device = self.host.iter().find(|device| device.port == port).ok_or_else(|| Error::Failed(format!("there is no USB device in the host's port <{port}>")))?;
        if !self.running().contains(uuid) {
            return self.set(uuid, port, LinkState::Ready, "", signals).await;
        }
        let _turn = self.turn.lock().await;
        // Asked for twice, it is there after the first.
        if self.stands(uuid, port, LinkState::Connected) {
            return Ok(());
        }
        self.set(uuid, port, LinkState::Connecting, "", signals).await?;
        let answer = ask(device).await;
        if !self.stands(uuid, port, LinkState::Connecting) {
            return Err(Error::Failed("the machine was turned off meanwhile".into()));
        }
        match answer {
            Ok(()) => self.set(uuid, port, LinkState::Connected, "", signals).await,
            Err(error) => {
                self.set(uuid, port, LinkState::Failed, &qvirt_lib::describe(&error.clone().into()), signals).await?;
                Err(error)
            }
        }
    }

    /// The machine started: it gets its devices, one after another, whoever waits for what.
    pub async fn settle(self: Arc<Self>, uuid: String, signals: SignalEmitter<'static>) {
        self.running().insert(uuid.clone());
        for device in self.machine(&uuid) {
            // Turned off or taken away meanwhile, or given by hand.
            if !self.running().contains(&uuid) || !self.stands(&uuid, &device.port, LinkState::Ready) {
                continue;
            }
            if let Err(error) = self.attach(&uuid, &device.port, &signals).await {
                eprintln!("{}: {error}", device.port);
            }
        }
    }

    pub async fn detach(&self, uuid: &str, port: &str, id: &str, signals: &SignalEmitter<'_>) -> Result<()> {
        if let Some(devices) = self.given().get_mut(uuid) {
            devices.retain(|device| device.port != port || device.id != id);
        }
        Ok(StandIn::usb_changed(signals).await?)
    }
}

/// Asks polkit whether this process may have the device, as `qvirt-usb` does.
async fn ask(device: &HostDevice) -> Result<()> {
    const POLKIT: &str = "org.freedesktop.PolicyKit1";
    let bus = zbus::Connection::system().await?;
    let own = bus.unique_name().map(ToString::to_string).unwrap_or_default();
    let subject = ("system-bus-name", HashMap::from([("name", Variant::from(own.as_str()))]));
    let name = if device.name.is_empty() { &device.id } else { &device.name };
    let details = HashMap::from([("device", name.as_str()), ("id", device.id.as_str()), ("port", device.port.as_str())]);
    let question = (subject, "fun.wmde.QVirt.usb", details, 1_u32, "");
    let answer = bus.call_method(Some(POLKIT), "/org/freedesktop/PolicyKit1/Authority", Some("org.freedesktop.PolicyKit1.Authority"), "CheckAuthorization", &question).await?;
    let (allowed, challenge, _): (bool, bool, HashMap<String, String>) = answer.body().deserialize()?;
    if allowed {
        Ok(())
    } else if challenge {
        Err(Error::Failed("there is no program in the session to ask for the password".into()))
    } else {
        Err(Error::AccessDenied("the device was not allowed: no password was given, or a wrong one".into()))
    }
}
