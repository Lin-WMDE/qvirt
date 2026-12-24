// SPDX-License-Identifier: GPL-3.0-only

//! A machine's shared folders, as in the WMDE window: a folder's page in the Hardware section,
//! which edits the form that section shares with Settings, how the folders stand while the window
//! is open, and the message when a running machine loses one.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use qvirt_lib::State;
use qvirt_lib::folder::FolderInfo;
use qvirt_ui::settings::{Device, FolderEdit, SettingsForm};
use qvirt_ui::{fl, text};

use super::guest_folders::WindowsCard;
use super::message::Kind;
use super::rows::{self, Card};
use super::settings::IntoFn;
use super::{App, SPACE_XS, SPACE_XXS, SPACE_XXXS, WARNING_CLASS, line_tool};
use crate::daemon;

/// The width of the field of a folder's name in the guest.
const NAME_WIDTH: i32 = 160;

/// What of a folder's page follows its fields and the machine without the page built anew, which
/// would take the focus from the field being typed in.
pub(super) struct FolderPage {
    /// How the folder stands, in the colour of a warning when something is wrong with it.
    state: gtk::Label,
    /// The card for the guest: the commands of a Linux one and who in it writes the folder, or
    /// the drive in a Windows one. Hidden for a name that is no Linux guest's yet.
    pub(super) guest: gtk::Box,
    /// The card in `guest` while it is a Windows guest's.
    windows: Option<WindowsCard>,
    /// What the card in `guest` says while it is a Linux one's: the commands, and who writes the
    /// folder. It is built anew only when that changes, for the texts in it are there to be selected.
    linux: Option<(Vec<(String, String)>, String)>,
}

impl App {
    /// A folder's card: its directory, its name in the guest, whether the guest only reads it and
    /// how it stands. The card for the guest comes with [`App::sync_folder_page`].
    pub(super) fn folder_cards(self: &Rc<Self>, settings: &SettingsForm, index: usize, free: bool) -> Vec<Card> {
        let Some(folder) = settings.folders.get(index) else {
            return Vec::new();
        };
        let card = Card::new(Some(&fl!("group-folder")));
        let path = rows::text(&folder.path);
        rows::break_anywhere(&path);
        if free {
            // The path above its button, as a drive's image: in one row they do not fit a column.
            let column = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
            column.set_halign(gtk::Align::End);
            column.append(&path);
            let choose = gtk::Button::with_label(&fl!("choose-iso"));
            choose.set_halign(gtk::Align::End);
            let uuid = settings.uuid.clone();
            choose.connect_clicked(
                self.handler(move |app, _: gtk::Button| {
                    let target = Rc::clone(app);
                    let uuid = uuid.clone();
                    app.choose_directory(fl!("choose-folder-title"), move |path| {
                        if target.form_is(&uuid) {
                            target.device_edit(|settings| settings.edit_folder(index, FolderEdit::Path(path)), true);
                        }
                    });
                })
                .into_fn(),
            );
            column.append(&choose);
            card.add_path(&fl!("field-folder-path"), &column);
            card.add(
                &fl!("field-folder-name"),
                &rows::entry(
                    &folder.tag,
                    None,
                    NAME_WIDTH,
                    self.handler(move |app, tag| app.device_edit(|settings| settings.edit_folder(index, FolderEdit::Tag(tag)), false)),
                ),
            );
            card.add(
                &fl!("field-read-only"),
                &rows::switch(
                    folder.read_only,
                    self.handler(move |app, on| app.device_edit(|settings| settings.edit_folder(index, FolderEdit::ReadOnly(on)), false)),
                ),
            );
        } else {
            card.add_path(&fl!("field-folder-path"), &path);
            card.add(&fl!("field-folder-name"), &rows::text(&folder.tag));
            card.add(&fl!("field-read-only"), &rows::text(&rows::on_off(folder.read_only)));
        }

        // Under its name, not at the right: with something wrong it is a sentence or two.
        let state = gtk::Label::builder().xalign(0.0).wrap(true).selectable(true).build();
        let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
        lines.append(&gtk::Label::builder().label(fl!("field-folder-state")).xalign(0.0).build());
        lines.append(&state);
        card.add_widget(&lines);

        let guest = gtk::Box::new(gtk::Orientation::Vertical, 0);
        *self.hardware_page.folder.borrow_mut() = Some(FolderPage { state, guest, windows: None, linux: None });
        vec![card]
    }

