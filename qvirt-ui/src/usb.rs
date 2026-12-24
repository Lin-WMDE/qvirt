// SPDX-License-Identifier: GPL-3.0-only

//! The USB devices of the host for a machine: the lines of the screen window's menu and of the
//! USB page in the Hardware section, and what each asks of the daemon. A window reads
//! [`Devices`] for every machine it shows, and again on the daemon's `UsbChanged`.
//!
//! What the user chooses is done at once, whether or not the machine runs: it is no change of
//! the form.

use std::hash::{DefaultHasher, Hash, Hasher};

use qvirt_lib::usb::{HostDevice, Kind, LinkState, MachineDevice, guest_ports};
use qvirt_lib::{MachineDetails, MachineInfo};

use crate::screen_menu::{Action, Item};
use crate::{fl, names};

/// The most letters of a device's name a menu shows.
const MENU_NAME: usize = 40;

/// What `HostUsb`, `MachineUsb` and `MachineDetails` said for one machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    host: Vec<HostDevice>,
    machine: Vec<MachineDevice>,
    /// How many devices the machine may be given.
    room: usize,
}

/// A call to the daemon for the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `AttachUsb`. It answers when the guest has the device, which may take a password: the
    /// window goes on meanwhile.
    Attach { port: String },
    /// `DetachUsb`
    Detach { port: String, id: String },
}

/// A line of the USB page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    /// The lines under the name: which device it is, and how it stands or what giving it does.
    pub place: String,
    pub detail: String,
    /// The detail is to stand out.
    pub warning: bool,
    /// What the button of the line does; none while it cannot.
    pub request: Option<Request>,
}

impl Devices {
    #[must_use]
    pub fn new(host: Vec<HostDevice>, machine: Vec<MachineDevice>, details: &MachineDetails) -> Self {
        Self { host, machine, room: guest_ports(&names::details_hardware(details)).len() }
    }

    /// The devices the machine is given, for the page; the button takes one away.
    #[must_use]
    pub fn given(&self) -> Vec<Line> {
        let line = |device: &MachineDevice| {
            let state = device.state();
            Line {
                name: name(&device.name, &device.id),
                place: fl!("usb-place", port = device.port.as_str(), id = device.id.as_str()),
                detail: match state {
                    Some(LinkState::Connected) => fl!("usb-connected"),
                    Some(LinkState::Connecting) => fl!("usb-connecting"),
                    Some(LinkState::Ready) => fl!("usb-ready"),
                    Some(LinkState::Absent) => fl!("usb-absent"),
                    Some(LinkState::Failed) => fl!("usb-failed", reason = device.reason.as_str()),
                    None => device.state.clone(),
                },
                warning: state == Some(LinkState::Failed),
                request: Some(Request::Detach { port: device.port.clone(), id: device.id.clone() }),
            }
        };
        self.machine.iter().map(line).collect()
    }

    /// The host's devices the machine is not given, for the page; the button gives one. Those that
    /// failed are here too, so that they can be tried again.
    #[must_use]
    pub fn offered(&self, machines: &[MachineInfo]) -> Vec<Line> {
        let line = |device: &HostDevice| {
            let input = Kind::parse(&device.kind) == Kind::Input;
            let detail = if let Some(machine) = machines.iter().find(|machine| machine.uuid == device.machine) {
                fl!("usb-other-machine", name = machine.name.as_str())
            } else if device.held {
                fl!("usb-held")
            } else if input {
                fl!("usb-input")
            } else if device.mounted.is_empty() {
                String::new()
            } else {
                fl!("usb-mounted", path = device.mounted.join(", "))
            };
            Line {
                name: name(&device.name, &device.id),
                place: fl!("usb-place", port = device.port.as_str(), id = device.id.as_str()),
                detail,
                warning: input,
                request: self.may_have(device).then(|| Request::Attach { port: device.port.clone() }),
            }
        };
        self.host.iter().filter(|device| !self.has(device)).map(line).collect()
    }

    /// Every place for a device of the host is taken: the page says so over [`Devices::offered`].
    #[must_use]
    pub fn full(&self) -> bool {
        self.machine.len() >= self.room
    }

