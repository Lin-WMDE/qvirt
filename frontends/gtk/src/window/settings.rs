// SPDX-License-Identifier: GPL-3.0-only

//! The Settings section, as in the WMDE window: that the machine exists rather than what it has,
//! in four cards in two columns - the general, the clock and the guest agent on the left, the
//! boot and its order on the right, one under the other when the window is narrow. It edits one
//! form with the Hardware section, `qvirt_ui::settings::SettingsForm`, and shares its bar of
//! changes. What the machine's state does not let change is words, with a line above saying why.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};

use qvirt_lib::boot::BootDevice;
use qvirt_lib::folder::FolderInfo;
use qvirt_lib::hardware::Board;
use qvirt_lib::network::NetworkInfo;
use qvirt_lib::storage::Storage;
use qvirt_lib::{MachineChanges, MachineDetails, State};
use qvirt_ui::fields::{HardwareField, Part};
use qvirt_ui::settings::{BootEdit, Device, Invalid, SettingsForm};
use qvirt_ui::{fl, names, text};

use super::rows::{self, Card};
use super::{App, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, SPACE_XXXS, line_tool, machine_image, margins, theme_image};
use crate::daemon;

/// The width a column of cards takes before the two stand one under the other.
const SETTINGS_COLUMN: i32 = 380;
/// The width of the icon popup and of the name and group fields.
const ICON_POPUP_WIDTH: i32 = 300;
const FIELD_WIDTH: i32 = 200;

/// The bar of changes under the Settings and the Hardware sections: from the first edit and while
/// `UpdateMachine` is under way, words for what is wrong or that there are unsaved changes, and
/// Cancel and Apply.
pub(super) struct ChangesBar {
    pub(super) root: gtk::Box,
    words: gtk::Label,
    cancel: gtk::Button,
    apply: gtk::Button,
}

impl ChangesBar {
    pub(super) fn new() -> Self {
        let words = gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).build();
        let cancel = gtk::Button::with_label(&fl!("cancel"));
        let apply = gtk::Button::with_label(&fl!("apply"));
        // Added, not set in the builder, where it would replace the button's `text-button` class.
        apply.add_css_class("suggested-action");
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        margins(&inner, SPACE_S, SPACE_M);
        inner.append(&words);
        inner.append(&cancel);
        inner.append(&apply);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&inner);
        root.set_visible(false);
        Self { root, words, cancel, apply }
    }

    /// The bar on WMDE's layer one step up, in place of the line over it.
    pub(super) fn on_layer(&self) {
        if let Some(line) = self.root.first_child() {
            line.set_visible(false);
        }
        self.root.add_css_class(super::LAYER_CLASS);
    }
}

pub(super) struct SettingsPage {
    /// The page with its bar under it.
    pub(super) root: gtk::Box,
    /// `loading` or `page`.
    stack: gtk::Stack,
    scroll: gtk::ScrolledWindow,
    /// The cards, built anew when the form or what may change does.
    content: gtk::Box,
    /// The boot order's card, built anew with every change of the order.
    boot_order: gtk::Box,
    /// The machine's icon before its name.
    icon: gtk::MenuButton,
    agent_state: gtk::Label,
    pub(super) bar: ChangesBar,
}

impl SettingsPage {
    pub(super) fn new() -> Self {
        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
        margins(&content, SPACE_M, SPACE_M);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&content)
            .build();
        let loading = gtk::Label::builder().label(fl!("loading")).xalign(0.0).valign(gtk::Align::Start).build();
        margins(&loading, SPACE_M, SPACE_M);
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&scroll, Some("page"));
        let bar = ChangesBar::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&stack);
        root.append(&bar.root);
        Self {
            root,
            stack,
            scroll,
            content,
            boot_order: gtk::Box::new(gtk::Orientation::Vertical, 0),
            icon: gtk::MenuButton::new(),
            agent_state: gtk::Label::new(None),
            bar,
        }
    }
}

/// What the Settings and Hardware pages were last built for: the machine, its state, and whether
/// `UpdateMachine` was under way. A change of any rebuilds them; edits alone do not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Built {
    uuid: String,
    state: Option<State>,
    busy: bool,
}

impl App {
    pub(super) fn connect_settings(self: &Rc<Self>) {
        for bar in [&self.settings_page.bar, &self.hardware_page.bar] {
            self.on_click(&bar.cancel, Self::settings_reset);
            self.on_click(&bar.apply, Self::settings_apply);
        }
    }