    /// The shown folder's state and its card for the guest, as the form is now.
    pub(super) fn sync_folder_page(self: &Rc<Self>) {
        let model = self.model.borrow();
        let mut page = self.hardware_page.folder.borrow_mut();
        let (Some(page), Some(settings), Device::Folder(index)) = (page.as_mut(), model.settings.as_ref(), self.shown_device()) else {
            return;
        };
        let Some(folder) = settings.folders.get(index) else { return };
        let state = settings.folder_state(index);
        page.state.set_text(&text::folder_state(state));
        if text::folder_problem(state).is_some() {
            page.state.add_css_class(WARNING_CLASS);
        } else {
            page.state.remove_css_class(WARNING_CLASS);
        }

        let os = model.selected_machine().map(|machine| machine.os.as_str()).unwrap_or_default();
        let windows = model.guest_folders.is_windows(os);
        let linux = (!windows).then(|| (text::folder_commands(os, &folder.tag), text::folder_access(folder.read_only)));
        if windows != page.windows.is_some() || linux != page.linux {
            while let Some(child) = page.guest.first_child() {
                page.guest.remove(&child);
            }
            page.windows = None;
            page.linux.clone_from(&linux);
        } else if !windows {
            return;
        }
        let Some((commands, access)) = linux else {
            let card = page.windows.get_or_insert_with(|| {
                let card = self.windows_card();
                page.guest.append(&card.card.root);
                card
            });
            card.sync(&text::windows_folder(model.guest_folders.answer(), &folder.tag));
            page.guest.set_visible(true);
            return;
        };
        page.guest.set_visible(!commands.is_empty());
        if commands.is_empty() {
            return;
        }
        let card = Card::new(Some(&fl!("group-folder-guest")));
        for (name, command) in commands {
            let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
            lines.set_hexpand(true);
            lines.append(&gtk::Label::builder().label(name).xalign(0.0).build());
            let words = gtk::Label::builder()
                .label(&command)
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .css_classes(["monospace"])
                .build();
            rows::break_anywhere(&words);
            lines.append(&words);
            let copy = line_tool("edit-copy-symbolic", &fl!("copy"));
            copy.set_valign(gtk::Align::Center);
            copy.connect_clicked(move |button| button.clipboard().set_text(&command));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
            line.append(&lines);
            line.append(&copy);
            card.add_widget(&line);
        }
        card.add_widget(&gtk::Label::builder().label(access).xalign(0.0).wrap(true).build());
        page.guest.append(&card.root);
    }

    /// How the folders of the machine `uuid` stand now, under fields someone may be editing.
    pub(super) fn follow_folder_states(self: &Rc<Self>, uuid: &str, folders: &[FolderInfo]) {
        let states = |settings: &SettingsForm| (0..settings.folders.len()).map(|index| settings.folder_state(index)).collect::<Vec<_>>();
        let changed = {
            let mut model = self.model.borrow_mut();
            let Some(settings) = model.settings.as_mut().filter(|settings| settings.uuid == uuid) else { return };
            let before = states(settings);
            settings.follow_folders(folders);
            before != states(settings)
        };
        if changed {
            self.rebuild_device_list();
            self.sync_device_head();
            self.sync_folder_page();
        }
    }

    /// `FoldersChanged`: the machine `uuid`, selected or not, lost a shared folder. The pages
    /// that show it follow, and a message says what to do.
    pub(super) fn folders_changed(self: &Rc<Self>, uuid: String) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let folders = match daemon::call(&manager, move |manager| async move { manager.machine_folders(&asked).await }).await {
                Ok(folders) => folders,
                // The machine was deleted meanwhile, or the daemon is gone.
                Err(error) => {
                    tracing::warn!("the shared folders of machine {uuid} not read: {error}");
                    return;
                }
            };
            app.follow_folder_states(&uuid, &folders);
            // No text for a machine that stopped meanwhile.
            let lost = {
                let model = app.model.borrow();
                let machine = model.machines.iter().find(|machine| machine.uuid == uuid);
                machine.and_then(|machine| text::folders_lost(&machine.name, &folders))
            };
            if app.model.borrow().selected.as_ref() == Some(&uuid) {
                app.model.borrow_mut().folders = Some(folders);
                app.sync_overview();
            }
            if let Some(lost) = lost {
                app.show_folders_lost(uuid, &lost);
            }
        });
    }

    /// The message of the shared folders the machine `uuid` lost; a newer one takes the open
    /// message's text.
    fn show_folders_lost(self: &Rc<Self>, uuid: String, lost: &str) {
        if let Some((of, text)) = &mut self.model.borrow_mut().dialogs.folders_lost {
            *of = uuid;
            text.set_text(lost);
            return;
        }
        self.release_keyboard();
        let app = Rc::clone(self);
        let text = self.message(&fl!("folder-lost-title"), lost, (&fl!("ok"), Kind::Suggested), None, move |_| {
            app.model.borrow_mut().dialogs.folders_lost = None;
        });
        self.model.borrow_mut().dialogs.folders_lost = Some((uuid, text));
    }

    /// The message goes once its machine has no QEMU: what it advises is done.
    pub(super) fn close_folders_lost(&self) {
        let ended = {
            let model = self.model.borrow();
            let alive = |uuid: &str| model.machines.iter().any(|machine| machine.uuid == uuid && machine.state().is_some_and(State::alive));
            model.dialogs.folders_lost.as_ref().filter(|(uuid, _)| !alive(uuid)).map(|(_, text)| text.clone())
        };
        if let Some(window) = ended.and_then(|text| text.root()).and_downcast::<gtk::Window>() {
            window.close();
        }
    }
}
