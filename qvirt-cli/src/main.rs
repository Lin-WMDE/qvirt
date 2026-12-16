// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus. Machines are named by their names here; the daemon knows them
//! by uuid.

use std::path::PathBuf;
use std::process::ExitCode;

use qvirt_lib::boot::{BootDevice, Places};
use qvirt_lib::network::{self, Forward, Mode, NetworkInfo};
use qvirt_lib::storage::{CdInfo, DiskInfo, Format, GIB, Storage};
use qvirt_lib::template::{self, Family, TEMPLATES};
use qvirt_lib::{CreateOptions, DriversState, MachineChanges, ManagerProxy, describe};

const USAGE: &str = "\
Usage: qvirt COMMAND [ARGUMENTS]

Commands:
  list            the machines, their groups and whether they run
  create NAME [--os ID] [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB]
              [--cpus N] [--firmware uefi|uefi-secure-boot|bios]
              [--disk-bus virtio|sata|ide] [--nic virtio|e1000e|e1000|rtl8139|pcnet]
              [--video virtio|vga|cirrus] [--usb xhci|uhci] [--tpm|--no-tpm]
              [--drivers|--no-drivers]
                  a new machine from a template (see templates); without --os the
                  template the ISO's label names, or linux. The rest overrides the template
  templates       the templates of guest systems and what they give a machine
  set NAME [--name NEW] [--group GROUP] [--icon ICON] [--memory MIB] [--cpus N]
           [--firmware ..] [--nic ..] [--video ..] [--usb ..] [--tpm|--no-tpm]
           [--clock utc|localtime] [--hyperv|--no-hyperv]
           [--add-disk GIB].. [--attach-disk PATH].. [--remove-disk N] [--disk-number N]
           [--disk GIB] [--disk-bus ..] [--read-only|--writable]
           [--add-cd] [--remove-cd N] [--cd N] [--iso PATH | --eject] [--drivers|--no-drivers]
           [--boot DEVICE,..|default]
           [--add-card] [--remove-card N] [--card N]
           [--network nat|internal|tunnel|none] [--nat-net A.B.C.D/N|default]
           [--forward [tcp|udp:][ADDR:]HOST:GUEST].. [--no-forward [tcp|udp:]HOST]..
           [--no-forwards] [--internal NETWORK] [--tunnel PORT:HOST:PORT] [--mac MAC|auto]
           [--link|--no-link] [--capture|--no-capture]
                  change a machine; a running one takes --name, --group, --icon, the images,
                  the forwards, the cable and the capture only; a saved one the same but the
                  images. --disk grows disk N of --disk-number, the first without it, and
                  --disk-bus and --read-only change it; the first disk's bus is the machine's.
                  New and attached disks go after the others first, --remove-disk takes one
                  away last and leaves its image where it is. --iso and --eject change CD
                  drive N of --cd; --drivers adds the drivers drive, --no-drivers takes it
                  away. --boot boots from the devices named, in that order, after the other
                  changes: diskN, cdN, netN; default boots the first disk, then the first
                  drive. The network options change card N of --card, the first without it;
                  --add-card puts a NAT card after the others first, --remove-card takes one
                  away last, --network none takes the card away. A forward listens on
                  127.0.0.1 unless ADDR says otherwise
  icons           the icons a machine may wear (see set --icon)
  move NAME GROUP put a machine in a group; \"\" takes it out of any
  delete NAME     delete a stopped or saved machine with its disk
  start NAME      start a machine, or bring a saved one back where it was
  stop NAME       ask the guest to power off, as the power button does
  kill NAME       stop a machine at once
  pause NAME      freeze a running machine
  resume NAME     let a paused machine go on
  save NAME       save a machine's state to disk and end it
  discard NAME    throw away a saved state; the next start boots afresh
  stats NAME      one reading of a running machine's load: processor time, memory, disk
  guest NAME      what the guest agent of a running machine says: its host name and addresses
  storage NAME    a machine's disks and CD drives: each disk's image, format, bus and size,
                  each drive's image
  network NAME    a machine's network cards: each one's mode, model, addresses, forwards and MAC
  drivers [--download]
                  where the virtio-win image (drivers and agent for Windows) stands;
                  --download fetches it if it is not there
  ping            ask the daemon for its version; starts it if it is not running

Options:
  -h, --help      show this help
  -V, --version   show the version of this program";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Ping,
    List,
    Templates,
    Icons,
    Create {
        name: String,
        /// The template; `None` lets the ISO's label decide.
        os: Option<String>,
        iso: Option<PathBuf>,
        /// Everything else; the ISO goes in once it is an absolute path. Boxed: the dictionary
        /// is ten times the size of any other command.
        options: Box<CreateOptions>,
    },
    Set {
        name: String,
        /// Boxed for the size, as `Create`'s options.
        changes: Box<MachineChanges>,
        /// Changes to the network cards, made to the ones the machine has when the command runs.
        network: CardEdits,
        /// Changes to the disks and CD drives, made to the ones the machine has then. Boxed for
        /// the size, as the changes.
        drives: Box<DriveEdits>,
        /// `--boot`: the boot order after the other changes. Boxed for the size.
        boot: Option<Box<BootOrder>>,
    },
    Move(String, String),
    Delete(String),
    Start(String),
    Stop(String),
    Kill(String),
    Pause(String),
    Resume(String),
    Save(String),
    Discard(String),
    Stats(String),
    Guest(String),
    Storage(String),
    Network(String),
    Drivers {
        download: bool,
    },
}

