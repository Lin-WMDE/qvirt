// SPDX-License-Identifier: GPL-3.0-only

//! The main window, laid out as the WMDE window is: the actions on the chosen machine in a
//! strip at the top, the machines by group on the left, the sections of the chosen machine on
//! the right.

mod folders;
mod form;
mod guest_folders;
mod hardware;
mod import;
mod message;
mod overview;
mod rows;
mod screen_menu;
mod screens;
mod settings;
mod snapshots;
mod usb;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::os::unix::process::CommandExt;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, pango};

use qvirt_lib::folder::FolderInfo;
use qvirt_lib::network::NetworkInfo;
use qvirt_lib::snapshot::Snapshots;
use qvirt_lib::storage::Storage;
use qvirt_lib::{DriversStatus, MachineDetails, MachineInfo, ManagerProxy, State};

use qvirt_ui::fl;
use qvirt_ui::guest_folders::Watch;
use qvirt_ui::sections::{Outdated, Section};
use qvirt_ui::text;

use crate::fit::Fit;
use crate::screen::BUSY_CLASS;
use crate::{daemon, icons};
use form::FormSlot;
use hardware::HardwarePage;
use import::ImportWindow;
use overview::{Guest, Monitor, OverviewPage};
use qvirt_ui::settings::{Device, SettingsForm};
use settings::{Built, SettingsPage};
use screens::{ConsoleWindow, Screen, ScreenPage};
use snapshots::{OpenQuestion, SnapshotsPage};
use usb::UsbRead;

/// The application id: the GTK application on the session bus, the Wayland app id, the X11
/// window class and the desktop entry's name. Not the WMDE window's `fun.wmde.QVirt`: both may
/// be installed, and an application holds its id on the bus.
pub const APP_ID: &str = "fun.wmde.QVirt.Gtk";
/// The icon both windows wear, from the `qvirt` package.
pub const ICON: &str = "fun.wmde.QVirt";
/// The window's program, for a restart that finds no name of its own in `argv`.
const APP_BINARY: &str = "qvirt-gtk";
const DAEMON_UNIT: &str = "qvirtd.service";

/// How much of a machine's journal the Log section shows.
const LOG_LINES: u32 = 200;
/// The machine list's width, the WMDE window's sidebar width.
const LIST_WIDTH: i32 = 208;
const MACHINE_ICON_SIZE: i32 = 24;
/// The window's size and its least, the WMDE window's. The least height, the title bar in it,
/// fits a desktop of 1920x1080 at 200%: 540 logical pixels less the panel's 40.
const WINDOW_SIZE: (i32, i32) = (1280, 800);
const WINDOW_MIN: (i32, i32) = (900, 480);
/// The steps of WMDE's spacing scale: every margin and gap the window sets is one of them. The
/// shape of the widgets themselves is the GTK theme's.
const SPACE_XXXS: i32 = 4;
pub(crate) const SPACE_XXS: i32 = 8;
const SPACE_XS: i32 = 12;
const SPACE_S: i32 = 16;
const SPACE_M: i32 = 24;
const SPACE_L: i32 = 32;
/// The icons of a machine whose own icon the icon theme lacks, in order.
const FALLBACK_ICONS: [&str; 2] = ["computer", "computer-symbolic"];

/// The id of a section's page in the stack of sections.
fn section_id(section: Section) -> &'static str {
    match section {
        Section::Overview => "overview",
        Section::Screen => "screen",
        Section::Log => "log",
        Section::Settings => "settings",
        Section::Hardware => "hardware",
        Section::Snapshots => "snapshots",
    }
}

#[derive(Default)]
struct Model {
    manager: Option<ManagerProxy<'static>>,
    /// The first list has come: until then the window says it is loading.
    listed: bool,
    machines: Vec<MachineInfo>,
    selected: Option<String>,
    /// A call on a machine is under way: its actions wait.
    busy: bool,
    log: Option<Vec<String>>,
    /// The selected machine's details, cards, drives and shared folders, as the daemon gave them
    /// last.
    details: Option<(String, MachineDetails)>,
    networks: Option<Vec<NetworkInfo>>,
    storage: Option<Storage>,
    folders: Option<Vec<FolderInfo>>,
    /// How those folders stand in a Windows guest, while the page of one is shown.
    guest_folders: Watch,
    /// Where the virtio-win image stands.
    drivers: Option<DriversStatus>,
    /// The host's bridges as the daemon last said, for a bridged card's editor.
    bridges: Option<qvirt_lib::bridge::Bridges>,
    /// The screen of the selected machine as it was saved.
    screenshot: Option<(String, gdk::Texture)>,
    monitor: Monitor,
    guest: Guest,
    /// The fields of the Settings and Hardware sections, of the selected machine.
    settings: Option<SettingsForm>,
    /// What those pages were built for.
    built: Option<Built>,
    /// The selected machine's snapshots, loaded for their section.
    snapshots: Option<Snapshots>,
    /// The machine whose snapshots the daemon is changing for this window, and what the section
    /// says of it.
    snapshot_progress: Option<(String, String)>,
    /// The USB devices of the host for the machines shown, by their uuids.
    usb: HashMap<String, UsbRead>,
    /// The keyboard goes to the guest.
    captured: bool,
    dialogs: Dialogs,
    title: String,
}

/// The dialogs that are open: one of each at a time; the texts of the error and of the lost
/// shared folders, which a newer one takes, the latter with its machine; the question about the
/// selected machine's snapshots.
#[derive(Default)]
struct Dialogs {
    error: Option<gtk::Label>,
    folders_lost: Option<(String, gtk::Label)>,
    snapshot: Option<OpenQuestion>,
    outdated: bool,
}

