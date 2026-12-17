// SPDX-License-Identifier: GPL-3.0-only

//! The hardware rows the New dialog's expert mode and the Settings section share: a dropdown per
//! choice and the TPM and drivers switches, or the same values as text where they cannot change now. The New
//! dialog shows them in one card, Settings by group.

use cosmic::prelude::*;
use cosmic::widget;

use qvirt_lib::hardware::{Board, Clock, Firmware, Hardware, Nic, Usb, Video};
pub use qvirt_ui::fields::{HardwareField, MACHINE_BUSES, Part};

use crate::{Message, fl, names};

/// The row of `part`; with `on_change` it can be changed, without it it is text.
pub fn item<'a>(part: Part, hardware: Hardware, on_change: Option<fn(HardwareField) -> Message>) -> Element<'a, Message> {
    let choice = |label: String, names: Vec<&'static str>, selected: Option<usize>, field: fn(usize) -> HardwareField| {
        let control: Element<'a, Message> = match on_change {
            Some(on_change) => widget::dropdown(names, selected, move |index| on_change(field(index))).into(),
            None => widget::text::body(selected.and_then(|index| names.get(index).copied()).unwrap_or_default()).into(),
        };
        widget::settings::item(label, control).into()
    };
    match part {
        Part::Firmware => choice(
            fl!("field-firmware"),
            names::list(Firmware::ALL, names::firmware),
            position(Firmware::ALL, hardware.firmware),
            HardwareField::Firmware,
        ),
        Part::DiskBus => choice(
            fl!("field-disk-bus"),
            names::list(MACHINE_BUSES, names::disk_bus),
            position(MACHINE_BUSES, hardware.disk_bus),
            HardwareField::DiskBus,
        ),
        Part::Nic => choice(
            fl!("field-nic"),
            names::list(Nic::ALL, names::nic),
            position(Nic::ALL, hardware.nic),
            HardwareField::Nic,
        ),
        Part::Video => {
            // Why the screen window's "fit the screen" may be gray, where the adapter is chosen.
            let names = names::list(Video::ALL, names::video);
            let selected = position(Video::ALL, hardware.video);
            let control: Element<'a, Message> = match on_change {
                Some(on_change) => widget::dropdown(names, selected, move |index| on_change(HardwareField::Video(index))).into(),
                None => widget::text::body(selected.and_then(|index| names.get(index).copied()).unwrap_or_default()).into(),
            };
            widget::settings::item::builder(fl!("field-video")).description(fl!("video-fit-hint")).control(control).into()
        }
        Part::Usb => choice(
            fl!("field-usb"),
            names::list(Usb::ALL, names::usb),
            position(Usb::ALL, hardware.usb),
            HardwareField::Usb,
        ),
        Part::Tpm => switch("TPM 2.0".to_owned(), hardware.tpm, on_change, HardwareField::Tpm),
        Part::Drivers => switch(fl!("field-drivers"), hardware.drivers, on_change, HardwareField::Drivers),
        Part::Clock => {
            // Its names are translated, so they are not `&'static`, unlike the other choices'.
            let names: Vec<String> = Clock::ALL.iter().map(|clock| names::clock(*clock)).collect();
            let selected = position(Clock::ALL, hardware.clock);
            let control: Element<'a, Message> = match on_change {
                Some(on_change) => widget::dropdown(names, selected, move |index| on_change(HardwareField::Clock(index))).into(),
                None => widget::text::body(names::clock(hardware.clock)).into(),
            };
            widget::settings::item(fl!("field-clock"), control).into()
        }
        Part::Hyperv => switch(fl!("field-hyperv"), hardware.hyperv, on_change, HardwareField::Hyperv),
    }
}

/// A switch row, or its value as text where it cannot change now.
fn switch<'a>(
    label: String,
    on: bool,
    on_change: Option<fn(HardwareField) -> Message>,
    field: fn(bool) -> HardwareField,
) -> Element<'a, Message> {
    let control: Element<'a, Message> = match on_change {
        Some(on_change) => widget::toggler(on).on_toggle(move |on| on_change(field(on))).into(),
        None => widget::text::body(if on { fl!("on") } else { fl!("off") }).into(),
    };
    widget::settings::item(label, control).into()
}


/// A board's rows: the board, and how it starts. Its hardware is its own.
pub fn board_rows<'a>(board: Board) -> widget::settings::Section<'a, Message> {
    widget::settings::section()
        .add(widget::settings::item(fl!("field-board"), widget::text::body(names::board(board))))
        .add(widget::settings::item(fl!("field-firmware"), widget::text::body(fl!("boot-from-card"))))
}

/// Every row of `hardware` in one card, as the New dialog's expert mode shows them; a board's
/// are its own.
pub fn rows<'a>(hardware: Hardware, on_change: Option<fn(HardwareField) -> Message>) -> widget::settings::Section<'a, Message> {
    if hardware.board != Board::Generic {
        return board_rows(hardware.board);
    }
    Part::ALL
        .into_iter()
        .fold(widget::settings::section(), |section, part| section.add(item(part, hardware, on_change)))
}

/// Where `value` stands in `all`, for a dropdown's selection.
fn position<T: PartialEq + Copy>(all: &[T], value: T) -> Option<usize> {
    all.iter().position(|item| *item == value)
}
