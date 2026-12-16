// SPDX-License-Identifier: GPL-3.0-only

//! The main window, laid out as the WMDE window is: the actions on the chosen machine in a
//! strip at the top, the machines by group on the left, the sections of the chosen machine on
//! the right.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};

use qvirt_lib::display::Display;
use qvirt_lib::{MachineInfo, ManagerProxy, State, describe};

use crate::screen::{Console, RIGHT_CTRL, ScreenView, evdev};
use crate::{daemon, fl, names};

/// The application id: the GTK application on the session bus, the Wayland app id, the X11
/// window class and the desktop entry's name. Not the WMDE window's `fun.wmde.QVirt`: both may
/// be installed, and an application holds its id on the bus.
pub const APP_ID: &str = "fun.wmde.QVirt.Gtk";
/// The icon both windows wear, from the `qvirt` package.
pub const ICON: &str = "fun.wmde.QVirt";
/// The window's program, for a restart that finds no name of its own in `argv`.
const APP_BINARY: &str = "qvirt-gtk";
const DAEMON_UNIT: &str = "qvirtd.service";

/// How often the screen takes a new frame: at most about 30 times a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// How much of a machine's journal the Log section shows.
const LOG_LINES: u32 = 200;
/// The machine list's width, the WMDE window's sidebar width.
const LIST_WIDTH: i32 = 208;
const MACHINE_ICON_SIZE: i32 = 24;
/// The padding round a page and between its parts.
const SPACE: i32 = 12;
const SPACE_SMALL: i32 = 6;
/// The icons of a machine whose own icon the icon theme lacks, in order.
const FALLBACK_ICONS: [&str; 2] = ["computer", "computer-symbolic"];

/// The sections of a machine, the tabs over the content; the names are the stack's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Screen,
    Log,
}

impl Section {
    const ALL: [Section; 2] = [Section::Screen, Section::Log];

    fn id(self) -> &'static str {
        match self {
            Section::Screen => "screen",
            Section::Log => "log",
        }
    }

    fn title(self) -> String {
        match self {
            Section::Screen => fl!("section-screen"),
            Section::Log => fl!("section-log"),
        }
    }
}

/// Which side of a window and a daemon of different builds is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outdated {
    /// An update replaced this window's program on disk.
    Window,
    /// The daemon still runs a program an update replaced.
    Daemon,
}

impl Outdated {
    /// This window when its own program was replaced on disk, else the daemon.
    fn side() -> Self {
        let replaced = std::fs::read_link("/proc/self/exe").is_ok_and(|path| path.to_string_lossy().ends_with(" (deleted)"));
        if replaced { Self::Window } else { Self::Daemon }
    }
}

/// The screen of the selected machine.
enum Screen {
    /// No display is open for it.
    Closed,
    /// `OpenDisplay` is under way for this machine.
    Opening(String),
    Open(Console),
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
    /// The keyboard goes to the guest.
    captured: bool,
    dialogs: Dialogs,
    title: String,
}

/// The dialogs that are open: one of each at a time.
#[derive(Default)]
struct Dialogs {
    error: bool,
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

struct ScreenPage {
    /// `off`, `waiting` or `screen`.
    stack: gtk::Stack,
    off_label: gtk::Label,
    start: gtk::Button,
    view: ScreenView,
    hint: gtk::Label,
    ctrl_alt_del: gtk::Button,
}

pub struct App {
    window: gtk::ApplicationWindow,
    /// `loading`, `empty` or `machines`.
    body: gtk::Stack,
    list: gtk::ListBox,
    /// `choose` or `machine`.
    right: gtk::Stack,
    sections: gtk::Stack,
    actions: Actions,
    screen_page: ScreenPage,
    log_text: gtk::TextBuffer,
    /// The machine rows of the list and their machines.
    rows: RefCell<Vec<(gtk::ListBoxRow, String)>>,
    /// The list is being rebuilt: the row it selects is not a person's choice.
    rebuilding: Cell<bool>,
    model: RefCell<Model>,
    screen: RefCell<Screen>,
    frames: RefCell<Option<glib::SourceId>>,
}

/// The application's `activate`: the window, or the one already open.
pub fn activate(application: &gtk::Application) {
    if let Some(window) = application.active_window() {
        window.present();
        return;
    }
    let app = App::new(application);
    // The window keeps the application's state alive: the widgets' closures hold it weakly.
    // Closing the window closes the screen first, so the guest gets its held keys back.
    let keep = Rc::clone(&app);
    app.window.connect_close_request(move |_| {
        keep.close_screen();
        glib::Propagation::Proceed
    });
    app.window.present();
    app.start();
}

impl App {
    fn new(application: &gtk::Application) -> Rc<Self> {
        let (strip, actions) = strip();
        let (body, list, right, sections, screen_page, log_text, log_refresh) = body();

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&strip);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&body);

        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title(fl!("app-title"))
            .icon_name(ICON)
            .default_width(1280)
            .default_height(800)
            .child(&content)
            .build();
        window.set_size_request(900, 560);