/// What `set` does to a machine's disks and CD drives: `UpdateMachine` takes all of either.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DriveEdits {
    /// `--disk-number`: the disk, from 1, the disk options change; the first without it.
    disk: Option<usize>,
    /// `--disk`: the size the disk grows to.
    grow_gib: Option<u64>,
    /// `--disk-bus` for the disk of `--disk-number`.
    bus: Option<String>,
    /// `--read-only`, `--writable`.
    read_only: Option<bool>,
    /// `--add-disk`: new disks of these sizes, put after the others first.
    add: Vec<u64>,
    /// `--attach-disk`: images the machine is given, after the new disks.
    attach: Vec<PathBuf>,
    /// `--remove-disk`: this disk, from 1, goes after the options applied; its image stays.
    remove: Option<usize>,
    /// `--cd`: the drive, from 1, `--iso` and `--eject` change; the first without it.
    cd: Option<usize>,
    /// `--iso` or `--eject`.
    iso: Option<Medium>,
    /// `--add-cd`: an empty drive after the others, first.
    add_cd: bool,
    /// `--remove-cd`: this drive, from 1, goes last.
    remove_cd: Option<usize>,
    /// `--drivers` adds the drivers drive if there is none, `--no-drivers` takes it away.
    drivers: Option<bool>,
}

/// The order `--boot` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BootOrder {
    /// The first disk, then the first drive: no device has a boot place.
    Default,
    Devices(Vec<BootDevice>),
}

impl BootOrder {
    fn parse(text: &str) -> Result<Self, String> {
        if text == "default" {
            return Ok(Self::Default);
        }
        let devices = text
            .split(',')
            .map(|name| BootDevice::parse(name.trim()).ok_or_else(|| format!("'{name}' is no device to boot: give diskN, cdN or netN")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::Devices(devices))
    }

    /// The boot places of a machine's devices as they are to be.
    ///
    /// # Errors
    ///
    /// A device the machine does not have.
    fn apply(&self, disks: &mut [DiskInfo], cds: &mut [CdInfo], cards: &mut [NetworkInfo]) -> Result<(), String> {
        let mut places = Places {
            disks: disks.iter().map(|disk| disk.boot).collect(),
            cds: cds.iter().map(|cd| (cd.boot, cd.drivers)).collect(),
            cards: cards.iter().map(|card| card.boot).collect(),
        };
        let order = match self {
            Self::Default => places.default_order(),
            Self::Devices(devices) => devices.clone(),
        };
        for device in &order {
            let has = match *device {
                BootDevice::Disk(index) => index < disks.len(),
                BootDevice::Cd(index) => index < cds.len(),
                BootDevice::Network(index) => index < cards.len(),
            };
            if !has {
                return Err(format!("the machine has no {}", device.name()));
            }
        }
        places.set(&order);
        for (disk, place) in disks.iter_mut().zip(&places.disks) {
            disk.boot = *place;
        }
        for (cd, (place, _)) in cds.iter_mut().zip(&places.cds) {
            cd.boot = *place;
        }
        for (card, place) in cards.iter_mut().zip(&places.cards) {
            card.boot = *place;
        }
        Ok(())
    }
}

/// The place `device` boots in among a machine's devices, or `off`.
fn boot_line(storage: &Storage, cards: &[NetworkInfo], device: BootDevice) -> String {
    let places = Places {
        disks: storage.disks.iter().map(|disk| disk.boot).collect(),
        cds: storage.cds.iter().map(|cd| (cd.boot, cd.drivers)).collect(),
        cards: cards.iter().map(|card| card.boot).collect(),
    };
    places.index_of(device).map_or_else(|| "off".to_owned(), |place| place.to_string())
}

/// What goes into a CD drive.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Medium {
    Image(PathBuf),
    /// The drive is emptied.
    Eject,
}

impl DriveEdits {
    fn touches_disks(&self) -> bool {
        self.disk.is_some()
            || self.grow_gib.is_some()
            || self.bus.is_some()
            || self.read_only.is_some()
            || !self.add.is_empty()
            || !self.attach.is_empty()
            || self.remove.is_some()
    }

    fn touches_cds(&self) -> bool {
        self.cd.is_some() || self.iso.is_some() || self.add_cd || self.remove_cd.is_some() || self.drivers.is_some()
    }

    /// The paths as the daemon takes them: absolute, as it has a working directory of its own.
    fn absolute(mut self) -> Result<Self, String> {
        let absolute = |path: &PathBuf| std::fs::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()));
        self.attach = self.attach.iter().map(absolute).collect::<Result<_, _>>()?;
        if let Some(Medium::Image(iso)) = &self.iso {
            self.iso = Some(Medium::Image(absolute(iso)?));
        }
        Ok(self)
    }

    /// The machine's disks after the edits: disks added and attached on the machine's bus
    /// `bus`, the options on disk `--disk-number`, a disk removed, in that order.
    fn apply_disks(&self, mut disks: Vec<DiskInfo>, bus: &str) -> Result<Vec<DiskInfo>, String> {
        for gib in &self.add {
            disks.push(DiskInfo { format: Format::Qcow2.as_str().to_owned(), bus: bus.to_owned(), size: gib * GIB, ..DiskInfo::default() });
        }
        for path in &self.attach {
            disks.push(DiskInfo { file: path.to_string_lossy().into_owned(), bus: bus.to_owned(), ..DiskInfo::default() });
        }
        let number = self.disk.unwrap_or(1);
        if self.grow_gib.is_some() || self.bus.is_some() || self.read_only.is_some() {
            let disk = number
                .checked_sub(1)
                .and_then(|index| disks.get_mut(index))
                .ok_or_else(|| format!("the machine has no disk {number}"))?;
            if let Some(gib) = self.grow_gib {
                disk.size = gib * GIB;
            }
            if let Some(bus) = &self.bus {
                bus.clone_into(&mut disk.bus);
            }
            if let Some(read_only) = self.read_only {
                disk.read_only = read_only;
            }
        }
        if let Some(number) = self.remove {
            if number == 0 || number > disks.len() {
                return Err(format!("the machine has no disk {number}"));
            }
            disks.remove(number - 1);
        }
        Ok(disks)
    }

    /// The machine's CD drives after the edits: a drive added, the image of drive `--cd`, the
    /// drivers drive, a drive removed, in that order.
    fn apply_cds(&self, mut cds: Vec<CdInfo>) -> Result<Vec<CdInfo>, String> {
        if self.add_cd {
            cds.push(CdInfo::default());
        }
        if let Some(iso) = &self.iso {
            let number = self.cd.unwrap_or(1);
            let cd = number
                .checked_sub(1)
                .and_then(|index| cds.get_mut(index))
                .ok_or_else(|| format!("the machine has no CD drive {number}"))?;
            if cd.drivers {
                return Err(format!("CD drive {number} is the drivers drive"));
            }
            cd.iso = match iso {
                Medium::Image(iso) => iso.to_string_lossy().into_owned(),
                Medium::Eject => String::new(),
            };
        }
        match self.drivers {
            Some(true) if !cds.iter().any(|cd| cd.drivers) => cds.push(CdInfo { drivers: true, ..CdInfo::default() }),
            Some(false) => cds.retain(|cd| !cd.drivers),
            _ => {}
        }
        if let Some(number) = self.remove_cd {
            if number == 0 || number > cds.len() {
                return Err(format!("the machine has no CD drive {number}"));
            }
            cds.remove(number - 1);
        }
        Ok(cds)
    }
}

