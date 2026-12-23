// SPDX-License-Identifier: GPL-3.0-only

//! The pieces the Settings and Hardware sections and the New dialog are made of, as GTK draws
//! libcosmic's settings cards: a titled card of rows, a row of a name and its control, the
//! controls, and the hardware rows the expert New dialog and Settings share.

use gtk::prelude::*;
use gtk::{glib, pango};

use qvirt_lib::hardware::{Board, Clock, Firmware, Hardware, Nic, Usb, Video};
use qvirt_ui::fields::{HardwareField, MACHINE_BUSES, Part};
use qvirt_ui::{fl, names};

use super::{SPACE_XS, SPACE_XXS};

/// A card of rows under its title, 8 apart, as libcosmic's settings section; a line between its
/// rows.
pub(super) struct Card {
    pub(super) root: gtk::Box,
    list: gtk::ListBox,
}

impl Card {
    pub(super) fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
        if let Some(title) = title {
            let heading = gtk::Label::builder().xalign(0.0).build();
            heading.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(title)));
            root.append(&heading);
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .show_separators(true)
            .build();
        // Added, not set in the builder: `css_classes` there replaces every class, and with it
        // the `separators` one that `show_separators` gives the list.
        list.add_css_class("rich-list");
        root.append(&gtk::Frame::builder().child(&list).build());
        Self { root, list }
    }

    /// A row of `name` and its `control` at the right.
    pub(super) fn add(&self, name: &str, control: &impl IsA<gtk::Widget>) {
        self.add_described(name, None, control);
    }

    /// A row of `name`, a line under it saying more, and its `control` at the right.
    pub(super) fn add_described(&self, name: &str, description: Option<&str>, control: &impl IsA<gtk::Widget>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        let label = gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .build();
        control.set_valign(gtk::Align::Center);
        match description {
            Some(description) => {
                let lines = gtk::Box::new(gtk::Orientation::Vertical, 2);
                lines.set_hexpand(true);
                let more = gtk::Label::builder()
                    .label(description)
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .build();
                lines.append(&label);
                lines.append(&more);
                row.append(&lines);
            }
            None => row.append(&label),
        }
        row.append(control);
        self.add_widget(&row);
    }

    /// A row of `name` and a `value` that may break anywhere (`break_anywhere`), as a path. The
    /// name stays in one line and the value has the rest of the row: were both to wrap, GTK would
    /// let the name make do with the value's height, down to a column of letters.
    pub(super) fn add_path(&self, name: &str, value: &impl IsA<gtk::Widget>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        row.append(&gtk::Label::builder().label(name).xalign(0.0).build());
        value.set_valign(gtk::Align::Center);
        value.set_hexpand(true);
        row.append(value);
        self.add_widget(&row);
    }

    /// A row of a widget of its own. The theme pads the row, as it pads every `rich-list` row.
    pub(super) fn add_widget(&self, widget: &impl IsA<gtk::Widget>) {
        // A column, so that the widget takes the row's width and its own alignment holds.
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        // The theme's row is higher than a line of words, which stands in its middle.
        content.set_valign(gtk::Align::Center);
        content.append(widget);
        let row = gtk::ListBoxRow::builder().activatable(false).child(&content).build();
        self.list.append(&row);
    }
}

/// A value as words, where it cannot change now.
pub(super) fn text(value: &str) -> gtk::Label {
    gtk::Label::builder().label(value).xalign(1.0).wrap(true).selectable(true).build()
}

/// Lets a path or a command in `label` break inside a word too, as its parts may be longer than
/// the line. No hyphen stands at the break: it would read as a part of the path.
pub(super) fn break_anywhere(label: &gtk::Label) {
    label.set_wrap_mode(pango::WrapMode::WordChar);
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&attributes));
}

/// `on` or `off` in words.
pub(super) fn on_off(on: bool) -> String {
    if on { fl!("on") } else { fl!("off") }
}

/// A text field of `width` holding `value`, `hint` while empty; `changed` gets every edit.
pub(super) fn entry(value: &str, hint: Option<&str>, width: i32, changed: impl Fn(String) + 'static) -> gtk::Entry {
    let entry = gtk::Entry::builder().text(value).width_request(width).build();
    if let Some(hint) = hint {
        entry.set_placeholder_text(Some(hint));
    }
    entry.connect_changed(move |entry| changed(entry.text().to_string()));
    entry
}

/// A switch; `toggled` gets every change.
pub(super) fn switch(on: bool, toggled: impl Fn(bool) + 'static) -> gtk::Switch {
    let switch = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
    switch.connect_active_notify(move |switch| toggled(switch.is_active()));
    switch
}