impl Model {
    fn selected_machine(&self) -> Option<&MachineInfo> {
        let uuid = self.selected.as_ref()?;
        self.machines.iter().find(|machine| &machine.uuid == uuid)
    }

    fn selected_state(&self) -> Option<State> {
        self.selected_machine().and_then(MachineInfo::state)
    }
}

/// The strip's buttons.
struct Actions {
    new_machine: gtk::Button,
    import: gtk::Button,
    /// `start` or `resume`, by the state.
    start: gtk::Button,
    start_label: gtk::Label,
    pause: gtk::Button,
    save: gtk::Button,
    shutdown: gtk::Button,
    power_off: gtk::Button,
    discard: gtk::Button,
    delete: gtk::Button,
}

pub struct App {
    window: gtk::ApplicationWindow,
    /// WMDE's theme draws the window (`load_layer`).
    layered: bool,
    /// `loading`, `empty` or `machines`.
    body: gtk::Stack,
    list: gtk::ListBox,
    /// `choose` or `machine`.
    right: gtk::Stack,
    sections: gtk::Stack,
    actions: Actions,
    overview: OverviewPage,
    screen_page: ScreenPage,
    log_text: gtk::TextBuffer,
    settings_page: SettingsPage,
    hardware_page: HardwarePage,
    snapshots_page: SnapshotsPage,
    /// The device the Hardware section shows; at start the first disk.
    device: Cell<Device>,
    /// The New dialog while it is open, the mode it opens in, and the machine it made, to be
    /// selected once the list has it.
    form: FormSlot,
    /// The Import dialog while it is open.
    import: RefCell<Option<ImportWindow>>,
    expert_mode: Cell<bool>,
    select_after_list: RefCell<Option<String>>,
    /// A machine's details, log or snapshots that could not be read, shown once the list read
    /// again still has the machine: one deleted meanwhile, by `qvirt delete` or another window, is no error.
    error_after_list: RefCell<Option<(String, String)>>,
    /// A screen that did not open, shown once the list read again still has its machine running
    /// and the screen awaited: one killed meanwhile fails its `OpenDisplay` before its state comes.
    screen_error_after_list: RefCell<Option<(String, String)>>,
    /// New machine in place of the list while there are no machines.
    empty_new: gtk::Button,
    /// The machine rows of the list and their machines.
    rows: RefCell<Vec<(gtk::ListBoxRow, String)>>,
    /// The list is being rebuilt: the row it selects is not a person's choice.
    rebuilding: Cell<bool>,
    model: RefCell<Model>,
    screen: RefCell<Screen>,
    /// The screens in windows of their own, and the key the next one gets.
    windows: RefCell<Vec<ConsoleWindow>>,
    next_window: Cell<u32>,
    /// How many times the USB devices were asked for.
    usb_readings: Cell<u64>,
    /// The timers of the frames and of the lights, while a screen is open.
    frames: RefCell<Option<glib::SourceId>>,
    activity: RefCell<Option<glib::SourceId>>,
    /// The timer of the load readings, while the Overview shows a machine with a QEMU.
    load_timer: RefCell<Option<glib::SourceId>>,
}

/// The application's `activate`: the window, or the one already open.
pub fn activate(application: &gtk::Application) {
    if let Some(window) = application.active_window() {
        window.present();
        return;
    }
    load_style();
    let app = App::new(application);
    // The window keeps the application's state alive: the widgets' closures hold it weakly.
    // Closing the window closes the screen first, so the guest gets its held keys back.
    let keep = Rc::clone(&app);
    app.window.connect_close_request(move |_| {
        keep.close_screen();
        keep.close_windows();
        glib::Propagation::Proceed
    });
    app.window.present();
    app.start();
}

impl App {
    fn new(application: &gtk::Application) -> Rc<Self> {
        let (strip, actions) = strip();
        let overview = OverviewPage::new();
        let screen_page = ScreenPage::new();
        let (log, log_text, log_refresh) = log_page();
        let settings_page = SettingsPage::new();
        let hardware_page = HardwarePage::new();
        let snapshots_page = SnapshotsPage::new();
        let pages = [
            (Section::Overview, overview.stack.clone().upcast()),
            (Section::Screen, screen_page.stack.clone().upcast()),
            (Section::Log, log.upcast()),
            (Section::Settings, settings_page.root.clone().upcast()),
            (Section::Hardware, hardware_page.root.clone().upcast()),
            (Section::Snapshots, snapshots_page.stack.clone().upcast()),
        ];
        let (body, list, right, sections, empty_new) = body(&pages);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let under_strip = gtk::Separator::new(gtk::Orientation::Horizontal);
        content.append(&strip);
        content.append(&under_strip);
        content.append(&body);

        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title(fl!("app-title"))
            .icon_name(ICON)
            .default_width(WINDOW_SIZE.0)
            .default_height(WINDOW_SIZE.1)
            .child(&content)
            .build();
        window.set_size_request(WINDOW_MIN.0, WINDOW_MIN.1);
        // On WMDE's theme the strip and the bars of changes stand on its layer one step up, as
        // in the WMDE window, without a line; elsewhere the line parts them from the page.
        let layered = load_layer(&window);
        if layered {
            strip.add_css_class(LAYER_CLASS);
            under_strip.set_visible(false);
            settings_page.bar.on_layer();
            hardware_page.bar.on_layer();
        }

        let app = Rc::new(Self {
            window,
            layered,
            body,
            list,
            right,
            sections,
            actions,
            overview,
            screen_page,
            log_text,
            settings_page,
            hardware_page,
            snapshots_page,
            device: Cell::new(Device::Disk(0)),
            form: RefCell::new(None),
            import: RefCell::new(None),
            expert_mode: Cell::new(false),
            select_after_list: RefCell::new(None),
            error_after_list: RefCell::new(None),
            screen_error_after_list: RefCell::new(None),
            empty_new,
            rows: RefCell::new(Vec::new()),
            rebuilding: Cell::new(false),
            model: RefCell::new(Model::default()),
            screen: RefCell::new(Screen::Closed),
            windows: RefCell::new(Vec::new()),
            next_window: Cell::new(0),
            usb_readings: Cell::new(0),
            frames: RefCell::new(None),
            activity: RefCell::new(None),
            load_timer: RefCell::new(None),
        });
        app.connect(&log_refresh);
        app
    }