/// What `set` does to a machine's network cards: `UpdateMachine` takes all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CardEdits {
    /// `--card`: the card, from 1, the network options change; the first without it.
    card: Option<usize>,
    /// `--add-card`: a NAT card goes after the others, before the options apply.
    add: bool,
    /// `--remove-card`: this card, from 1, goes after the options applied.
    remove: Option<usize>,
    /// `--network`; `none` takes the card away.
    mode: Option<String>,
    nat_net: Option<String>,
    forwards: ForwardEdits,
    internal: Option<String>,
    tunnel: Option<(u16, String)>,
    mac: Option<String>,
    link: Option<bool>,
    capture: Option<bool>,
}

impl CardEdits {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Some option changes the card of `--card`.
    fn changes_a_card(&self) -> bool {
        Self { card: None, add: false, remove: None, ..self.clone() } != Self::default()
    }

    /// The machine's cards after the edits: a card added, the options on card `--card`, a card
    /// removed, in that order. An added card gets a MAC address no other card of machine `uuid`
    /// has.
    fn apply(&self, mut cards: Vec<NetworkInfo>, uuid: &str) -> Result<Vec<NetworkInfo>, String> {
        if self.add {
            let taken: Vec<String> = cards.iter().map(|card| card.mac.clone()).collect();
            cards.push(NetworkInfo {
                mode: Mode::Nat.as_str().to_owned(),
                link: true,
                mac: network::free_mac(uuid, cards.len(), &taken),
                ..NetworkInfo::default()
            });
        }
        let number = self.card.unwrap_or(1);
        let mut gone = self.remove;
        if self.changes_a_card() {
            let card = number
                .checked_sub(1)
                .and_then(|index| cards.get_mut(index))
                .ok_or_else(|| format!("the machine has no network card {number}"))?;
            match self.mode.as_deref() {
                Some("none") => gone = Some(number),
                Some(mode) => mode.clone_into(&mut card.mode),
                None => {}
            }
            if let Some(net) = &self.nat_net {
                net.clone_into(&mut card.nat_net);
            }
            card.forwards = self.forwards.apply(std::mem::take(&mut card.forwards));
            if let Some(name) = &self.internal {
                name.clone_into(&mut card.internal);
            }
            if let Some((port, remote)) = &self.tunnel {
                card.tunnel_port = *port;
                remote.clone_into(&mut card.tunnel_remote);
            }
            if let Some(mac) = &self.mac {
                mac.clone_into(&mut card.mac);
            }
            if let Some(link) = self.link {
                card.link = link;
            }
            if let Some(capture) = self.capture {
                card.capture = capture;
            }
        }
        if let Some(number) = gone {
            if number == 0 || number > cards.len() {
                return Err(format!("the machine has no network card {number}"));
            }
            cards.remove(number - 1);
        }
        Ok(cards)
    }
}

/// What `set` does to a card's port forwards: `UpdateMachine` takes the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ForwardEdits {
    /// `--no-forwards`: none of the old ones stay.
    clear: bool,
    /// `--no-forward`: protocol and host port.
    remove: Vec<(String, u16)>,
    add: Vec<Forward>,
}

impl ForwardEdits {
    /// The machine's forwards after the edits; a new rule on a host port that has one replaces
    /// it.
    fn apply(&self, mut forwards: Vec<Forward>) -> Vec<Forward> {
        if self.clear {
            forwards.clear();
        }
        forwards.retain(|forward| {
            !self.remove.iter().any(|(protocol, port)| forward.protocol == *protocol && forward.host_port == *port)
                && !self.add.iter().any(|new| new.clashes(forward))
        });
        forwards.extend(self.add.iter().cloned());
        forwards
    }
}

