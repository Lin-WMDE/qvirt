// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog: its fields and how they are checked.

use std::path::PathBuf;

use cosmic::iced::window;

use qvirt_lib::{DEFAULT_CPUS, DEFAULT_DISK_GIB, DEFAULT_MEMORY_MIB};

pub struct Form {
    pub window: window::Id,
    pub name: String,
    /// A group path; the selected machine's group to begin with.
    pub group: String,
    pub iso: Option<PathBuf>,
    pub disk_gib: String,
    pub memory_mib: String,
    pub cpus: String,
    /// The daemon is creating the machine.
    pub busy: bool,
    pub error: Option<String>,
}

/// What the daemon's `CreateMachine` takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub group: String,
    pub iso: String,
    pub disk_gib: u32,
    pub memory_mib: u32,
    pub cpus: u32,
}

impl Form {
    pub fn new(window: window::Id, group: String) -> Self {
        Self {
            window,
            name: String::new(),
            group,
            iso: None,
            disk_gib: DEFAULT_DISK_GIB.to_string(),
            memory_mib: DEFAULT_MEMORY_MIB.to_string(),
            cpus: DEFAULT_CPUS.to_string(),
            busy: false,
            error: None,
        }
    }

    /// The request, or `None` while a field is empty or not a positive whole number.
    pub fn request(&self) -> Option<Request> {
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0);
        let name = self.name.trim();
        if name.is_empty() {
            return None;
        }
        Some(Request {
            name: name.to_owned(),
            group: self.group.clone(),
            iso: self
                .iso
                .as_ref()
                .map(|iso| iso.to_string_lossy().into_owned())
                .unwrap_or_default(),
            disk_gib: number(&self.disk_gib)?,
            memory_mib: number(&self.memory_mib)?,
            cpus: number(&self.cpus)?,
        })
    }
}
