// SPDX-License-Identifier: GPL-3.0-only

//! A machine on disk: `~/.qvirt/machines/<uuid>/` holds `machine.toml`, the disks QVirt made
//! for it and the UEFI variables. What runs lives apart, under `$XDG_RUNTIME_DIR/qvirt/<uuid>/`.

use std::path::{Path, PathBuf};

use qvirt_lib::agent::AgentUse;
use qvirt_lib::folder::Folder;
use qvirt_lib::hardware::{Arch, Board, Hardware};
use qvirt_lib::network::{Mode, Network};
use qvirt_lib::storage::{Cd, Disk};
use qvirt_lib::usb::Remembered;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const CONFIG: &str = "machine.toml";
/// The recorded traffic of a machine's first network card; card N records to `network-N.pcap`.
pub const CAPTURE: &str = "network.pcap";

/// The file card `index` records to: `network.pcap` for the first, as before there were cards,
/// then `network-2.pcap` and on.
pub fn capture_name(index: usize) -> String {
    if index == 0 { CAPTURE.to_owned() } else { format!("network-{}.pcap", index + 1) }
}

/// The socket card `index` sends an internal network's frames from: `net.sock` for the first,
/// then `net1.sock` and on.
pub fn net_socket_name(index: usize) -> String {
    if index == 0 { "net.sock".to_owned() } else { format!("net{index}.sock") }
}

/// The socket shared folder `index` is served on: `fs0.sock` and on.
pub fn folder_socket_name(index: usize) -> String {
    format!("fs{index}.sock")
}

pub const EFIVARS: &str = "efivars.qcow2";
/// The guest's memory of a saved machine, written by QEMU's migration to a file.
pub const SAVED_STATE: &str = "state.sav";
/// The guest's screen as a saved machine left it, in PNG.
pub const SCREENSHOT: &str = "screen.png";
/// The guest's USB ports that had a device of the host when the state was saved, beside it.
pub const SAVED_USB: &str = "state.usb";
/// The directory swtpm keeps a machine's TPM in.
pub const TPM_STATE: &str = "tpm";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MachineFile")]
pub struct Machine {
    pub name: String,
    /// The group's name, see `qvirt_lib::group`; empty for no group, and then not written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    pub uuid: String,
    /// The guest architecture; `x86_64` is the only one so far.
    pub arch: String,
    /// The machine type with its version, `pc-q35-11.1`: fixed when the machine is created, so
    /// a newer QEMU does not change the guest's hardware.
    #[serde(rename = "machine")]
    #[allow(clippy::struct_field_names)] // QEMU's own term
    pub machine_type: String,
    pub cpus: u32,
    pub memory_mib: u32,
    /// The template the machine was made from (`qvirt_lib::template`); empty for a machine
    /// made before there were templates.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    /// The icon the machine wears (`qvirt_lib::icons`); empty for a machine made before there
    /// were icons, which wears its template's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The disks in order, `[[disk]]`; `[hardware] disk_bus` is the first one's bus. A machine
    /// with its one `disk.qcow2` writes none.
    #[serde(rename = "disk", skip_serializing_if = "is_the_first_disk")]
    pub disks: Vec<Disk>,
    /// The CD drives in order, `[[cd]]`. A machine with one drive and no image in it writes none.
    #[serde(rename = "cd", skip_serializing_if = "is_one_empty_cd")]
    pub cds: Vec<Cd>,
    /// `drivers` is whether a CD drive is the drivers drive: it follows `cds`.
    pub hardware: Hardware,
    /// What the guest agent does for the machine, `[agent]`; written only when something is off.
    #[serde(default, skip_serializing_if = "AgentUse::is_default")]
    pub agent: AgentUse,
    /// What the windows do with the machine's screen, `[screen]`; written only when something
    /// is off.
    #[serde(default, skip_serializing_if = "ScreenUse::is_default")]
    pub screen: ScreenUse,
    /// The network cards in order: one is the `[network]` table, as before there were several,
    /// several are `[[network]]` tables, none is a `[network]` with `mode = "none"`. A machine
    /// with no key has one NAT card and writes none.
    #[serde(rename = "network", skip_serializing_if = "is_one_nat_card", serialize_with = "write_cards")]
    pub networks: Vec<Network>,
    /// The shared folders in order, `[[folder]]`. A machine without one writes none.
    #[serde(rename = "folder", skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Folder>,
    /// The USB devices of the host the machine is given, `[[usb]]`. A machine without one writes
    /// none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub usb: Vec<Remembered>,
    /// The UEFI code; none for a BIOS machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firmware: Option<Firmware>,
}

