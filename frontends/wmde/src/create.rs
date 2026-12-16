// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog of the window: the fields and their checks are
//! `qvirt_ui::create::Form`, which this one derefs to; the window adds its own id and the
//! system list's icons.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use cosmic::iced::window;
use cosmic::widget::icon;
use qvirt_ui::create::Platform;

use crate::names;

pub struct Form {
    pub window: window::Id,
    /// The icons of each architecture's systems, in the order of its list, looked up once.
    icons: HashMap<Platform, Vec<icon::Handle>>,
    fields: qvirt_ui::create::Form,
}

impl Form {
    pub fn new(window: window::Id, group: String, expert: bool) -> Self {
        let fields = qvirt_ui::create::Form::new(group, expert);
        let icons = fields
            .platforms
            .iter()
            .map(|platform| (*platform, platform.templates().iter().map(|template| names::icon_handle(template.icon)).collect()))
            .collect();
        Self { window, icons, fields }
    }

    /// The icons of the second list, the systems of the architecture chosen.
    pub fn os_icons(&self) -> &[icon::Handle] {
        self.icons.get(&self.fields.platform).map_or(&[], Vec::as_slice)
    }
}

impl Deref for Form {
    type Target = qvirt_ui::create::Form;

    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

impl DerefMut for Form {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fields
    }
}