        let app = Rc::new(Self {
            window,
            body,
            list,
            right,
            sections,
            actions,
            screen_page,
            log_text,
            rows: RefCell::new(Vec::new()),
            rebuilding: Cell::new(false),
            model: RefCell::new(Model::default()),
            screen: RefCell::new(Screen::Closed),
            frames: RefCell::new(None),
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
            }
        });

        self.on_click(&self.actions.start, Self::start_or_resume);
        self.on_click(&self.screen_page.start, Self::start_or_resume);
        self.on_click(&self.actions.pause, |app| app.act(|manager, uuid| async move { manager.pause(&uuid).await }));
        self.on_click(&self.actions.save, |app| app.act(|manager, uuid| async move { manager.save_state(&uuid).await }));
        self.on_click(&self.actions.shutdown, |app| app.act(|manager, uuid| async move { manager.shutdown(&uuid).await }));
        self.on_click(&self.actions.power_off, |app| app.act(|manager, uuid| async move { manager.power_off(&uuid).await }));
        self.on_click(&self.actions.discard, |app| app.act(|manager, uuid| async move { manager.discard_state(&uuid).await }));
        self.on_click(&self.actions.delete, Self::confirm_delete);
        self.on_click(log_refresh, Self::load_log);
        self.on_click(&self.screen_page.ctrl_alt_del, |app| {
            if let Screen::Open(console) = &*app.screen.borrow() {
                console.ctrl_alt_del();
            }
        });

        // Keys reach the guest before the window sees them: no focus moves, no shortcut fires
        // while the guest has the keyboard.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, _, keycode, _| match weak.upgrade() {
            Some(app) => app.key(keycode, true),
            None => glib::Propagation::Proceed,
        });
        let weak = Rc::downgrade(self);
        keys.connect_key_released(move |_, _, keycode, _| {
            if let Some(app) = weak.upgrade() {
                app.key(keycode, false);
            }
        });
        self.window.add_controller(keys);

        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            if let Some(app) = weak.upgrade().filter(|_| !window.is_active()) {
                app.release_keyboard();
            }
        });

        let view = &self.screen_page.view;
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(app) = weak.upgrade() {
                app.pointer(x, y);
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if let Screen::Open(console) = &mut *app.screen.borrow_mut() {
                console.pointer_inside = false;
            }
        });
        view.add_controller(motion);

        let buttons = gtk::EventControllerLegacy::new();
        let weak = Rc::downgrade(self);
        buttons.connect_event(move |_, event| match weak.upgrade() {
            Some(app) => app.button(event),
            None => glib::Propagation::Proceed,
        });
        view.add_controller(buttons);

        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let weak = Rc::downgrade(self);
        wheel.connect_scroll(move |_, _, steps| {
            if let Some(app) = weak.upgrade()
                && let Screen::Open(console) = &*app.screen.borrow()
            {
                console.scroll(steps);
            }
            glib::Propagation::Stop
        });
        view.add_controller(wheel);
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
            app.list();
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
            while changes.recv().await.is_some() {
                let Some(app) = weak.upgrade() else { break };
                app.list();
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
                Err(error) => app.show_error(error),
            }
        });
    }

    /// A new list: the selection stays on its machine, or goes to the first one of the list.
    fn listed(self: &Rc<Self>, machines: Vec<MachineInfo>) {
        let next = {
            let mut model = self.model.borrow_mut();
            model.machines = machines;
            model.listed = true;
            let keep = model
                .selected
                .clone()
                .filter(|uuid| model.machines.iter().any(|machine| &machine.uuid == uuid));
            keep.or_else(|| {
                qvirt_lib::group::arrange(&model.machines)
                    .first()
                    .and_then(|(_, members)| members.first())
                    .map(|machine| machine.uuid.clone())
            })
        };
        self.rebuild_list(next.as_deref());
        if next == self.model.borrow().selected {
            self.load_section();
            self.sync_screen();
            self.sync_all();
        } else {
            self.select(next);
        }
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
        let theme = icon_theme();
        let mut rows = Vec::new();
        for (name, members) in groups {
            if !name.is_empty() {
                self.list.append(&group_row(&name));
            }
            for machine in members {
                let row = machine_row(&machine, theme.as_ref());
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
        }
        self.load_section();
        self.sync_screen();
        self.sync_all();
    }

    fn section(&self) -> Section {
        let name = self.sections.visible_child_name();
        Section::ALL
            .into_iter()
            .find(|section| name.as_deref() == Some(section.id()))
            .unwrap_or(Section::Screen)
    }

    /// What the current section needs from the daemon.
    fn load_section(self: &Rc<Self>) {
        if self.section() == Section::Log {
            self.load_log();
        }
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
                Err(error) => app.show_error(error),
            }
        });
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
        self.model.borrow_mut().busy = true;
        self.sync_actions();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let done = daemon::call(&manager, move |manager| call(manager, uuid)).await;
            app.model.borrow_mut().busy = false;
            app.sync_actions();
            if let Err(error) = done {
                app.show_error(error);
            }
        });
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
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(fl!("delete-title", name = name))
            .detail(fl!("delete-body"))
            .buttons([fl!("cancel"), fl!("delete")])
            .cancel_button(0)
            .default_button(0)
            .build();
        let app = Rc::clone(self);
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |answer| {
            if answer == Ok(1) {
                app.act_on(uuid, |manager, uuid| async move { manager.delete_machine(&uuid).await });
            }
        });
    }

    /// A refusal or a failure, in a dialog; a daemon of another build asks for a restart.
    fn show_error(self: &Rc<Self>, error: String) {
        if error == qvirt_lib::OUTDATED {
            self.show_outdated(Outdated::side());
            return;
        }
        if self.model.borrow().dialogs.error {
            tracing::warn!("{error}");
            return;
        }
        self.model.borrow_mut().dialogs.error = true;
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(fl!("error-title"))
            .detail(error)
            .buttons([fl!("ok")])
            .cancel_button(0)
            .default_button(0)
            .build();
        let app = Rc::clone(self);
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |_| {
            app.model.borrow_mut().dialogs.error = false;
            // A screen that failed to open gets another try once the error is read.
            app.sync_screen();
        });
    }

    /// The window and the daemon are of different builds: restarting is the only way on, so
    /// the dialog has no other button.
    fn show_outdated(self: &Rc<Self>, side: Outdated) {
        if std::mem::replace(&mut self.model.borrow_mut().dialogs.outdated, true) {
            return;
        }
        let detail = match side {
            Outdated::Window => fl!("outdated-window"),
            Outdated::Daemon => fl!("outdated-daemon"),
        };
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(fl!("outdated-title"))
            .detail(detail)
            .buttons([fl!("restart")])
            .default_button(0)
            .build();
        let app = Rc::clone(self);
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |_| app.restart(side));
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

    /// Brings the screen in line with the selection, the section and the machine's state: the
    /// screen of the selected machine is open while it has a QEMU and the Screen section is
    /// open, and stays open on its own machine.
    fn sync_screen(self: &Rc<Self>) {
        let (selected, alive, manager) = {
            let model = self.model.borrow();
            (
                model.selected.clone(),
                model.selected_state().is_some_and(State::alive),
                model.manager.clone(),
            )
        };
        let Some(uuid) = selected else {
            self.close_screen();
            return self.sync_screen_page();
        };
        let current = match &*self.screen.borrow() {
            Screen::Open(console) => Some(console.uuid.clone()),
            Screen::Opening(opening) => Some(opening.clone()),
            Screen::Closed => None,
        };
        if alive && current.as_ref() == Some(&uuid) {
            return self.sync_screen_page();
        }
        self.close_screen();
        let Some(manager) = manager.filter(|_| alive && self.section() == Section::Screen) else {
            return self.sync_screen_page();
        };
        *self.screen.borrow_mut() = Screen::Opening(uuid.clone());
        self.sync_screen_page();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let opened = daemon::run(async move {
                let socket = manager.open_display(&asked).await?;
                Display::connect(OwnedFd::from(socket)).await
            })
            .await;
            app.display_opened(uuid, opened.map(Arc::new).map_err(|error| describe(&error)));
        });
    }

    fn display_opened(self: &Rc<Self>, uuid: String, opened: Result<Arc<Display>, String>) {
        let awaited = matches!(&*self.screen.borrow(), Screen::Opening(opening) if *opening == uuid);
        match opened {
            Ok(display) if awaited => {
                *self.screen.borrow_mut() = Screen::Open(Console::new(uuid, display));
                self.start_frames();
            }
            // Nobody waits for it any more: dropping it closes the connection.
            Ok(_) => {}
            Err(error) => {
                if awaited {
                    *self.screen.borrow_mut() = Screen::Closed;
                }
                self.show_error(error);
            }
        }
        self.sync_screen_page();
    }

    fn start_frames(self: &Rc<Self>) {
        if let Some(source) = self.frames.take() {
            source.remove();
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local(FRAME_INTERVAL, move || match weak.upgrade() {
            Some(app) => app.refresh_frame(),
            None => glib::ControlFlow::Break,
        });
        self.frames.replace(Some(source));
    }

    fn refresh_frame(&self) -> glib::ControlFlow {
        let (texture, first) = {
            let mut screen = self.screen.borrow_mut();
            let Screen::Open(console) = &mut *screen else {
                // The source goes away with the Break: nothing to remove later.
                self.frames.take();
                return glib::ControlFlow::Break;
            };
            let had_frame = console.has_frame;
            (console.take_texture(), !had_frame)
        };
        if let Some(texture) = texture {
            self.screen_page.view.set_texture(Some(texture));
            if first {
                self.sync_screen_page();
            }
        }
        glib::ControlFlow::Continue
    }

    /// Drops the display, and the keyboard with it.
    fn close_screen(&self) {
        self.release_keyboard();
        if let Some(source) = self.frames.take() {
            source.remove();
        }
        *self.screen.borrow_mut() = Screen::Closed;
        self.screen_page.view.set_texture(None);
    }

    /// The click that grabs the keyboard for the guest; under X11 the window grabs the keyboard,
    /// under Wayland the compositor gives it its own shortcuts as well when it allows that.
    fn capture(&self, event: &gdk::Event) {
        if !matches!(*self.screen.borrow(), Screen::Open(_)) || self.model.borrow().captured {
            return;
        }
        self.model.borrow_mut().captured = true;
        self.screen_page.view.grab_focus();
        if let Some(toplevel) = self.toplevel() {
            toplevel.inhibit_system_shortcuts(Some(event));
        }
        self.sync_hint();
    }

    /// The keyboard back to the window, with every key the guest holds let go of.
    fn release_keyboard(&self) {
        if !std::mem::replace(&mut self.model.borrow_mut().captured, false) {
            return;
        }
        if let Screen::Open(console) = &mut *self.screen.borrow_mut() {
            console.release_keys();
        }
        if let Some(toplevel) = self.toplevel() {
            toplevel.restore_system_shortcuts();
        }
        self.sync_hint();
    }

    fn toplevel(&self) -> Option<gdk::Toplevel> {
        self.window.surface().and_then(|surface| surface.downcast().ok())
    }

    /// A key of the window's: the guest's while it has the keyboard. The right Ctrl gives the
    /// keyboard back and never reaches the guest.
    fn key(&self, keycode: u32, pressed: bool) -> glib::Propagation {
        if !self.model.borrow().captured {
            return glib::Propagation::Proceed;
        }
        let Some(code) = evdev(keycode) else {
            return glib::Propagation::Stop;
        };
        if code == RIGHT_CTRL {
            if pressed {
                self.release_keyboard();
            }
            return glib::Propagation::Stop;
        }
        if let Screen::Open(console) = &mut *self.screen.borrow_mut() {
            console.key(code, pressed);
        }
        glib::Propagation::Stop
    }

    fn pointer(&self, x: f64, y: f64) {
        let guest = self.screen_page.view.to_guest(x, y);
        if let Screen::Open(console) = &mut *self.screen.borrow_mut() {
            console.pointer_inside = guest.is_some();
            if let Some((x, y)) = guest {
                console.pointer(x, y);
            }
        }
    }

    /// A mouse button on the screen: the left one grabs the keyboard, and the click goes to
    /// the guest as well.
    fn button(&self, event: &gdk::Event) -> glib::Propagation {
        let pressed = match event.event_type() {
            gdk::EventType::ButtonPress => true,
            gdk::EventType::ButtonRelease => false,
            _ => return glib::Propagation::Proceed,
        };
        let Some(button) = event.downcast_ref::<gdk::ButtonEvent>().map(gdk::ButtonEvent::button) else {
            return glib::Propagation::Proceed;
        };
        if pressed && button == gdk::BUTTON_PRIMARY {
            self.capture(event);
        }
        if let Screen::Open(console) = &*self.screen.borrow() {
            console.button(button, pressed);
        }
        glib::Propagation::Stop
    }

    fn sync_all(&self) {
        self.sync_body();
        self.sync_title();
        self.sync_actions();
        self.sync_screen_page();
        self.sync_log();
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
            Some(machine) => fl!("window-title", name = machine.name.clone(), state = names::state(machine.state())),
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

    fn sync_screen_page(&self) {
        let state = self.model.borrow().selected_state();
        let page = &self.screen_page;
        if state.is_some_and(State::alive) {
            let framed = matches!(&*self.screen.borrow(), Screen::Open(console) if console.has_frame);
            page.stack.set_visible_child_name(if framed { "screen" } else { "waiting" });
        } else {
            page.off_label.set_text(&if state == Some(State::Saved) {
                fl!("machine-saved")
            } else {
                fl!("machine-stopped")
            });
            page.stack.set_visible_child_name("off");
        }
        self.sync_hint();
    }

    fn sync_hint(&self) {
        self.screen_page.hint.set_text(&if self.model.borrow().captured {
            fl!("screen-hint-captured")
        } else {
            fl!("screen-hint-click")
        });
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

/// The strip of actions above the list and the page.
fn strip() -> (gtk::Box, Actions) {
    let strip = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_SMALL);
    strip.set_margin_top(SPACE_SMALL);
    strip.set_margin_bottom(SPACE_SMALL);
    strip.set_margin_start(SPACE_SMALL);
    strip.set_margin_end(SPACE_SMALL);

    let (start, start_label) = action("media-playback-start-symbolic", &fl!("start"));
    let (pause, _) = action("media-playback-pause-symbolic", &fl!("pause"));
    let (save, _) = action("document-save-symbolic", &fl!("save-state"));
    let (shutdown, _) = action("system-shutdown-symbolic", &fl!("shutdown"));
    let power_off = tool("process-stop-symbolic", &fl!("power-off"));
    let discard = tool("edit-clear-symbolic", &fl!("discard-state"));
    let (delete, _) = action("edit-delete-symbolic", &fl!("delete"));

    for button in [&start, &pause, &save, &shutdown] {
        strip.append(button);
    }
    strip.append(&separator());
    strip.append(&power_off);
    strip.append(&discard);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    strip.append(&spacer);
    strip.append(&delete);

    let actions = Actions {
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
    let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_SMALL);
    if drawable(icon_theme().as_ref(), icon) {
        content.append(&gtk::Image::from_icon_name(icon));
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
    if drawable(icon_theme().as_ref(), icon) {
        button.set_icon_name(icon);
    } else {
        button.set_label(name);
    }
    button
}

fn separator() -> gtk::Separator {
    let separator = gtk::Separator::new(gtk::Orientation::Vertical);
    separator.set_margin_top(SPACE_SMALL);
    separator.set_margin_bottom(SPACE_SMALL);
    separator
}

/// Everything under the strip: the list and the sections, or a word in their place.
#[allow(clippy::type_complexity)]
fn body() -> (gtk::Stack, gtk::ListBox, gtk::Stack, gtk::Stack, ScreenPage, gtk::TextBuffer, gtk::Button) {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.add_css_class("navigation-sidebar");
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .width_request(LIST_WIDTH)
        .build();

    let sections = gtk::Stack::new();
    sections.set_vexpand(true);
    let screen_page = screen_page();
    sections.add_titled(&screen_page.stack, Some(Section::Screen.id()), &Section::Screen.title());
    let (log, log_text, log_refresh) = log_page();
    sections.add_titled(&log, Some(Section::Log.id()), &Section::Log.title());
    let switcher = gtk::StackSwitcher::builder()
        .stack(&sections)
        .halign(gtk::Align::Start)
        .margin_top(SPACE)
        .margin_start(SPACE)
        .margin_end(SPACE)
        .build();
    let machine = gtk::Box::new(gtk::Orientation::Vertical, 0);
    machine.append(&switcher);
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
    body.add_named(&centered(&fl!("no-machines")), Some("empty"));
    body.add_named(&machines, Some("machines"));
    (body, list, right, sections, screen_page, log_text, log_refresh)
}

/// The Screen section: a word and the start button for a machine without a QEMU, a word while
/// the screen opens, then the screen with a hint and Ctrl+Alt+Del under it.
fn screen_page() -> ScreenPage {
    let off_label = gtk::Label::new(None);
    let start = gtk::Button::builder()
        .label(fl!("start"))
        .css_classes(["suggested-action"])
        .halign(gtk::Align::Center)
        .build();
    let off = gtk::Box::new(gtk::Orientation::Vertical, SPACE);
    off.set_valign(gtk::Align::Center);
    off.append(&off_label);
    off.append(&start);

    let view = ScreenView::default();
    let hint = gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["dim-label"])
        .build();
    let ctrl_alt_del = gtk::Button::with_label(&fl!("ctrl-alt-del"));
    let under = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_SMALL);
    under.append(&hint);
    under.append(&ctrl_alt_del);
    let screen = gtk::Box::new(gtk::Orientation::Vertical, SPACE_SMALL);
    padded(&screen);
    screen.append(&view);
    screen.append(&under);

    let stack = gtk::Stack::new();
    stack.add_named(&off, Some("off"));
    stack.add_named(&centered(&fl!("waiting-screen")), Some("waiting"));
    stack.add_named(&screen, Some("screen"));
    ScreenPage {
        stack,
        off_label,
        start,
        view,
        hint,
        ctrl_alt_del,
    }
}

/// The Log section: the refresh button, and the journal's lines under it.
fn log_page() -> (gtk::Box, gtk::TextBuffer, gtk::Button) {
    let refresh = gtk::Button::builder().label(fl!("refresh")).halign(gtk::Align::End).build();
    let text = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .build();
    let scroll = gtk::ScrolledWindow::builder().child(&text).vexpand(true).build();
    let page = gtk::Box::new(gtk::Orientation::Vertical, SPACE_SMALL);
    padded(&page);
    page.append(&refresh);
    page.append(&scroll);
    (page, text.buffer(), refresh)
}

fn padded(widget: &impl IsA<gtk::Widget>) {
    widget.set_margin_top(SPACE);
    widget.set_margin_bottom(SPACE);
    widget.set_margin_start(SPACE);
    widget.set_margin_end(SPACE);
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

/// A group's heading in the list: its name in bold; it selects nothing.
fn group_row(name: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .margin_top(SPACE)
        .margin_start(SPACE_SMALL)
        .build();
    label.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(name)));
    gtk::ListBoxRow::builder()
        .child(&label)
        .selectable(false)
        .activatable(false)
        .focusable(false)
        .build()
}

