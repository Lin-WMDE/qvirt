// SPDX-License-Identifier: GPL-3.0-only

//! The Hardware section, as in the WMDE window: the machine's devices as the form has them in a
//! list on the left, with Add and Remove under it, and the chosen device's fields on the right.
//! It edits the same form as Settings and shares its bar of changes.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};

use qvirt_lib::hardware::{Board, DiskBus, Nic};
use qvirt_lib::network::{self, Mode};
use qvirt_lib::{State, storage};
use qvirt_ui::fields::{HardwareField, Part};
use qvirt_ui::settings::{CdEdit, Device, DiskEdit, NetworkEdit, NewDevice, SettingsForm};
use qvirt_ui::{fl, names, text, units};

use super::folders::FolderPage;
use super::rows::{self, Card};
use super::settings::{IntoFn, restore_scroll, state_hint};
use super::usb::UsbCards;
use super::{App, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, SPACE_XXXS, Section, entry_margins, line_tool, margins, theme_image};
use crate::daemon;

/// The width of the list of devices and of the Add menu.
const DEVICE_LIST_WIDTH: i32 = 280;
const ADD_MENU_WIDTH: i32 = 300;
/// The fields' widths: numbers, addresses, ports, the protocol of a forward.
const NUMBER_WIDTH: i32 = 120;
const ADDRESS_WIDTH: i32 = 160;
const HOST_WIDTH: i32 = 110;
const PORT_WIDTH: i32 = 72;
const TUNNEL_PORT_WIDTH: i32 = 100;
const FORWARD_PROTOCOL_WIDTH: i32 = 72;

pub(super) struct HardwarePage {
    /// The page with its bar under it.
    pub(super) root: gtk::Box,
    /// `loading` or `page`.
    pub(super) stack: gtk::Stack,
    list: gtk::ListBox,
    add: gtk::MenuButton,
    remove: gtk::Button,
    pub(super) scroll: gtk::ScrolledWindow,
    details: gtk::Box,
    /// The line under the shown device's name, which follows every edit.
    head_detail: RefCell<Option<gtk::Label>>,
    /// What of a shared folder's page follows it, while one is shown.
    pub(super) folder: RefCell<Option<FolderPage>>,
    /// The cards of the host's USB devices, while the USB page is shown.
    pub(super) usb: RefCell<Option<UsbCards>>,
    pub(super) bar: super::settings::ChangesBar,
}

impl HardwarePage {
    pub(super) fn new() -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .css_classes(["navigation-sidebar", super::SIDEBAR_CLASS])
            .build();
        let list_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        let add = gtk::MenuButton::builder().label(fl!("device-add")).direction(gtk::ArrowType::Up).build();
        let remove = gtk::Button::with_label(&fl!("device-remove"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        margins(&buttons, SPACE_XS, SPACE_XS);
        buttons.append(&add);
        buttons.append(&remove);
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        left.set_width_request(DEVICE_LIST_WIDTH);
        left.set_hexpand(false);
        left.append(&list_scroll);
        left.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        left.append(&buttons);

        let details = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
        margins(&details, SPACE_M, SPACE_M);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .vexpand(true)
            .child(&details)
            .build();
        let page = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        page.append(&left);
        page.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        page.append(&scroll);

        let loading = gtk::Label::builder().label(fl!("loading")).xalign(0.0).valign(gtk::Align::Start).build();
        margins(&loading, SPACE_M, SPACE_M);
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&page, Some("page"));
        let bar = super::settings::ChangesBar::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&stack);
        root.append(&bar.root);
        Self {
            root,
            stack,
            list,
            add,
            remove,
            scroll,
            details,
            head_detail: RefCell::default(),
            folder: RefCell::default(),
            usb: RefCell::default(),
            bar,
        }
    }
}

