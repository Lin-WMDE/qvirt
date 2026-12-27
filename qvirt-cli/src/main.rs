// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus. Machines are named by their names here; the daemon knows them
//! by uuid.

#[macro_use]
mod out;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use qvirt_lib::boot::{self, BootDevice, Places};
use qvirt_lib::folder::{self, FolderInfo, FolderState};
use qvirt_lib::network::{self, Forward, Mode, NetworkInfo};
use qvirt_lib::snapshot::Snapshots;
use qvirt_lib::storage::{CdInfo, DiskInfo, Format, GIB, Storage};
use qvirt_lib::template::{self, Family, TEMPLATES};
use qvirt_lib::usb::{HostDevice, Kind, LinkState, MachineDevice};
use qvirt_lib::windows::{self, GuestFolders, GuestFoldersState};
use qvirt_lib::{CreateOptions, DriversState, ImportOptions, MachineChanges, ManagerProxy, State, describe, input, keymap};

const USAGE: &str = "\
Usage: qvirt COMMAND [ARGUMENTS]

Commands:
  list            the machines, their groups and whether they run
  create NAME [--os ID] [--group GROUP] [--iso PATH] [--image PATH] [--disk GIB]
              [--memory MIB] [--cpus N] [--firmware uefi|uefi-secure-boot|bios]
              [--disk-bus virtio|sata|ide] [--nic virtio|e1000e|e1000|rtl8139|pcnet]
              [--video virtio|vga|cirrus] [--usb xhci|uhci] [--tpm|--no-tpm]
              [--drivers|--no-drivers]
                  a new machine from a template (see templates); without --os the
                  template the ISO's label or the image's name names, or linux. The rest
                  overrides the template. --image makes the first disk of a system ready
                  to boot, a disk image as .img or .img.xz, --disk GiB large at least; a
                  board's template (rpi3, rpi4, rpi5) takes one and no ISO, and its memory,
                  processors and hardware are the board's
  templates       the templates of guest systems and what they give a machine: the
                  processor (x86_64, or aarch64 for ARM) and the hardware, or the board
  set NAME [--name NEW] [--group GROUP] [--icon ICON] [--memory MIB] [--cpus N]
           [--firmware ..] [--nic ..] [--video ..] [--usb ..] [--tpm|--no-tpm]
           [--clock utc|localtime] [--hyperv|--no-hyperv]
           [--sync-time|--no-sync-time] [--agent-shutdown|--no-agent-shutdown]
           [--fit-screen|--no-fit-screen]
           [--add-disk GIB].. [--attach-disk PATH].. [--remove-disk N] [--disk-number N]
           [--disk GIB] [--disk-bus ..] [--read-only|--writable]
           [--add-cd] [--remove-cd N] [--cd N] [--iso PATH | --eject] [--drivers|--no-drivers]
           [--boot DEVICE,..|default]
           [--add-card] [--remove-card N] [--card N]
           [--network nat|bridge|internal|tunnel|none] [--bridge BRIDGE] [--nat-net A.B.C.D/N|default]
           [--forward [tcp|udp:][ADDR:]HOST:GUEST].. [--no-forward [tcp|udp:]HOST]..
           [--no-forwards] [--internal NETWORK] [--tunnel PORT:HOST:PORT] [--mac MAC|auto]
           [--link|--no-link] [--capture|--no-capture]
           [--add-folder PATH].. [--remove-folder N] [--folder N] [--folder-name NAME]
           [--folder-read-only|--folder-writable]
                  change a machine; a running one takes --name, --group, --icon, the images,
                  the forwards, the cable, the capture and the agent options only; a saved one
                  the same but the images. --sync-time has the guest agent set the guest's
                  clock after a restore and a pause; --agent-shutdown has stop ask the agent
                  before the power button; both are on by default. --fit-screen has the
                  guest's screen follow the size of its own window, where the video adapter
                  can, on by default and taken in any state. --disk grows disk N of --disk-number, the first without it, and
                  --disk-bus and --read-only change it; the first disk's bus is the machine's.
                  New and attached disks go after the others first, --remove-disk takes one
                  away last and leaves its image where it is. --iso and --eject change CD
                  drive N of --cd; --drivers adds the drivers drive, --no-drivers takes it
                  away. --boot boots from the devices named, in that order, after the other
                  changes: diskN, cdN, netN; default boots the first disk, then the first
                  drive. The network options change card N of --card, the first without it;
                  --add-card puts a NAT card after the others first, --remove-card takes one
                  away last, --network none takes the card away. A forward listens on
                  127.0.0.1 unless ADDR says otherwise. --add-folder shares a directory of
                  the host with the guest, named after it; --folder-name and
                  --folder-read-only change folder N of --folder, the last without it;
                  --remove-folder takes one away last and leaves the directory as it is
  icons           the icons a machine may wear (see set --icon)
  move NAME GROUP put a machine in a group; \"\" takes it out of any
  import FILE [--name NAME] [--group GROUP] [--link] [--dry-run]
                  make a machine of a powered-off VirtualBox machine, FILE being its settings
                  file (.vbox), or of an appliance (.ova, .ovf): its disks copied into qcow2,
                  or, of a .vbox, used where they are with --link (VirtualBox and QVirt then
                  share them and must not run the machine both); an appliance's sums are
                  checked first. Prints what comes along and what does not. --dry-run makes
                  nothing
  delete NAME     delete a stopped or saved machine with its disk
  start NAME      start a machine, or bring a saved one back where it was
  stop NAME       ask the guest to power off, as the power button does
  kill NAME       stop a machine at once
  pause NAME      freeze a running machine
  reset NAME      reset a running or paused machine, as its reset button would
  resume NAME     let a paused machine go on
  save NAME       save a machine's state to disk and end it
  discard NAME    throw away a saved state; the next start boots afresh
  stats NAME      one reading of a running machine's load: processor time, memory, disk
  guest NAME      what the guest agent of a running machine says - its host name and
                  addresses - and what the machine lets it do
  storage NAME    a machine's disks and CD drives: each disk's image, format, bus and size,
                  each drive's image
  network NAME    a machine's network cards: each one's mode, model, addresses, forwards and MAC
  snapshots NAME [--create SNAPSHOT | --restore SNAPSHOT | --delete SNAPSHOT]
                  a machine's snapshots, in the order they were taken. --create takes one of a
                  machine in any state, a running one with its memory; --restore goes back to
                  one: the disks, the settings and the memory are what they were then, and what
                  they are now is lost; the USB devices stay the ones given to it now
  folders NAME [--connect]
                  a machine's shared folders: each one's directory, name, state and how a
                  Linux guest mounts it or which drive it is in a Windows guest; --connect
                  makes them drives of a running Windows guest that has the guest tools: it
                  installs WinFsp there (Copyright (C) Bill Zissimopoulos, GPLv3,
                  https://github.com/winfsp/winfsp). Use it again after a change of the folders
  usb             the USB devices plugged into the host: each one's port, name, kind, where the
                  host has it mounted and which machine has it
  usb NAME [--attach PORT [--input] | --detach PORT|ID]
                  the USB devices a machine is given whenever they are plugged in, and how each
                  stands. --attach gives it the device in PORT, a running machine at once: a
                  window may ask for a password, and what the host has mounted of the device is
                  unmounted. An input device, such as a mouse, needs --input too: the host does
                  without it while the machine has it. --detach takes a device away for good
  drivers [--download]
                  where the virtio-win image (drivers and agent for Windows) stands;
                  --download fetches it if it is not there
  bridges         the host's bridges a card can join (set --network bridge --bridge NAME):
                  QEMU's qemu-bridge-helper and what /etc/qemu/bridge.conf allows; a bridge
                  over Wi-Fi carries nothing
  screenshot NAME FILE
                  write a machine's screen to FILE in PNG: a running one's as it is, a saved
                  one's as it was saved
  keys NAME CHORD..
                  press keys on a running machine, chord after chord: Ctrl+Alt+Delete, Enter,
                  F2; a key is a W3C code (KeyA, ControlLeft) or a short name (Ctrl, Esc, a)
  type NAME TEXT  type TEXT on a running machine as a US keyboard layout would
  click NAME X Y [--button left|middle|right] [--double]
                  click a point of a running machine's screen, in the pixels screenshot shows
  pointer NAME X Y
                  lead the pointer to a point of a running machine's screen and leave it there;
                  with a mouse button held it goes there in steps, as drag leads it
  drag NAME X Y TO_X TO_Y [--button left|middle|right] [--time MS]
                  press a mouse button at one point, lead the pointer to another in MS
                  milliseconds (500 unless told otherwise) and let go there
  scroll NAME X Y up|down [CLICKS]
                  turn the mouse wheel at a point, by one click unless told otherwise
  hold NAME [KEY..] [--button left|middle|right]
                  press keys and a mouse button and leave them down for the commands that
                  follow: what is held is let go of by release, after a minute without input
                  or a command of exec, cat or put, and before the machine is paused, reset,
                  saved, shut down or has a snapshot taken. The commands of input print what is
                  held, and once what that minute let go of
  release NAME [KEY..] [--button left|middle|right]
  release NAME --all
                  let go of what hold holds
  exec NAME [--timeout SECONDS] PROGRAM [ARGUMENT..]
                  run a program in the guest by its agent, wait for it (30 s unless told
                  otherwise), print its output and end with its exit code
  cat NAME PATH   print a file of the guest, by its agent
  put NAME PATH   write what comes on standard input to a file of the guest, by its agent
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
        /// A system image the first disk is made of.
        image: Option<PathBuf>,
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
        /// Changes to the shared folders, made to the ones the machine has then. Boxed for the
        /// size.
        folders: Box<FolderEdits>,
    },
    Move(String, String),
    Delete(String),
    Start(String),
    Stop(String),
    Kill(String),
    Pause(String),
    Reset(String),
    Resume(String),
    Save(String),
    Discard(String),
    Stats(String),
    Guest(String),
    Storage(String),
    Network(String),
    Folders { name: String, connect: bool },
    Snapshots { name: String, change: Option<SnapshotChange> },
    HostUsb,
    Usb { name: String, change: Option<UsbChange> },
    Drivers {
        download: bool,
    },
    Bridges,
    Screenshot(String, PathBuf),
    Import {
        path: PathBuf,
        /// Boxed as `Create`'s: the dictionary is the largest part of the command.
        options: Box<ImportOptions>,
        dry_run: bool,
    },
    /// Chords as `keymap::chord` reads them.
    Keys(String, Vec<Vec<String>>),
    Click {
        name: String,
        x: u32,
        y: u32,
        button: String,
        count: u32,
    },
    Pointer {
        name: String,
        x: u32,
        y: u32,
    },
    Drag {
        name: String,
        from: (u32, u32),
        to: (u32, u32),
        button: String,
        time: u32,
    },
    Scroll {
        name: String,
        x: u32,
        y: u32,
        direction: String,
        count: u32,
    },
    Hold {
        name: String,
        keys: Vec<String>,
        buttons: Vec<String>,
    },
    Release {
        name: String,
        keys: Vec<String>,
        buttons: Vec<String>,
    },
    ReleaseAll(String),
    Exec {
        name: String,
        timeout: u64,
        program: String,
        args: Vec<String>,
    },
    Cat(String, String),
    Put(String, String),
}