    /// Wires the widgets to the window; the closures hold it weakly, the widgets being its own.
    fn connect(self: &Rc<Self>, log_refresh: &gtk::Button) {
        let weak = Rc::downgrade(self);
        self.list.connect_row_selected(move |_, row| {
            let (Some(app), Some(row)) = (weak.upgrade(), row) else { return };
            if app.rebuilding.get() {
                return;
            }
            let uuid = app.rows.borrow().iter().find(|(known, _)| known == row).map(|(_, uuid)| uuid.clone());
            if uuid.is_some() {
                app.select(uuid);
            }
        });

        let weak = Rc::downgrade(self);
        self.sections.connect_visible_child_name_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.release_keyboard();
                app.load_section();
                app.sync_screen();
                app.sync_overview();
                app.watch_guest_folders();
            }
        });

        self.on_click(&self.actions.new_machine, Self::open_form);
        self.on_click(&self.actions.import, Self::choose_import);
        self.on_click(&self.empty_new, Self::open_form);
        self.on_click(&self.actions.start, Self::start_or_resume);
        self.on_click(&self.actions.pause, |app| app.act(|manager, uuid| async move { manager.pause(&uuid).await }));
        self.on_click(&self.actions.save, |app| app.act(|manager, uuid| async move { manager.save_state(&uuid).await }));
        self.on_click(&self.actions.shutdown, |app| app.act(|manager, uuid| async move { manager.shutdown(&uuid).await }));
        self.on_click(&self.actions.power_off, |app| app.act(|manager, uuid| async move { manager.power_off(&uuid).await }));
        self.on_click(&self.actions.discard, |app| app.act(|manager, uuid| async move { manager.discard_state(&uuid).await }));
        self.on_click(&self.actions.delete, Self::confirm_delete);
        self.on_click(log_refresh, Self::load_log);
        self.connect_screen();
        self.connect_overview();
        self.connect_settings();
        self.connect_hardware();
        self.connect_snapshots();
    }

    fn on_click(self: &Rc<Self>, button: &gtk::Button, action: impl Fn(&Rc<Self>) + 'static) {
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                action(&app);
            }
        });
    }

    /// Connects to the daemon, checks its build, lists the machines, and lists them again on
    /// every change the daemon reports.
    fn start(self: &Rc<Self>) {
        self.sync_all();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let manager = match daemon::connect().await {
                Ok(manager) => manager,
                Err(error) => return app.show_error(error),
            };
            app.model.borrow_mut().manager = Some(manager.clone());
            // New and Import from the connection on, whatever the list does.
            app.sync_actions();
            app.list();
            app.read_drivers();
            match daemon::call(&manager, |manager| async move { manager.version().await }).await {
                Ok(build) if build != qvirt_lib::BUILD => {
                    tracing::warn!("the daemon is of build {build}, this window of {}", qvirt_lib::BUILD);
                    app.show_outdated(Outdated::side());
                }
                Ok(_) => {}
                Err(error) => app.show_error(error),
            }
        });
        let mut changes = daemon::changes();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(change) = changes.recv().await {
                let Some(app) = weak.upgrade() else { break };
                match change {
                    daemon::Change::Machines => app.list(),
                    daemon::Change::Drivers => app.read_drivers(),
                    daemon::Change::Folders(uuid) => app.folders_changed(uuid),
                    daemon::Change::GuestFolders(uuid) => app.guest_folders_changed(&uuid),
                    daemon::Change::Snapshots(uuid) => app.snapshots_changed(&uuid),
                    daemon::Change::Usb => app.read_usb(),
                    daemon::Change::Import { path, done, total } => app.import_progress(&path, done, total),
                }
            }
        });
    }

    fn list(self: &Rc<Self>) {
        let Some(manager) = self.model.borrow().manager.clone() else {
            return;
        };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            match daemon::call(&manager, |manager| async move { manager.list_machines().await }).await {
                Ok(machines) => app.listed(machines),
                Err(error) => {
                    app.error_after_list.borrow_mut().take();
                    app.screen_error_after_list_failed();
                    app.show_error(error);
                }
            }
        });
    }

    /// A new list: the selection stays on its machine, or goes to the first one of the list.
    fn listed(self: &Rc<Self>, machines: Vec<MachineInfo>) {
        let next = {
            let mut model = self.model.borrow_mut();
            model.machines = machines;
            model.listed = true;
            let wanted = self.select_after_list.borrow_mut().take().or_else(|| model.selected.clone());
            let keep = wanted.filter(|uuid| model.machines.iter().any(|machine| &machine.uuid == uuid));
            keep.or_else(|| {
                qvirt_lib::group::arrange(&model.machines)
                    .first()
                    .and_then(|(_, members)| members.first())
                    .map(|machine| machine.uuid.clone())
            })
        };
        // The machine is still there: its error is real, and its section is not read again, which
        // would fail the same way and read the list again.
        let failed = self
            .error_after_list
            .borrow_mut()
            .take()
            .filter(|(uuid, _)| self.model.borrow().machines.iter().any(|machine| &machine.uuid == uuid));
        let reload = failed.is_none();
        if let Some((_, error)) = failed {
            self.show_error(error);
        }
        self.rebuild_list(next.as_deref());
        if next == self.model.borrow().selected {
            if reload {
                self.load_section();
            }
            self.sync_screen();
            self.sync_all();
        } else {
            self.select(next);
        }
        self.screen_error_listed();
        self.close_stopped_windows();
        self.close_folders_lost();
        self.follow_window_icons();
        self.follow_window_names();
        self.prune_entries();
        // The state may have changed with the list, the drives of a window's machine with an
        // update.
        self.sync_window_menus();
        self.load_window_info();
        self.read_usb();
    }

    /// The list anew from the model, the machine `selected` selected.
    fn rebuild_list(&self, selected: Option<&str>) {
        let groups: Vec<(String, Vec<MachineInfo>)> = qvirt_lib::group::arrange(&self.model.borrow().machines)
            .into_iter()
            .map(|(name, members)| (name.to_owned(), members.into_iter().cloned().collect()))
            .collect();
        self.rebuilding.set(true);
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        let mut rows = Vec::new();
        for (name, members) in groups {
            if !name.is_empty() {
                self.list.append(&group_row(&name));
            }
            for machine in members {
                let row = machine_row(&machine);
                self.list.append(&row);
                if selected == Some(machine.uuid.as_str()) {
                    self.list.select_row(Some(&row));
                }
                rows.push((row, machine.uuid));
            }
        }
        *self.rows.borrow_mut() = rows;
        self.rebuilding.set(false);
    }

    /// Makes `uuid` the selected machine and loads what its sections show.
    fn select(self: &Rc<Self>, uuid: Option<String>) {
        if self.model.borrow().selected == uuid {
            return;
        }
        self.release_keyboard();
        {
            let mut model = self.model.borrow_mut();
            model.selected = uuid;
            model.log = None;
            model.details = None;
            model.networks = None;
            model.storage = None;
            model.folders = None;
            model.screenshot = None;
            model.settings = None;
            model.built = None;
            model.snapshots = None;
        }
        self.close_snapshot_question();
        self.sync_list_selection();
        self.load_section();
        self.sync_screen();
        self.sync_all();
    }

    /// The list's highlight on the selected machine, as when a screen window brings its own
    /// machine back; without the list's own signal.
    fn sync_list_selection(&self) {
        let selected = self.model.borrow().selected.clone();
        let row = self
            .rows
            .borrow()
            .iter()
            .find(|(_, uuid)| Some(uuid) == selected.as_ref())
            .map(|(row, _)| row.clone());
        let was = self.rebuilding.replace(true);
        self.list.select_row(row.as_ref());
        self.rebuilding.set(was);
    }

    fn section(&self) -> Section {
        let name = self.sections.visible_child_name();
        Section::ALL
            .into_iter()
            .find(|section| name.as_deref() == Some(section_id(*section)))
            .unwrap_or(Section::Overview)
    }

    /// What the current section needs from the daemon.
    fn load_section(self: &Rc<Self>) {
        match self.section() {
            Section::Overview => {
                self.load_details();
                self.load_screenshot();
            }
            Section::Settings => {
                self.load_details();
                self.ask_guest();
            }
            // The cards' editors offer the host's bridges, read again each time.
            Section::Hardware => {
                self.load_details();
                self.load_bridges();
                self.read_usb();
            }
            Section::Log => self.load_log(),
            // What can have a snapshot taken is told by the machine's hardware and disks.
            Section::Snapshots => {
                self.load_details();
                self.load_snapshots();
            }
            // The network's light under the screen has the cables of the cards in its menu.
            Section::Screen => self.load_details(),
        }
        self.sync_load();
    }

    fn load_log(self: &Rc<Self>) {
        let (Some(manager), Some(uuid)) = ({
            let model = self.model.borrow();
            (model.manager.clone(), model.selected.clone())
        }) else {
            return;
        };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let log = daemon::call(&manager, move |manager| async move { manager.log(&asked, LOG_LINES).await }).await;
            match log {
                Ok(lines) => {
                    if app.model.borrow().selected.as_ref() == Some(&uuid) {
                        app.model.borrow_mut().log = Some(lines);
                        app.sync_log();
                    }
                }
                Err(error) => app.error_after_list(uuid, error),
            }
        });
    }

    /// A machine's details, log or snapshots could not be read: the list is read again, and the error shown
    /// only if the machine is still in it.
    fn error_after_list(self: &Rc<Self>, uuid: String, error: String) {
        *self.error_after_list.borrow_mut() = Some((uuid, error));
        self.list();
    }

    /// Runs a call on the selected machine; its actions wait for it.
    fn act<F, Fut>(self: &Rc<Self>, call: F)
    where
        F: FnOnce(ManagerProxy<'static>, String) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        let Some(uuid) = self.model.borrow().selected.clone() else {
            return;
        };
        self.act_on(uuid, call);
    }

    fn act_on<F, Fut>(self: &Rc<Self>, uuid: String, call: F)
    where
        F: FnOnce(ManagerProxy<'static>, String) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        let Some(manager) = self.model.borrow().manager.clone() else {
            return;
        };
        self.set_busy(true);
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let done = daemon::call(&manager, move |manager| call(manager, uuid)).await;
            app.set_busy(false);
            if let Err(error) = done {
                app.show_error(error);
            }
        });
    }

    /// A call on a machine began or ended: everything that waits for it follows.
    fn set_busy(self: &Rc<Self>, busy: bool) {
        self.model.borrow_mut().busy = busy;
        self.sync_actions();
        self.sync_window_menus();
        // The Overview's drive buttons wait too, and the snapshots' buttons.
        self.sync_overview();
        self.sync_snapshots();
    }

    fn start_or_resume(self: &Rc<Self>) {
        if self.model.borrow().selected_state() == Some(State::Paused) {
            self.act(|manager, uuid| async move { manager.resume(&uuid).await });
        } else {
            self.act(|manager, uuid| async move { manager.start(&uuid).await });
        }
    }

    fn confirm_delete(self: &Rc<Self>) {
        let Some((uuid, name)) = self
            .model
            .borrow()
            .selected_machine()
            .map(|machine| (machine.uuid.clone(), machine.name.clone()))
        else {
            return;
        };
        let app = Rc::clone(self);
        self.message(
            &fl!("delete-title", name = name),
            &fl!("delete-body"),
            (&fl!("delete"), message::Kind::Destructive),
            Some(&fl!("cancel")),
            move |delete| {
                if delete {
                    app.act_on(uuid, |manager, uuid| async move { manager.delete_machine(&uuid).await });
                }
            },
        );
    }

    /// A refusal or a failure, in a dialog; a daemon of another build asks for a restart.
    // reason: every caller hands over the refusal it owns, which the message only shows.
    #[allow(clippy::needless_pass_by_value)]
    fn show_error(self: &Rc<Self>, error: String) {
        if error == qvirt_lib::OUTDATED {
            self.show_outdated(Outdated::side());
            return;
        }
        // One error at a time, the newest, as the WMDE window shows it.
        if let Some(text) = &self.model.borrow().dialogs.error {
            text.set_text(&error);
            return;
        }
        let app = Rc::clone(self);
        let text = self.message(&fl!("error-title"), &error, (&fl!("ok"), message::Kind::Suggested), None, move |_| {
            app.model.borrow_mut().dialogs.error = None;
            // A screen that failed to open gets another try once the error is read.
            app.sync_screen();
        });
        self.model.borrow_mut().dialogs.error = Some(text);
    }

    /// The window and the daemon are of different builds: restarting is the only way on. Close,
    /// Escape and the message's own close end the program, its screen windows with it; the
    /// machines run on.
    fn show_outdated(self: &Rc<Self>, side: Outdated) {
        if std::mem::replace(&mut self.model.borrow_mut().dialogs.outdated, true) {
            return;
        }
        let detail = match side {
            Outdated::Window => fl!("outdated-window"),
            Outdated::Daemon => fl!("outdated-daemon"),
        };
        let app = Rc::clone(self);
        self.message(
            &fl!("outdated-title"),
            &detail,
            (&fl!("restart"), message::Kind::Suggested),
            Some(&fl!("close")),
            move |restart| {
                if restart {
                    app.restart(side);
                } else {
                    app.window.close();
                }
            },
        );
    }

    fn restart(self: &Rc<Self>, side: Outdated) {
        if side == Outdated::Daemon {
            // The machines run on: the new daemon takes them over.
            let restarted = std::process::Command::new("systemctl")
                .args(["--user", "restart", DAEMON_UNIT])
                .status();
            match restarted {
                Ok(status) if status.success() => {}
                Ok(status) => tracing::error!("systemctl restart {DAEMON_UNIT}: {status}"),
                Err(error) => tracing::error!("systemctl restart {DAEMON_UNIT}: {error}"),
            }
        }
        let error = restart_window();
        self.model.borrow_mut().dialogs.outdated = false;
        self.show_error(fl!("restart-failed", error = error.to_string()));
    }

    fn sync_all(self: &Rc<Self>) {
        self.sync_body();
        self.sync_title();
        self.sync_actions();
        self.sync_screen_page();
        self.sync_log();
        self.sync_form_pages();
        self.sync_snapshots();
    }

    fn sync_body(&self) {
        let model = self.model.borrow();
        let body = if !model.listed {
            "loading"
        } else if model.machines.is_empty() {
            "empty"
        } else {
            "machines"
        };
        self.body.set_visible_child_name(body);
        self.right
            .set_visible_child_name(if model.selected_machine().is_some() { "machine" } else { "choose" });
    }

    /// The window's title: the selected machine and its state, then the application, as
    /// `test [Running] - QVirt`; the application alone without a machine.
    fn sync_title(&self) {
        let title = match self.model.borrow().selected_machine() {
            Some(machine) => fl!("window-title", name = machine.name.clone(), state = text::state_name(machine.state())),
            None => fl!("app-title"),
        };
        if title != self.model.borrow().title {
            self.window.set_title(Some(&title));
            self.model.borrow_mut().title = title;
        }
    }

    /// The actions a machine's state allows, none while a call is under way.
    fn sync_actions(&self) {
        let model = self.model.borrow();
        let ready = model.manager.is_some() && !model.busy;
        self.actions.new_machine.set_sensitive(model.manager.is_some());
        self.actions.import.set_sensitive(model.manager.is_some());
        self.empty_new.set_sensitive(model.manager.is_some());
        let state = model.selected_state();
        let allowed = |states: &[State]| ready && state.is_some_and(|state| states.contains(&state));
        let actions = &self.actions;
        actions.start.set_sensitive(allowed(&[State::Stopped, State::Saved, State::Paused]));
        actions.start_label.set_text(&if state == Some(State::Paused) { fl!("resume") } else { fl!("start") });
        actions.pause.set_sensitive(allowed(&[State::Running]));
        actions.save.set_sensitive(allowed(&[State::Running, State::Paused]));
        actions.shutdown.set_sensitive(allowed(&[State::Running]));
        actions.power_off.set_sensitive(allowed(&[State::Running, State::Paused]));
        actions.discard.set_sensitive(allowed(&[State::Saved]));
        actions.delete.set_sensitive(allowed(&[State::Stopped, State::Saved]));
        self.screen_page.start.set_sensitive(allowed(&[State::Stopped, State::Saved]));
    }


    fn sync_log(&self) {
        let text = match &self.model.borrow().log {
            None => fl!("loading"),
            Some(lines) if lines.is_empty() => fl!("log-empty"),
            Some(lines) => lines.join("\n"),
        };
        self.log_text.set_text(&text);
    }
}

