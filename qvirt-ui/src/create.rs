// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog: its fields and how they are checked. The basic mode takes
//! a name, an image, an architecture and a system of it, and a group, and leaves the rest to the
//! system's template; the
//! expert mode shows the template's numbers and hardware and lets them be changed. The image is
//! an installation ISO, or a system ready to boot that the first disk is made of; a board takes
//! the latter only, and its numbers and hardware are the board's.

use std::path::PathBuf;

use qvirt_lib::CreateOptions;
use qvirt_lib::hardware::{Arch, Board, Conflict, Hardware};
use qvirt_lib::template::{self, TEMPLATES, Template};

use crate::{fl, names};

/// What the New dialog chooses first: the system's architecture as a person knows it, 64-bit and
/// 32-bit x86 and 64-bit ARM, whose list holds the boards too. The second list holds the
/// templates of the one chosen, so neither list is a sheet of every system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    X86_64,
    /// The 32-bit editions (`Template::bits32`).
    X86,
    Arm64,
}

impl Platform {
    /// In the order the dialog lists them.
    pub const ALL: [Platform; 3] = [Platform::X86_64, Platform::X86, Platform::Arm64];

    /// The architecture a template is of.
    #[must_use]
    pub fn of(template: &Template) -> Self {
        if template.hardware.arch == Arch::Aarch64 {
            Self::Arm64
        } else if template.bits32 {
            Self::X86
        } else {
            Self::X86_64
        }
    }

    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::X86_64 => "x86-64".to_owned(),
            Self::X86 => fl!("platform-x86-32"),
            Self::Arm64 => "ARM 64".to_owned(),
        }
    }

    /// Its templates, in the order of `TEMPLATES`.
    #[must_use]
    pub fn templates(self) -> Vec<&'static Template> {
        TEMPLATES.iter().filter(|template| Self::of(template) == self).collect()
    }

    /// The system it starts with when a system has no namesake in it: its generic Linux, or the
    /// first of its list where it has none.
    fn fallback(self) -> &'static Template {
        let generic = match self {
            Self::X86_64 => Some(template::FALLBACK),
            Self::Arm64 => Some(template::FALLBACK_ARM),
            Self::X86 => None,
        };
        generic
            .and_then(template::find)
            .or_else(|| self.templates().first().copied())
            .unwrap_or(&TEMPLATES[0])
    }
}

/// The architectures that have templates, in their order: what the first list offers.
#[must_use]
pub fn platforms() -> Vec<Platform> {
    Platform::ALL.into_iter().filter(|platform| !platform.templates().is_empty()).collect()
}

pub struct Form {
    pub name: String,
    /// A group path; the selected machine's group to begin with.
    pub group: String,
    pub iso: Option<PathBuf>,
    /// A system image instead of the ISO, `.img` or `.img.xz`.
    pub image: Option<PathBuf>,
    /// The system: an entry of `TEMPLATES`.
    pub template: &'static Template,
    pub expert: bool,
    // What the expert mode shows, filled from the template whenever the system changes.
    pub disk_gib: String,
    pub memory_mib: String,
    pub cpus: String,
    pub hardware: Hardware,
    /// The daemon is creating the machine.
    pub busy: bool,
    pub error: Option<String>,
    /// The architecture, the first list; it follows the system.
    pub platform: Platform,
    /// The first list: [`platforms`] and their names.
    pub platforms: Vec<Platform>,
    pub platform_labels: Vec<String>,
    /// The second list: the templates of `platform` and their short names
    /// (`names::template_short`); a frontend draws each with its template's icon
    /// (`Template::icon`).
    pub os_templates: Vec<&'static Template>,
    pub os_labels: Vec<String>,
}

/// What the daemon's `CreateMachine` takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub os: String,
    pub options: CreateOptions,
}

impl Form {
    #[must_use]
    pub fn new(group: String, expert: bool) -> Self {
        let fallback = template::find(template::FALLBACK).unwrap_or(&TEMPLATES[0]);
        let mut form = Self {
            name: String::new(),
            group,
            iso: None,
            image: None,
            template: fallback,
            expert,
            disk_gib: String::new(),
            memory_mib: String::new(),
            cpus: String::new(),
            hardware: fallback.hardware,
            busy: false,
            error: None,
            platform: Platform::of(fallback),
            platforms: platforms(),
            platform_labels: platforms().into_iter().map(Platform::name).collect(),
            os_templates: Vec::new(),
            os_labels: Vec::new(),
        };
        form.set_template(fallback);
        form
    }

