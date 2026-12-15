// SPDX-License-Identifier: GPL-3.0-only

//! The hardware rows the New dialog's expert mode and the Settings section share: a dropdown per
//! choice and the TPM switch, or the same values as text where they cannot change now.

use cosmic::prelude::*;
use cosmic::widget;

use qvirt_lib::hardware::{DiskBus, Firmware, Hardware, Nic, Usb, Video};

use crate::{Message, fl, names};

/// One hardware row changed: a position in the choice's `ALL`, or the TPM switch.
#[derive(Clone, Copy, Debug)]
pub enum HardwareField {
    Firmware(usize),
    DiskBus(usize),
    Nic(usize),
    Video(usize),
    Usb(usize),
    Tpm(bool),
}

impl HardwareField {
    /// Writes the change into `hardware`; a position outside the list changes nothing.
    pub fn apply(self, hardware: &mut Hardware) {
        match self {
            Self::Firmware(index) => set(&mut hardware.firmware, Firmware::ALL, index),
            Self::DiskBus(index) => set(&mut hardware.disk_bus, DiskBus::ALL, index),
            Self::Nic(index) => set(&mut hardware.nic, Nic::ALL, index),
            Self::Video(index) => set(&mut hardware.video, Video::ALL, index),
            Self::Usb(index) => set(&mut hardware.usb, Usb::ALL, index),
            Self::Tpm(on) => hardware.tpm = on,
        }
    }
}

fn set<T: Copy>(value: &mut T, all: &[T], index: usize) {
    if let Some(choice) = all.get(index) {
        *value = *choice;
    }
}

/// The rows of `hardware`; with `on_change` they can be changed, without it they are text.
pub fn rows<'a>(hardware: Hardware, on_change: Option<fn(HardwareField) -> Message>) -> widget::settings::Section<'a, Message> {
    let row = |label: String, names: Vec<&'static str>, selected: Option<usize>, field: fn(usize) -> HardwareField| {
        let control: Element<'a, Message> = match on_change {
            Some(on_change) => widget::dropdown(names, selected, move |index| on_change(field(index))).into(),
            None => widget::text::body(selected.and_then(|index| names.get(index).copied()).unwrap_or_default()).into(),
        };
        widget::settings::item(label, control)
    };
    let tpm: Element<'a, Message> = match on_change {
        Some(on_change) => widget::toggler(hardware.tpm)
            .on_toggle(move |on| on_change(HardwareField::Tpm(on)))
            .into(),
        None => widget::text::body(if hardware.tpm { fl!("on") } else { fl!("off") }).into(),
    };
    widget::settings::section()
        .add(row(
            fl!("field-firmware"),
            names::list(Firmware::ALL, names::firmware),
            position(Firmware::ALL, hardware.firmware),
            HardwareField::Firmware,
        ))
        .add(row(
            fl!("field-disk-bus"),
            names::list(DiskBus::ALL, names::disk_bus),
            position(DiskBus::ALL, hardware.disk_bus),
            HardwareField::DiskBus,
        ))
        .add(row(
            fl!("field-nic"),
            names::list(Nic::ALL, names::nic),
            position(Nic::ALL, hardware.nic),
            HardwareField::Nic,
        ))
        .add(row(
            fl!("field-video"),
            names::list(Video::ALL, names::video),
            position(Video::ALL, hardware.video),
            HardwareField::Video,
        ))
        .add(row(
            fl!("field-usb"),
            names::list(Usb::ALL, names::usb),
            position(Usb::ALL, hardware.usb),
            HardwareField::Usb,
        ))
        .add(widget::settings::item("TPM 2.0", tpm))
}

/// Where `value` stands in `all`, for a dropdown's selection.
fn position<T: PartialEq + Copy>(all: &[T], value: T) -> Option<usize> {
    all.iter().position(|item| *item == value)
}