/// The strip of actions above the list and the page, without margins of its own, as WMDE's.
/// The common actions carry their names while they fit, the rare ones are icons with their
/// names in tooltips; a window too narrow for the names has all of them as icons (`fit::Fit`).
fn strip() -> (Fit, Actions) {
    let (new_machine, _) = action("list-add-symbolic", &fl!("new-machine"));
    let (import, _) = action("document-import-symbolic", &fl!("import"));
    let (start, start_label) = action("media-playback-start-symbolic", &fl!("start"));
    let (pause, _) = action("media-playback-pause-symbolic", &fl!("pause"));
    let (save, _) = action("document-save-symbolic", &fl!("save-state"));
    let (shutdown, _) = action("system-shutdown-symbolic", &fl!("shutdown"));
    let power_off = tool("process-stop-symbolic", &fl!("power-off"));
    let discard = tool("edit-clear-symbolic", &fl!("discard-state"));
    let (delete, _) = action("edit-delete-symbolic", &fl!("delete"));

    let narrow = [
        twin(&new_machine, "list-add-symbolic", &fl!("new-machine")),
        twin(&import, "document-import-symbolic", &fl!("import")),
        twin(&start, "media-playback-start-symbolic", &fl!("start")),
        twin(&pause, "media-playback-pause-symbolic", &fl!("pause")),
        twin(&save, "document-save-symbolic", &fl!("save-state")),
        twin(&shutdown, "system-shutdown-symbolic", &fl!("shutdown")),
        twin(&power_off, "process-stop-symbolic", &fl!("power-off")),
        twin(&discard, "edit-clear-symbolic", &fl!("discard-state")),
        twin(&delete, "edit-delete-symbolic", &fl!("delete")),
    ];
    // Start or resume, by the state: the icon's tooltip follows the name.
    start_label.bind_property("label", &narrow[2], "tooltip-text").sync_create().build();
    let wide = [&new_machine, &import, &start, &pause, &save, &shutdown, &power_off, &discard, &delete];
    let strip = Fit::new(&row(wide), &row(narrow.each_ref()));

    let actions = Actions {
        new_machine,
        import,
        start,
        start_label,
        pause,
        save,
        shutdown,
        power_off,
        discard,
        delete,
    };
    (strip, actions)
}