impl App {
    pub(super) fn connect_hardware(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.hardware_page.list.connect_row_selected(move |list, row| {
            let (Some(app), Some(row)) = (weak.upgrade(), row) else { return };
            if app.rebuilding.get() {
                return;
            }
            let index = usize::try_from(row.index()).unwrap_or_default();
            let devices = app.model.borrow().settings.as_ref().map(SettingsForm::devices).unwrap_or_default();
            if let Some(device) = devices.get(index) {
                list.grab_focus();
                app.device.set(*device);
                app.rebuild_device_details();
                app.sync_hardware_buttons();
            }
        });
        self.on_click(&self.hardware_page.remove, |app| {
            let device = app.device.get();
            if !device.optional() {
                return;
            }
            app.edit(|settings| settings.remove(device));
            app.device.set(Device::Memory);
            app.rebuild_hardware();
            app.rebuild_boot_order();
        });
    }

    /// The device shown: the chosen one while the form has it, else the memory.
    pub(super) fn shown_device(&self) -> Device {
        let device = self.device.get();
        let has = self.model.borrow().settings.as_ref().is_some_and(|settings| settings.devices().contains(&device));
        if has { device } else { Device::Memory }
    }

    /// Whether the machine's hardware may change now: no call under way, the machine stopped.
    fn hardware_free(&self) -> bool {
        let model = self.model.borrow();
        let idle = model.settings.as_ref().is_some_and(|settings| !settings.busy);
        idle && model.selected_state() == Some(State::Stopped)
    }

    /// The Hardware page anew from the form: the list, its buttons and the chosen device.
    pub(super) fn rebuild_hardware(self: &Rc<Self>) {
        self.rebuild_device_list();
        self.rebuild_add_menu();
        self.sync_hardware_buttons();
        self.rebuild_device_details();
    }

    /// The list of devices as the form has them: an icon, the name and under it the device's
    /// line.
    pub(super) fn rebuild_device_list(&self) {
        let page = &self.hardware_page;
        let shown = self.shown_device();
        self.rebuilding.set(true);
        while let Some(row) = page.list.row_at_index(0) {
            page.list.remove(&row);
        }
        let model = self.model.borrow();
        if let Some(settings) = model.settings.as_ref() {
            for device in settings.devices() {
                let icon = theme_image(text::device_icon(device), 24);
                let name = gtk::Label::builder()
                    .label(text::device_name(device, settings))
                    .xalign(0.0)
                    .ellipsize(pango::EllipsizeMode::End)
                    .build();
                let detail = gtk::Label::builder()
                    .label(text::device_detail(settings, device, model.drivers.as_ref()))
                    .xalign(0.0)
                    .ellipsize(pango::EllipsizeMode::End)
                    .build();
                let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
                lines.set_valign(gtk::Align::Center);
                lines.append(&name);
                lines.append(&detail);
                let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
                entry_margins(&content);
                content.append(&icon);
                content.append(&lines);
                let row = gtk::ListBoxRow::builder().child(&content).build();
                page.list.append(&row);
                if device == shown {
                    page.list.select_row(Some(&row));
                }
            }
        }
        self.rebuilding.set(false);
    }

    /// Add offers what the machine lacks, opening upwards from the bottom of the list.
    fn rebuild_add_menu(self: &Rc<Self>) {
        let addable = self.model.borrow().settings.as_ref().map(SettingsForm::addable).unwrap_or_default();
        let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
        items.set_width_request(ADD_MENU_WIDTH);
        // From the button's left edge: in its middle the menu, wider than the button, would go over
        // the list of machines.
        let popover = gtk::Popover::builder().halign(gtk::Align::Start).build();
        for device in addable {
            let icon = theme_image(text::new_device_icon(device), 16);
            let name = gtk::Label::builder().label(text::new_device_name(device)).xalign(0.0).build();
            let hint = gtk::Label::builder().label(text::new_device_hint(device)).xalign(0.0).build();
            let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
            lines.append(&name);
            lines.append(&hint);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
            content.append(&icon);
            content.append(&lines);
            let item = gtk::Button::builder().child(&content).css_classes(["flat"]).build();
            let weak = Rc::downgrade(self);
            let shut = popover.clone();
            item.connect_clicked(move |_| {
                shut.popdown();
                if let Some(app) = weak.upgrade() {
                    app.add_device(device);
                }
            });
            items.append(&item);
        }
        popover.set_child(Some(&items));
        self.hardware_page.add.set_popover(Some(&popover));
    }