/// `machine.toml` as it is read: what a machine made before there were several disks and CD
/// drives wrote reads too.
#[derive(Deserialize)]
struct MachineFile {
    name: String,
    #[serde(default)]
    group: String,
    uuid: String,
    arch: String,
    #[serde(rename = "machine")]
    machine_type: String,
    cpus: u32,
    memory_mib: u32,
    /// The image in the one CD drive machines had before there were several.
    iso: Option<PathBuf>,
    #[serde(default)]
    os: String,
    #[serde(default)]
    icon: String,
    #[serde(rename = "disk")]
    disks: Option<Vec<Disk>>,
    #[serde(rename = "cd")]
    cds: Option<Vec<Cd>>,
    /// A machine without `[hardware]` has the hardware every machine had before there was a
    /// choice.
    #[serde(default)]
    hardware: Hardware,
    #[serde(default)]
    agent: AgentUse,
    #[serde(default)]
    screen: ScreenUse,
    #[serde(rename = "network", default = "one_nat_card", deserialize_with = "read_cards")]
    networks: Vec<Network>,
    #[serde(rename = "folder", default)]
    folders: Vec<Folder>,
    #[serde(default)]
    usb: Vec<Remembered>,
    firmware: Option<Firmware>,
}

impl TryFrom<MachineFile> for Machine {
    type Error = String;

    /// A machine of an architecture QVirt does not know is no machine: its command line would
    /// be another's.
    fn try_from(file: MachineFile) -> Result<Self, String> {
        let mut hardware = file.hardware;
        hardware.arch = Arch::parse(&file.arch).ok_or_else(|| format!("unknown arch '{}'", file.arch))?;
        hardware.board = Board::of_machine_type(&file.machine_type);
        // Before there were several: one drive with `iso`, then the drivers drive if
        // `[hardware]` had one.
        let cds = file.cds.unwrap_or_else(|| {
            let mut cds = vec![Cd { iso: file.iso, drivers: false, boot: 0 }];
            if hardware.drivers {
                cds.push(Cd { iso: None, drivers: true, boot: 0 });
            }
            cds
        });
        hardware.drivers = cds.iter().any(|cd| cd.drivers);
        Ok(Self {
            name: file.name,
            group: file.group,
            uuid: file.uuid,
            arch: file.arch,
            machine_type: file.machine_type,
            cpus: file.cpus,
            memory_mib: file.memory_mib,
            os: file.os,
            icon: file.icon,
            disks: file.disks.unwrap_or_else(|| vec![Disk::first()]),
            cds,
            hardware,
            agent: file.agent,
            screen: file.screen,
            networks: file.networks,
            folders: file.folders,
            usb: file.usb,
            firmware: file.firmware,
        })
    }
}

// reason: serde's skip_serializing_if hands the field as it is, a `&Vec`.
#[allow(clippy::ptr_arg)]
fn is_the_first_disk(disks: &Vec<Disk>) -> bool {
    *disks == [Disk::first()]
}

#[allow(clippy::ptr_arg)]
/// What the windows do with a machine's screen: the `[screen]` table of `machine.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenUse {
    /// The guest's screen follows the size of the screen's own window, where the machine's video
    /// adapter takes a size; on unless switched off.
    #[serde(skip_serializing_if = "is_on")]
    pub fit: bool,
}

impl Default for ScreenUse {
    fn default() -> Self {
        Self { fit: true }
    }
}

impl ScreenUse {
    /// All on: the machine writes no `[screen]` table.
    #[must_use]
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if hands it by reference
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

// reason: serde's skip_serializing_if hands the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_on(on: &bool) -> bool {
    *on
}

fn is_one_empty_cd(cds: &Vec<Cd>) -> bool {
    *cds == [Cd::default()]
}