/// How long `exec` waits for the program unless told otherwise, in seconds.
const EXEC_TIMEOUT: u64 = 30;
/// The next item of a signal stream of zbus.
async fn next_signal<S: zbus::export::futures_core::Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|context| std::pin::Pin::new(&mut *stream).poll_next(context)).await
}

/// What an import makes and what does not come along.
fn print_import(plan: &qvirt_lib::vbox::ImportPlan, link: bool) {
    let template = template::find(&plan.os).map_or_else(|| plan.os.clone(), |template| format!("{} ({})", plan.os, template_name(template)));
    println!("name       {}", plan.name);
    if !plan.group.is_empty() {
        println!("group      {}", plan.group);
    }
    println!("system     {template}");
    println!("memory     {} MiB, {} processors", plan.memory_mib, plan.cpus);
    println!(
        "hardware   {} {} {} {} {}{}{}, clock {}",
        plan.firmware,
        plan.disk_bus,
        plan.nic,
        plan.video,
        plan.usb,
        if plan.tpm { " tpm" } else { "" },
        if plan.hyperv { " hyperv" } else { "" },
        plan.clock
    );
    for (index, disk) in plan.disks.iter().enumerate() {
        let copy = if link { "used where it is".to_owned() } else { format!("copied into qcow2, about {}", size(disk.used)) };
        println!("disk {:<5} {} ({}, {}, {}), {copy}", index + 1, disk.source, disk.format, disk.bus, size(disk.size));
    }
    for (index, cd) in plan.cds.iter().enumerate() {
        println!("cd {:<7} {}", index + 1, if cd.is_empty() { "empty" } else { cd });
    }
    for (index, card) in plan.networks.iter().enumerate() {
        let mode = match card.mode.as_str() {
            "internal" => format!("internal {}", card.internal),
            "bridge" => format!("bridge {}", card.bridge),
            mode => mode.to_owned(),
        };
        let cable = if card.link { "" } else { ", cable out" };
        let mac = if card.mac.is_empty() { "the machine's own address" } else { &card.mac };
        println!("card {:<5} {mode}, {} {mac}{cable}", index + 1, card.nic);
        for forward in &card.forwards {
            println!("           forward {}:{}:{} -> {}", forward.protocol, forward.host_addr, forward.host_port, forward.guest_port);
        }
    }
    for (index, folder) in plan.folders.iter().enumerate() {
        println!("folder {:<3} {} as {}{}", index + 1, folder.path, folder.tag, if folder.read_only { ", read-only" } else { "" });
    }
    for note in &plan.notes {
        println!("note       {}", qvirt_lib::vbox::note_text(note));
    }
}

/// What one guest file call carries: `GuestReadFile` and `GuestWriteFile` take 16 MiB.
const GUEST_FILE_PIECE: u32 = 16 << 20;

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
        let order = match self {
            Self::Default => None,
            Self::Devices(devices) => Some(devices.as_slice()),
        };
        boot::set_order(disks, cds, cards, order)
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
        self.attach = self.attach.iter().map(|path| absolute(path)).collect::<Result<_, _>>()?;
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

/// What `snapshots` does, each with the snapshot's name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SnapshotChange {
    Create(String),
    Restore(String),
    Delete(String),
}

/// What `usb` does with a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
enum UsbChange {
    /// The device in a port of the host; an input device only with `input`.
    Attach { port: String, input: bool },
    /// The device in a port, or with an id, of the machine's.
    Detach(String),
}

/// What `set` does to a machine's shared folders: `UpdateMachine` takes all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FolderEdits {
    /// `--add-folder`: directories shared after the other folders, first.
    add: Vec<PathBuf>,
    /// `--folder`: the folder, from 1, the folder options change; the last without it, which is
    /// the one just added.
    folder: Option<usize>,
    /// `--folder-name`
    name: Option<String>,
    /// `--folder-read-only`, `--folder-writable`.
    read_only: Option<bool>,
    /// `--remove-folder`: this folder, from 1, goes after the options applied.
    remove: Option<usize>,
}

impl FolderEdits {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The machine's folders after the edits: folders added, the options on folder `--folder`, a
    /// folder removed, in that order. An added folder is named after its directory.
    fn apply(&self, mut folders: Vec<FolderInfo>) -> Result<Vec<FolderInfo>, String> {
        for path in &self.add {
            let taken: Vec<String> = folders.iter().map(|folder| folder.tag.clone()).collect();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            folders.push(FolderInfo {
                path: path.to_string_lossy().into_owned(),
                tag: folder::free_tag(&name, &taken),
                ..FolderInfo::default()
            });
        }
        if self.name.is_some() || self.read_only.is_some() {
            let number = self.folder.unwrap_or(folders.len());
            let folder = number
                .checked_sub(1)
                .and_then(|index| folders.get_mut(index))
                .ok_or_else(|| no_folder(number))?;
            if let Some(name) = &self.name {
                name.clone_into(&mut folder.tag);
            }
            if let Some(read_only) = self.read_only {
                folder.read_only = read_only;
            }
        }
        if let Some(number) = self.remove {
            if number == 0 || number > folders.len() {
                return Err(no_folder(number));
            }
            folders.remove(number - 1);
        }
        Ok(folders)
    }
}