    /// The Settings and Hardware form is still the machine `uuid`'s: a file chosen for it goes to
    /// no other.
    pub(super) fn form_is(&self, uuid: &str) -> bool {
        self.model.borrow().settings.as_ref().is_some_and(|settings| settings.uuid == uuid)
    }

    fn add_device(self: &Rc<Self>, device: NewDevice) {
        if matches!(device, NewDevice::Image | NewDevice::Folder) {
            let Some(uuid) = self.model.borrow().settings.as_ref().map(|settings| settings.uuid.clone()) else { return };
            let app = Rc::clone(self);
            let chosen = move |path: PathBuf| {
                if !app.form_is(&uuid) {
                    return;
                }
                let added = app.model.borrow_mut().settings.as_mut().and_then(|settings| match device {
                    NewDevice::Folder => settings.add_folder(&path),
                    _ => settings.add_image(&path),
                });
                if let Some(added) = added {
                    app.device.set(added);
                }
                app.sync_bars();
                app.rebuild_hardware();
                app.rebuild_boot_order();
            };
            if device == NewDevice::Folder {
                self.choose_directory(fl!("choose-folder-title"), chosen);
            } else {
                self.choose_file(fl!("choose-image-title"), chosen);
            }
            return;
        }
        let added = self.model.borrow_mut().settings.as_mut().and_then(|settings| settings.add(device));
        if let Some(added) = added {
            self.device.set(added);
        }
        self.sync_bars();
        self.rebuild_hardware();
        self.rebuild_boot_order();
    }

    /// Add and Remove: only for a stopped machine without a call in progress; Remove only for a
    /// device the machine may lack.
    fn sync_hardware_buttons(&self) {
        let free = self.hardware_free();
        let addable = self.model.borrow().settings.as_ref().is_some_and(|settings| !settings.addable().is_empty());
        self.hardware_page.add.set_sensitive(free && addable);
        self.hardware_page.remove.set_sensitive(free && self.shown_device().optional());
    }