/// One row of the strip: new and import, the four common actions, the two rare ones, and
/// delete at the right end.
fn row(buttons: [&gtk::Button; 9]) -> gtk::Box {
    let [new_machine, import, start, pause, save, shutdown, power_off, discard, delete] = buttons;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
    row.append(new_machine);
    row.append(import);
    row.append(&separator());
    for button in [start, pause, save, shutdown] {
        row.append(button);
    }
    row.append(&separator());
    row.append(power_off);
    row.append(discard);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    row.append(&spacer);
    row.append(delete);
    row
}

/// `button`'s icon in the narrow strip: its name in a tooltip, available when `button` is, and
/// a click on it is a click on `button`.
fn twin(button: &gtk::Button, icon: &str, name: &str) -> gtk::Button {
    let twin = tool(icon, name);
    button.bind_property("sensitive", &twin, "sensitive").sync_create().build();
    let button = button.clone();
    twin.connect_clicked(move |_| button.emit_clicked());
    twin
}

/// The icon theme of the default display.
fn icon_theme() -> Option<gtk::IconTheme> {
    gdk::Display::default().map(|display| gtk::IconTheme::for_display(&display))
}

/// Whether the icon theme draws `name`, or for a symbolic name its full-colour form, which
/// GTK falls back to. An icon it does not draw would come out as GTK's missing image.
fn drawable(theme: Option<&gtk::IconTheme>, name: &str) -> bool {
    theme.is_some_and(|theme| {
        theme.has_icon(name) || name.strip_suffix("-symbolic").is_some_and(|plain| theme.has_icon(plain))
    })
}

