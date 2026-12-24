// SPDX-License-Identifier: GPL-3.0-only

//! The USB devices of the host for a machine, as in the WMDE window: the two cards of the page
//! "USB" in the Hardware section, and the calls that page and a screen window's menu make. What
//! both say is `qvirt_ui::usb`'s. Giving a device is no edit of the form: it is done at once,
//! whatever the machine's state, and nothing in the window waits for it, as a password window may
//! stand meanwhile.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use qvirt_lib::is_by_user;
use qvirt_ui::fl;
use qvirt_ui::settings::Device;
use qvirt_ui::usb::{Devices, Line, Request};

use super::rows::Card;
use super::settings::restore_scroll;
use super::{App, SPACE_M, SPACE_XS, SPACE_XXXS, WARNING_CLASS, snapshots};
use crate::daemon;

/// The devices of one machine as the window read them last.
pub(super) struct UsbRead {
    /// Which reading it was: an earlier one may answer later.
    number: u64,
    /// None when the daemon did not say, as an older one does not.
    pub(super) devices: Option<Devices>,
}

/// The cards of the host's devices on the page "USB", under the controller's card.
pub(super) struct UsbCards {
    pub(super) root: gtk::Box,
    /// What the cards were built for: they are built anew only when that changes, so that a signal
    /// about another device takes no focus.
    shown: Option<Shown>,
}

#[derive(PartialEq)]
struct Shown {
    /// The machine the buttons are for.
    uuid: String,
    given: Vec<Line>,
    offered: Vec<Line>,
    full: bool,
}

impl UsbCards {
    pub(super) fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
        root.set_visible(false);
        Self { root, shown: None }
    }
}

impl App {
    /// Reads the devices for the selected machine and for those of the screen windows.
    pub(super) fn read_usb(self: &Rc<Self>) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let mut shown: Vec<String> = self.model.borrow().selected.iter().cloned().collect();
        shown.extend(self.windows.borrow().iter().map(|window| window.console.uuid.clone()));
        shown.sort_unstable();
        shown.dedup();
        let number = self.usb_readings.get() + 1;
        self.usb_readings.set(number);
        for uuid in shown {
            let app = Rc::clone(self);
            let manager = manager.clone();
            glib::spawn_future_local(async move {
                let asked = uuid.clone();
                let read = daemon::call(&manager, move |manager| async move {
                    let (host, machine) = (manager.host_usb().await?, manager.machine_usb(&asked).await?);
                    Ok(Devices::new(host, machine, &manager.machine_details(&asked).await?))
                });
                let devices = match read.await {
                    Ok(devices) => Some(devices),
                    // A machine just gone, or an older daemon: there is no menu and no cards then.
                    Err(error) => {
                        tracing::debug!("the USB devices of {uuid} not read: {error}");
                        None
                    }
                };
                app.usb_read(uuid, UsbRead { number, devices });
            });
        }
    }

    fn usb_read(self: &Rc<Self>, uuid: String, read: UsbRead) {
        {
            let mut model = self.model.borrow_mut();
            if model.usb.get(&uuid).is_some_and(|last| last.number > read.number) {
                return;
            }
            model.usb.insert(uuid, read);
        }
        self.sync_window_menus();
        self.sync_usb_cards();
    }

    /// The line `line` of the menu of a screen window of the machine `uuid` was chosen.
    pub(super) fn choose_usb(self: &Rc<Self>, uuid: String, line: u64) {
        let request = self.model.borrow().usb.get(&uuid).and_then(|read| read.devices.as_ref()).and_then(|devices| devices.request(line));
        if let Some(request) = request {
            self.change_usb(uuid, request);
        }
    }

    /// Gives the machine `uuid` a device or takes one away; a refusal is the error message,
    /// wherever the window is by then, but for a password window the user closed. The daemon's
    /// `UsbChanged` brings what came of it.
    fn change_usb(self: &Rc<Self>, uuid: String, request: Request) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let changed = daemon::call(&manager, move |manager| async move {
                let changed = match request {
                    Request::Attach { port } => manager.attach_usb(&uuid, &port).await,
                    Request::Detach { port, id } => manager.detach_usb(&uuid, &port, &id).await,
                };
                if changed.as_ref().is_err_and(is_by_user) { Ok(()) } else { changed }
            });
            if let Err(error) = changed.await {
                app.show_error(error);
            }
        });
    }

    /// The cards of the page "USB", while it is shown, as the devices are now: those the machine
    /// is given, and those plugged into the host it can be given.
    pub(super) fn sync_usb_cards(self: &Rc<Self>) {
        if self.shown_device() != Device::Usb {
            return;
        }
        let mut cards = self.hardware_page.usb.borrow_mut();
        let Some(cards) = cards.as_mut() else { return };
        let now = {
            let model = self.model.borrow();
            let Some(uuid) = model.settings.as_ref().map(|settings| settings.uuid.clone()) else { return };
            let devices = model.usb.get(&uuid).and_then(|read| read.devices.as_ref());
            devices.map(|devices| Shown { uuid, given: devices.given(), offered: devices.offered(&model.machines), full: devices.full() })
        };
        if cards.shown == now {
            return;
        }
        // The focus of a button that goes is a row's nearby, and the page would scroll to it.
        let scroll = &self.hardware_page.scroll;
        restore_scroll(scroll, scroll.vadjustment().value());
        while let Some(child) = cards.root.first_child() {
            cards.root.remove(&child);
        }
        cards.root.set_visible(now.is_some());
        if let Some(now) = &now {
            let given = Card::new(Some(&fl!("group-usb-given")));
            for line in &now.given {
                given.add_widget(&self.usb_row(&now.uuid, line, &fl!("device-remove")));
            }
            given.add_widget(&words(&if now.given.is_empty() { fl!("usb-given-none") } else { fl!("usb-given-hint") }));
            cards.root.append(&given.root);
            let offered = Card::new(Some(&fl!("group-usb-offered")));
            if now.full {
                offered.add_widget(&words(&fl!("usb-full")));
            } else if now.offered.is_empty() {
                offered.add_widget(&words(&fl!("usb-none")));
            }
            for line in &now.offered {
                offered.add_widget(&self.usb_row(&now.uuid, line, &fl!("usb-connect")));
            }
            cards.root.append(&offered.root);
        }
        cards.shown = now;
    }

    /// A device's row: its name, which one it is, how it stands or what giving it does, and the
    /// button `button`, gray while it can do nothing.
    fn usb_row(self: &Rc<Self>, uuid: &str, line: &Line, button: &str) -> gtk::Box {
        let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
        lines.set_hexpand(true);
        lines.append(&words(&line.name));
        lines.append(&words(&line.place));
        if !line.detail.is_empty() {
            let detail = words(&line.detail);
            if line.warning {
                detail.add_css_class(WARNING_CLASS);
            }
            lines.append(&detail);
        }
        let button = gtk::Button::builder().label(button).valign(gtk::Align::Center).sensitive(line.request.is_some()).build();
        if let Some(request) = line.request.clone() {
            let uuid = uuid.to_owned();
            self.on_click(&button, move |app| app.change_usb(uuid.clone(), request.clone()));
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        row.append(&lines);
        row.append(&button);
        row
    }
}

fn words(text: &str) -> gtk::Label {
    let label = snapshots::words();
    label.set_text(text);
    label
}