    /// An edit of the chosen device's fields: the list's lines, the line under its name, the
    /// boot order of Settings and the bars follow; an edit that changes which fields there are
    /// builds them anew, once its control is done with it.
    pub(super) fn device_edit(self: &Rc<Self>, edit: impl FnOnce(&mut SettingsForm), relayout: bool) {
        self.edit(edit);
        self.rebuild_device_list();
        self.sync_device_head();
        self.sync_folder_page();
        self.rebuild_boot_order();
        if relayout {
            let weak = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.rebuild_device_details();
                    app.sync_hardware_buttons();
                }
            });
        }
    }

    /// The chosen device's fields: its name and line, then its cards, where the scroll was. What
    /// the machine's state does not let change is words, as in Settings.
    fn rebuild_device_details(self: &Rc<Self>) {
        let page = &self.hardware_page;
        let scrolled = page.scroll.vadjustment().value();
        while let Some(child) = page.details.first_child() {
            page.details.remove(&child);
        }
        page.folder.take();
        page.usb.take();
        let device = self.shown_device();
        let (alive, saved) = {
            let model = self.model.borrow();
            let state = model.selected_state();
            (state.is_some_and(State::alive), state == Some(State::Saved))
        };
        if let Some(hint) = state_hint(alive, saved) {
            page.details.append(&hint);
        }
        let cards = {
            let model = self.model.borrow();
            let Some(settings) = model.settings.as_ref() else { return };
            let head = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_S);
            head.append(&theme_image(text::device_icon(device), 32));
            let names = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
            names.set_valign(gtk::Align::Center);
            let name = gtk::Label::builder().xalign(0.0).build();
            // WMDE's title4: 167% of the body's size, bold.
            name.set_markup(&format!(
                "<span size=\"167%\" weight=\"bold\">{}</span>",
                glib::markup_escape_text(&text::device_name(device, settings))
            ));
            names.append(&name);
            let detail = gtk::Label::builder()
                .label(text::device_detail(settings, device, model.drivers.as_ref()))
                .xalign(0.0)
                .wrap(true)
                .build();
            names.append(&detail);
            *page.head_detail.borrow_mut() = Some(detail);
            head.append(&names);
            page.details.append(&head);
            self.device_cards(settings, device, model.drivers.as_ref())
        };
        for card in cards {
            page.details.append(&card.root);
        }
        if let Some(folder) = page.folder.borrow().as_ref() {
            page.details.append(&folder.guest);
        }
        if device == Device::Usb {
            let cards = UsbCards::new();
            page.details.append(&cards.root);
            *page.usb.borrow_mut() = Some(cards);
        }
        self.sync_folder_page();
        self.sync_usb_cards();
        self.watch_guest_folders();
        restore_scroll(&page.scroll, scrolled);
    }

    /// The line under the shown device's name, as the form and the drivers image are now.
    pub(super) fn sync_device_head(&self) {
        let model = self.model.borrow();
        let (Some(settings), Some(detail)) = (model.settings.as_ref(), self.hardware_page.head_detail.borrow().clone()) else {
            return;
        };
        detail.set_text(&text::device_detail(settings, self.shown_device(), model.drivers.as_ref()));
    }

    /// A new state of the drivers image: the device list, the shown device and the boot order
    /// say it as it is now.
    pub(super) fn follow_drivers(self: &Rc<Self>) {
        self.rebuild_device_list();
        self.sync_device_head();
        if matches!(self.shown_device(), Device::Cd(_)) {
            self.rebuild_device_details();
        }
        self.rebuild_boot_order();
    }

    #[allow(clippy::too_many_lines)] // one arm per device
    fn device_cards(self: &Rc<Self>, settings: &SettingsForm, device: Device, drivers: Option<&qvirt_lib::DriversStatus>) -> Vec<Card> {
        let free = self.hardware_free();
        let idle = !settings.busy;
        let saved = self.model.borrow().selected_state() == Some(State::Saved);
        let iso_free = idle && !saved;
        let fixed_size = settings.hardware.board != Board::Generic;
        let on_hardware: Option<Rc<dyn Fn(HardwareField)>> = free.then(|| {
            let changed: Rc<dyn Fn(HardwareField)> = Rc::new(
                self.handler(|app, field: HardwareField| app.device_edit(|settings| field.apply(&mut settings.hardware), false)),
            );
            changed
        });
        let titled = |title: String| Card::new(Some(&title));
        match device {
            // A board's are the board's.
            Device::Memory | Device::Cpus => {
                let card = titled(text::device_name(device, settings));
                let (label, value, set): (String, &str, fn(&mut SettingsForm, String)) = if device == Device::Memory {
                    (fl!("field-memory"), &settings.memory_mib, |settings, value| settings.memory_mib = value)
                } else {
                    (fl!("field-cpus"), &settings.cpus, |settings, value| settings.cpus = value)
                };
                if free && !fixed_size {
                    card.add(&label, &rows::entry(value, None, NUMBER_WIDTH, self.handler(move |app, value| app.device_edit(|settings| set(settings, value), false))));
                } else {
                    card.add(&label, &rows::text(value));
                }
                vec![card]
            }
            Device::Disk(index) => self.disk_cards(settings, index, free),
            Device::Cd(index) => self.cd_cards(settings, index, free, iso_free, drivers),
            Device::Network(card) => self.network_cards(settings, card, free, idle),
            Device::Folder(index) => self.folder_cards(settings, index, free),
            Device::Video | Device::Usb => {
                let card = titled(text::device_name(device, settings));
                let part = if device == Device::Video { Part::Video } else { Part::Usb };
                rows::hardware_item(&card, part, settings.hardware, on_hardware.as_ref());
                vec![card]
            }
            Device::Tpm => {
                let card = titled(text::device_name(device, settings));
                card.add(&fl!("field-tpm-kind"), &rows::text(&fl!("device-tpm-detail")));
                vec![card]
            }
        }
    }

    /// A disk's cards: the medium - its file, format, size and what it takes - and the connection
    /// - its bus and whether the guest only reads it.
    fn disk_cards(self: &Rc<Self>, settings: &SettingsForm, index: usize, free: bool) -> Vec<Card> {
        let Some(disk) = settings.disks.get(index) else {
            return Vec::new();
        };
        let medium = Card::new(Some(&fl!("group-medium")));
        let file = if disk.file.is_empty() { fl!("disk-file-new") } else { disk.file.clone() };
        let file = rows::text(&file);
        rows::break_anywhere(&file);
        medium.add_path(&fl!("field-disk-file"), &file);
        let format = disk.format.map_or_else(|| fl!("format-unknown"), |format| names::disk_format(format).to_owned());
        medium.add(&fl!("field-disk-format"), &rows::text(&format));
        if free && disk.sized() {
            medium.add(
                &fl!("field-disk"),
                &rows::entry(
                    &disk.size_gib,
                    None,
                    NUMBER_WIDTH,
                    self.handler(move |app, value| app.device_edit(|settings| settings.edit_disk(index, DiskEdit::Size(value)), false)),
                ),
            );
        } else if disk.size > 0 {
            medium.add(&fl!("field-disk"), &rows::text(&units::size(disk.size)));
        } else {
            medium.add(&fl!("field-disk"), &rows::text(&fl!("unknown")));
        }
        if !disk.new {
            let used = if disk.used > 0 { units::size(disk.used) } else { fl!("unknown") };
            medium.add(&fl!("field-disk-used"), &rows::text(&used));
        }
        let connection = Card::new(Some(&fl!("group-connection")));
        if free {
            let choices = settings.bus_choices(index);
            let position = choices.iter().position(|bus| *bus == disk.bus);
            let names = names::list(&choices, names::disk_bus);
            connection.add(
                &fl!("field-disk-bus"),
                &rows::dropdown(
                    &names,
                    position,
                    self.handler(move |app, picked: usize| {
                        if let Some(bus) = choices.get(picked) {
                            let bus = *bus;
                            app.device_edit(|settings| settings.edit_disk(index, DiskEdit::Bus(bus)), true);
                        }
                    }),
                ),
            );
        } else {
            connection.add(&fl!("field-disk-bus"), &rows::text(names::disk_bus(disk.bus)));
        }
        if free && disk.bus == DiskBus::Virtio {
            connection.add(
                &fl!("field-read-only"),
                &rows::switch(
                    disk.read_only,
                    self.handler(move |app, on| app.device_edit(|settings| settings.edit_disk(index, DiskEdit::ReadOnly(on)), false)),
                ),
            );
        } else {
            connection.add(&fl!("field-read-only"), &rows::text(&rows::on_off(disk.read_only)));
        }
        vec![medium, connection]
    }

    /// A CD drive's cards: the image in it, with Choose and Eject, or the drivers image of the
    /// drivers drive and the switch that makes the drive one; the controller it is on.
    fn cd_cards(
        self: &Rc<Self>,
        settings: &SettingsForm,
        index: usize,
        free: bool,
        iso_free: bool,
        drivers: Option<&qvirt_lib::DriversStatus>,
    ) -> Vec<Card> {
        let Some(cd) = settings.cds.get(index) else {
            return Vec::new();
        };
        let medium = Card::new(Some(&fl!("group-medium")));
        if cd.drivers {
            medium.add(&fl!("field-drivers-image"), &rows::text(&text::drivers_text(drivers)));
        } else {
            let iso = cd.iso.as_ref().map_or_else(
                || fl!("no-iso"),
                |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
            );
            // The file's name above its two buttons: in one row they do not fit a column.
            let column = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
            column.set_halign(gtk::Align::End);
            column.append(&rows::text(&iso));
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
            buttons.set_halign(gtk::Align::End);
            let choose = gtk::Button::with_label(&fl!("choose-iso"));
            choose.set_sensitive(iso_free);
            let uuid = settings.uuid.clone();
            choose.connect_clicked(
                self.handler(move |app, _: gtk::Button| {
                    let target = Rc::clone(app);
                    let uuid = uuid.clone();
                    app.choose_file(fl!("choose-iso-title"), move |path| {
                        if !target.form_is(&uuid) {
                            return;
                        }
                        target.device_edit(|settings| settings.edit_cd(index, CdEdit::Iso(Some(path))), true);
                    });
                })
                .into_fn(),
            );
            let eject = gtk::Button::with_label(&fl!("eject"));
            eject.set_sensitive(iso_free && cd.iso.is_some());
            eject.connect_clicked(
                self.handler(move |app, _: gtk::Button| app.device_edit(|settings| settings.edit_cd(index, CdEdit::Iso(None)), true))
                    .into_fn(),
            );
            buttons.append(&choose);
            buttons.append(&eject);
            column.append(&buttons);
            medium.add(&fl!("field-iso"), &column);
        }
        if free {
            medium.add(
                &fl!("field-drivers"),
                &rows::switch(
                    cd.drivers,
                    self.handler(move |app, on| app.device_edit(|settings| settings.edit_cd(index, CdEdit::Drivers(on)), true)),
                ),
            );
        } else {
            medium.add(&fl!("field-drivers"), &rows::text(&rows::on_off(cd.drivers)));
        }
        let controller = storage::controller(&settings.effective_hardware());
        let connection = Card::new(Some(&fl!("group-connection")));
        connection.add(&fl!("field-disk-bus"), &rows::text(names::cd_bus(controller)));
        vec![medium, connection]
    }

    /// A network card's cards: the adapter, the connection by its mode, and for NAT the forwards.
    #[allow(clippy::too_many_lines)] // three cards, field after field
    fn network_cards(self: &Rc<Self>, settings: &SettingsForm, card: usize, free: bool, idle: bool) -> Vec<Card> {
        let Some(fields) = settings.networks.get(card) else {
            return Vec::new();
        };
        let edit = move |relayout: bool| {
            move |app: &Rc<Self>, edit: NetworkEdit| {
                let bridges = app.model.borrow().bridges.clone();
                app.device_edit(
                    |settings| {
                        if let Some(fields) = settings.networks.get_mut(card) {
                            edit.apply(fields);
                            // A card just made bridged takes the first bridge it may join.
                            qvirt_ui::bridges::settle(fields, bridges.as_ref());
                        }
                    },
                    relayout,
                );
            }
        };
        // A text field, or the value as words where it cannot change now.
        let field = |value: &str, open: bool, hint: &str, width: i32, make: fn(String) -> NetworkEdit| -> gtk::Widget {
            if open {
                let apply = edit(false);
                rows::entry(value, Some(hint), width, self.handler(move |app, text| apply(app, make(text)))).upcast()
            } else {
                rows::text(value).upcast()
            }
        };
        let switch = |label: String, on: bool, make: fn(bool) -> NetworkEdit, relayout: bool, target: &Card| {
            if idle {
                let apply = edit(relayout);
                target.add(&label, &rows::switch(on, self.handler(move |app, on| apply(app, make(on)))));
            } else {
                target.add(&label, &rows::text(&rows::on_off(on)));
            }
        };

        let adapter = Card::new(Some(&fl!("group-adapter")));
        if settings.hardware.board != Board::Generic {
            adapter.add(&fl!("field-nic"), &rows::text(names::BOARD_NIC));
        } else if free {
            let apply = edit(false);
            adapter.add(
                &fl!("field-nic"),
                &rows::dropdown(
                    &names::list(Nic::ALL, names::nic),
                    Nic::ALL.iter().position(|nic| *nic == fields.nic),
                    self.handler(move |app, index| apply(app, NetworkEdit::Nic(index))),
                ),
            );
        } else {
            adapter.add(&fl!("field-nic"), &rows::text(names::nic(fields.nic)));
        }
        adapter.add(
            &fl!("field-mac"),
            &field(&fields.mac, free, &network::default_mac_for(&settings.uuid, card), ADDRESS_WIDTH, NetworkEdit::Mac),
        );
        switch(fl!("field-link"), fields.link, NetworkEdit::Link, false, &adapter);
        switch(fl!("field-capture"), fields.capture, NetworkEdit::Capture, true, &adapter);
        if fields.capture {
            let file = rows::text(&settings.capture_files.get(card).cloned().unwrap_or_default());
            rows::break_anywhere(&file);
            adapter.add_path(&fl!("field-capture-file"), &file);
        }

        // The modes with a card, the bridge after NAT as VirtualBox lists them; an edit names the
        // mode by its place in `Mode::ALL`.
        let with_card = [Mode::Nat, Mode::Bridge, Mode::Internal, Mode::Tunnel];
        let connection = Card::new(Some(&fl!("group-connection")));
        if free {
            let modes: Vec<String> = with_card.iter().map(|mode| names::network_mode(*mode)).collect();
            let apply = edit(true);
            connection.add(
                &fl!("field-network-mode"),
                &rows::dropdown(
                    &modes,
                    with_card.iter().position(|mode| *mode == fields.mode),
                    self.handler(move |app, index: usize| {
                        let all = with_card.get(index).and_then(|mode| Mode::ALL.iter().position(|each| each == mode)).unwrap_or(0);
                        apply(app, NetworkEdit::Mode(all));
                    }),
                ),
            );
        } else {
            connection.add(&fl!("field-network-mode"), &rows::text(&names::network_mode(fields.mode)));
        }
        let mut cards = Vec::new();
        match fields.mode {
            Mode::Nat => {
                connection.add(
                    &fl!("field-nat-net"),
                    &field(&fields.nat_net, free, network::DEFAULT_NAT_NET, ADDRESS_WIDTH, NetworkEdit::NatNet),
                );
                let forwards = Card::new(Some(&fl!("field-forwards")));
                let add = gtk::Button::with_label(&fl!("forward-add"));
                add.set_sensitive(idle);
                let apply = edit(true);
                add.connect_clicked(self.handler(move |app, _: gtk::Button| apply(app, NetworkEdit::AddForward)).into_fn());
                forwards.add(&fl!("forward-list"), &add);
                for (index, row) in fields.forwards.iter().enumerate() {
                    let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
                    // One width for TCP and UDP, so the fields of every rule stand in columns.
                    let protocol: gtk::Widget = if idle {
                        let apply = edit(false);
                        rows::dropdown(&["TCP", "UDP"], Some(usize::from(row.udp)), self.handler(move |app, protocol| {
                            apply(app, NetworkEdit::ForwardProtocol(index, protocol));
                        }))
                        .upcast()
                    } else {
                        rows::text(if row.udp { "UDP" } else { "TCP" }).upcast()
                    };
                    protocol.set_width_request(FORWARD_PROTOCOL_WIDTH);
                    line.append(&protocol);
                    let text = |value: &str, hint: &str, width: i32, make: fn(usize, String) -> NetworkEdit| -> gtk::Widget {
                        if idle {
                            let apply = edit(false);
                            rows::entry(value, Some(hint), width, self.handler(move |app, text| apply(app, make(index, text)))).upcast()
                        } else {
                            rows::text(value).upcast()
                        }
                    };
                    line.append(&text(&row.host_addr, "127.0.0.1", HOST_WIDTH, NetworkEdit::ForwardAddr));
                    line.append(&text(&row.host_port, &fl!("forward-host-port"), PORT_WIDTH, NetworkEdit::ForwardHostPort));
                    line.append(&gtk::Label::new(Some("->")));
                    line.append(&text(&row.guest_port, &fl!("forward-guest-port"), PORT_WIDTH, NetworkEdit::ForwardGuestPort));
                    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    spacer.set_hexpand(true);
                    line.append(&spacer);
                    let remove = line_tool("edit-delete-symbolic", &fl!("forward-remove"));
                    remove.set_sensitive(idle);
                    let apply = edit(true);
                    remove.connect_clicked(self.handler(move |app, _: gtk::Button| apply(app, NetworkEdit::RemoveForward(index))).into_fn());
                    line.append(&remove);
                    forwards.add_widget(&line);
                }
                cards.push(adapter);
                cards.push(connection);
                cards.push(forwards);
                return cards;
            }
            Mode::Internal => {
                connection.add(&fl!("field-internal"), &field(&fields.internal, free, "", ADDRESS_WIDTH, NetworkEdit::Internal));
            }
            Mode::Tunnel => {
                connection.add(
                    &fl!("field-tunnel-port"),
                    &field(&fields.tunnel_port, free, "", TUNNEL_PORT_WIDTH, NetworkEdit::TunnelPort),
                );
                connection.add(
                    &fl!("field-tunnel-remote"),
                    &field(&fields.tunnel_remote, free, "HOST:PORT", ADDRESS_WIDTH, NetworkEdit::TunnelRemote),
                );
            }
            Mode::Bridge => {
                let choice = qvirt_ui::bridges::choice(self.model.borrow().bridges.as_ref(), &fields.bridge);
                let control: gtk::Widget = if free && !choice.names.is_empty() {
                    // Built anew: the problem under it and the list follow the bridge chosen.
                    let apply = edit(true);
                    let names = choice.names.clone();
                    rows::dropdown(&choice.names, choice.selected, self.handler(move |app, index: usize| {
                        apply(app, NetworkEdit::Bridge(names.get(index).cloned().unwrap_or_default()));
                    }))
                    .upcast()
                } else {
                    rows::text(&fields.bridge).upcast()
                };
                connection.add_described(&fl!("field-bridge"), Some(&fl!("bridge-wifi-hint")), &control);
                if let Some(problem) = choice.problem {
                    let line = gtk::Label::builder()
                        .label(problem)
                        .xalign(0.0)
                        .wrap(true)
                        .wrap_mode(pango::WrapMode::WordChar)
                        .build();
                    connection.add_widget(&line);
                }
                if choice.help {
                    let link = gtk::LinkButton::with_label(qvirt_ui::bridges::help_url(), &fl!("bridge-help"));
                    link.set_halign(gtk::Align::End);
                    connection.add_widget(&link);
                }
            }
            Mode::None => {}
        }
        cards.push(adapter);
        cards.push(connection);
        cards
    }

    /// Reads the host's bridges for the cards' editors; the details follow when they come.
    pub(super) fn load_bridges(self: &Rc<Self>) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            match daemon::call(&manager, |manager| async move { manager.host_bridges().await }).await {
                Ok(bridges) => {
                    let changed = app.model.borrow().bridges.as_ref() != Some(&bridges);
                    app.model.borrow_mut().bridges = Some(bridges);
                    if changed && app.section() == Section::Hardware {
                        app.rebuild_device_details();
                    }
                }
                // An older daemon, or none: the editor offers the card's own bridge alone.
                Err(error) => tracing::debug!("the host's bridges not read: {error}"),
            }
        });
    }
}