/// The file of a new disk QVirt makes in the machine's directory `dir`: `disk-2.qcow2` and on,
/// the first that is neither there nor one of `disks`.
pub fn new_disk_file(dir: &Path, disks: &[Disk]) -> PathBuf {
    // Far more than a machine ever has, its disks left out included.
    (2..10_000)
        .map(|number| PathBuf::from(format!("disk-{number}.qcow2")))
        .find(|file| !dir.join(file).exists() && !disks.iter().any(|disk| disk.file == *file))
        .unwrap_or_default()
}

/// The UEFI code the machine boots; its variables are the machine's own `efivars.qcow2`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firmware {
    pub code: PathBuf,
    pub code_format: String,
}

fn one_nat_card() -> Vec<Network> {
    vec![Network::default()]
}

#[allow(clippy::ptr_arg)]
fn is_one_nat_card(cards: &Vec<Network>) -> bool {
    *cards == one_nat_card()
}

#[allow(clippy::ptr_arg)]
fn write_cards<S: Serializer>(cards: &Vec<Network>, serializer: S) -> Result<S::Ok, S::Error> {
    match cards.as_slice() {
        [] => Network { mode: Mode::None, ..Network::default() }.serialize(serializer),
        [card] => card.serialize(serializer),
        _ => cards.serialize(serializer),
    }
}

fn read_cards<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Network>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Cards {
        Many(Vec<Network>),
        One(Network),
    }
    let cards = match Cards::deserialize(deserializer)? {
        Cards::Many(cards) => cards,
        Cards::One(card) => vec![card],
    };
    // `mode = "none"` is a machine without cards.
    Ok(cards.into_iter().filter(|card| card.mode != Mode::None).collect())
}

impl Machine {
    /// # Errors
    ///
    /// Never for a machine built here; the error is TOML's own.
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        // Through a value, which writes plain values first and tables after: an empty list of
        // disks or CD drives is a plain value wherever it stands.
        toml::to_string(&toml::Value::try_from(self)?)
    }

    /// # Errors
    ///
    /// The text is not a machine.
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }
}

/// Where machines and their running state live.
#[derive(Clone, Debug)]
pub struct Dirs {
    /// `~/.qvirt/machines`
    pub machines: PathBuf,
    /// `$XDG_RUNTIME_DIR/qvirt`
    pub runtime: PathBuf,
    /// `~/.qvirt/drivers`: the virtio-win image, one for every machine.
    pub drivers: PathBuf,
}