    /// The menu's "USB": a line for each device of the host, ticked when the machine is given it.
    /// None for a machine that takes no device. With `free` the lines can be chosen.
    pub(crate) fn menu(&self, free: bool) -> Option<Item> {
        if self.room == 0 {
            return None;
        }
        let items: Vec<Item> = self.host.iter().map(|device| self.menu_line(device, free)).collect();
        // reason: the action of a gray item is never taken.
        let none = || vec![Item::Button { label: fl!("usb-none"), action: Action::Usb(0), enabled: false }];
        Some(Item::Folder { label: fl!("device-usb"), items: if items.is_empty() { none() } else { items } })
    }

    fn menu_line(&self, device: &HostDevice, free: bool) -> Item {
        let mut label: String = name(&device.name, &device.id).chars().take(MENU_NAME).collect();
        // Two alike are told apart by their ports.
        if self.host.iter().filter(|other| other.name == device.name && other.id == device.id).count() > 1 {
            label = fl!("usb-name-port", name = label, port = device.port.as_str());
        }
        let action = Action::Usb(key(device));
        if self.has(device) {
            return Item::Check { label, action, checked: true, enabled: free };
        }
        let enabled = free && self.may_have(device);
        if enabled && Kind::parse(&device.kind) == Kind::Input {
            // The host does without it at once, so the menu says that first.
            let warning = Item::Button { label: fl!("usb-input-menu"), action, enabled: false };
            return Item::Folder { label, items: vec![warning, Item::Button { label: fl!("usb-give"), action, enabled: true }] };
        }
        if device.held || !device.machine.is_empty() {
            label = fl!("usb-name-busy", name = label);
        }
        Item::Check { label, action, checked: false, enabled }
    }

    /// What choosing the menu's line `line`, of [`Action::Usb`], asks for; none when the device is
    /// gone meanwhile.
    #[must_use]
    pub fn request(&self, line: u64) -> Option<Request> {
        let device = self.host.iter().find(|device| key(device) == line)?;
        let port = device.port.clone();
        Some(if self.has(device) { Request::Detach { port, id: device.id.clone() } } else { Request::Attach { port } })
    }

    fn entry(&self, device: &HostDevice) -> Option<&MachineDevice> {
        self.machine.iter().find(|entry| entry.port == device.port && entry.id == device.id)
    }

    /// The guest has the device, is getting it or gets it when it starts.
    fn has(&self, device: &HostDevice) -> bool {
        self.entry(device).is_some_and(|entry| entry.state() != Some(LinkState::Failed))
    }

    /// Whether the device can be asked for now: nobody has it, there is a place for it, and no
    /// other one is being connected, whose password window may be open.
    fn may_have(&self, device: &HostDevice) -> bool {
        let connecting = self.machine.iter().any(|entry| entry.state() == Some(LinkState::Connecting));
        device.machine.is_empty() && !device.held && !connecting && (self.entry(device).is_some() || !self.full())
    }
}

/// A device without a name of its own is called by its id.
fn name(name: &str, id: &str) -> String {
    if name.is_empty() { fl!("usb-unnamed", id = id) } else { name.to_owned() }
}

