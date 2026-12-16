// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog: its fields and how they are checked. The basic mode takes
//! a name, an image, a system and a group and leaves the rest to the system's template; the
//! expert mode shows the template's numbers and hardware and lets them be changed. The image is
//! an installation ISO, or a system ready to boot that the first disk is made of; a board takes
//! the latter only, and its numbers and hardware are the board's.

use std::path::PathBuf;

use cosmic::iced::window;
use cosmic::widget::icon;

use qvirt_lib::CreateOptions;
use qvirt_lib::hardware::{Board, Conflict, Hardware};
use qvirt_lib::template::{self, TEMPLATES, Template};

use crate::names;

pub struct Form {
    pub window: window::Id,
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
    /// The system list: every template's name and icon, in the order of `TEMPLATES`.
    pub os_labels: Vec<String>,
    pub os_icons: Vec<icon::Handle>,
}

/// What the daemon's `CreateMachine` takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub os: String,
    pub options: CreateOptions,
}

impl Form {
    pub fn new(window: window::Id, group: String, expert: bool) -> Self {
        let fallback = template::find(template::FALLBACK).unwrap_or(&TEMPLATES[0]);
        let mut form = Self {
            window,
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
            os_labels: names::template_labels(),
            os_icons: names::template_icons(),
        };
        form.set_template(fallback);
        form
    }

    /// Takes the system and everything its template says.
    pub fn set_template(&mut self, template: &'static Template) {
        self.template = template;
        self.disk_gib = template.disk_gib.to_string();
        self.memory_mib = template.memory_mib.to_string();
        self.cpus = template.cpus.to_string();
        self.hardware = template.hardware;
    }

    /// The position of the system in the list.
    pub fn template_index(&self) -> Option<usize> {
        TEMPLATES.iter().position(|template| template.id == self.template.id)
    }

    /// The system is a board's: its image is a must, its numbers are its own.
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
    pub fn conflict(&self) -> Option<Conflict> {
        if self.expert { self.hardware.conflict() } else { None }
    }

    /// The request, or `None` while the name is empty, an expert number is not a positive whole
    /// number or the hardware is impossible. The basic mode sends no numbers and no hardware:
    /// the daemon takes the template's.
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