impl Dirs {
    /// Makes `~/.qvirt` readable by its owner alone: it holds the guests' disks, memory and
    /// recorded traffic. A directory made before, with the umask's mode, is narrowed too.
    ///
    /// # Errors
    ///
    /// The directory cannot be made or its mode changed.
    pub fn prepare(&self) -> Result<(), String> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let Some(root) = self.machines.parent() else {
            return Ok(());
        };
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)
            .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
        let mode = std::fs::metadata(root)
            .map_err(|error| format!("cannot read {}: {error}", root.display()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            std::fs::set_permissions(root, std::fs::Permissions::from_mode(mode & 0o700))
                .map_err(|error| format!("cannot narrow the mode of {}: {error}", root.display()))?;
            tracing::info!("{} is readable by its owner alone now", root.display());
        }
        Ok(())
    }

    /// # Errors
    ///
    /// `HOME` or `XDG_RUNTIME_DIR` is not set.
    pub fn from_env() -> Result<Self, String> {
        let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
        Ok(Self {
            machines: Path::new(&home).join(".qvirt").join("machines"),
            runtime: Path::new(&runtime).join("qvirt"),
            drivers: Path::new(&home).join(".qvirt").join("drivers"),
        })
    }

    pub fn machine(&self, uuid: &str) -> PathBuf {
        self.machines.join(uuid)
    }

    pub fn runtime(&self, uuid: &str) -> PathBuf {
        self.runtime.join(uuid)
    }

    pub fn qmp(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("qmp.sock")
    }

    /// The socket of the guest agent's channel, which QEMU listens on.
    pub fn qga(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("qga.sock")
    }

    /// The socket QEMU sends card `index`'s internal network frames from and gets them on.
    pub fn network_socket(&self, uuid: &str, index: usize) -> PathBuf {
        self.runtime(uuid).join(net_socket_name(index))
    }

    /// The socket virtiofsd serves shared folder `index` on, which QEMU connects to.
    pub fn folder_socket(&self, uuid: &str, index: usize) -> PathBuf {
        self.runtime(uuid).join(folder_socket_name(index))
    }

    /// The directory of the internal networks' switch sockets.
    pub fn hubs(&self) -> PathBuf {
        self.runtime.join("net")
    }

    /// The switch socket of the internal network `name`.
    pub fn hub(&self, name: &str) -> PathBuf {
        self.hubs().join(format!("{name}.sock"))
    }

    /// Where card `index` of a machine records its traffic.
    pub fn capture(&self, uuid: &str, index: usize) -> PathBuf {
        self.machine(uuid).join(capture_name(index))
    }

    /// The virtio-win image, once downloaded.
    pub fn drivers_image(&self) -> PathBuf {
        self.drivers.join(crate::drivers::IMAGE)
    }

    /// QVirt's own directories, which no guest gets to write in.
    pub fn own(&self) -> Vec<&Path> {
        self.machines.parent().into_iter().chain([self.machines.as_path(), &self.drivers, &self.runtime]).collect()
    }

    /// Where QEMU writes its process id.
    pub fn pidfile(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("qemu.pid")
    }

    /// There from before a machine's QEMU starts until its guest is let run or its saved state is
    /// loaded: a QEMU found waiting beside it is one whose start nobody finishes.
    pub fn starting(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("starting")
    }

    /// The saved state of a machine; it exists only while the machine is saved.
    pub fn saved_state(&self, uuid: &str) -> PathBuf {
        self.machine(uuid).join(SAVED_STATE)
    }

    /// The screen of a saved machine; it exists only while the machine is saved.
    pub fn screenshot(&self, uuid: &str) -> PathBuf {
        self.machine(uuid).join(SCREENSHOT)
    }

    /// Where swtpm keeps the machine's TPM.
    pub fn tpm_state(&self, uuid: &str) -> PathBuf {
        self.machine(uuid).join(TPM_STATE)
    }

    /// The control socket of the machine's swtpm, which QEMU connects to.
    pub fn swtpm_socket(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("swtpm.sock")
    }

    /// The machine in the directory `uuid`. Its directory's name is its uuid: a file that says
    /// another one - a directory copied by hand - is no machine, as every request to it would go
    /// to the machine it was copied from.
    ///
    /// # Errors
    ///
    /// The file cannot be read, is not a machine, or names another uuid.
    pub fn load(&self, uuid: &str) -> Result<Machine, String> {
        read(&self.machine(uuid).join(CONFIG), uuid)
    }

    /// Writes the machine's `machine.toml` whole: a new file renamed over the old one, so a
    /// failure leaves the old file as it was.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn save(&self, machine: &Machine) -> Result<(), String> {
        let text = machine.to_toml().map_err(|error| error.to_string())?;
        replace(&self.machine(&machine.uuid), CONFIG, &text)
    }

    /// Every machine that loads, sorted by name. One that does not load is logged and left out.
    pub fn load_all(&self) -> Vec<Machine> {
        let Ok(entries) = std::fs::read_dir(&self.machines) else {
            return Vec::new();
        };
        let mut machines: Vec<Machine> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let uuid = entry.file_name().into_string().ok()?;
                // A directory that is not named by a uuid is nothing of QVirt's.
                uuid::Uuid::parse_str(&uuid).ok()?;
                self.load(&uuid)
                    .inspect_err(|error| tracing::warn!("machine left out: {error}"))
                    .ok()
            })
            .collect();
        machines.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.uuid.cmp(&b.uuid)));
        machines
    }
}

/// The machine `uuid` that the file `path` describes.
///
/// # Errors
///
/// The file cannot be read, is not a machine, or names another uuid.
pub fn read(path: &Path, uuid: &str) -> Result<Machine, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let machine = Machine::from_toml(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    if machine.uuid != uuid {
        return Err(format!("{}: the file is of machine {}, not of the directory it is in", path.display(), machine.uuid));
    }
    Ok(machine)
}