/// A strip button: an icon and the action's name; the name alone when the theme lacks the
/// icon.
fn action(icon: &str, name: &str) -> (gtk::Button, gtk::Label) {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXXS);
    let icon = icons::name(icon);
    if drawable(icon_theme().as_ref(), &icon) {
        content.append(&gtk::Image::from_icon_name(&icon));
    }
    let label = gtk::Label::new(Some(name));
    content.append(&label);
    let button = gtk::Button::builder().child(&content).css_classes(["flat"]).build();
    (button, label)
}

/// A strip button of an icon alone, its name in a tooltip; the name in place of the icon when
/// the theme lacks it, so that the button is never blank.
fn tool(icon: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::builder().tooltip_text(name).css_classes(["flat"]).build();
    let icon = icons::name(icon);
    if drawable(icon_theme().as_ref(), &icon) {
        button.set_icon_name(&icon);
    } else {
        button.set_label(name);
    }
    button
}

/// A line between groups of the strip's buttons, 16 high in the middle of the strip.
fn separator() -> gtk::Separator {
    let separator = gtk::Separator::new(gtk::Orientation::Vertical);
    separator.set_height_request(SPACE_S);
    separator.set_valign(gtk::Align::Center);
    separator
}

/// Everything under the strip: the list and the sections, or a word in their place. `pages`
/// are the sections' pages, in the order of their tabs; the first is open at start.
fn body(pages: &[(Section, gtk::Widget)]) -> (gtk::Stack, gtk::ListBox, gtk::Stack, gtk::Stack, gtk::Button) {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.add_css_class("navigation-sidebar");
    list.add_css_class(SIDEBAR_CLASS);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .width_request(LIST_WIDTH)
        .build();

    let sections = gtk::Stack::new();
    sections.set_vexpand(true);
    for (section, page) in pages {
        sections.add_titled(page, Some(section_id(*section)), &section.name());
    }
    // The tabs at their own width right by the list's rule; past them the line the theme draws
    // under its tabs goes on to the window's edge, on WMDE's theme (`load_layer`).
    let switcher = gtk::StackSwitcher::builder().stack(&sections).build();
    switcher.add_css_class(TABS_CLASS);
    let tab_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab_line.set_hexpand(true);
    tab_line.add_css_class(TAB_LINE_CLASS);
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tabs.append(&switcher);
    tabs.append(&tab_line);
    let machine = gtk::Box::new(gtk::Orientation::Vertical, 0);
    machine.append(&tabs);
    machine.append(&sections);

    let right = gtk::Stack::new();
    right.set_hexpand(true);
    right.add_named(&centered(&fl!("choose-machine")), Some("choose"));
    right.add_named(&machine, Some("machine"));

    let machines = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    machines.append(&scroll);
    machines.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    machines.append(&right);

    let body = gtk::Stack::new();
    body.set_vexpand(true);
    body.add_named(&centered(&fl!("loading")), Some("loading"));
    // No machines: the whole window says so, with New machine under it.
    let empty_new = gtk::Button::builder().label(fl!("new-machine")).halign(gtk::Align::Center).build();
    let empty = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
    empty.set_valign(gtk::Align::Center);
    empty.append(&centered(&fl!("no-machines")));
    empty.append(&empty_new);
    body.add_named(&empty, Some("empty"));
    body.add_named(&machines, Some("machines"));
    (body, list, right, sections, empty_new)
}