/// A dropdown of `names` with `selected` chosen; `chosen` gets the position of every choice.
pub(super) fn dropdown<S: AsRef<str>>(names: &[S], selected: Option<usize>, chosen: impl Fn(usize) + 'static) -> gtk::DropDown {
    let strings: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    let dropdown = gtk::DropDown::from_strings(&strings);
    if let Some(selected) = selected.and_then(|selected| u32::try_from(selected).ok()) {
        dropdown.set_selected(selected);
    }
    dropdown.connect_selected_notify(move |dropdown| {
        if let Ok(selected) = usize::try_from(dropdown.selected())
            && dropdown.selected() != gtk::INVALID_LIST_POSITION
        {
            chosen(selected);
        }
    });
    dropdown
}

/// Where `value` stands in `all`, for a dropdown's selection.
pub(super) fn position<T: PartialEq + Copy>(all: &[T], value: T) -> Option<usize> {
    all.iter().position(|item| *item == value)
}

/// The row of `part` in `card`; with `changed` it can be changed, without it it is words.
pub(super) fn hardware_item(card: &Card, part: Part, hardware: Hardware, changed: Option<&std::rc::Rc<dyn Fn(HardwareField)>>) {
    let choice = |label: String, names: Vec<&'static str>, selected: Option<usize>, field: fn(usize) -> HardwareField| {
        match &changed {
            Some(changed) => {
                let changed = std::rc::Rc::clone(changed);
                card.add(&label, &dropdown(&names, selected, move |index| changed(field(index))));
            }
            None => card.add(&label, &text(selected.and_then(|index| names.get(index).copied()).unwrap_or_default())),
        }
    };
    let toggle = |label: String, on: bool, field: fn(bool) -> HardwareField| match &changed {
        Some(changed) => {
            let changed = std::rc::Rc::clone(changed);
            card.add(&label, &switch(on, move |on| changed(field(on))));
        }
        None => card.add(&label, &text(&on_off(on))),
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
        Part::Nic => choice(fl!("field-nic"), names::list(Nic::ALL, names::nic), position(Nic::ALL, hardware.nic), HardwareField::Nic),
        Part::Video => {
            // Why the screen window's "fit the screen" may be gray, where the adapter is chosen.
            let names = names::list(Video::ALL, names::video);
            let selected = position(Video::ALL, hardware.video);
            let (label, hint) = (fl!("field-video"), fl!("video-fit-hint"));
            match &changed {
                Some(changed) => {
                    let changed = std::rc::Rc::clone(changed);
                    let control = dropdown(&names, selected, move |index| changed(HardwareField::Video(index)));
                    card.add_described(&label, Some(&hint), &control);
                }
                None => card.add_described(&label, Some(&hint), &text(selected.and_then(|index| names.get(index).copied()).unwrap_or_default())),
            }
        }
        Part::Usb => choice(fl!("field-usb"), names::list(Usb::ALL, names::usb), position(Usb::ALL, hardware.usb), HardwareField::Usb),
        Part::Tpm => toggle("TPM 2.0".to_owned(), hardware.tpm, HardwareField::Tpm),
        Part::Drivers => toggle(fl!("field-drivers"), hardware.drivers, HardwareField::Drivers),
        Part::Clock => {
            // Its names are translated, so they are not `&'static`, unlike the other choices'.
            let names: Vec<String> = Clock::ALL.iter().map(|clock| names::clock(*clock)).collect();
            match &changed {
                Some(changed) => {
                    let changed = std::rc::Rc::clone(changed);
                    card.add(
                        &fl!("field-clock"),
                        &dropdown(&names, position(Clock::ALL, hardware.clock), move |index| changed(HardwareField::Clock(index))),
                    );
                }
                None => card.add(&fl!("field-clock"), &text(&names::clock(hardware.clock))),
            }
        }
        Part::Hyperv => toggle(fl!("field-hyperv"), hardware.hyperv, HardwareField::Hyperv),
    }
}

/// A board's rows: the board, and how it starts. Its hardware is its own.
pub(super) fn board_rows(card: &Card, board: Board) {
    card.add(&fl!("field-board"), &text(names::board(board)));
    card.add(&fl!("field-firmware"), &text(&fl!("boot-from-card")));
}

/// Every row of `hardware` in one card, as the New dialog's expert mode shows them; a board's
/// are its own.
pub(super) fn hardware_rows(card: &Card, hardware: Hardware, changed: Option<&std::rc::Rc<dyn Fn(HardwareField)>>) {
    if hardware.board != Board::Generic {
        board_rows(card, hardware.board);
        return;
    }
    for part in Part::ALL {
        hardware_item(card, part, hardware, changed);
    }
}
