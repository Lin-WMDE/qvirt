// SPDX-License-Identifier: GPL-3.0-only

//! A machine on disk: `~/.qvirt/machines/<uuid>/` holds `machine.toml`, the disk and the UEFI
//! variables. What runs lives apart, under `$XDG_RUNTIME_DIR/qvirt/<uuid>/`.

use std::path::{Path, PathBuf};

use qvirt_lib::hardware::Hardware;
use qvirt_lib::network::{Mode, Network};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const CONFIG: &str = "machine.toml";
pub const DISK: &str = "disk.qcow2";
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
pub const EFIVARS: &str = "efivars.qcow2";
/// The guest's memory of a saved machine, written by QEMU's migration to a file.
pub const SAVED_STATE: &str = "state.sav";
/// The guest's screen as a saved machine left it, in PNG.
pub const SCREENSHOT: &str = "screen.png";
/// The directory swtpm keeps a machine's TPM in.
pub const TPM_STATE: &str = "tpm";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iso: Option<PathBuf>,
    /// The template the machine was made from (`qvirt_lib::template`); empty for a machine
    /// made before there were templates.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    /// The icon the machine wears (`qvirt_lib::icons`); empty for a machine made before there
    /// were icons, which wears its template's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    // Tables: TOML wants them after every plain value. A machine without `[hardware]` has the
    // hardware every machine had before there was a choice.
    #[serde(default)]
    pub hardware: Hardware,
    /// The network cards in order: one is the `[network]` table, as before there were several,
    /// several are `[[network]]` tables, none is a `[network]` with `mode = "none"`. A machine
    /// with no key has one NAT card and writes none.
    #[serde(
        rename = "network",
        default = "one_nat_card",
        skip_serializing_if = "is_one_nat_card",
        serialize_with = "write_cards",
        deserialize_with = "read_cards"
    )]
    pub networks: Vec<Network>,
    /// The UEFI code; none for a BIOS machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<Firmware>,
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

// reason: serde's skip_serializing_if hands the field as it is, a `&Vec`.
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
        toml::to_string(self)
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

    /// Where QEMU writes its process id.
    pub fn pidfile(&self, uuid: &str) -> PathBuf {
        self.runtime(uuid).join("qemu.pid")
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

    /// # Errors
    ///
    /// The file cannot be read or is not a machine.
    pub fn load(&self, uuid: &str) -> Result<Machine, String> {
        let path = self.machine(uuid).join(CONFIG);
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        Machine::from_toml(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Writes the machine's `machine.toml` whole: a new file renamed over the old one, so a
    /// failure leaves the old file as it was.
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn save(&self, machine: &Machine) -> Result<(), String> {
        let text = machine.to_toml().map_err(|error| error.to_string())?;
        let dir = self.machine(&machine.uuid);
        let fresh = dir.join(format!(".{CONFIG}.new"));
        std::fs::write(&fresh, text)
            .and_then(|()| std::fs::rename(&fresh, dir.join(CONFIG)))
            .map_err(|error| format!("cannot write {}: {error}", dir.join(CONFIG).display()))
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
                self.load(&uuid)
                    .inspect_err(|error| tracing::warn!("machine left out: {error}"))
                    .ok()
            })
            .collect();
        machines.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.uuid.cmp(&b.uuid)));
        machines
    }
}

/// A name a machine may take: not blank, no control characters, at most 64 characters.
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::{DiskBus, Firmware as Boot, Hardware, Nic};

    use super::{Firmware, Machine, valid_name};

    fn machine(iso: Option<&str>) -> Machine {
        Machine {
            name: "alpine".into(),
            group: String::new(),
            uuid: "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90".into(),
            arch: "x86_64".into(),
            machine_type: "pc-q35-11.1".into(),
            cpus: 2,
            memory_mib: 512,
            iso: iso.map(Into::into),
            os: String::new(),
            icon: String::new(),
            hardware: Hardware::default(),
            networks: vec![qvirt_lib::network::Network::default()],
            firmware: Some(Firmware {
                code: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                code_format: "raw".into(),
            }),
        }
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
    fn names() {
        assert!(valid_name("Alpine 3.21, тест"));
        assert!(!valid_name(""));
        assert!(!valid_name("   "));
        assert!(!valid_name("a\nb"));
        assert!(!valid_name(&"x".repeat(65)));
    }
}