/// The number a line of the menu carries: of the device and not of its place in the list, which
/// may change between drawing the menu and the click.
fn key(device: &HostDevice) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&device.port, &device.id).hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use qvirt_lib::usb::{HostDevice, Kind, LinkState, MachineDevice};
    use qvirt_lib::{MachineDetails, MachineInfo};

    use super::{Devices, Request};
    use crate::screen_menu::{Action, Item};

    fn device(port: &str, id: &str, name: &str, kind: Kind) -> HostDevice {
        HostDevice { port: port.into(), id: id.into(), name: name.into(), kind: kind.as_str().into(), ..HostDevice::default() }
    }

    fn given(device: &HostDevice, state: LinkState) -> MachineDevice {
        MachineDevice { port: device.port.clone(), id: device.id.clone(), name: device.name.clone(), state: state.as_str().into(), reason: String::new() }
    }

    fn details(usb: &str, machine_type: &str) -> MachineDetails {
        MachineDetails { usb: usb.into(), machine_type: machine_type.into(), ..crate::settings::tests::details() }
    }

    fn lines(devices: &Devices, free: bool) -> Vec<Item> {
        match devices.menu(free) {
            Some(Item::Folder { items, .. }) => items,
            other => panic!("{other:?}"),
        }
    }

    fn line(item: &Item) -> (&str, Action, bool, bool) {
        match item {
            Item::Check { label, action, checked, enabled } => (label, *action, *checked, *enabled),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_menu_gives_a_device_and_takes_it_away() {
        let stick = device("1-6", "8564:4000", "Stick", Kind::Storage);
        let phones = [device("1-7", "12d1:155e", "Mobile", Kind::Other), device("1-8", "12d1:155e", "Mobile", Kind::Other)];
        let mouse = device("1-2", "046d:c077", "", Kind::Input);
        let camera = HostDevice { held: true, ..device("1-3", "046d:0825", "Camera", Kind::Other) };
        let host = vec![stick.clone(), phones[0].clone(), phones[1].clone(), mouse, camera];
        let mut devices = Devices::new(host, vec![given(&stick, LinkState::Connected)], &details("xhci", "pc-q35-11.1"));
        let items = lines(&devices, true);
        let (label, action, checked, enabled) = line(&items[0]);
        assert_eq!((label, checked, enabled), ("Stick", true, true));
        let Action::Usb(key) = action else { panic!("{action:?}") };
        assert_eq!(devices.request(key), Some(Request::Detach { port: "1-6".into(), id: "8564:4000".into() }));
        // Two alike have their ports beside their names, and each line its own device.
        let (label, action, checked, enabled) = line(&items[2]);
        assert!(label.contains("1-8") && !checked && enabled, "{label}");
        let Action::Usb(key) = action else { panic!("{action:?}") };
        assert_eq!(devices.request(key), Some(Request::Attach { port: "1-8".into() }));
        assert_eq!(devices.request(1), None);
        // What a mouse costs the host is read before it goes.
        let Item::Folder { items: mouse, .. } = &items[3] else { panic!("{:?}", items[3]) };
        assert!(matches!(mouse[..], [Item::Button { enabled: false, .. }, Item::Button { enabled: true, .. }]));
        assert!(!line(&items[4]).3);
        assert!(lines(&devices, false).iter().all(|item| !line(item).3));

        // One that failed is tried again, also when there is no place for another.
        devices.machine = vec![given(&stick, LinkState::Failed), given(&phones[0], LinkState::Connected), given(&phones[1], LinkState::Absent)];
        assert!(devices.full());
        let items = lines(&devices, true);
        let (_, action, checked, enabled) = line(&items[0]);
        assert_eq!((checked, enabled), (false, true));
        let Action::Usb(key) = action else { panic!("{action:?}") };
        assert_eq!(devices.request(key), Some(Request::Attach { port: "1-6".into() }));
        assert!(!line(&items[3]).3);
        // Under a password window no other one is asked for.
        devices.machine = vec![given(&phones[0], LinkState::Connecting)];
        assert!(!line(&lines(&devices, true)[0]).3);
        assert!(line(&lines(&devices, true)[1]).3);
    }

    #[test]
    fn a_machine_without_a_controller_has_no_such_menu() {
        let none = Devices::new(Vec::new(), Vec::new(), &details("xhci", "pc-q35-11.1"));
        assert!(matches!(lines(&none, true)[..], [Item::Button { enabled: false, .. }]));
        let board = Devices::new(Vec::new(), Vec::new(), &details("xhci", "raspi3b"));
        assert_eq!(board.menu(true), None);
    }

    #[test]
    fn the_page_says_what_giving_a_device_does() {
        let machine = MachineInfo {
            uuid: "other".into(),
            name: "alpine".into(),
            state: "running".into(),
            group: String::new(),
            os: String::new(),
            icon: String::new(),
        };
        let stick = HostDevice { mounted: vec!["/run/media/u/A".into(), "/run/media/u/B".into()], ..device("1-6", "8564:4000", "Stick", Kind::Storage) };
        let taken = HostDevice { machine: "other".into(), ..device("1-7", "12d1:155e", "Mobile", Kind::Other) };
        let kept = device("1-2", "046d:c077", "", Kind::Input);
        let devices = Devices::new(vec![stick, taken, kept.clone()], vec![given(&kept, LinkState::Failed)], &details("uhci", "pc-i440fx-11.1"));
        let offered = devices.offered(&[machine]);
        assert!(offered[0].detail.contains("/run/media/u/A, /run/media/u/B"));
        // One place, and the one that failed has it.
        assert_eq!(offered[0].request, None);
        assert!(offered[1].detail.contains("alpine") && offered[1].request.is_none());
        assert_eq!((offered[2].warning, &offered[2].request), (true, &Some(Request::Attach { port: "1-2".into() })));
        let given = devices.given();
        assert!(given[0].name.contains("046d:c077") && given[0].warning);
        assert_eq!(given[0].request, Some(Request::Detach { port: "1-2".into(), id: "046d:c077".into() }));
    }
}
