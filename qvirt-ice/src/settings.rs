// SPDX-License-Identifier: GPL-3.0-only

//! The Settings section: the selected machine's name, system, image, memory, processors, disk
//! and hardware as fields, and what of them changed, for `UpdateMachine`.

use std::path::PathBuf;

use cosmic::widget::icon;

use qvirt_lib::hardware::{Conflict, Hardware};
use qvirt_lib::template::{self, TEMPLATES, Template};
use qvirt_lib::{MachineChanges, MachineDetails};

use crate::names;

const GIB: u64 = 1024 * 1024 * 1024;

/// What the machine has, to compare the fields with and to go back to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Machine {
    name: String,
    os: String,
    iso: Option<PathBuf>,
    memory_mib: u32,
    cpus: u32,
    disk_gib: u32,
    hardware: Hardware,
}

pub struct SettingsForm {
    /// The machine the fields are of.
    pub uuid: String,
    pub name: String,
    /// `None` for a machine made before templates, until a system is chosen.
    pub template: Option<&'static Template>,
    pub iso: Option<PathBuf>,
    pub memory_mib: String,
    pub cpus: String,
    pub disk_gib: String,
    pub hardware: Hardware,
    /// `UpdateMachine` is under way.
    pub busy: bool,
    pub os_labels: Vec<String>,
    pub os_icons: Vec<icon::Handle>,
    machine: Machine,
}

/// Why the fields cannot be applied as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// A number field is not a positive whole number.
    Number,
    /// The disk would shrink.
    Shrink,
    Conflict(Conflict),
}

impl SettingsForm {
    pub fn new(uuid: String, name: String, details: &MachineDetails) -> Self {
        let machine = Machine {
            name,
            os: details.os.clone(),
            iso: (!details.iso.is_empty()).then(|| PathBuf::from(&details.iso)),
            memory_mib: details.memory_mib,
            cpus: details.cpus,
            disk_gib: u32::try_from(details.disk_bytes.div_ceil(GIB)).unwrap_or(u32::MAX),
            hardware: names::details_hardware(details),
        };
        let mut settings = Self {
            uuid,
            name: String::new(),
            template: None,
            iso: None,
            memory_mib: String::new(),
            cpus: String::new(),
            disk_gib: String::new(),
            hardware: Hardware::default(),
            busy: false,
            os_labels: names::template_labels(),
            os_icons: names::template_icons(),
            machine,
        };
        settings.reset();
        settings
    }

    /// The fields back to what the machine has.
    pub fn reset(&mut self) {
        let machine = &self.machine;
        self.name.clone_from(&machine.name);
        self.template = template::find(&machine.os);
        self.iso.clone_from(&machine.iso);
        self.memory_mib = machine.memory_mib.to_string();
        self.cpus = machine.cpus.to_string();
        self.disk_gib = machine.disk_gib.to_string();
        self.hardware = machine.hardware;
    }

    pub fn template_index(&self) -> Option<usize> {
        let template = self.template?;
        TEMPLATES.iter().position(|other| other.id == template.id)
    }

    /// What differs from the machine, or why the fields cannot go as they are. Nothing that
    /// differs is an empty set of changes.
    pub fn changes(&self) -> Result<MachineChanges, Invalid> {
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or(Invalid::Number);
        let machine = &self.machine;
        let memory_mib = number(&self.memory_mib)?;
        let cpus = number(&self.cpus)?;
        let disk_gib = number(&self.disk_gib)?;
        if disk_gib < machine.disk_gib {
            return Err(Invalid::Shrink);
        }
        if let Some(conflict) = self.hardware.conflict() {
            return Err(Invalid::Conflict(conflict));
        }
        let mut changes = MachineChanges::default();
        let name = self.name.trim();
        if name != machine.name {
            changes.name = Some(name.to_owned());
        }
        if let Some(template) = self.template.filter(|template| template.id != machine.os) {
            changes.os = Some(template.id.to_owned());
        }
        if self.iso != machine.iso {
            changes.iso = Some(self.iso.as_ref().map(|iso| iso.to_string_lossy().into_owned()).unwrap_or_default());
        }
        changes.memory_mib = (memory_mib != machine.memory_mib).then_some(memory_mib);
        changes.cpus = (cpus != machine.cpus).then_some(cpus);
        changes.disk_gib = (disk_gib != machine.disk_gib).then_some(disk_gib);
        let (new, old) = (self.hardware, machine.hardware);
        changes.firmware = (new.firmware != old.firmware).then(|| new.firmware.as_str().to_owned());
        changes.disk_bus = (new.disk_bus != old.disk_bus).then(|| new.disk_bus.as_str().to_owned());
        changes.nic = (new.nic != old.nic).then(|| new.nic.as_str().to_owned());
        changes.video = (new.video != old.video).then(|| new.video.as_str().to_owned());
        changes.usb = (new.usb != old.usb).then(|| new.usb.as_str().to_owned());
        changes.tpm = (new.tpm != old.tpm).then_some(new.tpm);
        Ok(changes)
    }

    /// Some field differs from the machine.
    pub fn dirty(&self) -> bool {
        self.changes().map_or(true, |changes| changes != MachineChanges::default())
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::DiskBus;
    use qvirt_lib::{MachineChanges, MachineDetails};

    use super::{Invalid, SettingsForm};

    fn details() -> MachineDetails {
        MachineDetails {
            group: String::new(),
            cpus: 2,
            memory_mib: 2048,
            disk_bytes: 20 * 1024 * 1024 * 1024,
            disk_used_bytes: 0,
            iso: "/home/u/alpine.iso".into(),
            machine_type: "pc-q35-11.1".into(),
            firmware: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
            arch: "x86_64".into(),
            os: "alpine".into(),
            boot: "uefi".into(),
            disk_bus: "virtio".into(),
            nic: "virtio".into(),
            video: "virtio".into(),
            usb: "xhci".into(),
            tpm: false,
        }
    }

    #[test]
    fn only_what_differs_is_sent() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), &details());
        assert_eq!(settings.changes(), Ok(MachineChanges::default()));
        assert!(!settings.dirty());
        settings.memory_mib = "4096".into();
        settings.iso = None;
        settings.name = " beta ".into();
        assert_eq!(
            settings.changes(),
            Ok(MachineChanges {
                name: Some("beta".into()),
                memory_mib: Some(4096),
                iso: Some(String::new()),
                ..MachineChanges::default()
            })
        );
        settings.reset();
        assert!(!settings.dirty());
    }

    #[test]
    fn a_disk_does_not_shrink_and_uefi_needs_no_ide() {
        let mut settings = SettingsForm::new("u".into(), "alpine".into(), &details());
        settings.disk_gib = "10".into();
        assert_eq!(settings.changes(), Err(Invalid::Shrink));
        settings.disk_gib = "20".into();
        settings.hardware.disk_bus = DiskBus::Ide;
        assert!(matches!(settings.changes(), Err(Invalid::Conflict(_))));
        settings.disk_gib = "lots".into();
        assert_eq!(settings.changes(), Err(Invalid::Number));
    }
}