    /// Takes the system and everything its template says, and its architecture with the list of
    /// that architecture's systems.
    pub fn set_template(&mut self, template: &'static Template) {
        self.template = template;
        self.disk_gib = template.disk_gib.to_string();
        self.memory_mib = template.memory_mib.to_string();
        self.cpus = template.cpus.to_string();
        self.hardware = template.hardware;
        let platform = Platform::of(template);
        if platform != self.platform || self.os_templates.is_empty() {
            self.platform = platform;
            self.os_templates = platform.templates();
            self.os_labels = self.os_templates.iter().map(|template| names::template_short(template)).collect();
        }
    }

    /// The position of the architecture in the first list.
    #[must_use]
    pub fn platform_index(&self) -> Option<usize> {
        self.platforms.iter().position(|platform| *platform == self.platform)
    }

    /// Chooses the architecture at `index` of the first list: the system goes to its namesake
    /// there (Debian to Debian for ARM), or to the architecture's own first system.
    pub fn set_platform(&mut self, index: usize) {
        let Some(platform) = self.platforms.get(index).copied() else {
            return;
        };
        if platform == self.platform {
            return;
        }
        let now = self.template;
        let namesake = platform
            .templates()
            .into_iter()
            .find(|template| template.family == now.family && template.name.is_some() && template.name == now.name);
        self.set_template(namesake.unwrap_or_else(|| platform.fallback()));
    }

    /// The position of the system in the second list.
    #[must_use]
    pub fn template_index(&self) -> Option<usize> {
        self.os_templates.iter().position(|template| template.id == self.template.id)
    }

    /// Chooses the system at `index` of the second list.
    pub fn set_template_at(&mut self, index: usize) {
        if let Some(template) = self.os_templates.get(index).copied() {
            self.set_template(template);
        }
    }

    /// The system is a board's: its image is a must, its numbers are its own.
    #[must_use]
    pub fn board(&self) -> bool {
        self.template.hardware.board != Board::Generic
    }

    /// Takes the file chosen as the image: an ISO by its label, which names the system as
    /// VirtualBox reads it, anything else as a system image by its name. A name that says
    /// nothing leaves the system as it was.
    pub fn set_image(&mut self, path: PathBuf) {
        if let Some(label) = qvirt_lib::iso::volume_label(&path) {
            if let Some(template) = template::detect(&label) {
                self.set_template(template);
            }
            (self.iso, self.image) = (Some(path), None);
        } else {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(template) = template::detect_image(&name) {
                self.set_template(template);
            }
            (self.iso, self.image) = (None, Some(path));
        }
    }

    /// What makes the expert mode's hardware impossible, if anything.
    #[must_use]
    pub fn conflict(&self) -> Option<Conflict> {
        if self.expert { self.hardware.conflict() } else { None }
    }

    /// Why "Створити" is gray, where the fields do not show it themselves: said by the buttons.
    #[must_use]
    pub fn obstacle(&self) -> Option<String> {
        if self.board() && self.image.is_none() {
            return Some(fl!("board-needs-image"));
        }
        self.conflict().map(crate::names::conflict)
    }