/// Writes the file `name` of a machine's directory `dir` whole: a new file renamed over the old
/// one, so a failure leaves the old file as it was.
///
/// # Errors
///
/// The file cannot be written.
pub fn replace(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    let fresh = dir.join(format!(".{name}.new"));
    // The file reaches the disk before it takes the old one's name, and the names after it:
    // a power cut left an empty machine.toml, or none, where a rename had gone ahead of the
    // data. The parent holds a new machine's directory, written with the first save.
    let durable = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&fresh)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&fresh, dir.join(name))?;
        std::fs::File::open(dir)?.sync_all()?;
        if let Some(parent) = dir.parent() {
            std::fs::File::open(parent)?.sync_all()?;
        }
        Ok(())
    };
    durable().map_err(|error| format!("cannot write {}: {error}", dir.join(name).display()))
}

/// A name a machine may take: not blank, no control characters, at most 64 characters.
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

#[cfg(test)]
pub mod tests {
    use qvirt_lib::folder::Folder;
    use qvirt_lib::hardware::{DiskBus, Firmware as Boot, Hardware, Nic};
    use qvirt_lib::storage::{Cd, Disk, Format};
    use qvirt_lib::usb::Remembered;

    use super::{CONFIG, Dirs, Firmware, Machine, new_disk_file, valid_name};

    pub fn machine(iso: Option<&str>) -> Machine {
        Machine {
            name: "alpine".into(),
            group: String::new(),
            uuid: "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90".into(),
            arch: "x86_64".into(),
            machine_type: "pc-q35-11.1".into(),
            cpus: 2,
            memory_mib: 512,
            os: String::new(),
            icon: String::new(),
            disks: vec![Disk::first()],
            cds: vec![Cd { iso: iso.map(Into::into), drivers: false, boot: 0 }],
            hardware: Hardware::default(),
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: super::ScreenUse::default(),
            networks: vec![qvirt_lib::network::Network::default()],
            folders: Vec::new(),
            usb: Vec::new(),
            firmware: Some(Firmware {
                code: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                code_format: "raw".into(),
            }),
        }
    }

    #[test]
    fn shared_folders_are_tables_of_their_own() {
        let plain = machine(None).to_toml().unwrap();
        assert!(!plain.contains("folder"), "{plain}");
        let folder = |path: &str, tag: &str, read_only| Folder { path: path.into(), tag: tag.into(), read_only };
        let shared = Machine { folders: vec![folder("/home/u/Docs", "docs", false), folder("/srv/iso, old", "iso", true)], ..machine(None) };
        let text = shared.to_toml().unwrap();
        assert!(text.contains("[[folder]]\npath = \"/home/u/Docs\"\ntag = \"docs\"\n"), "{text}");
        assert_eq!(text.matches("read_only").count(), 1, "{text}");
        assert_eq!(Machine::from_toml(&text).unwrap(), shared);
    }

    #[test]
    fn usb_devices_are_tables_of_their_own() {
        assert!(!machine(None).to_toml().unwrap().contains("usb]"));
        let entry = |name: &str| Remembered { vendor: "8564".into(), product: "4000".into(), name: name.into(), port: "1-6.3".into() };
        let given = Machine { usb: vec![entry("Stick"), entry("")], ..machine(None) };
        let text = given.to_toml().unwrap();
        assert!(text.contains("[[usb]]\nvendor = \"8564\"\nproduct = \"4000\"\nname = \"Stick\"\nport = \"1-6.3\"\n"), "{text}");
        assert_eq!(text.matches("name = \"\"").count(), 0, "{text}");
        assert_eq!(Machine::from_toml(&text).unwrap(), given);
    }

    #[test]
    fn a_machine_survives_its_file() {
        for iso in [None, Some("/home/u/alpine.iso")] {
            let machine = machine(iso);
            let text = machine.to_toml().unwrap();
            assert_eq!(Machine::from_toml(&text).unwrap(), machine);
        }
    }

    #[test]
    fn the_agent_table_holds_only_what_is_off() {
        let mut machine = machine(None);
        assert!(!machine.to_toml().unwrap().contains("[agent]"));
        machine.agent.shutdown = false;
        let text = machine.to_toml().unwrap();
        assert!(text.contains("[agent]\nshutdown = false\n"), "{text}");
        assert!(!text.contains("sync_time"));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
        machine.agent.sync_time = false;
        assert_eq!(Machine::from_toml(&machine.to_toml().unwrap()).unwrap(), machine);
    }

