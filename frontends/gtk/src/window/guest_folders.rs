// SPDX-License-Identifier: GPL-3.0-only

//! A machine's shared folders in its Windows guest, as in the WMDE window: the card of a folder's
//! page that says which drive the folder is there, with the button that connects them, and the
//! questions to the daemon while such a page is shown. When to ask is `Watch`'s to say.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use qvirt_lib::State;
use qvirt_lib::windows::{GuestFolders, WINFSP_LICENSE, WINFSP_LINK, WINFSP_NOTICE};
use qvirt_ui::fl;
use qvirt_ui::guest_folders::{INTERVAL, Next};
use qvirt_ui::sections::Section;
use qvirt_ui::settings::Device;
use qvirt_ui::text::WindowsFolder;

use super::rows::{self, Card};
use super::{App, SPACE_XS, SPACE_XXXS, WARNING_CLASS};
use crate::daemon;

/// The card of a Windows guest on a folder's page; it is built once, so that an answer that comes
/// every few seconds takes neither the focus nor a selected text.
pub(super) struct WindowsCard {
    pub(super) card: Card,
    state: gtk::Label,
    connect: gtk::Button,
}

impl WindowsCard {
    pub(super) fn sync(&self, folder: &WindowsFolder) {
        self.state.set_text(&folder.line);
        if folder.problem {
            self.state.add_css_class(WARNING_CLASS);
        } else {
            self.state.remove_css_class(WARNING_CLASS);
        }
        self.connect.set_sensitive(folder.connect);
    }
}

impl App {
    pub(super) fn windows_card(self: &Rc<Self>) -> WindowsCard {
        let card = Card::new(Some(&fl!("group-folder-windows")));
        let words = |text: &str| {
            let label = gtk::Label::builder().label(text).xalign(0.0).wrap(true).build();
            rows::break_anywhere(&label);
            label
        };
        let state = words("");
        state.set_selectable(true);
        let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
        lines.set_hexpand(true);
        lines.append(&words(&fl!("field-folder-state")));
        lines.append(&state);
        let connect = gtk::Button::with_label(&fl!("folders-connect"));
        connect.set_valign(gtk::Align::Center);
        self.on_click(&connect, Self::connect_folders);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        row.append(&lines);
        row.append(&connect);
        card.add_widget(&row);
        card.add_widget(&words(&fl!("folders-connect-hint")));
        // WinFsp's licence asks for its notice and its link wherever it is offered.
        let winfsp = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
        winfsp.append(&words(&fl!("winfsp-installs", license = WINFSP_LICENSE)));
        winfsp.append(&words(WINFSP_NOTICE));
        let link = words("");
        link.set_markup(&format!("<a href=\"{WINFSP_LINK}\">{WINFSP_LINK}</a>"));
        winfsp.append(&link);
        card.add_widget(&winfsp);
        WindowsCard { card, state, connect }
    }

    /// Whether a folder's page is on the screen and its machine runs, for the questions about its
    /// guest. To be called whenever either may have changed.
    pub(super) fn watch_guest_folders(self: &Rc<Self>) {
        let shown = self.section() == Section::Hardware && matches!(self.shown_device(), Device::Folder(_));
        let (ask, changed) = {
            let mut model = self.model.borrow_mut();
            let machine = model
                .selected_machine()
                .filter(|_| shown)
                .map(|machine| (machine.uuid.clone(), machine.state() == Some(State::Running)));
            let before = model.guest_folders.answer().cloned();
            let ask = model.guest_folders.show(machine.as_ref().map(|(uuid, running)| (uuid.as_str(), *running)));
            (ask, model.guest_folders.answer() != before.as_ref())
        };
        if ask {
            self.ask_guest_folders();
        }
        if changed {
            self.sync_folder_page();
        }
    }

    /// `GuestFoldersChanged`: the folders of the machine `uuid` began to be connected, or ended.
    pub(super) fn guest_folders_changed(self: &Rc<Self>, uuid: &str) {
        let ask = self.model.borrow_mut().guest_folders.changed(uuid);
        if ask {
            self.ask_guest_folders();
        }
    }

    fn ask_guest_folders(self: &Rc<Self>) {
        let (Some(manager), Some(uuid)) = ({
            let model = self.model.borrow();
            (model.manager.clone(), model.guest_folders.machine().map(str::to_owned))
        }) else {
            return;
        };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let answer = daemon::call(&manager, move |manager| async move { manager.guest_folders(&asked).await }).await;
            app.guest_folders_answered(&uuid, answer);
        });
    }

    fn guest_folders_answered(self: &Rc<Self>, uuid: &str, answer: Result<GuestFolders, String>) {
        let next = self.model.borrow_mut().guest_folders.answered(uuid, answer);
        self.sync_folder_page();
        match next {
            Next::Ask => self.ask_guest_folders(),
            Next::Wait(turn) => {
                let weak = Rc::downgrade(self);
                glib::timeout_add_local_once(INTERVAL, move || {
                    let Some(app) = weak.upgrade() else { return };
                    let ask = app.model.borrow_mut().guest_folders.again(turn);
                    if ask {
                        app.ask_guest_folders();
                    }
                });
            }
            Next::Nothing => {}
        }
    }

    /// `ConnectFolders` of the shown machine. It answers in minutes: nothing in the window waits
    /// for it, and the daemon goes on with it when the page or the window is gone. Its refusal is
    /// the error message, wherever the window is by then.
    fn connect_folders(self: &Rc<Self>) {
        let (Some(manager), Some(uuid)) = ({
            let model = self.model.borrow();
            (model.manager.clone(), model.guest_folders.machine().map(str::to_owned))
        }) else {
            return;
        };
        self.model.borrow_mut().guest_folders.connecting();
        self.sync_folder_page();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let connected = daemon::call(&manager, move |manager| async move { manager.connect_folders(&asked).await }).await;
            match connected {
                // The same as the next question would bring, only sooner: a slow guest answers one
                // for seconds.
                Ok(guest) => app.guest_folders_answered(&uuid, Ok(guest)),
                // A refusal has no signal.
                Err(error) => {
                    app.guest_folders_changed(&uuid);
                    app.show_error(error);
                }
            }
        });
    }
}