fn no_folder(number: usize) -> String {
    if number == 0 { "the machine has no shared folder".to_owned() } else { format!("the machine has no shared folder {number}") }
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
    /// `--bridge`: the host's bridge of a bridged card.
    bridge: Option<String>,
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
            if let Some(name) = &self.bridge {
                name.clone_into(&mut card.bridge);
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
    out::end(run())
}

fn run() -> ExitCode {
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
        Ok(code) => code,
        Err(error) => {
            eprintln!("qvirt: {error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)] // one arm per command
fn parse(args: Vec<String>) -> Result<Command, String> {
    // `--help` after a command is a question, not a machine's name or an option's value - but
    // past the machine's name, keys, text and a guest program's arguments are what they say.
    let asks = |arg: &String| arg == "-h" || arg == "--help";
    let verbatim = matches!(args.first().map(String::as_str), Some("keys" | "type" | "exec"));
    if if verbatim { args.get(1).is_some_and(asks) } else { args.iter().skip(1).any(asks) } {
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
            let (mut os, mut iso, mut image, mut options) = (None, None, None, CreateOptions::default());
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
                    "--image" => image = Some(PathBuf::from(value)),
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
            return Ok(Command::Create { name, os, iso, image, options: Box::new(options) });
        }
        "set" => {
            let name = args.next().ok_or("set needs a machine name")?;
            return parse_set(name, args);
        }
        "bridges" => Command::Bridges,
        "folders" => {
            let name = args.next().ok_or("folders needs a machine name")?;
            match args.next().as_deref() {
                None => Command::Folders { name, connect: false },
                Some("--connect") => Command::Folders { name, connect: true },
                Some(other) => return Err(format!("unknown option '{other}'")),
            }
        }
        "snapshots" => {
            let name = args.next().ok_or("snapshots needs a machine name")?;
            let change = match args.next() {
                None => None,
                Some(option) => {
                    let mut snapshot = || args.next().ok_or(format!("{option} needs the snapshot's name"));
                    Some(match option.as_str() {
                        "--create" => SnapshotChange::Create(snapshot()?),
                        "--restore" => SnapshotChange::Restore(snapshot()?),
                        "--delete" => SnapshotChange::Delete(snapshot()?),
                        other => return Err(format!("unknown option '{other}'")),
                    })
                }
            };
            Command::Snapshots { name, change }
        }
        "usb" => {
            let Some(name) = args.next() else { return Ok(Command::HostUsb) };
            let change = match args.next().as_deref() {
                None => None,
                Some("--attach") => {
                    let port = args.next().ok_or("--attach needs the port of the device")?;
                    let input = match args.next().as_deref() {
                        None => false,
                        Some("--input") => true,
                        Some(other) => return Err(format!("unknown option '{other}'")),
                    };
                    Some(UsbChange::Attach { port, input })
                }
                Some("--detach") => Some(UsbChange::Detach(args.next().ok_or("--detach needs the port or the id of the device")?)),
                Some(other) => return Err(format!("unknown option '{other}'")),
            };
            Command::Usb { name, change }
        }
        "drivers" => match args.next().as_deref() {
            None => Command::Drivers { download: false },
            Some("--download") => Command::Drivers { download: true },
            Some(other) => return Err(format!("unknown option '{other}'")),
        },
        "import" => {
            let path = PathBuf::from(args.next().ok_or("import needs a VirtualBox machine's settings file or an appliance")?);
            let (mut options, mut dry_run) = (ImportOptions::default(), false);
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--link" => options.link = Some(true),
                    "--dry-run" => dry_run = true,
                    "--name" => options.name = Some(args.next().ok_or("--name needs a value")?),
                    "--group" => options.group = Some(args.next().ok_or("--group needs a value")?),
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            if options.link == Some(true) && qvirt_lib::ova::is_appliance(&path) {
                return Err("--link uses a VirtualBox machine's disks where they are; an appliance's are copied".into());
            }
            return Ok(Command::Import { path, options: Box::new(options), dry_run });
        }
        "screenshot" => {
            let name = args.next().ok_or("screenshot needs a machine name")?;
            let file = args.next().ok_or("screenshot needs a file to write")?;
            Command::Screenshot(name, PathBuf::from(file))
        }
        "keys" => {
            let name = args.next().ok_or("keys needs a machine name")?;
            let chords = args.map(|chord| keymap::chord(&chord)).collect::<Result<Vec<_>, _>>()?;
            if chords.is_empty() {
                return Err("keys needs a chord to press".into());
            }
            return Ok(Command::Keys(name, chords));
        }
        "type" => {
            let name = args.next().ok_or("type needs a machine name")?;
            let text = args.next().ok_or("type needs a text")?;
            let chords = keymap::text_chords(&text).map_err(|c| format!("there is no key for {c:?} on a US layout"))?;
            let chords = chords.into_iter().map(|chord| chord.into_iter().map(str::to_owned).collect()).collect();
            Command::Keys(name, chords)
        }
        "click" => {
            let name = args.next().ok_or("click needs a machine name")?;
            let (x, y) = point(&mut args, "click needs X and Y")?;
            let (mut button, mut count) = ("left".to_owned(), 1);
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--double" => count = 2,
                    "--button" => button = args.next().ok_or("--button needs a value")?,
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Click { name, x, y, button, count });
        }
        "pointer" => {
            let name = args.next().ok_or("pointer needs a machine name")?;
            let (x, y) = point(&mut args, "pointer needs X and Y")?;
            Command::Pointer { name, x, y }
        }
        "drag" => {
            let name = args.next().ok_or("drag needs a machine name")?;
            let from = point(&mut args, "drag needs X and Y")?;
            let to = point(&mut args, "drag needs TO_X and TO_Y")?;
            let (mut button, mut time) = ("left".to_owned(), input::DRAG_MS);
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--button" => button = args.next().ok_or("--button needs a value")?,
                    "--time" => time = number("--time", &args.next().ok_or("--time needs a value")?)?,
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Drag { name, from, to, button, time });
        }
        "scroll" => {
            let name = args.next().ok_or("scroll needs a machine name")?;
            let (x, y) = point(&mut args, "scroll needs X and Y")?;
            let direction = args.next().filter(|word| word == "up" || word == "down").ok_or("scroll needs up or down")?;
            let count = args.next().map_or(Ok(1), |count| number("scroll", &count))?;
            Command::Scroll { name, x, y, direction, count }
        }
        "hold" | "release" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            let (mut keys, mut buttons) = (Vec::new(), Vec::new());
            while let Some(argument) = args.next() {
                match argument.as_str() {
                    "--button" => buttons.push(args.next().ok_or("--button needs a value")?),
                    "--all" if word == "release" && keys.is_empty() && buttons.is_empty() => {
                        return args.next().map_or(Ok(Command::ReleaseAll(name)), |extra| Err(format!("unexpected '{extra}'")));
                    }
                    option if option.starts_with("--") => return Err(format!("unknown option '{option}'")),
                    chord => keys.extend(keymap::chord(chord)?),
                }
            }
            if keys.is_empty() && buttons.is_empty() {
                return Err(format!("{word} needs a key or --button"));
            }
            return Ok(if word == "hold" { Command::Hold { name, keys, buttons } } else { Command::Release { name, keys, buttons } });
        }
        "exec" => {
            let name = args.next().ok_or("exec needs a machine name")?;
            let mut timeout = EXEC_TIMEOUT;
            let program = loop {
                let word = args.next().ok_or("exec needs a program")?;
                if word != "--timeout" {
                    break word;
                }
                let value = args.next().ok_or("--timeout needs a value")?;
                timeout = number("--timeout", &value)?.into();
            };
            return Ok(Command::Exec { name, timeout, program, args: args.collect() });
        }
        "cat" | "put" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            let path = args.next().ok_or_else(|| format!("{word} needs a path in the guest"))?;
            if word == "cat" { Command::Cat(name, path) } else { Command::Put(name, path) }
        }
        "move" => {
            let name = args.next().ok_or("move needs a machine name")?;
            let group = args.next().ok_or("move needs a group")?;
            Command::Move(name, group)
        }
        "delete" | "start" | "stop" | "kill" | "pause" | "reset" | "resume" | "save" | "discard" | "stats" | "guest"
        | "storage" | "network" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            match word.as_str() {
                "delete" => Command::Delete(name),
                "start" => Command::Start(name),
                "stop" => Command::Stop(name),
                "pause" => Command::Pause(name),
                "reset" => Command::Reset(name),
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
    let mut folders = FolderEdits::default();
    while let Some(option) = args.next() {
        match option.as_str() {
            "--folder-read-only" | "--folder-writable" => {
                folders.read_only = Some(option == "--folder-read-only");
                continue;
            }
            "--link" | "--no-link" => {
                network.link = Some(option == "--link");
                continue;
            }
            "--add-card" => {
                network.add = true;
                continue;
            }
            "--sync-time" | "--no-sync-time" => {
                changes.sync_time = Some(option == "--sync-time");
                continue;
            }
            "--agent-shutdown" | "--no-agent-shutdown" => {
                changes.agent_shutdown = Some(option == "--agent-shutdown");
                continue;
            }
            "--fit-screen" | "--no-fit-screen" => {
                changes.fit_screen = Some(option == "--fit-screen");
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
            "--add-folder" => folders.add.push(PathBuf::from(value)),
            "--folder-name" => folders.name = Some(value),
            "--folder" | "--remove-folder" => {
                let number = value
                    .parse::<usize>()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| format!("{option} takes a folder's number from 1, not '{value}'"))?;
                if option == "--folder" {
                    folders.folder = Some(number);
                } else {
                    folders.remove = Some(number);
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
                Mode::parse(&value).ok_or_else(|| format!("--network takes nat, bridge, internal, tunnel or none, not '{value}'"))?;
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
            "--bridge" => network.bridge = Some(value),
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
    // The bus of a disk named by number, or of the first when the disks change anyway - a boot
    // order sends them too: it goes with the disks; alone it is the machine's.
    if let Some(bus) = changes.disk_bus.take() {
        if drives.touches_disks() || boot.is_some() {
            drives.bus = Some(bus);
        } else {
            changes.disk_bus = Some(bus);
        }
    }
    if changes == MachineChanges::default() && network.is_empty() && drives == DriveEdits::default() && boot.is_none() && folders.is_empty() {
        return Err("set needs something to change".into());
    }
    Ok(Command::Set { name, changes: Box::new(changes), network, drives: Box::new(drives), boot, folders: Box::new(folders) })
}

/// A template's name in English: its own, or what the generic ones stand for.
fn template_name(template: &template::Template) -> String {
    let name = template.name.unwrap_or(match template.family {
        Family::Linux => "Other Linux",
        Family::Windows | Family::Other | Family::Board => "Other system",
    });
    if template.bits32 {
        format!("{name} (32-bit)")
    } else {
        name.to_owned()
    }
}

/// A shared folder's state and what to do about it.
fn folder_state(info: &FolderInfo) -> &str {
    match info.state() {
        Some(FolderState::Ready) => "ready for the next start",
        Some(FolderState::Missing) => "missing: the machine does not start until the directory is back or the folder is removed",
        Some(FolderState::Shared) => "shared",
        Some(FolderState::Lost) => "lost: turn the machine off (kill, if stop does not) and start it again",
        None => &info.state,
    }
}

/// Which drive a shared folder is in a Windows guest, or what to do for it to become one.
fn guest_drive(machine: &str, guest: Option<&GuestFolders>, tag: &str) -> String {
    let connect = format!("qvirt folders '{machine}' --connect makes it one");
    match guest.and_then(GuestFolders::state) {
        None | Some(GuestFoldersState::Off | GuestFoldersState::Other) => format!("not known while the machine does not run; {connect} once Windows is up"),
        Some(GuestFoldersState::Silent) => "not known: the guest agent does not answer; Windows is starting or has no guest tools".into(),
        Some(GuestFoldersState::NoTools) => "none: Windows has no guest tools with virtiofs; install them from the drivers drive".into(),
        Some(GuestFoldersState::Connecting) => "the folders are being connected".into(),
        Some(GuestFoldersState::Unconnected | GuestFoldersState::Connected) => match guest.and_then(|guest| guest.drive(tag)) {
            Some(drive) if drive.connected => drive.drive.clone(),
            Some(drive) if !drive.drive.is_empty() => format!("{} when it is connected, now it is not; {connect}", drive.drive),
            _ => format!("none; {connect}"),
        },
    }
}

/// A machine's snapshots as `snapshots` prints them, a block each, the times in the zone `zone`.
fn snapshot_list(snapshots: &Snapshots, zone: &TimeZone) -> String {
    let name = |id: &str| snapshots.with_id(id).map_or(id, |snapshot| &snapshot.name).to_owned();
    let mut blocks = Vec::new();
    if !snapshots.going.is_empty() {
        blocks.push(format!(
            "going back to '{}' did not finish: --restore it again, or another one; the machine does not start until then\n",
            name(&snapshots.going)
        ));
    }
    if snapshots.list.is_empty() {
        blocks.push("no snapshot\n".to_owned());
    }
    for snapshot in &snapshots.list {
        let taken = Timestamp::from_second(snapshot.created).unwrap_or_default().to_zoned_datetime(zone.clone());
        let memory = if snapshot.memory_bytes == 0 { "none: the machine was turned off".to_owned() } else { size(snapshot.memory_bytes) };
        let mut block = format!("snapshot   {}\ntaken      {}\nmemory     {memory}\n", snapshot.name, taken.strftime("%Y-%m-%d %H:%M"));
        if !snapshot.parent.is_empty() {
            block.extend(["after      ", &name(&snapshot.parent), "\n"]);
        }
        if snapshot.id == snapshots.current {
            block.push_str("now        the machine goes on from this one\n");
        }
        blocks.push(block);
    }
    blocks.join("\n")
}

/// The host's USB devices as `usb` prints them, a block each; `machines` are the machines' uuids
/// and names.
fn host_usb_list(devices: &[HostDevice], machines: &[(String, String)]) -> String {
    let block = |device: &HostDevice| {
        let mut block = usb_device(&device.port, &device.id, &device.name);
        match Kind::parse(&device.kind) {
            Kind::Storage => block.push_str("kind       storage\n"),
            Kind::Input => block.push_str("kind       input device\n"),
            Kind::Other => {}
        }
        for path in &device.mounted {
            block.extend(["mounted    ", path, "\n"]);
        }
        if let Some((_, name)) = machines.iter().find(|(uuid, _)| *uuid == device.machine) {
            block.extend(["machine    ", name, "\n"]);
        } else if device.held {
            block.push_str("used by    another program\n");
        }
        block
    };
    if devices.is_empty() { "no USB device\n".to_owned() } else { devices.iter().map(block).collect::<Vec<_>>().join("\n") }
}

/// The USB devices a machine is given as `usb NAME` prints them, a block each.
fn machine_usb_list(devices: &[MachineDevice]) -> String {
    let block = |device: &MachineDevice| {
        let state = match device.state() {
            Some(LinkState::Connected) => "connected",
            Some(LinkState::Connecting) => "being connected",
            Some(LinkState::Ready) => "plugged in, for the next start",
            Some(LinkState::Absent) => "not plugged in",
            Some(LinkState::Failed) => &format!("not connected: {}", device.reason),
            None => &device.state,
        };
        format!("{}state      {state}\n", usb_device(&device.port, &device.id, &device.name))
    };
    if devices.is_empty() { "no USB device\n".to_owned() } else { devices.iter().map(block).collect::<Vec<_>>().join("\n") }
}

fn usb_device(port: &str, id: &str, name: &str) -> String {
    format!("port       {port}\ndevice     {}\n", format!("{id} {name}").trim_end())
}

/// The machine's device `which` names, its port or its id.
fn usb_named<'a>(devices: &'a [MachineDevice], which: &str) -> Result<&'a MachineDevice, String> {
    let named: Vec<&MachineDevice> = devices.iter().filter(|device| device.port == which || device.id == which).collect();
    match named[..] {
        [] => Err(format!("the machine is not given a USB device '{which}'")),
        [device] => Ok(device),
        [one, ..] if one.port == which => Err(format!("the machine is given several devices last seen in port {which}: name one by its id")),
        _ => Err(format!("the machine is given several devices {which}: name one by its port")),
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

/// Prints what is held down in a machine and what the silence before let go of, if anything,
/// after input it has taken. That input may have turned the machine off: nothing is held in it
/// then, and the command has not failed.
async fn print_held(manager: &ManagerProxy<'_>, uuid: &str) {
    let Ok(held) = manager.held_input(uuid).await else {
        return;
    };
    if !held.lapsed.is_empty() {
        println!("let go of after {} s of silence: {}", input::HELD_FOR.as_secs(), held.lapsed.join(", "));
    }
    if !held.is_empty() {
        println!("held: {held}");
    }
}

/// The X and Y of a point; `missing` says who needs them.
fn point(args: &mut impl Iterator<Item = String>, missing: &str) -> Result<(u32, u32), String> {
    let (Some(x), Some(y)) = (args.next(), args.next()) else {
        return Err(missing.to_owned());
    };
    Ok((number("X", &x)?, number("Y", &y)?))
}

#[allow(clippy::too_many_lines)] // one arm per command
async fn execute(command: Command) -> Result<ExitCode, String> {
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
            println!("{:15}  {:28}  {:7}  HARDWARE", "ID", "NAME", "ARCH");
            for template in TEMPLATES {
                let hardware = template.hardware;
                if hardware.board != qvirt_lib::hardware::Board::Generic {
                    println!("{:15}  {:28}  {:7}  board {}", template.id, template_name(template), hardware.arch.as_str(), hardware.board.as_str());
                    continue;
                }
                println!(
                    "{:15}  {:28}  {:7}  {} {} {} {} {}{}{}",
                    template.id,
                    template_name(template),
                    hardware.arch.as_str(),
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
        Command::Create { name, os, iso, image, mut options } => {
            // The daemon has a working directory of its own: it gets absolute paths.
            let iso = iso.as_deref().map(absolute).transpose()?;
            let image = image.as_deref().map(absolute).transpose()?;
            let os = os
                .or_else(|| {
                    let label = qvirt_lib::iso::volume_label(iso.as_deref()?)?;
                    Some(template::detect(&label)?.id.to_owned())
                })
                .or_else(|| {
                    let name = image.as_deref()?.file_name()?.to_string_lossy().into_owned();
                    Some(template::detect_image(&name)?.id.to_owned())
                })
                .unwrap_or_else(|| template::FALLBACK.to_owned());
            options.iso = iso.map(|iso| iso.to_string_lossy().into_owned());
            options.image = image.map(|image| image.to_string_lossy().into_owned());
            let uuid = manager.create_machine(&name, &os, *options).await.map_err(call)?;
            println!("created {name} ({uuid}) from template {os}");
        }
        Command::Set { name, mut changes, network, drives, boot, mut folders } => {
            let drives = drives.absolute()?;
            for path in &mut folders.add {
                *path = absolute(path)?;
            }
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
            if !folders.is_empty() {
                changes.folders = Some(folders.apply(manager.machine_folders(&uuid).await.map_err(call)?)?);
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
        Command::Reset(name) => manager.reset(&uuid(&manager, &name).await?).await.map_err(call)?,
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
            let machine = machine(&manager, &name).await?;
            let details = manager.machine_details(&machine.uuid).await.map_err(call)?;
            if State::parse(&machine.state).is_some_and(State::alive) {
                let guest = manager.guest_info(&machine.uuid).await.map_err(call)?;
                if guest.agent {
                    println!("agent      answers");
                    println!("hostname   {}", guest.hostname);
                    println!("addresses  {}", guest.addresses.join(" "));
                } else {
                    println!("agent      no answer");
                }
            } else {
                println!("agent      the machine does not run");
            }
            println!("sync-time  {}", if details.sync_time { "on" } else { "off" });
            println!("shutdown   {}", if details.agent_shutdown { "agent, then ACPI" } else { "ACPI" });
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
                    Some(Mode::Bridge) => println!("bridge     {}", info.bridge),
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
        Command::Folders { name, connect } => {
            let machine = machine(&manager, &name).await?;
            let guest = if connect {
                eprintln!("connecting the folders; with WinFsp to install it takes a minute or a few");
                Some(manager.connect_folders(&machine.uuid).await.map_err(call)?)
            } else {
                None
            };
            let folders = manager.machine_folders(&machine.uuid).await.map_err(call)?;
            let guest = match guest {
                None if State::parse(&machine.state) == Some(State::Running) && !folders.is_empty() => {
                    Some(manager.guest_folders(&machine.uuid).await.map_err(call)?)
                }
                guest => guest,
            };
            let os = manager.machine_details(&machine.uuid).await.map_err(call)?.os;
            let windows = windows::is_windows(&os, guest.as_ref());
            if folders.is_empty() {
                println!("no shared folder");
            }
            for (index, info) in folders.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                println!("folder     {}", index + 1);
                println!("path       {}", info.path);
                println!("name       {}", info.tag);
                println!("read-only  {}", if info.read_only { "on" } else { "off" });
                println!("state      {}", folder_state(info));
                if windows {
                    println!("drive      {}", guest_drive(&machine.name, guest.as_ref(), &info.tag));
                } else {
                    println!("mount      {}", folder::mount_command(&info.tag));
                    println!("fstab      {}", folder::fstab_line(&info.tag));
                }
            }
        }
        Command::Snapshots { name, change } => {
            let uuid = uuid(&manager, &name).await?;
            let snapshots = manager.machine_snapshots(&uuid).await.map_err(call)?;
            let id = |snapshot: &str| {
                let found = snapshots.named(snapshot).map(|found| found.id.clone());
                found.ok_or_else(|| format!("{name} has no snapshot named '{snapshot}'"))
            };
            match change {
                None => print!("{}", snapshot_list(&snapshots, &TimeZone::system())),
                Some(SnapshotChange::Create(snapshot)) => println!("{}", manager.create_snapshot(&uuid, &snapshot).await.map_err(call)?),
                Some(SnapshotChange::Restore(snapshot)) => manager.restore_snapshot(&uuid, &id(&snapshot)?).await.map_err(call)?,
                Some(SnapshotChange::Delete(snapshot)) => manager.delete_snapshot(&uuid, &id(&snapshot)?).await.map_err(call)?,
            }
        }
        Command::HostUsb => {
            let devices = manager.host_usb().await.map_err(call)?;
            let machines = manager.list_machines().await.map_err(call)?;
            let machines: Vec<_> = machines.into_iter().map(|machine| (machine.uuid, machine.name)).collect();
            print!("{}", host_usb_list(&devices, &machines));
        }
        Command::Usb { name, change } => {
            let uuid = uuid(&manager, &name).await?;
            match change {
                None => print!("{}", machine_usb_list(&manager.machine_usb(&uuid).await.map_err(call)?)),
                Some(UsbChange::Attach { port, input }) => {
                    let devices = manager.host_usb().await.map_err(call)?;
                    if !input && devices.iter().any(|device| device.port == port && Kind::parse(&device.kind) == Kind::Input) {
                        return Err(format!("the device in {port} is an input device, and the host does without it while the machine has it: add --input to give it all the same"));
                    }
                    manager.attach_usb(&uuid, &port).await.map_err(call)?;
                }
                Some(UsbChange::Detach(which)) => {
                    let devices = manager.machine_usb(&uuid).await.map_err(call)?;
                    let device = usb_named(&devices, &which)?;
                    manager.detach_usb(&uuid, &device.port, &device.id).await.map_err(call)?;
                }
            }
        }
        Command::Bridges => {
            let bridges = manager.host_bridges().await.map_err(call)?;
            match bridges.helper.as_str() {
                qvirt_lib::bridge::helper::OK => println!("helper     {}", bridges.helper_path),
                qvirt_lib::bridge::helper::NOT_ROOT => {
                    println!("helper     {} does not run as root (chmod u+s or cap_net_admin)", bridges.helper_path);
                }
                _ => println!("helper     qemu-bridge-helper is not installed"),
            }
            if !bridges.acl_read {
                println!("acl        {} cannot be read: the helper decides at the start", qvirt_lib::bridge::ACL_FILE);
            }
            if bridges.bridges.is_empty() {
                println!("bridges    none: make one with the host's network manager");
            }
            for bridge in &bridges.bridges {
                let mut notes = Vec::new();
                if !bridge.allowed {
                    notes.push(format!("not allowed: add 'allow {}' to {}", bridge.name, qvirt_lib::bridge::ACL_FILE));
                }
                if !bridge.ports {
                    notes.push("no port: the host alone".to_owned());
                }
                if bridge.wireless {
                    notes.push("a Wi-Fi port: most likely nothing gets through".to_owned());
                }
                let notes = if notes.is_empty() { String::new() } else { format!("  ({})", notes.join("; ")) };
                println!("bridge     {}{notes}", bridge.name);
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
        Command::Import { path, options, dry_run } => {
            // The daemon has a working directory of its own: it gets an absolute path.
            let path = absolute(&path)?;
            let path = path.to_string_lossy().into_owned();
            let plan = manager.inspect_import(&path).await.map_err(call)?;
            print_import(&plan, options.link == Some(true));
            if !dry_run {
                use std::io::IsTerminal;
                // The copy's progress on a terminal, from the daemon's ImportProgress, while the
                // one call runs.
                let mut progress = manager.receive_import_progress().await.map_err(call)?;
                let show = std::io::stderr().is_terminal() && options.link != Some(true);
                let what = if qvirt_lib::ova::is_appliance(Path::new(&path)) { "checking and copying the disks" } else { "copying the disks" };
                let import = manager.import_machine(&path, *options);
                tokio::pin!(import);
                let mut shown = false;
                let uuid = loop {
                    tokio::select! {
                        result = &mut import => break result.map_err(call)?,
                        Some(signal) = next_signal(&mut progress) => {
                            if let Ok(args) = signal.args()
                                && show
                                && args.path == path
                                && args.total > 0
                            {
                                let percent = args.done.saturating_mul(100) / args.total;
                                eprint!("\r{what}: {percent}% ({} of {})   ", size(args.done), size(args.total));
                                shown = true;
                            }
                        }
                    }
                };
                if shown {
                    eprintln!();
                }
                // The daemon may have numbered the name: the machine says what it got.
                let name = manager
                    .list_machines()
                    .await
                    .map_err(call)?
                    .into_iter()
                    .find(|machine| machine.uuid == uuid)
                    .map_or(plan.name, |machine| machine.name);
                println!("imported {name} ({uuid})");
            }
        }
        Command::Screenshot(name, file) => {
            let machine = machine(&manager, &name).await?;
            // A saved machine has the screen it was saved with; a running or paused one is dumped.
            let png = if machine.state == "saved" {
                manager.machine_screenshot(&machine.uuid).await.map_err(call)?
            } else {
                manager.capture_screen(&machine.uuid).await.map_err(call)?
            };
            if png.is_empty() {
                return Err(format!("{name} has no screen to show"));
            }
            std::fs::write(&file, png).map_err(|error| format!("cannot write {}: {error}", file.display()))?;
        }
        Command::Keys(name, chords) => {
            let uuid = uuid(&manager, &name).await?;
            manager.send_keys(&uuid, &chords).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Click { name, x, y, button, count } => {
            let uuid = uuid(&manager, &name).await?;
            manager.click(&uuid, x, y, &button, count).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Pointer { name, x, y } => {
            let uuid = uuid(&manager, &name).await?;
            manager.move_pointer(&uuid, x, y).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Drag { name, from, to, button, time } => {
            let uuid = uuid(&manager, &name).await?;
            manager.drag(&uuid, from, to, &button, time).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Scroll { name, x, y, direction, count } => {
            let uuid = uuid(&manager, &name).await?;
            manager.scroll(&uuid, x, y, &direction, count).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Hold { name, keys, buttons } => {
            let uuid = uuid(&manager, &name).await?;
            manager.hold(&uuid, &keys, &buttons, false).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::Release { name, keys, buttons } => {
            let uuid = uuid(&manager, &name).await?;
            manager.release(&uuid, &keys, &buttons).await.map_err(call)?;
            print_held(&manager, &uuid).await;
        }
        Command::ReleaseAll(name) => {
            manager.release_all(&uuid(&manager, &name).await?).await.map_err(call)?;
        }
        Command::Exec { name, timeout, program, args } => {
            return exec(&manager, &uuid(&manager, &name).await?, &program, &args, timeout).await;
        }
        Command::Cat(name, path) => {
            let uuid = uuid(&manager, &name).await?;
            let mut offset = 0;
            loop {
                let (data, eof) = manager.guest_read_file(&uuid, &path, offset, GUEST_FILE_PIECE).await.map_err(call)?;
                out::output(&data);
                offset += data.len() as u64;
                if eof || data.is_empty() || !out::taken() {
                    break;
                }
            }
        }
        Command::Put(name, path) => {
            use std::io::Read;
            let uuid = uuid(&manager, &name).await?;
            let mut data = Vec::new();
            std::io::stdin().read_to_end(&mut data).map_err(|error| format!("cannot read the input: {error}"))?;
            // The first piece makes the file anew, the rest go after it; no input leaves it empty.
            let mut pieces = data.chunks(GUEST_FILE_PIECE as usize).peekable();
            if pieces.peek().is_none() {
                manager.guest_write_file(&uuid, &path, &[], false).await.map_err(call)?;
            }
            for (index, piece) in pieces.enumerate() {
                manager.guest_write_file(&uuid, &path, piece, index > 0).await.map_err(call)?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Runs a program in the guest, waits for it at most `timeout` seconds and passes on its output;
/// the exit code is the program's, or 128 and the signal that ended it.
async fn exec(manager: &ManagerProxy<'_>, uuid: &str, program: &str, args: &[String], timeout: u64) -> Result<ExitCode, String> {
    let call = |error: zbus::Error| describe(&error);
    let pid = manager.guest_exec(uuid, program, args, &[]).await.map_err(call)?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(timeout);
    let mut wait = std::time::Duration::from_millis(50);
    let status = loop {
        let status = manager.guest_exec_status(uuid, pid).await.map_err(call)?;
        if status.exited {
            break status;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{program} still runs in the guest as process {pid} after {timeout} s"));
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(std::time::Duration::from_millis(500));
    };
    out::output(&status.stdout);
    out::errors(&status.stderr);
    if status.stdout_truncated || status.stderr_truncated {
        eprintln!("qvirt: the guest agent kept only the beginning of the output");
    }
    Ok(ExitCode::from(exit_code(status.exit_code, status.signal)))
}

/// The exit code of a program the guest ran: its own, or 128 and the signal that ended it. One
/// that does not fit a byte - Windows gives any 32-bit code, and its crashes as a negative
/// signal - is 1: it must not read as success.
fn exit_code(code: i64, signal: i64) -> u8 {
    let code = if signal == 0 { code } else { 128 + signal };
    if code == 0 { 0 } else { u8::try_from(code).ok().filter(|code| *code != 0).unwrap_or(1) }
}

/// `path` as the daemon takes it: it has a working directory of its own. Links stay in it: the
/// daemon says which of them a guest can replace, see [`qvirt_lib::swap`].
fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))
}

async fn uuid(manager: &ManagerProxy<'_>, name: &str) -> Result<String, String> {
    Ok(machine(manager, name).await?.uuid)
}

async fn machine(manager: &ManagerProxy<'_>, name: &str) -> Result<qvirt_lib::MachineInfo, String> {
    manager
        .list_machines()
        .await
        .map_err(|error| describe(&error))?
        .into_iter()
        .find(|machine| machine.name == name)
        .ok_or_else(|| format!("no machine named '{name}'"))
}

#[cfg(test)]
mod tests {
    use super::{BootOrder, CardEdits, Command, DriveEdits, ForwardEdits, Medium, SnapshotChange, UsbChange, host_usb_list, machine_usb_list, parse, size, snapshot_list, usb_named};
    use qvirt_lib::boot::BootDevice;
    use jiff::tz::TimeZone;
    use qvirt_lib::folder::FolderInfo;
    use qvirt_lib::network::NetworkInfo;
    use qvirt_lib::snapshot::{SnapshotInfo, Snapshots};
    use qvirt_lib::storage::{CdInfo, DiskInfo, GIB};
    use qvirt_lib::network::Forward;
    use qvirt_lib::usb::{HostDevice, Kind, LinkState, MachineDevice};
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
                image: None,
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
    fn import_takes_a_settings_file_and_its_options() {
        let Ok(Command::Import { path, options, dry_run }) = parse(words("import /vms/Win/Win.vbox --link --name win --group Lab --dry-run")) else {
            panic!("import did not parse");
        };
        assert_eq!((path, dry_run), (std::path::PathBuf::from("/vms/Win/Win.vbox"), true));
        assert_eq!(
            *options,
            qvirt_lib::ImportOptions {
                name: Some("win".into()),
                group: Some("Lab".into()),
                link: Some(true),
                sources: None,
                forward_addr: None,
                bridges: None,
                folders: None
            }
        );
        assert!(parse(words("import")).is_err());
        assert!(parse(words("import a.vbox --copy")).is_err());
        assert!(parse(words("import a.ova --link")).unwrap_err().contains("copied"));
        assert!(parse(words("import a.OVF --dry-run")).is_ok());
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
                folders: Box::default(),
            })
        );
        let Ok(Command::Create { image, .. }) = parse(words("create pi --image /srv/raspios.img.xz")) else {
            panic!("create did not parse");
        };
        assert_eq!(image, Some("/srv/raspios.img.xz".into()));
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
                image: None,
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
                folders: Box::default(),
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
        // A boot order sends the disks, and the first disk's bus with them, which the daemon
        // takes for the machine's.
        let Ok(Command::Set { changes, drives, .. }) = parse(words("set xp --disk-bus ide --boot cd1,disk1")) else {
            panic!("set did not parse");
        };
        assert_eq!((changes.disk_bus, drives.bus.as_deref()), (None, Some("ide")));
        assert!(parse(words("set alpine --remove-cd 0")).is_err());
    }

    #[test]
    fn folder_edits_go_onto_the_folders_the_machine_has() {
        let edits = |line: &str| match parse(words(line)) {
            Ok(Command::Set { folders, .. }) => *folders,
            other => panic!("{line}: {other:?}"),
        };
        let folder = |path: &str, tag: &str, read_only| FolderInfo { path: path.into(), tag: tag.into(), read_only, ..FolderInfo::default() };
        let now = vec![folder("/home/u/Docs", "Docs", false)];
        // The options go to the folder just added, or to the one named by number.
        let added = edits("set alpine --add-folder /srv/Docs --folder-read-only").apply(now.clone()).unwrap();
        assert_eq!(added, [now[0].clone(), folder("/srv/Docs", "Docs-2", true)]);
        let named = edits("set alpine --folder 1 --folder-name papers --folder-writable").apply(added.clone()).unwrap();
        assert_eq!(named, [folder("/home/u/Docs", "papers", false), added[1].clone()]);
        assert_eq!(edits("set alpine --remove-folder 1").apply(added.clone()).unwrap(), added[1..]);
        assert!(edits("set alpine --remove-folder 2").apply(now.clone()).is_err());
        assert!(edits("set alpine --folder 2 --folder-name a").apply(now).is_err());
        assert!(edits("set alpine --folder-name a").apply(Vec::new()).is_err());
        assert!(parse(words("set alpine --folder 0 --folder-name a")).is_err());
        assert_eq!(parse(words("folders alpine")), Ok(Command::Folders { name: "alpine".into(), connect: false }));
        assert_eq!(parse(words("folders win --connect")), Ok(Command::Folders { name: "win".into(), connect: true }));
        assert!(parse(words("folders win --mount")).is_err() && parse(words("folders")).is_err());
    }

    #[test]
    fn a_guest_s_program_ends_with_its_code() {
        assert_eq!([super::exit_code(0, 0), super::exit_code(3, 0), super::exit_code(255, 0), super::exit_code(0, 9)], [0, 3, 255, 137]);
        // Codes that do not fit a byte, and Windows' crashes, are no success.
        assert_eq!([super::exit_code(256, 0), super::exit_code(512, 0), super::exit_code(-1, 0), super::exit_code(0, -1_073_741_819)], [1, 1, 1, 1]);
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
        let Ok(Command::Set { network, .. }) = parse(words("set lab --network bridge --bridge br0")) else {
            panic!("set did not parse");
        };
        assert_eq!((network.mode.as_deref(), network.bridge.as_deref()), (Some("bridge"), Some("br0")));
        assert!(parse(words("set lab --network macvtap")).is_err());
        assert_eq!(parse(words("bridges")), Ok(Command::Bridges));
        assert!(parse(words("set lab --forward 2222")).is_err());
        assert!(parse(words("set lab --tunnel 5000")).is_err());
        assert_eq!(parse(words("network lab")), Ok(Command::Network("lab".into())));
        let Ok(Command::Set { changes, .. }) = parse(words("set w10 --no-sync-time --agent-shutdown --no-fit-screen")) else {
            panic!("set did not parse");
        };
        assert_eq!((changes.sync_time, changes.agent_shutdown, changes.fit_screen), (Some(false), Some(true), Some(false)));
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
        assert_eq!(parse(words("reset alpine")), Ok(Command::Reset("alpine".into())));
        assert_eq!(parse(words("resume alpine")), Ok(Command::Resume("alpine".into())));
        assert_eq!(parse(words("save alpine")), Ok(Command::Save("alpine".into())));
        assert_eq!(parse(words("discard alpine")), Ok(Command::Discard("alpine".into())));
        assert!(parse(words("start")).is_err());
        assert!(parse(words("start a b")).is_err());
    }

    #[test]
    fn snapshots_are_listed_taken_gone_back_to_and_deleted() {
        let snapshots = |change| Ok(Command::Snapshots { name: "alpine".into(), change });
        assert_eq!(parse(words("snapshots alpine")), snapshots(None));
        assert_eq!(parse(words("snapshots alpine --create clean")), snapshots(Some(SnapshotChange::Create("clean".into()))));
        assert_eq!(parse(words("snapshots alpine --restore clean")), snapshots(Some(SnapshotChange::Restore("clean".into()))));
        assert_eq!(parse(words("snapshots alpine --delete clean")), snapshots(Some(SnapshotChange::Delete("clean".into()))));
        for wrong in ["snapshots", "snapshots alpine --create", "snapshots alpine --rename a", "snapshots alpine --delete a b"] {
            assert!(parse(words(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn usb_devices_are_listed_given_and_taken_away() {
        let usb = |change| Ok(Command::Usb { name: "alpine".into(), change });
        let attach = |input| usb(Some(UsbChange::Attach { port: "1-6.3".into(), input }));
        assert_eq!(parse(words("usb")), Ok(Command::HostUsb));
        assert_eq!(parse(words("usb alpine")), usb(None));
        assert_eq!(parse(words("usb alpine --attach 1-6.3")), attach(false));
        assert_eq!(parse(words("usb alpine --attach 1-6.3 --input")), attach(true));
        assert_eq!(parse(words("usb alpine --detach 8564:4000")), usb(Some(UsbChange::Detach("8564:4000".into()))));
        for wrong in ["usb alpine --attach", "usb alpine --attach 1-6 --force", "usb alpine --detach", "usb alpine --detach 1-6 1-7", "usb alpine --input"] {
            assert!(parse(words(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn usb_devices_print_with_who_has_them() {
        let device = |port: &str, id: &str, name: &str, kind: Kind| HostDevice {
            port: port.into(),
            id: id.into(),
            name: name.into(),
            kind: kind.as_str().into(),
            ..HostDevice::default()
        };
        let stick = HostDevice { mounted: vec!["/run/media/u/STICK".into()], ..device("1-6.3", "8564:4000", "Mass Storage", Kind::Storage) };
        let phone = HostDevice { machine: "uuid".into(), held: false, ..device("1-13", "12d1:155e", "Mobile", Kind::Other) };
        let mouse = HostDevice { held: true, ..device("1-2", "046d:c077", "", Kind::Input) };
        assert_eq!(
            host_usb_list(&[stick, phone, mouse], &[("uuid".into(), "alpine".into())]),
            "port       1-6.3\ndevice     8564:4000 Mass Storage\nkind       storage\nmounted    /run/media/u/STICK\n\n\
             port       1-13\ndevice     12d1:155e Mobile\nmachine    alpine\n\n\
             port       1-2\ndevice     046d:c077\nkind       input device\nused by    another program\n"
        );
        assert_eq!(host_usb_list(&[], &[]), "no USB device\n");

        let given = |port: &str, id: &str, state: LinkState, reason: &str| MachineDevice {
            port: port.into(),
            id: id.into(),
            name: "Stick".into(),
            state: state.as_str().into(),
            reason: reason.into(),
        };
        let devices = [given("1-6", "8564:4000", LinkState::Absent, ""), given("1-6", "0951:1666", LinkState::Failed, "no password"), given("1-7", "0951:1666", LinkState::Connected, "")];
        assert_eq!(
            machine_usb_list(&devices[..2]),
            "port       1-6\ndevice     8564:4000 Stick\nstate      not plugged in\n\n\
             port       1-6\ndevice     0951:1666 Stick\nstate      not connected: no password\n"
        );
        assert_eq!(usb_named(&devices, "8564:4000"), Ok(&devices[0]));
        assert_eq!(usb_named(&devices, "1-7"), Ok(&devices[2]));
        assert!(usb_named(&devices, "1-6").unwrap_err().ends_with("by its id"));
        assert!(usb_named(&devices, "0951:1666").unwrap_err().ends_with("by its port"));
        assert!(usb_named(&devices, "1-8").is_err());
    }

    #[test]
    fn the_snapshots_print_in_the_zone_of_the_user() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        assert_eq!(snapshot_list(&Snapshots::default(), &zone), "no snapshot\n");
        let snapshot = |id: &str, name: &str, parent: &str, memory_bytes| SnapshotInfo { id: id.into(), name: name.into(), parent: parent.into(), created: 1_798_115_467, memory_bytes };
        let list = vec![snapshot("a", "clean", "", 0), snapshot("b", "before the update", "a", 3 << 29)];
        let text = snapshot_list(&Snapshots { current: "b".into(), going: "a".into(), list }, &zone);
        let (going, blocks) = text.split_once("\n\n").unwrap();
        assert!(going.starts_with("going back to 'clean' did not finish"), "{text}");
        assert_eq!(
            blocks,
            "snapshot   clean\ntaken      2026-12-24 14:31\nmemory     none: the machine was turned off\n\n\
             snapshot   before the update\ntaken      2026-12-24 14:31\nmemory     1.5 GiB\nafter      clean\nnow        the machine goes on from this one\n"
        );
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
    fn screen_keys_clicks_and_the_guest_s_programs_and_files() {
        assert_eq!(parse(words("screenshot alpine /tmp/a.png")), Ok(Command::Screenshot("alpine".into(), "/tmp/a.png".into())));
        let chord = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse(words("keys alpine Ctrl+Alt+Delete Enter")),
            Ok(Command::Keys("alpine".into(), vec![chord(&["Ctrl", "Alt", "Delete"]), chord(&["Enter"])]))
        );
        assert!(parse(words("keys alpine Ctrl+Hyper")).is_err());
        assert!(parse(words("keys alpine")).is_err());
        assert_eq!(
            parse(vec!["type".into(), "alpine".into(), "ls -A\n".into()]),
            Ok(Command::Keys(
                "alpine".into(),
                vec![chord(&["KeyL"]), chord(&["KeyS"]), chord(&["Space"]), chord(&["Minus"]), chord(&["ShiftLeft", "KeyA"]), chord(&["Enter"])]
            ))
        );
        assert!(parse(vec!["type".into(), "alpine".into(), "привіт".into()]).is_err());
        assert_eq!(
            parse(words("click alpine 10 20 --double --button right")),
            Ok(Command::Click { name: "alpine".into(), x: 10, y: 20, button: "right".into(), count: 2 })
        );
        assert!(parse(words("click alpine 10")).is_err());
        // A guest program's own options, --help among them, are its own.
        assert_eq!(
            parse(words("exec alpine --timeout 5 ls --help -l")),
            Ok(Command::Exec { name: "alpine".into(), timeout: 5, program: "ls".into(), args: vec!["--help".into(), "-l".into()] })
        );
        assert_eq!(parse(words("exec --help")), Ok(Command::Help));
        assert!(parse(words("exec alpine")).is_err());
        assert_eq!(parse(words("cat alpine /etc/hostname")), Ok(Command::Cat("alpine".into(), "/etc/hostname".into())));
        assert_eq!(parse(words("put alpine /tmp/x")), Ok(Command::Put("alpine".into(), "/tmp/x".into())));
        assert!(parse(words("cat alpine /a /b")).is_err());
    }

    #[test]
    fn the_pointer_the_wheel_and_what_is_held() {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(parse(words("pointer alpine 10 20")), Ok(Command::Pointer { name: "alpine".into(), x: 10, y: 20 }));
        assert!(parse(words("pointer alpine 10")).is_err() && parse(words("pointer alpine 10 20 30")).is_err());
        let drag = |button: &str, time| Command::Drag { name: "alpine".into(), from: (1, 2), to: (3, 4), button: button.into(), time };
        assert_eq!(parse(words("drag alpine 1 2 3 4")), Ok(drag("left", 500)));
        assert_eq!(parse(words("drag alpine 1 2 3 4 --time 2000 --button right")), Ok(drag("right", 2000)));
        assert!(parse(words("drag alpine 1 2 3")).is_err() && parse(words("drag alpine 1 2 3 4 --slow")).is_err());
        let scroll = |direction: &str, count| Command::Scroll { name: "alpine".into(), x: 1, y: 2, direction: direction.into(), count };
        assert_eq!(parse(words("scroll alpine 1 2 down")), Ok(scroll("down", 1)));
        assert_eq!(parse(words("scroll alpine 1 2 up 5")), Ok(scroll("up", 5)));
        assert!(parse(words("scroll alpine 1 2")).is_err() && parse(words("scroll alpine 1 2 left")).is_err());
        assert_eq!(
            parse(words("hold alpine Ctrl+Shift a --button left")),
            Ok(Command::Hold { name: "alpine".into(), keys: names(&["Ctrl", "Shift", "a"]), buttons: names(&["left"]) })
        );
        assert_eq!(parse(words("release alpine Alt")), Ok(Command::Release { name: "alpine".into(), keys: names(&["Alt"]), buttons: names(&[]) }));
        assert_eq!(parse(words("release alpine --all")), Ok(Command::ReleaseAll("alpine".into())));
        for bad in ["hold alpine", "hold alpine --all", "hold alpine Hyper", "release alpine", "release alpine --all Alt", "release alpine Alt --all"] {
            assert!(parse(words(bad)).is_err(), "{bad}");
        }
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