/// The Log section: the refresh button, and the journal's lines under it.
fn log_page() -> (gtk::Box, gtk::TextBuffer, gtk::Button) {
    let refresh = gtk::Button::builder().label(fl!("refresh")).halign(gtk::Align::End).build();
    // Long lines wrap, as the WMDE window's journal does.
    let text = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let scroll = gtk::ScrolledWindow::builder().child(&text).vexpand(true).build();
    let page = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XS);
    padded(&page);
    page.append(&refresh);
    page.append(&scroll);
    (page, text.buffer(), refresh)
}

/// The margin round a section's page.
fn padded(widget: &impl IsA<gtk::Widget>) {
    margins(widget, SPACE_M, SPACE_M);
}

/// `vertical` above and below `widget`, `horizontal` at its sides.
fn margins(widget: &impl IsA<gtk::Widget>, vertical: i32, horizontal: i32) {
    widget.set_margin_top(vertical);
    widget.set_margin_bottom(vertical);
    widget.set_margin_start(horizontal);
    widget.set_margin_end(horizontal);
}

fn centered(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build()
}

/// A group's heading in the list: its name in bold, 12 above it and 4 under it; it selects
/// nothing.
fn group_row(name: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .margin_top(SPACE_XS)
        .margin_bottom(SPACE_XXXS)
        .margin_start(SPACE_XXS)
        .margin_end(SPACE_XXS)
        .build();
    label.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(name)));
    gtk::ListBoxRow::builder()
        .child(&label)
        .selectable(false)
        .activatable(false)
        .focusable(false)
        .build()
}

/// The icon a machine is drawn with: its own, else the first of `FALLBACK_ICONS` there is.
fn machine_icon(icon: &str) -> Option<String> {
    let theme = icon_theme();
    std::iter::once(icon)
        .chain(FALLBACK_ICONS)
        .filter(|icon| !icon.is_empty())
        .map(icons::name)
        .find(|icon| drawable(theme.as_ref(), icon))
        .map(std::borrow::Cow::into_owned)
}

/// A machine's icon of `size`; with none the place stays empty rather than show GTK's missing
/// image.
fn machine_image(icon: &str, size: i32) -> gtk::Image {
    let image = gtk::Image::builder().pixel_size(size).build();
    if let Some(icon) = machine_icon(icon) {
        image.set_icon_name(Some(&icon));
    }
    image
}

/// A theme icon of `size`; empty where the theme lacks it, as the WMDE window draws one, rather
/// than GTK's missing image.
pub(crate) fn theme_image(icon: &str, size: i32) -> gtk::Image {
    let image = gtk::Image::builder().pixel_size(size).build();
    let icon = icons::name(icon);
    if drawable(icon_theme().as_ref(), &icon) {
        image.set_icon_name(Some(&icon));
    }
    image
}

/// A small button of a list's line: an icon, its name in a tooltip; the name in place of the
/// icon when the theme lacks it.
fn line_tool(icon: &str, name: &str) -> gtk::Button {
    tool(icon, name)
}

/// A machine in the list: its icon, its name and under it its state and system.
fn machine_row(machine: &MachineInfo) -> gtk::ListBoxRow {
    let image = machine_image(&machine.icon, MACHINE_ICON_SIZE);
    let name = gtk::Label::builder()
        .label(&machine.name)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    let summary = gtk::Label::builder()
        .label(text::summary(machine))
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    lines.set_valign(gtk::Align::Center);
    lines.append(&name);
    lines.append(&summary);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
    entry_margins(&content);
    content.append(&image);
    content.append(&lines);
    gtk::ListBoxRow::builder().child(&content).build()
}