    /// The request, or `None` while the name is empty, an expert number is not a positive whole
    /// number or the hardware is impossible. The basic mode sends no numbers and no hardware:
    /// the daemon takes the template's.
    #[must_use]
    pub fn request(&self) -> Option<Request> {
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0);
        let name = self.name.trim();
        if name.is_empty() || self.conflict().is_some() || (self.board() && self.image.is_none()) {
            return None;
        }
        let path = |path: &Option<PathBuf>| path.as_ref().map(|path| path.to_string_lossy().into_owned());
        let mut options = CreateOptions {
            group: Some(self.group.clone()),
            iso: path(&self.iso),
            image: path(&self.image),
            ..CreateOptions::default()
        };
        if self.expert {
            let hardware = self.hardware;
            options.disk_gib = Some(number(&self.disk_gib)?);
            options.memory_mib = Some(number(&self.memory_mib)?);
            options.cpus = Some(number(&self.cpus)?);
            options.firmware = Some(hardware.firmware.as_str().to_owned());
            options.disk_bus = Some(hardware.disk_bus.as_str().to_owned());
            options.nic = Some(hardware.nic.as_str().to_owned());
            options.video = Some(hardware.video.as_str().to_owned());
            options.usb = Some(hardware.usb.as_str().to_owned());
            options.tpm = Some(hardware.tpm);
            options.drivers = Some(hardware.drivers);
        }
        Some(Request {
            name: name.to_owned(),
            os: self.template.id.to_owned(),
            options,
        })
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::{DiskBus, Firmware};
    use qvirt_lib::template::find;

    use super::{Form, Platform, platforms};

    #[test]
    fn a_gray_create_says_why() {
        let mut form = Form::new(String::new(), true);
        form.name = "one".to_owned();
        assert_eq!((form.obstacle(), form.request().is_some()), (None, true));
        (form.hardware.firmware, form.hardware.disk_bus) = (Firmware::Uefi, DiskBus::Ide);
        assert!(form.obstacle().is_some() && form.request().is_none());
        // The basic mode takes the template's hardware.
        form.expert = false;
        assert_eq!((form.obstacle(), form.request().is_some()), (None, true));
        form.set_template(find("rpi4").unwrap());
        assert!(form.obstacle().is_some() && form.request().is_none());
        form.image = Some("/images/raspios.img".into());
        assert_eq!((form.obstacle(), form.request().is_some()), (None, true));
    }

    fn id(form: &Form) -> &'static str {
        form.template.id
    }

    #[test]
    fn the_architecture_comes_first_and_lists_its_systems() {
        assert_eq!(platforms(), [Platform::X86_64, Platform::X86, Platform::Arm64]);
        assert_eq!(Platform::of(find("debian").unwrap()), Platform::X86_64);
        assert_eq!(Platform::of(find("windowsxp").unwrap()), Platform::X86);
        assert_eq!(Platform::of(find("rpi4").unwrap()), Platform::Arm64);
        let mut form = Form::new(String::new(), false);
        assert_eq!((form.platform, id(&form)), (Platform::X86_64, "linux"));
        assert_eq!(form.os_templates[form.template_index().unwrap()].id, "linux");
        assert!(form.os_templates.iter().all(|template| Platform::of(template) == Platform::X86_64));
        // The names go without the architecture, which the first list says.
        let arm = form.platforms.iter().position(|platform| *platform == Platform::Arm64).unwrap();
        form.set_template(find("debian").unwrap());
        form.set_platform(arm);
        assert_eq!((form.platform, id(&form)), (Platform::Arm64, "debian-arm64"));
        assert!(form.os_labels.iter().any(|label| label == "Debian"));
        assert!(form.os_labels.iter().all(|label| !label.contains("ARM")), "{:?}", form.os_labels);
        assert!(form.os_templates.iter().any(|template| template.id == "rpi5"));
        // No namesake: the generic Linux of the architecture, or its first system.
        let x86_64 = 0;
        form.set_template(find("rpi3").unwrap());
        form.set_platform(x86_64);
        assert_eq!(id(&form), "linux");
        form.set_template(find("windows11").unwrap());
        form.set_platform(arm);
        assert_eq!(id(&form), "linux-arm64");
        form.set_template(find("windows10").unwrap());
        form.set_platform(1);
        assert_eq!((form.platform, id(&form)), (Platform::X86, "windows10-32"));
        form.set_template(find("debian").unwrap());
        form.set_platform(1);
        assert_eq!(id(&form), form.os_templates[0].id);
        // A system chosen from the second list, and one an image names, which takes its
        // architecture along.
        form.set_template_at(form.os_templates.len() - 1);
        assert_eq!(Platform::of(form.template), Platform::X86);
        form.set_template(find("alpine-arm64").unwrap());
        assert_eq!(form.platform, Platform::Arm64);
        assert_eq!(form.platform_index(), Some(arm));
    }
}
