// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog of the window: the fields and their checks are
//! `qvirt_ui::create::Form`, which this one derefs to; the window adds its own id and the
//! system list's icons.

use std::ops::{Deref, DerefMut};

use cosmic::iced::window;
use cosmic::widget::icon;

use crate::names;

pub struct Form {
    pub window: window::Id,
    /// The system list's icons, in the order of `TEMPLATES`.
    pub os_icons: Vec<icon::Handle>,
    fields: qvirt_ui::create::Form,
}

impl Form {
    pub fn new(window: window::Id, group: String, expert: bool) -> Self {
        Self { window, os_icons: names::template_icons(), fields: qvirt_ui::create::Form::new(group, expert) }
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