/// The margins of an entry's content in a list of the machines or the devices: 8 above and
/// below, 12 at the sides, as WMDE pads a sidebar entry.
fn entry_margins(content: &gtk::Box) {
    margins(content, SPACE_XXS, SPACE_XS);
}

/// The colour WMDE's GTK theme names its layer one step up by, on which the WMDE window draws
/// its header and its bars.
const LAYER_COLOR: &str = "wmde_component_bg_color";
/// The class of what stands on that layer.
pub(super) const LAYER_CLASS: &str = "qvirt-layer";
/// The class of a message's part over its buttons, which stands on the theme's dialog colour, as
/// libcosmic's dialog does, and leaves the buttons on the window's.
const MESSAGE_CLASS: &str = "qvirt-message";
/// The accent WMDE's GTK theme gives text and lines, that under every tab, 1 high, among them.
const ACCENT_TEXT_COLOR: &str = "wmde_accent_text_color";
/// The accent of a busy light and of a load graph on another theme. The selection colour alone is
/// a ground for white text: GTK's own dark theme has it nearly as dark as the window. Taken
/// towards the text colour it stands out on a dark window, and made lighter it is on a light one
/// what it was.
const ACCENT: &str = "shade(mix(@theme_selected_bg_color, @theme_fg_color, 0.3), 1.3)";
/// The class of the tabs, and the least width of one inside its padding, the one WMDE's GTK theme
/// has. GTK's own theme has 100, with which the six tabs would not let the window be `WINDOW_MIN`.
const TABS_CLASS: &str = "qvirt-tabs";
const TAB_MIN_WIDTH: i32 = 52;
/// The class of the tab bar's line on past its last tab.
const TAB_LINE_CLASS: &str = "qvirt-tab-line";
/// The class of words for what is wrong with a part of the machine.
pub(super) const WARNING_CLASS: &str = "qvirt-warning";
/// The class of the window's sidebar lists: the machines and the Hardware section's devices.
pub(super) const SIDEBAR_CLASS: &str = "qvirt-sidebar";

/// Whether the theme names WMDE's layer colour, that is, whether it is WMDE's; if so, the window's
/// rules for it are loaded: `LAYER_CLASS` on that layer, the tab bar's line on to the window's
/// edge in the colour of the theme's own under the tabs, a busy light in that colour and the load
/// graphs in the accent, the sidebar lists' selection across their whole column, as the stack's
/// sidebars have it, and a message's text on the colour of a dialog over the band of its buttons.
/// On another theme none is loaded at all, as a colour the theme lacks is an error there: the
/// tabs, the rows and the messages are the theme's own.
fn load_layer(window: &impl IsA<gtk::Widget>) -> bool {
    // reason: GTK 4.10 has no other way to ask the theme for a colour it names.
    #[allow(deprecated)]
    let theme_has = |color: &str| window.style_context().lookup_color(color).is_some();
    let named = theme_has(LAYER_COLOR);
    if named {
        let accent_text = if theme_has(ACCENT_TEXT_COLOR) {
            format!(".{TAB_LINE_CLASS} {{ box-shadow: inset 0 -1px @{ACCENT_TEXT_COLOR}; }} .{BUSY_CLASS} {{ color: @{ACCENT_TEXT_COLOR}; }}")
        } else {
            String::new()
        };
        // adw-gtk3, which WMDE's theme is built on, sets a sidebar row 6 in from either side of
        // its column: the 6 go inside the row, around its content, so that the selection fills
        // the column and the content stays where it was.
        // The accent by the name the session's own stylesheet gives it: that one stays for the user
        // on another theme too, whose selection colour is not the accent.
        let css = format!(
            ".{LAYER_CLASS} {{ background-color: @{LAYER_COLOR}; }} \
             .{SIDEBAR_CLASS} > row, .{SIDEBAR_CLASS} > row:selected {{ margin-left: 0; margin-right: 0; border-radius: 0; }} \
             .{SIDEBAR_CLASS} > row > * {{ margin-left: 6px; margin-right: 6px; }} \
             .{MESSAGE_CLASS} {{ background-color: @dialog_bg_color; color: @dialog_fg_color; }} \
             .{} {{ color: @accent_bg_color; }} {accent_text}",
            crate::graph::CLASS
        );
        let provider = gtk::CssProvider::new();
        provider.load_from_data(&css);
        gtk::style_context_add_provider_for_display(&window.display(), &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    named
}

/// The window's own style: a busy device's light and the load graphs in `ACCENT` and what is wrong
/// in the theme's warning colour, of colours every GTK theme names; the least width of a tab; and
/// the window's own icons.
fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    icons::add_to_theme(&display);
    let provider = gtk::CssProvider::new();
    provider.load_from_data(&format!(
        ".{BUSY_CLASS}, .{} {{ color: {ACCENT}; }} .{WARNING_CLASS} {{ color: @warning_color; }} \
         .{TABS_CLASS} > button {{ min-width: {TAB_MIN_WIDTH}px; }}",
        crate::graph::CLASS
    ));
    gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
}

/// Runs this window's program anew in this process; returns only when that failed.
fn restart_window() -> std::io::Error {
    let mut args = std::env::args_os();
    let program = args.next().unwrap_or_else(|| APP_BINARY.into());
    tracing::info!("restarting {}", program.to_string_lossy());
    std::process::Command::new(program).args(args).exec()
}