/// A machine in the list: its icon, its name and under it its state and system. The icon is
/// the machine's own, else the first of `FALLBACK_ICONS` the theme has; with none of them the
/// place stays empty rather than show GTK's missing image.
fn machine_row(machine: &MachineInfo, theme: Option<&gtk::IconTheme>) -> gtk::ListBoxRow {
    let image = gtk::Image::builder().pixel_size(MACHINE_ICON_SIZE).build();
    let icon = std::iter::once(machine.icon.as_str())
        .chain(FALLBACK_ICONS)
        .find(|icon| !icon.is_empty() && drawable(theme, icon));
    if let Some(icon) = icon {
        image.set_icon_name(Some(icon));
    }
    let name = gtk::Label::builder()
        .label(&machine.name)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    let summary = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["dim-label"])
        .build();
    summary.set_markup(&format!("<small>{}</small>", glib::markup_escape_text(&names::summary(machine))));
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    lines.set_valign(gtk::Align::Center);
    lines.append(&name);
    lines.append(&summary);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_SMALL);
    content.set_margin_top(SPACE_SMALL / 2);
    content.set_margin_bottom(SPACE_SMALL / 2);
    content.append(&image);
    content.append(&lines);
    gtk::ListBoxRow::builder().child(&content).build()
}

/// Runs this window's program anew in this process; returns only when that failed.
fn restart_window() -> std::io::Error {
    let mut args = std::env::args_os();
    let program = args.next().unwrap_or_else(|| APP_BINARY.into());
    tracing::info!("restarting {}", program.to_string_lossy());
    std::process::Command::new(program).args(args).exec()
}