    /// A closure for a control: `act` gets the window and what the control gives.
    pub(super) fn handler<T: 'static>(self: &Rc<Self>, act: impl Fn(&Rc<Self>, T) + 'static) -> impl Fn(T) + 'static {
        let weak = Rc::downgrade(self);
        move |value| {
            if let Some(app) = weak.upgrade() {
                act(&app, value);
            }
        }
    }

    /// An edit of the form; the bars follow it.
    pub(super) fn edit(&self, edit: impl FnOnce(&mut SettingsForm)) {
        if let Some(settings) = self.model.borrow_mut().settings.as_mut() {
            edit(settings);
        }
        self.sync_bars();
    }

    /// New details of the selected machine: the fields follow the machine unless someone is
    /// editing them; how its shared folders stand follows it even then. Details that say what
    /// the pages show leave them as they are: they come a moment after a section is opened, and
    /// a row or a button built anew then would lose the click that is on it.
    pub(super) fn follow_form(
        self: &Rc<Self>,
        uuid: &str,
        details: &MachineDetails,
        networks: &[NetworkInfo],
        storage: &Storage,
        folders: &[FolderInfo],
    ) {
        let keep = self
            .model
            .borrow()
            .settings
            .as_ref()
            .is_some_and(|settings| settings.uuid == uuid && (settings.busy || settings.dirty()));
        if keep {
            self.follow_folder_states(uuid, folders);
            return;
        }
        let (name, icon) = self
            .model
            .borrow()
            .selected_machine()
            .map(|machine| (machine.name.clone(), machine.icon.clone()))
            .unwrap_or_default();
        let form = SettingsForm::new(uuid.to_owned(), name, icon, details, networks, storage, folders);
        {
            let mut model = self.model.borrow_mut();
            if !model.settings.as_ref().is_some_and(|shown| form.reads_as(shown)) {
                model.built = None;
            }
            model.settings = Some(form);
        }
        self.sync_form_pages();
    }

    /// Rebuilds the Settings and Hardware pages when the machine, its state or the call under
    /// way changed since they were built; otherwise only the bars follow.
    pub(super) fn sync_form_pages(self: &Rc<Self>) {
        let now = {
            let model = self.model.borrow();
            model.settings.as_ref().and_then(|settings| {
                model.selected_machine().filter(|machine| machine.uuid == settings.uuid).map(|machine| Built {
                    uuid: machine.uuid.clone(),
                    state: machine.state(),
                    busy: settings.busy,
                })
            })
        };
        if now.is_some() && now != self.model.borrow().built {
            self.model.borrow_mut().built.clone_from(&now);
            self.rebuild_settings();
            self.rebuild_hardware();
        }
        let shown = if now.is_some() { "page" } else { "loading" };
        self.settings_page.stack.set_visible_child_name(shown);
        self.hardware_page.stack.set_visible_child_name(shown);
        self.watch_guest_folders();
        self.sync_bars();
    }

    /// The fields back to the machine.
    fn settings_reset(self: &Rc<Self>) {
        if let Some(settings) = self.model.borrow_mut().settings.as_mut() {
            settings.reset();
        }
        self.model.borrow_mut().built = None;
        self.sync_form_pages();
    }

    /// `UpdateMachine` with what differs from the machine. Applied, the fields start over from
    /// the machine as it is now; refused, they stay as typed, to be put right.
    fn settings_apply(self: &Rc<Self>) {
        let (uuid, changes) = {
            let mut model = self.model.borrow_mut();
            let Some(settings) = model.settings.as_mut() else { return };
            let Ok(changes) = settings.changes() else { return };
            if settings.busy || changes == MachineChanges::default() {
                return;
            }
            settings.busy = true;
            (settings.uuid.clone(), changes)
        };
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        self.sync_form_pages();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let applied = daemon::call(&manager, move |manager| async move { manager.update_machine(&asked, changes).await }).await;
            // Another machine's fields, chosen meanwhile, are not this answer's.
            let ours = app.model.borrow().settings.as_ref().is_some_and(|settings| settings.uuid == uuid);
            match applied {
                Ok(()) if !ours => {}
                Ok(()) => {
                    app.model.borrow_mut().settings = None;
                    app.model.borrow_mut().built = None;
                    // Loading, without the bar, until the machine's new details come.
                    app.sync_form_pages();
                    app.load_details();
                }
                Err(error) => {
                    if let Some(settings) = app.model.borrow_mut().settings.as_mut().filter(|settings| settings.uuid == uuid) {
                        settings.busy = false;
                    }
                    app.sync_form_pages();
                    app.show_error(error);
                }
            }
        });
    }

    /// Both bars: shown from the first edit and while the call is under way; the words for what
    /// is wrong, Apply while the fields hold together and something differs.
    pub(super) fn sync_bars(&self) {
        let model = self.model.borrow();
        let Some(settings) = model.settings.as_ref() else {
            for bar in [&self.settings_page.bar, &self.hardware_page.bar] {
                bar.root.set_visible(false);
            }
            return;
        };
        let shown = settings.dirty() || settings.busy;
        let changes = settings.changes();
        let words = match &changes {
            Err(Invalid::Shrink) => fl!("settings-disk-shrink"),
            Err(Invalid::Group) => fl!("settings-group-bad"),
            Err(Invalid::Conflict(conflict)) => names::conflict(*conflict),
            Err(Invalid::Network) => fl!("settings-network-bad"),
            Err(Invalid::Storage) => fl!("settings-storage-bad"),
            Err(Invalid::Boot) => fl!("settings-boot-bad"),
            Err(Invalid::Folder) => fl!("settings-folder-bad"),
            Err(Invalid::Number) | Ok(_) => fl!("settings-unsaved"),
        };
        let idle = !settings.busy;
        let can_apply = idle && changes.is_ok_and(|changes| changes != MachineChanges::default());
        for bar in [&self.settings_page.bar, &self.hardware_page.bar] {
            bar.root.set_visible(shown);
            bar.words.set_text(&words);
            bar.cancel.set_sensitive(idle);
            bar.apply.set_sensitive(can_apply);
        }
    }

    /// The Settings page anew from the form, where its scroll was.
    #[allow(clippy::too_many_lines)] // one form, field after field
    fn rebuild_settings(self: &Rc<Self>) {
        let page = &self.settings_page;
        let scrolled = page.scroll.vadjustment().value();
        // The widgets the page keeps leave the cards they were in before those go.
        for kept in [page.icon.upcast_ref::<gtk::Widget>(), page.agent_state.upcast_ref(), page.boot_order.upcast_ref()] {
            if let Some(parent) = kept.parent().and_downcast::<gtk::Box>() {
                parent.remove(kept);
            }
        }
        while let Some(child) = page.content.first_child() {
            page.content.remove(&child);
        }
        let (machine, settings_icon, settings_name, settings_group, hardware, sync_time, agent_shutdown, busy) = {
            let model = self.model.borrow();
            let (Some(machine), Some(settings)) = (model.selected_machine().cloned(), model.settings.as_ref()) else {
                return;
            };
            (
                machine,
                settings.icon.clone(),
                settings.name.clone(),
                settings.group.clone(),
                settings.hardware,
                settings.agent.sync_time,
                settings.agent.shutdown,
                settings.busy,
            )
        };
        let state = machine.state();
        let alive = state.is_some_and(State::alive);
        let saved = state == Some(State::Saved);
        let idle = !busy;
        let hardware_free = idle && !alive && !saved;
        if let Some(hint) = state_hint(alive, saved) {
            page.content.append(&hint);
        }

        // The general card: the icon before the name, the group, the system.
        let general = Card::new(Some(&fl!("group-general")));
        let name_line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        self.build_icon_button(&settings_icon, idle);
        name_line.append(&page.icon);
        if idle {
            name_line.append(&rows::entry(
                &settings_name,
                None,
                FIELD_WIDTH,
                self.handler(|app, name| app.edit(|settings| settings.name = name)),
            ));
        } else {
            name_line.append(&rows::text(&settings_name));
        }
        general.add(&fl!("field-name"), &name_line);
        if idle {
            general.add(
                &fl!("field-group"),
                &rows::entry(
                    &settings_group,
                    Some(&fl!("no-group")),
                    FIELD_WIDTH,
                    self.handler(|app, group| app.edit(|settings| settings.group = group)),
                ),
            );
        } else {
            general.add(&fl!("field-group"), &rows::text(&settings_group));
        }
        general.add(&fl!("field-os"), &rows::text(&text::os_name(&machine.os)));

        let on_hardware: Option<Rc<dyn Fn(HardwareField)>> = hardware_free.then(|| {
            let changed: Rc<dyn Fn(HardwareField)> =
                Rc::new(self.handler(|app, field: HardwareField| app.edit(|settings| field.apply(&mut settings.hardware))));
            changed
        });
        let board = hardware.board;
        let boot = Card::new(Some(&fl!("group-boot")));
        if board == Board::Generic {
            rows::hardware_item(&boot, Part::Firmware, hardware, on_hardware.as_ref());
            rows::hardware_item(&boot, Part::Hyperv, hardware, on_hardware.as_ref());
        } else {
            rows::board_rows(&boot, board);
        }

        // The agent's switches change in any state: they are not hardware.
        let agent_switch = |card: &Card, label: String, on: bool, set: fn(&mut SettingsForm, bool)| {
            if idle {
                card.add(&label, &rows::switch(on, self.handler(move |app, on| app.edit(|settings| set(settings, on)))));
            } else {
                card.add(&label, &rows::text(&rows::on_off(on)));
            }
        };
        let clock = Card::new(Some(&fl!("group-clock")));
        rows::hardware_item(&clock, Part::Clock, hardware, on_hardware.as_ref());
        agent_switch(&clock, fl!("field-sync-time"), sync_time, |settings, on| settings.agent.sync_time = on);

        let agent = Card::new(Some(&fl!("group-agent")));
        page.agent_state.set_xalign(1.0);
        agent.add(&fl!("field-agent-state"), &page.agent_state);
        agent_switch(&agent, fl!("field-agent-shutdown"), agent_shutdown, |settings, on| settings.agent.shutdown = on);
        self.sync_settings_agent();

        let column = |cards: Vec<gtk::Widget>| {
            let column = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
            column.set_width_request(SETTINGS_COLUMN);
            for card in cards {
                column.append(&card);
            }
            column
        };
        let hint = gtk::Label::builder()
            .label(fl!("settings-devices-hint"))
            .xalign(0.0)
            .wrap(true)
            .build();
        let right = if board == Board::Generic {
            self.rebuild_boot_order();
            column(vec![boot.root.upcast(), page.boot_order.clone().upcast(), hint.upcast()])
        } else {
            // A board starts its card and nothing else.
            column(vec![boot.root.upcast(), hint.upcast()])
        };
        let columns = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(2)
            .homogeneous(true)
            .column_spacing(u32::try_from(SPACE_M).unwrap_or_default())
            .row_spacing(u32::try_from(SPACE_M).unwrap_or_default())
            .build();
        columns.append(&column(vec![general.root.upcast(), clock.root.upcast(), agent.root.upcast()]));
        columns.append(&right);
        // The columns are no targets of their own: a click falls through to the fields.
        let mut child = columns.first_child();
        while let Some(widget) = child {
            widget.set_focusable(false);
            child = widget.next_sibling();
        }
        page.content.append(&columns);
        restore_scroll(&page.scroll, scrolled);
    }

    /// The machine's icon before its name; a click opens every icon it may wear, by group, the one
    /// it wears pressed.
    fn build_icon_button(self: &Rc<Self>, icon: &str, idle: bool) {
        let button = &self.settings_page.icon;
        button.set_child(Some(&machine_image(icon, 24)));
        button.set_tooltip_text(Some(&fl!("field-icon")));
        button.set_sensitive(idle);
        button.add_css_class("flat");
        let groups = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        groups.set_width_request(ICON_POPUP_WIDTH);
        let popover = gtk::Popover::new();
        for group in qvirt_lib::icons::Group::ALL {
            let heading = gtk::Label::builder().xalign(0.0).build();
            heading.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(&names::icon_group(group))));
            let flow = gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .min_children_per_line(6)
                .max_children_per_line(10)
                .column_spacing(u32::try_from(SPACE_XXXS).unwrap_or_default())
                .row_spacing(u32::try_from(SPACE_XXXS).unwrap_or_default())
                .build();
            for choice in qvirt_lib::icons::ICONS.iter().filter(|choice| choice.group == group) {
                let toggle = gtk::ToggleButton::builder()
                    .child(&machine_image(choice.name, 24))
                    .tooltip_text(names::icon_name(choice.name))
                    .active(icon == choice.name)
                    .css_classes(["flat"])
                    .build();
                let name = choice.name;
                let weak = Rc::downgrade(self);
                let shut = popover.clone();
                toggle.connect_clicked(move |_| {
                    let Some(app) = weak.upgrade() else { return };
                    shut.popdown();
                    app.edit(|settings| name.clone_into(&mut settings.icon));
                    app.settings_page.icon.set_child(Some(&machine_image(name, 24)));
                    app.rebuild_icon_popup();
                });
                flow.append(&toggle);
            }
            let group = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
            group.append(&heading);
            group.append(&flow);
            groups.append(&group);
        }
        popover.set_child(Some(&groups));
        button.set_popover(Some(&popover));
    }

    /// The icon popup anew, so that the icon chosen is the one pressed.
    fn rebuild_icon_popup(self: &Rc<Self>) {
        let (icon, idle) = {
            let model = self.model.borrow();
            let Some(settings) = model.settings.as_ref() else { return };
            (settings.icon.clone(), !settings.busy)
        };
        self.build_icon_button(&icon, idle);
    }

    /// The boot order of Settings: a row a device, first the ones the machine boots from in their
    /// order, then the rest; a check for whether it boots and Up and Down for its place. It
    /// changes only while the machine is stopped.
    pub(super) fn rebuild_boot_order(self: &Rc<Self>) {
        let holder = &self.settings_page.boot_order;
        while let Some(child) = holder.first_child() {
            holder.remove(&child);
        }
        let model = self.model.borrow();
        let (Some(machine), Some(settings)) = (model.selected_machine(), model.settings.as_ref()) else {
            return;
        };
        let free = !settings.busy && machine.state() == Some(State::Stopped);
        let rows = settings.boot_rows();
        let booting = rows.iter().filter(|(_, on)| *on).count();
        let card = Card::new(Some(&fl!("group-boot-order")));
        for (place, (device, on)) in rows.into_iter().enumerate() {
            let shown = match device {
                BootDevice::Disk(index) => Device::Disk(index),
                BootDevice::Cd(index) => Device::Cd(index),
                BootDevice::Network(index) => Device::Network(index),
            };
            // Inset in its row as WMDE insets it: 8 above and below, 16 at the sides.
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
            margins(&line, SPACE_XXS, SPACE_S);
            let check = gtk::CheckButton::builder().active(on).sensitive(free).build();
            check.connect_toggled(self.handler(move |app, check: gtk::CheckButton| app.boot_edit(BootEdit::Boot(device, check.is_active()))).into_fn());
            let icon = theme_image(text::device_icon(shown), 16);
            let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
            names.set_hexpand(true);
            names.append(&gtk::Label::builder().label(text::device_name(shown, settings)).xalign(0.0).build());
            let detail = gtk::Label::builder()
                .label(text::device_detail(settings, shown, model.drivers.as_ref()))
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            names.append(&detail);
            let up = line_tool("go-up-symbolic", &fl!("boot-up"));
            up.set_sensitive(free && on && place > 0);
            up.connect_clicked(self.handler(move |app, _: gtk::Button| app.boot_edit(BootEdit::Up(device))).into_fn());
            let down = line_tool("go-down-symbolic", &fl!("boot-down"));
            down.set_sensitive(free && on && place + 1 < booting);
            down.connect_clicked(self.handler(move |app, _: gtk::Button| app.boot_edit(BootEdit::Down(device))).into_fn());
            line.append(&check);
            line.append(&icon);
            line.append(&names);
            line.append(&up);
            line.append(&down);
            card.add_widget(&line);
        }
        holder.append(&card.root);
    }

    fn boot_edit(self: &Rc<Self>, edit: BootEdit) {
        self.edit(|settings| settings.edit_boot(edit));
        // The rows move: built anew after the click that moved them is done.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.rebuild_boot_order();
            }
        });
    }

    /// What the guest agent said last; the Settings section asks it once when it opens.
    pub(super) fn sync_settings_agent(&self) {
        let model = self.model.borrow();
        let Some(machine) = model.selected_machine() else { return };
        let alive = machine.state().is_some_and(State::alive);
        let words = match model.guest.info.as_ref().filter(|(of, _)| *of == machine.uuid) {
            _ if !alive => fl!("agent-off"),
            Some((_, guest)) if guest.agent => fl!("agent-answers", host = guest.hostname.clone()),
            Some(_) => fl!("agent-silent"),
            None => fl!("agent-unknown"),
        };
        self.settings_page.agent_state.set_text(&words);
    }
}

/// A handler of a widget's signal, which gives the widget itself.
pub(super) trait IntoFn<W> {
    fn into_fn(self) -> impl Fn(&W) + 'static;
}

impl<W: Clone + 'static, F: Fn(W) + 'static> IntoFn<W> for F {
    fn into_fn(self) -> impl Fn(&W) + 'static {
        move |widget: &W| self(widget.clone())
    }
}

/// The line over the fields that says why some of them are words, for a machine with a QEMU or
/// with a saved state.
pub(super) fn state_hint(alive: bool, saved: bool) -> Option<gtk::Label> {
    let words = if alive {
        fl!("settings-hint-running")
    } else if saved {
        fl!("settings-hint-saved")
    } else {
        return None;
    };
    Some(gtk::Label::builder().label(words).xalign(0.0).wrap(true).build())
}

/// Puts a scroll back where it was once the page built anew under it has its size.
pub(super) fn restore_scroll(scroll: &gtk::ScrolledWindow, value: f64) {
    let adjustment = scroll.vadjustment();
    glib::idle_add_local_once(move || adjustment.set_value(value));
}