fn main() -> ExitCode {
    let command = match parse(std::env::args().skip(1).collect()) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("qvirt: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match command {
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("qvirt {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("qvirt: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(execute(command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qvirt: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse(args: Vec<String>) -> Result<Command, String> {
    // `--help` after a command is a question, not a machine's name or an option's value.
    if args.iter().skip(1).any(|arg| arg == "-h" || arg == "--help") {
        return Ok(Command::Help);
    }
    let mut args = args.into_iter();
    let Some(word) = args.next() else {
        return Err("no command".into());
    };
    let command = match word.as_str() {
        "-h" | "--help" => Command::Help,
        "-V" | "--version" => Command::Version,
        "ping" => Command::Ping,
        "list" => Command::List,
        "templates" => Command::Templates,
        "icons" => Command::Icons,
        "create" => {
            let name = args.next().ok_or("create needs a name")?;
            if name.starts_with('-') {
                return Err(format!("create needs a name before its options, not '{name}'"));
            }
            let (mut os, mut iso, mut options) = (None, None, CreateOptions::default());
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--tpm" => {
                        options.tpm = Some(true);
                        continue;
                    }
                    "--no-tpm" => {
                        options.tpm = Some(false);
                        continue;
                    }
                    "--drivers" | "--no-drivers" => {
                        options.drivers = Some(option == "--drivers");
                        continue;
                    }
                    _ => {}
                }
                let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
                match option.as_str() {
                    "--os" => os = Some(value),
                    "--group" => options.group = Some(value),
                    "--iso" => iso = Some(PathBuf::from(value)),
                    "--disk" => options.disk_gib = Some(number(&option, &value)?),
                    "--memory" => options.memory_mib = Some(number(&option, &value)?),
                    "--cpus" => options.cpus = Some(number(&option, &value)?),
                    "--firmware" => options.firmware = Some(value),
                    "--disk-bus" => options.disk_bus = Some(value),
                    "--nic" => options.nic = Some(value),
                    "--video" => options.video = Some(value),
                    "--usb" => options.usb = Some(value),
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Create { name, os, iso, options: Box::new(options) });
        }
        "set" => {
            let name = args.next().ok_or("set needs a machine name")?;
            return parse_set(name, args);
        }
        "drivers" => match args.next().as_deref() {
            None => Command::Drivers { download: false },
            Some("--download") => Command::Drivers { download: true },
            Some(other) => return Err(format!("unknown option '{other}'")),
        },
        "move" => {
            let name = args.next().ok_or("move needs a machine name")?;
            let group = args.next().ok_or("move needs a group")?;
            Command::Move(name, group)
        }
        "delete" | "start" | "stop" | "kill" | "pause" | "resume" | "save" | "discard" | "stats" | "guest"
        | "storage" | "network" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            match word.as_str() {
                "delete" => Command::Delete(name),
                "start" => Command::Start(name),
                "stop" => Command::Stop(name),
                "pause" => Command::Pause(name),
                "resume" => Command::Resume(name),
                "save" => Command::Save(name),
                "discard" => Command::Discard(name),
                "stats" => Command::Stats(name),
                "guest" => Command::Guest(name),
                "storage" => Command::Storage(name),
                "network" => Command::Network(name),
                _ => Command::Kill(name),
            }
        }
        other => return Err(format!("unknown command '{other}'")),
    };
    match args.next() {
        Some(extra) => Err(format!("unexpected '{extra}'")),
        None => Ok(command),
    }
}

/// `set NAME` and what follows it.
#[allow(clippy::too_many_lines)] // one arm per option
fn parse_set(name: String, mut args: std::vec::IntoIter<String>) -> Result<Command, String> {
    let (mut changes, mut network, mut drives) = (MachineChanges::default(), CardEdits::default(), DriveEdits::default());
    let mut boot = None;
    while let Some(option) = args.next() {
        match option.as_str() {
            "--link" | "--no-link" => {
                network.link = Some(option == "--link");
                continue;
            }
            "--add-card" => {
                network.add = true;
                continue;
            }
            "--hyperv" | "--no-hyperv" => {
                changes.hyperv = Some(option == "--hyperv");
                continue;
            }
            "--capture" | "--no-capture" => {
                network.capture = Some(option == "--capture");
                continue;
            }
            "--no-forwards" => {
                network.forwards.clear = true;
                continue;
            }
            "--tpm" | "--no-tpm" => {
                changes.tpm = Some(option == "--tpm");
                continue;
            }
            "--drivers" | "--no-drivers" => {
                drives.drivers = Some(option == "--drivers");
                continue;
            }
            "--eject" => {
                if drives.iso.is_some() {
                    return Err("--iso and --eject together".into());
                }
                drives.iso = Some(Medium::Eject);
                continue;
            }
            "--read-only" | "--writable" => {
                drives.read_only = Some(option == "--read-only");
                continue;
            }
            "--add-cd" => {
                drives.add_cd = true;
                continue;
            }
            _ => {}
        }
        let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
        match option.as_str() {
            "--name" => changes.name = Some(value),
            "--icon" => changes.icon = Some(value),
        "--group" => changes.group = Some(value),
            "--iso" => {
                if drives.iso.is_some() {
                    return Err("--iso and --eject together".into());
                }
                drives.iso = Some(Medium::Image(PathBuf::from(value)));
            }
            "--boot" => boot = Some(Box::new(BootOrder::parse(&value)?)),
            "--disk" => drives.grow_gib = Some(u64::from(number(&option, &value)?)),
            "--add-disk" => drives.add.push(u64::from(number(&option, &value)?)),
            "--attach-disk" => drives.attach.push(PathBuf::from(value)),
            "--disk-number" | "--remove-disk" | "--cd" | "--remove-cd" => {
                let number = value
                    .parse::<usize>()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| format!("{option} takes a number from 1, not '{value}'"))?;
                match option.as_str() {
                    "--disk-number" => drives.disk = Some(number),
                    "--remove-disk" => drives.remove = Some(number),
                    "--cd" => drives.cd = Some(number),
                    _ => drives.remove_cd = Some(number),
                }
            }
            "--memory" => changes.memory_mib = Some(number(&option, &value)?),
            "--cpus" => changes.cpus = Some(number(&option, &value)?),
            "--firmware" => changes.firmware = Some(value),
            "--disk-bus" => changes.disk_bus = Some(value),
            "--nic" => changes.nic = Some(value),
            "--video" => changes.video = Some(value),
            "--usb" => changes.usb = Some(value),
            "--clock" => changes.clock = Some(value),
            "--card" | "--remove-card" => {
                let number = value
                    .parse::<usize>()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| format!("{option} takes a card's number from 1, not '{value}'"))?;
                if option == "--card" {
                    network.card = Some(number);
                } else {
                    network.remove = Some(number);
                }
            }
            "--network" => {
                Mode::parse(&value).ok_or_else(|| format!("--network takes nat, internal, tunnel or none, not '{value}'"))?;
                network.mode = Some(value);
            }
            "--nat-net" => network.nat_net = Some(if value == "default" { String::new() } else { value }),
            "--forward" => network
                .forwards
                .add
                .push(Forward::parse(&value).ok_or_else(|| format!("'{value}' is not a forward: give [tcp|udp:][ADDR:]HOST:GUEST"))?),
            "--no-forward" => {
                let (protocol, port) = match value.split_once(':') {
                    Some((protocol @ ("tcp" | "udp"), port)) => (protocol, port),
                    _ => ("tcp", value.as_str()),
                };
                let port = port.parse().map_err(|_| format!("'{value}' is not a forwarded port: give [tcp|udp:]HOST"))?;
                network.forwards.remove.push((protocol.to_owned(), port));
            }
            "--internal" => network.internal = Some(value),
            "--tunnel" => {
                let (port, remote) = value
                    .split_once(':')
                    .and_then(|(port, remote)| Some((port.parse::<u16>().ok()?, network::parse_remote(remote)?)))
                    .ok_or_else(|| format!("'{value}' is not a tunnel: give PORT:HOST:PORT"))?;
                network.tunnel = Some((port, format!("{}:{}", remote.0, remote.1)));
            }
            "--mac" => network.mac = Some(if value == "auto" { String::new() } else { value }),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    // The bus of a disk named by number, or of the first when the disks change anyway: it goes
    // with the disks; alone it is the machine's.
    if let Some(bus) = changes.disk_bus.take() {
        if drives.touches_disks() {
            drives.bus = Some(bus);
        } else {
            changes.disk_bus = Some(bus);
        }
    }
    if changes == MachineChanges::default() && network.is_empty() && drives == DriveEdits::default() && boot.is_none() {
        return Err("set needs something to change".into());
    }
    Ok(Command::Set { name, changes: Box::new(changes), network, drives: Box::new(drives), boot })
}

/// A template's name in English: its own, or what the generic ones stand for.
fn template_name(template: &template::Template) -> String {
    let name = template.name.unwrap_or(match template.family {
        Family::Linux => "Other Linux",
        Family::Windows | Family::Other => "Other system",
    });
    if template.bits32 {
        format!("{name} (32-bit)")
    } else {
        name.to_owned()
    }
}

/// A size in bytes for a person: in the largest binary unit it has one of, with a decimal below 10.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut unit = 0;
    let mut value = bytes;
    while value >= 1024 && unit < UNITS.len() - 1 {
        value /= 1024;
        unit += 1;
    }
    if unit > 0 && value < 10 {
        let tenths = bytes * 10 / (1u64 << (10 * unit)) % 10;
        format!("{value}.{tenths} {}", UNITS[unit])
    } else {
        format!("{value} {}", UNITS[unit])
    }
}

fn number(option: &str, value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("{option} takes a whole number, not '{value}'"))
}