    #[test]
    fn the_screen_table_is_written_only_when_fitting_is_off() {
        let mut machine = machine(None);
        assert!(machine.screen.fit && !machine.to_toml().unwrap().contains("[screen]"));
        machine.screen.fit = false;
        let text = machine.to_toml().unwrap();
        assert!(text.contains("[screen]\nfit = false\n"), "{text}");
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
    }

    #[test]
    fn a_network_with_every_value_survives_its_file() {
        use qvirt_lib::network::{Forward, Mode, Network};
        let mut machine = machine(None);
        assert!(!machine.to_toml().unwrap().contains("[network]"));
        machine.networks = vec![Network {
            mode: Mode::Tunnel,
            nat_net: "10.0.3.0/24".into(),
            internal: "lab".into(),
            tunnel_port: 5000,
            tunnel_remote: "peer.lan:5001".into(),
            mac: "52:54:00:aa:bb:cc".into(),
            link: false,
            capture: true,
            forwards: vec![Forward::parse("2222:22").unwrap(), Forward::parse("udp:0.0.0.0:5353:53").unwrap()],
            ..Network::default()
        }];
        let text = machine.to_toml().unwrap();
        assert!(text.contains("[network]") && text.contains("[[network.forwards]]"));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);

        // Several cards are an array of tables; none is a table that says so.
        machine.networks.push(Network { mode: Mode::Internal, internal: "lab".into(), ..Network::default() });
        let text = machine.to_toml().unwrap();
        assert_eq!(text.matches("[[network]]").count(), 2);
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
        machine.networks.clear();
        let text = machine.to_toml().unwrap();
        assert!(text.contains("[network]") && text.contains("mode = \"none\""));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
    }

    #[test]
    fn disks_and_cd_drives_survive_their_file() {
        let mut machine = machine(None);
        let text = machine.to_toml().unwrap();
        assert!(!text.contains("[[disk]]") && !text.contains("[[cd]]"));
        machine.disks.push(Disk { file: "/srv/w.vdi".into(), format: Format::Vdi, bus: Some(DiskBus::Sata), read_only: false, boot: 0 });
        machine.cds = vec![Cd { iso: Some("/home/u/a.iso".into()), ..Cd::default() }, Cd { drivers: true, ..Cd::default() }];
        machine.hardware.drivers = true;
        machine.disks[1].boot = 1;
        machine.networks[0].boot = 2;
        let text = machine.to_toml().unwrap();
        assert_eq!((text.matches("[[disk]]").count(), text.matches("[[cd]]").count()), (2, 2));
        assert_eq!(text.matches("boot = ").count(), 2);
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
        // None of either: plain empty lists, written before the tables.
        machine.disks.clear();
        machine.cds.clear();
        machine.hardware.drivers = false;
        let text = machine.to_toml().unwrap();
        assert!(text.contains("disk = []") && text.contains("cd = []"));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
    }

    #[test]
    fn a_file_of_before_gets_its_drives() {
        let text = r#"
            name = "w10"
            uuid = "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90"
            arch = "x86_64"
            machine = "pc-q35-11.1"
            cpus = 2
            memory_mib = 512
            iso = "/home/u/w10.iso"

            [hardware]
            drivers = true
        "#;
        let machine = Machine::from_toml(text).unwrap();
        assert_eq!(machine.disks, [Disk::first()]);
        assert_eq!(machine.cds, [Cd { iso: Some("/home/u/w10.iso".into()), ..Cd::default() }, Cd { drivers: true, ..Cd::default() }]);
        assert!(machine.hardware.drivers);
        // The drives decide: without a drivers drive `drivers` is off.
        let text = text.replace("iso = \"/home/u/w10.iso\"", "cd = []");
        let machine = Machine::from_toml(&text).unwrap();
        assert!(machine.cds.is_empty() && !machine.hardware.drivers);
    }

    #[test]
    fn a_machine_is_the_directory_it_is_in() {
        let root = std::env::temp_dir().join(format!("qvirt-dirs-{}", std::process::id()));
        let dirs = Dirs { machines: root.join("machines"), runtime: root.join("run"), drivers: root.join("drivers") };
        let original = machine(None);
        std::fs::create_dir_all(dirs.machine(&original.uuid)).unwrap();
        dirs.save(&original).unwrap();
        // A copy by hand carries the original's uuid; a stray directory is no machine at all.
        let copy = "6b1d2c3e-0000-4000-8000-000000000001";
        std::fs::create_dir_all(dirs.machine(copy)).unwrap();
        std::fs::copy(dirs.machine(&original.uuid).join(CONFIG), dirs.machine(copy).join(CONFIG)).unwrap();
        std::fs::create_dir_all(dirs.machines.join("backup")).unwrap();
        std::fs::copy(dirs.machine(&original.uuid).join(CONFIG), dirs.machines.join("backup").join(CONFIG)).unwrap();

        assert_eq!(dirs.load_all(), std::slice::from_ref(&original));
        assert_eq!(dirs.load(&original.uuid), Ok(original));
        assert!(dirs.load(copy).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_new_disk_takes_a_free_name() {
        let dir = std::env::temp_dir().join(format!("qvirt-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("disk-2.qcow2"), b"").unwrap();
        let disks = [Disk::first(), Disk { file: "disk-3.qcow2".into(), ..Disk::first() }];
        assert_eq!(new_disk_file(&dir, &disks), std::path::PathBuf::from("disk-4.qcow2"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_group_is_written_only_when_there_is_one() {
        let mut machine = machine(None);
        assert!(!machine.to_toml().unwrap().contains("group"));
        machine.group = "Сервери".into();
        let text = machine.to_toml().unwrap();
        assert!(text.contains("group = \"Сервери\""));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
    }

    #[test]
    fn a_bios_machine_from_a_template_survives_its_file() {
        let mut machine = machine(Some("/home/u/xp.iso"));
        machine.os = "windowsxp".into();
        machine.firmware = None;
        machine.hardware = Hardware {
            firmware: Boot::Bios,
            disk_bus: DiskBus::Ide,
            nic: Nic::Rtl8139,
            ..Hardware::default()
        };
        let text = machine.to_toml().unwrap();
        assert!(text.contains("os = \"windowsxp\"") && text.contains("disk_bus = \"ide\""));
        assert!(!text.contains("[firmware]"));
        assert_eq!(Machine::from_toml(&text).unwrap(), machine);
    }

    #[test]
    fn the_file_reads_as_written_by_hand() {
        let text = r#"
            name = "alpine"
            uuid = "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90"
            arch = "x86_64"
            machine = "pc-q35-11.1"
            cpus = 2
            memory_mib = 512

            [firmware]
            code = "/usr/share/edk2/x64/OVMF_CODE.4m.fd"
            code_format = "raw"
        "#;
        assert_eq!(Machine::from_toml(text).unwrap(), machine(None));
    }

    #[test]
    fn the_arch_of_the_file_is_the_hardware_s() {
        let mut arm = machine(None);
        arm.arch = "aarch64".into();
        arm.machine_type = "virt-11.1".into();
        arm.hardware.arch = qvirt_lib::hardware::Arch::Aarch64;
        let text = arm.to_toml().unwrap();
        assert!(text.contains("arch = \"aarch64\"") && !text.contains("[hardware]\narch"), "{text}");
        assert_eq!(Machine::from_toml(&text).unwrap(), arm);
        let riscv = text.replace("arch = \"aarch64\"", "arch = \"riscv64\"");
        assert!(Machine::from_toml(&riscv).unwrap_err().to_string().contains("unknown arch 'riscv64'"));
        // A board is its machine type, and its SD card and no CD drive are written out.
        let mut pi = arm.clone();
        pi.machine_type = "raspi4b".into();
        pi.hardware = qvirt_lib::hardware::Board::Raspi4b.hardware();
        pi.disks = vec![Disk { file: qvirt_lib::storage::SD_CARD.into(), format: qvirt_lib::storage::Format::Raw, ..Disk::first() }];
        pi.cds = Vec::new();
        let text = pi.to_toml().unwrap();
        assert!(text.contains("machine = \"raspi4b\"") && text.contains("disk_bus = \"sd\""), "{text}");
        assert_eq!(Machine::from_toml(&text).unwrap(), pi);
    }

    #[test]
    fn names() {
        assert!(valid_name("Alpine 3.21, тест"));
        assert!(!valid_name(""));
        assert!(!valid_name("   "));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name(&"x".repeat(65)));
    }
}