#[allow(clippy::too_many_lines)] // one arm per command
async fn execute(command: Command) -> Result<(), String> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|error| format!("cannot reach the session bus: {error}"))?;
    let manager = ManagerProxy::new(&connection)
        .await
        .map_err(|error| describe(&error))?;
    let call = |error: zbus::Error| describe(&error);
    match command {
        Command::Help | Command::Version => {}
        Command::Ping => println!("qvirtd {}", manager.version().await.map_err(call)?),
        Command::List => {
            let machines = manager.list_machines().await.map_err(call)?;
            let column = |name: &str, get: fn(&qvirt_lib::MachineInfo) -> &str| {
                machines
                    .iter()
                    .map(|machine| get(machine).chars().count())
                    .max()
                    .unwrap_or(0)
                    .max(name.len())
            };
            let width = column("NAME", |machine| &machine.name);
            let group_width = column("GROUP", |machine| &machine.group);
            println!("{:width$}  {:group_width$}  {:7}  UUID", "NAME", "GROUP", "STATE");
            for machine in machines {
                println!(
                    "{:width$}  {:group_width$}  {:7}  {}",
                    machine.name, machine.group, machine.state, machine.uuid
                );
            }
        }
        Command::Templates => {
            println!("{:15}  {:28}  HARDWARE", "ID", "NAME");
            for template in TEMPLATES {
                let hardware = template.hardware;
                println!(
                    "{:15}  {:28}  {} {} {} {} {}{}{}",
                    template.id,
                    template_name(template),
                    hardware.firmware.as_str(),
                    hardware.disk_bus.as_str(),
                    hardware.nic.as_str(),
                    hardware.video.as_str(),
                    hardware.usb.as_str(),
                    if hardware.tpm { " tpm" } else { "" },
                    if hardware.drivers { " drivers" } else { "" },
                );
            }
        }
        Command::Icons => {
            for icon in qvirt_lib::icons::ICONS {
                println!("{:30}  {:9}  {}", icon.name, format!("{:?}", icon.group).to_lowercase(), icon.title.unwrap_or(""));
            }
        }
        Command::Create { name, os, iso, mut options } => {
            // The daemon has a working directory of its own: it gets an absolute path.
            let iso = iso
                .map(|iso| std::fs::canonicalize(&iso).map_err(|error| format!("{}: {error}", iso.display())))
                .transpose()?;
            let os = os
                .or_else(|| {
                    let label = qvirt_lib::iso::volume_label(iso.as_deref()?)?;
                    Some(template::detect(&label)?.id.to_owned())
                })
                .unwrap_or_else(|| template::FALLBACK.to_owned());
            options.iso = iso.map(|iso| iso.to_string_lossy().into_owned());
            let uuid = manager.create_machine(&name, &os, *options).await.map_err(call)?;
            println!("created {name} ({uuid}) from template {os}");
        }
        Command::Set { name, mut changes, network, drives, boot } => {
            let drives = drives.absolute()?;
            let uuid = uuid(&manager, &name).await?;
            if !network.is_empty() || boot.is_some() {
                let now = manager.machine_networks(&uuid).await.map_err(call)?;
                changes.networks = Some(network.apply(now, &uuid)?);
            }
            if drives.touches_disks() || drives.touches_cds() || boot.is_some() {
                let storage = manager.machine_storage(&uuid).await.map_err(call)?;
                // A list goes only when it changes: an image in a drive changes on a running machine,
                // the disks do not.
                if drives.touches_disks() || boot.is_some() {
                    let bus = manager.machine_details(&uuid).await.map_err(call)?.disk_bus;
                    changes.disks = Some(drives.apply_disks(storage.disks, &bus)?);
                }
                if drives.touches_cds() || boot.is_some() {
                    changes.cds = Some(drives.apply_cds(storage.cds)?);
                }
            }
            // The order names the devices as the other changes leave them.
            if let (Some(boot), Some(disks), Some(cds), Some(cards)) =
                (&boot, changes.disks.as_mut(), changes.cds.as_mut(), changes.networks.as_mut())
            {
                boot.apply(disks, cds, cards)?;
            }
            manager.update_machine(&uuid, *changes).await.map_err(call)?;
        }
        Command::Move(name, group) => manager
            .set_group(&uuid(&manager, &name).await?, &group)
            .await
            .map_err(call)?,
        Command::Delete(name) => manager.delete_machine(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Start(name) => manager.start(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Stop(name) => manager.shutdown(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Kill(name) => manager.power_off(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Pause(name) => manager.pause(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Resume(name) => manager.resume(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Save(name) => manager.save_state(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Discard(name) => manager.discard_state(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Stats(name) => {
            let stats = manager
                .machine_stats(&uuid(&manager, &name).await?)
                .await
                .map_err(call)?;
            println!("time_usec           {}", stats.time_usec);
            println!("cpu_usec            {}", stats.cpu_usec);
            println!("memory_bytes        {}", stats.memory_bytes);
            println!("disk_read_bytes     {}", stats.disk_read_bytes);
            println!("disk_written_bytes  {}", stats.disk_written_bytes);
        }
        Command::Guest(name) => {
            let guest = manager.guest_info(&uuid(&manager, &name).await?).await.map_err(call)?;
            if !guest.agent {
                println!("agent      no answer");
                return Ok(());
            }
            println!("agent      answers");
            println!("hostname   {}", guest.hostname);
            println!("addresses  {}", guest.addresses.join(" "));
        }
        Command::Storage(name) => {
            let uuid = uuid(&manager, &name).await?;
            let storage = manager.machine_storage(&uuid).await.map_err(call)?;
            let cards = manager.machine_networks(&uuid).await.map_err(call)?;
            if storage.disks.is_empty() {
                println!("no disk");
            }
            for (index, disk) in storage.disks.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                println!("disk       {}", index + 1);
                println!("file       {}", disk.file);
                println!("format     {}", disk.format);
                println!("bus        {}", disk.bus);
                println!("size       {}, {} on the host", size(disk.size), size(disk.used));
                println!("read-only  {}", if disk.read_only { "on" } else { "off" });
                println!("boot       {}", boot_line(&storage, &cards, BootDevice::Disk(index)));
            }
            for (index, cd) in storage.cds.iter().enumerate() {
                println!();
                println!("cd         {}", index + 1);
                if cd.drivers {
                    println!("image      virtio-win, the drivers drive");
                } else if cd.iso.is_empty() {
                    println!("image      none");
                } else {
                    println!("image      {}", cd.iso);
                }
                println!("boot       {}", boot_line(&storage, &cards, BootDevice::Cd(index)));
            }
        }
        Command::Network(name) => {
            let uuid = uuid(&manager, &name).await?;
            let cards = manager.machine_networks(&uuid).await.map_err(call)?;
            let storage = manager.machine_storage(&uuid).await.map_err(call)?;
            if cards.is_empty() {
                println!("no network");
            }
            for (index, info) in cards.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                println!("card       {}", index + 1);
                println!("mode       {}", info.mode);
                println!("nic        {}", info.nic);
                match Mode::parse(&info.mode) {
                    Some(Mode::Nat) => {
                        println!("nat-net    {}", info.nat_net);
                        if let Some(guest) = network::guest_address(&info.nat_net) {
                            println!("guest      {guest}");
                        }
                        for forward in &info.forwards {
                            println!(
                                "forward    {} {}:{} -> {}",
                                forward.protocol, forward.host_addr, forward.host_port, forward.guest_port
                            );
                        }
                    }
                    Some(Mode::Internal) => println!("internal   {}", info.internal),
                    Some(Mode::Tunnel) => println!("tunnel     {} -> {}", info.tunnel_port, info.tunnel_remote),
                    Some(Mode::None) | None => {}
                }
                println!("mac        {}", info.mac);
                println!("boot       {}", boot_line(&storage, &cards, BootDevice::Network(index)));
                println!("link       {}", if info.link { "on" } else { "off" });
                if info.capture {
                    println!("capture    {}", info.capture_file);
                } else {
                    println!("capture    off");
                }
            }
        }
        Command::Drivers { download } => {
            if download {
                manager.download_drivers().await.map_err(call)?;
            }
            let status = manager.drivers_status().await.map_err(call)?;
            match status.state() {
                Some(DriversState::Ready) => println!("ready        {}", status.label),
                Some(DriversState::Downloading) => {
                    println!("downloading  {} of {} bytes", status.done, status.total);
                }
                Some(DriversState::Failed) => println!("failed       {}", status.error),
                Some(DriversState::Absent) | None => println!("{}", status.state),
            }
        }
    }
    Ok(())
}

async fn uuid(manager: &ManagerProxy<'_>, name: &str) -> Result<String, String> {
    manager
        .list_machines()
        .await
        .map_err(|error| describe(&error))?
        .into_iter()
        .find(|machine| machine.name == name)
        .map(|machine| machine.uuid)
        .ok_or_else(|| format!("no machine named '{name}'"))
}

#[cfg(test)]
mod tests {
    use super::{BootOrder, CardEdits, Command, DriveEdits, ForwardEdits, Medium, parse, size};
    use qvirt_lib::boot::BootDevice;
    use qvirt_lib::network::NetworkInfo;
    use qvirt_lib::storage::{CdInfo, DiskInfo, GIB};
    use qvirt_lib::network::Forward;
    use qvirt_lib::{CreateOptions, MachineChanges};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn create_takes_its_options_in_any_order() {
        assert_eq!(
            parse(words("create alpine --memory 512 --iso a.iso --group Servers --disk 2")),
            Ok(Command::Create {
                name: "alpine".into(),
                os: None,
                iso: Some("a.iso".into()),
                options: Box::new(CreateOptions {
                    group: Some("Servers".into()),
                    disk_gib: Some(2),
                    memory_mib: Some(512),
                    ..CreateOptions::default()
                }),
            })
        );
    }

    #[test]
    fn the_guest_agent_and_the_drivers_image() {
        assert_eq!(parse(words("guest alpine")), Ok(Command::Guest("alpine".into())));
        assert_eq!(parse(words("drivers")), Ok(Command::Drivers { download: false }));
        assert_eq!(parse(words("drivers --download")), Ok(Command::Drivers { download: true }));
        assert!(parse(words("drivers --now")).is_err());
        assert_eq!(
            parse(words("set win --drivers")),
            Ok(Command::Set {
                name: "win".into(),
                changes: Box::new(MachineChanges::default()),
                network: CardEdits::default(),
                drives: Box::new(DriveEdits { drivers: Some(true), ..DriveEdits::default() }),
                boot: None,
            })
        );
        let Ok(Command::Create { options, .. }) = parse(words("create win --os windows10 --no-drivers")) else {
            panic!("create did not parse");
        };
        assert_eq!(options.drivers, Some(false));
    }

    #[test]
    fn create_takes_a_template_and_hardware() {
        assert_eq!(
            parse(words("create xp --os windowsxp --tpm --nic e1000 --disk-bus sata --no-tpm")),
            Ok(Command::Create {
                name: "xp".into(),
                os: Some("windowsxp".into()),
                iso: None,
                options: Box::new(CreateOptions {
                    nic: Some("e1000".into()),
                    disk_bus: Some("sata".into()),
                    tpm: Some(false),
                    ..CreateOptions::default()
                }),
            })
        );
        assert_eq!(parse(words("templates")), Ok(Command::Templates));
    }

    #[test]
    fn set_takes_what_changes() {
        assert_eq!(
            parse(words("set alpine --memory 1024 --eject --name beta --no-tpm --icon windows")),
            Ok(Command::Set {
                name: "alpine".into(),
                changes: Box::new(MachineChanges {
                    name: Some("beta".into()),
                    icon: Some("windows".into()),
                    memory_mib: Some(1024),
                    tpm: Some(false),
                    ..MachineChanges::default()
                }),
                network: CardEdits::default(),
                drives: Box::new(DriveEdits { iso: Some(Medium::Eject), ..DriveEdits::default() }),
                boot: None,
            })
        );
        assert!(parse(words("set alpine")).is_err());
        assert!(parse(words("set alpine --iso a.iso --eject")).is_err());
    }

    #[test]
    fn set_takes_the_disks_and_drives() {
        let Ok(Command::Set { changes, drives, .. }) = parse(words(
            "set alpine --add-disk 20 --attach-disk old.vdi --disk-number 2 --disk-bus sata --read-only \
             --remove-disk 1 --cd 2 --iso tools.iso --add-cd --no-drivers",
        )) else {
            panic!("set did not parse");
        };
        assert_eq!(changes.disk_bus, None);
        assert_eq!((drives.add.as_slice(), drives.attach.len(), drives.disk, drives.bus.as_deref()), (&[20][..], 1, Some(2), Some("sata")));
        assert_eq!((drives.read_only, drives.remove, drives.cd, drives.add_cd, drives.drivers), (Some(true), Some(1), Some(2), true, Some(false)));
        // Alone, the bus is the machine's.
        let Ok(Command::Set { changes, drives, .. }) = parse(words("set alpine --disk-bus ide")) else {
            panic!("set did not parse");
        };
        assert_eq!((changes.disk_bus.as_deref(), *drives), (Some("ide"), DriveEdits::default()));
        assert!(parse(words("set alpine --remove-cd 0")).is_err());
    }

    #[test]
    fn boot_orders_go_onto_the_devices() {
        let Ok(Command::Set { boot, .. }) = parse(words("set alpine --boot net1,disk2")) else {
            panic!("set did not parse");
        };
        assert_eq!(boot.as_deref(), Some(&BootOrder::Devices(vec![BootDevice::Network(0), BootDevice::Disk(1)])));
        assert!(parse(words("set alpine --boot floppy1")).is_err());
        let disk = DiskInfo::default;
        let (mut disks, mut cds, mut cards) = (vec![disk(), disk()], vec![CdInfo::default()], vec![NetworkInfo::default()]);
        boot.unwrap().apply(&mut disks, &mut cds, &mut cards).unwrap();
        assert_eq!((disks[0].boot, disks[1].boot, cds[0].boot, cards[0].boot), (0, 2, 0, 1));
        BootOrder::Default.apply(&mut disks, &mut cds, &mut cards).unwrap();
        assert_eq!((disks[1].boot, cards[0].boot), (0, 0));
        assert!(BootOrder::Devices(vec![BootDevice::Cd(1)]).apply(&mut disks, &mut cds, &mut cards).is_err());
    }

    #[test]
    fn drive_edits_go_onto_the_drives_the_machine_has() {
        let disk = |file: &str| DiskInfo { file: file.into(), format: "qcow2".into(), bus: "virtio".into(), size: 2 * GIB, ..DiskInfo::default() };
        let now = vec![disk("/m/disk.qcow2")];
        let edits = DriveEdits { add: vec![8], attach: vec!["/srv/a.vdi".into()], disk: Some(3), read_only: Some(true), remove: Some(1), ..DriveEdits::default() };
        let after = edits.apply_disks(now.clone(), "sata").unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!((after[0].file.as_str(), after[0].size, after[0].bus.as_str()), ("", 8 * GIB, "sata"));
        assert_eq!((after[1].file.as_str(), after[1].read_only), ("/srv/a.vdi", true));
        let grow = DriveEdits { grow_gib: Some(4), ..DriveEdits::default() };
        assert_eq!(grow.apply_disks(now.clone(), "virtio").unwrap()[0].size, 4 * GIB);
        assert!(DriveEdits { disk: Some(2), grow_gib: Some(4), ..DriveEdits::default() }.apply_disks(now, "virtio").is_err());

        let drivers = CdInfo { drivers: true, ..CdInfo::default() };
        let cds = vec![CdInfo::default(), drivers.clone()];
        let eject = DriveEdits { iso: Some(Medium::Image("/a.iso".into())), add_cd: true, cd: Some(3), ..DriveEdits::default() };
        assert_eq!(eject.apply_cds(cds.clone()).unwrap()[2].iso, "/a.iso");
        assert!(DriveEdits { iso: Some(Medium::Eject), cd: Some(2), ..DriveEdits::default() }.apply_cds(cds.clone()).is_err());
        assert_eq!(DriveEdits { drivers: Some(false), ..DriveEdits::default() }.apply_cds(cds.clone()).unwrap(), [CdInfo::default()]);
        assert_eq!(DriveEdits { drivers: Some(true), ..DriveEdits::default() }.apply_cds(cds.clone()).unwrap(), cds);
        assert_eq!(size(0), "0 B");
        assert_eq!(size(3 * GIB / 2), "1.5 GiB");
        assert_eq!(size(20 * GIB), "20 GiB");
    }

    #[test]
    fn set_takes_the_network() {
        let Ok(Command::Set { network, .. }) = parse(words(
            "set alpine --network nat --nat-net default --forward 2222:22 --forward udp:0.0.0.0:5353:53 \
             --no-forward 8080 --no-forward udp:69 --mac auto --no-link --capture",
        )) else {
            panic!("set did not parse");
        };
        assert_eq!(network.mode.as_deref(), Some("nat"));
        assert_eq!(network.nat_net.as_deref(), Some(""));
        assert_eq!(network.mac.as_deref(), Some(""));
        assert_eq!((network.link, network.capture), (Some(false), Some(true)));
        assert_eq!(network.forwards.remove, [("tcp".to_owned(), 8080), ("udp".to_owned(), 69)]);
        assert_eq!(network.forwards.add.len(), 2);

        let Ok(Command::Set { network, .. }) = parse(words("set lab --card 2 --network tunnel --tunnel 5000:peer.lan:5001")) else {
            panic!("set did not parse");
        };
        assert_eq!((network.card, network.tunnel), (Some(2), Some((5000, "peer.lan:5001".to_owned()))));
        assert!(parse(words("set lab --card 0 --no-link")).is_err());
        let Ok(Command::Set { network, .. }) = parse(words("set lab --add-card --remove-card 1")) else {
            panic!("set did not parse");
        };
        assert!(network.add && network.remove == Some(1));
        assert!(parse(words("set lab --network bridge")).is_err());
        assert!(parse(words("set lab --forward 2222")).is_err());
        assert!(parse(words("set lab --tunnel 5000")).is_err());
        assert_eq!(parse(words("network lab")), Ok(Command::Network("lab".into())));
        let Ok(Command::Set { changes, .. }) = parse(words("set w10 --clock localtime --no-hyperv")) else {
            panic!("set did not parse");
        };
        assert_eq!((changes.clock.as_deref(), changes.hyperv), (Some("localtime"), Some(false)));
    }

    #[test]
    fn card_edits_go_onto_the_cards_the_machine_has() {
        let uuid = "u";
        // The card left after the first went keeps the address of place 1.
        let nat = NetworkInfo { mode: "nat".into(), link: true, mac: qvirt_lib::network::default_mac_for(uuid, 1), ..NetworkInfo::default() };
        let now = vec![nat.clone()];
        // A card added is NAT with an address of its own; --card 2 then changes it; the first stays.
        let edits = CardEdits { add: true, card: Some(2), link: Some(false), ..CardEdits::default() };
        let after = edits.apply(now.clone(), uuid).unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!((after[0].link, after[1].link, after[1].mode.as_str()), (true, false, "nat"));
        assert_eq!(after[1].mac, qvirt_lib::network::default_mac_for(uuid, 2));
        // --network none takes the card away; --remove-card a numbered one.
        let none = CardEdits { mode: Some("none".into()), ..CardEdits::default() };
        assert_eq!(none.apply(now.clone(), uuid).unwrap(), Vec::new());
        let removed = CardEdits { remove: Some(2), ..CardEdits::default() };
        assert!(removed.apply(now.clone(), uuid).is_err());
        let missing = CardEdits { card: Some(3), capture: Some(true), ..CardEdits::default() };
        assert!(missing.apply(now, uuid).is_err());
    }

    #[test]
    fn forward_edits_go_onto_the_list_the_machine_has() {
        let forward = |text| Forward::parse(text).unwrap();
        let now = vec![forward("2222:22"), forward("8080:80"), forward("udp:5353:53")];
        let edits = ForwardEdits {
            remove: vec![("tcp".to_owned(), 8080)],
            add: vec![forward("0.0.0.0:2222:2200"), forward("3389:3389")],
            ..ForwardEdits::default()
        };
        // The new rule on 2222 replaces the old one; 8080 goes; UDP 5353 stays.
        assert_eq!(
            edits.apply(now.clone()),
            [forward("udp:5353:53"), forward("0.0.0.0:2222:2200"), forward("3389:3389")]
        );
        let cleared = ForwardEdits { clear: true, ..ForwardEdits::default() };
        assert_eq!(cleared.apply(now), Vec::new());
    }

    #[test]
    fn commands_on_a_machine_need_its_name() {
        assert_eq!(parse(words("start alpine")), Ok(Command::Start("alpine".into())));
        assert_eq!(parse(words("stats alpine")), Ok(Command::Stats("alpine".into())));
        assert_eq!(parse(words("pause alpine")), Ok(Command::Pause("alpine".into())));
        assert_eq!(parse(words("resume alpine")), Ok(Command::Resume("alpine".into())));
        assert_eq!(parse(words("save alpine")), Ok(Command::Save("alpine".into())));
        assert_eq!(parse(words("discard alpine")), Ok(Command::Discard("alpine".into())));
        assert!(parse(words("start")).is_err());
        assert!(parse(words("start a b")).is_err());
    }

    #[test]
    fn move_takes_a_name_and_a_group() {
        assert_eq!(
            parse(words("move alpine Test")),
            Ok(Command::Move("alpine".into(), "Test".into()))
        );
        assert!(parse(words("move alpine")).is_err());
    }

    #[test]
    fn bad_input_is_a_usage_error() {
        assert!(parse(words("")).is_err());
        assert_eq!(parse(words("create --help")), Ok(Command::Help));
        assert_eq!(parse(words("set alpine --card 2 -h")), Ok(Command::Help));
        assert!(parse(words("create --os linux")).is_err());
        assert!(parse(words("create a --disk lots")).is_err());
        assert!(parse(words("create a --colour red")).is_err());
        assert!(parse(words("frobnicate")).is_err());
    }
}
