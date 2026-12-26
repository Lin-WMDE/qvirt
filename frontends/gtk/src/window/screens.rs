// SPDX-License-Identifier: GPL-3.0-only

//! The screens of the machines: the one embedded in the Screen section and those in windows of
//! their own, their frames, their lights and the keyboard grab of the embedded one.

use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib, pango};

use qvirt_lib::display::Display;
use qvirt_lib::{State, describe};

use super::screen_menu::WindowMenu;
use super::{App, ICON, SPACE_S, SPACE_XS, SPACE_XXS, Section, centered, icon_theme, machine_icon, margins, padded};
use qvirt_ui::desktop;
use qvirt_ui::fl;
use qvirt_ui::lights::{Light, devices_after, lights};

use crate::daemon;
use crate::screen::{Console, Lights, RIGHT_CTRL, ScreenView, evdev};

/// How often a screen takes a new frame: at most about 30 times a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// How often an open screen asks what the machine's devices did, for their lights.
const ACTIVITY_INTERVAL: Duration = Duration::from_millis(250);
/// The screen window's size and its least.
const WINDOW_SIZE: (i32, i32) = (1024, 800);
const WINDOW_MIN: (i32, i32) = (320, 240);
/// What a button pinned from a screen window starts.
const EXEC: &str = "qvirt-gtk";

/// The screen of the selected machine.
// reason: the application has one.
#[allow(clippy::large_enum_variant)]
pub(super) enum Screen {
    /// No display is open for it.
    Closed,
    /// `OpenDisplay` is under way for this machine.
    Opening(String),
    Embedded(Console),
    /// It is in the screen window with this key.
    Detached(u32),
}

/// Where a screen is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Embedded,
    Window(u32),
}

/// A machine's screen in a window of its own: every key that reaches the window is the guest's.
pub(super) struct ConsoleWindow {
    pub(super) key: u32,
    pub(super) window: gtk::ApplicationWindow,
    pub(super) view: ScreenView,
    lights: Lights,
    pub(super) console: Console,
    /// The place of the menu bar over the screen, and what the menus and the fitting keep.
    pub(super) menu_place: gtk::Box,
    pub(super) menu: WindowMenu,
}

/// The Screen section: a word and the start button for a machine without a QEMU, a word while
/// the screen opens, the screen with its tools under it, or a word and two buttons while the
/// screen is in its own window.
pub(super) struct ScreenPage {
    /// `off`, `waiting`, `screen` or `detached`.
    pub(super) stack: gtk::Stack,
    off_label: gtk::Label,
    pub(super) start: gtk::Button,
    view: ScreenView,
    hint: gtk::Label,
    lights: Lights,
    ctrl_alt_del: gtk::Button,
    detach: gtk::Button,
    attach: gtk::Button,
    detached_ctrl_alt_del: gtk::Button,
}

impl ScreenPage {
    pub(super) fn new() -> Self {
        let off_label = gtk::Label::new(None);
        let start = gtk::Button::builder().label(fl!("start")).halign(gtk::Align::Center).build();
        // Added, not set in the builder, where it would replace the button's `text-button` class.
        start.add_css_class("suggested-action");
        let off = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        off.set_valign(gtk::Align::Center);
        off.append(&off_label);
        off.append(&start);

        let view = ScreenView::default();
        let hint = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let lights = Lights::default();
        let ctrl_alt_del = gtk::Button::with_label(&fl!("ctrl-alt-del"));
        let detach = gtk::Button::with_label(&fl!("detach"));
        // The screen's own tools sit under it, apart from the machine's buttons.
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        tools.append(&hint);
        tools.append(&lights.widget);
        tools.append(&ctrl_alt_del);
        tools.append(&detach);
        let screen = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XS);
        padded(&screen);
        screen.append(&view);
        screen.append(&tools);

        let attach = gtk::Button::with_label(&fl!("attach"));
        let detached_ctrl_alt_del = gtk::Button::with_label(&fl!("ctrl-alt-del"));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        buttons.set_halign(gtk::Align::Center);
        buttons.append(&attach);
        buttons.append(&detached_ctrl_alt_del);
        let detached = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        detached.set_valign(gtk::Align::Center);
        detached.append(&gtk::Label::new(Some(&fl!("screen-detached"))));
        detached.append(&buttons);

        let stack = gtk::Stack::new();
        stack.add_named(&off, Some("off"));
        stack.add_named(&centered(&fl!("waiting-screen")), Some("waiting"));
        stack.add_named(&screen, Some("screen"));
        stack.add_named(&detached, Some("detached"));
        Self {
            stack,
            off_label,
            start,
            view,
            hint,
            lights,
            ctrl_alt_del,
            detach,
            attach,
            detached_ctrl_alt_del,
        }
    }
}

impl App {
    /// Wires the Screen section's buttons and its screen.
    pub(super) fn connect_screen(self: &Rc<Self>) {
        let page = &self.screen_page;
        self.on_click(&page.start, Self::start_or_resume);
        self.on_click(&page.ctrl_alt_del, Self::ctrl_alt_del);
        self.on_click(&page.detached_ctrl_alt_del, Self::ctrl_alt_del);
        self.on_click(&page.detach, Self::detach);
        self.on_click(&page.attach, Self::attach);
        self.wire_screen(&page.view, Target::Embedded);
        self.wire_lights(&page.lights, Target::Embedded);

        // Keys reach the guest before the window sees them: no focus moves, no shortcut fires
        // while the guest has the keyboard. Else F11 maximizes the main window or brings it
        // back, as in the WMDE window.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, keyval, keycode, _| match weak.upgrade() {
            Some(app) => match app.key(keycode, true) {
                glib::Propagation::Proceed if keyval == gdk::Key::F11 => {
                    if app.window.is_maximized() {
                        app.window.unmaximize();
                    } else {
                        app.window.maximize();
                    }
                    glib::Propagation::Stop
                }
                propagation => propagation,
            },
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
    }

    /// The pointer, the buttons and the wheel over a screen go to its console; a press of the
    /// left button on the embedded one grabs the keyboard as well.
    fn wire_screen(self: &Rc<Self>, view: &ScreenView, target: Target) {
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        let over = view.clone();
        motion.connect_motion(move |_, x, y| {
            let guest = over.to_guest(x, y);
            if let Some(app) = weak.upgrade() {
                app.with_console(target, |console| {
                    console.pointer_inside = guest.is_some();
                    if let Some((x, y)) = guest {
                        console.pointer(x, y);
                    }
                });
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(app) = weak.upgrade() {
                app.with_console(target, |console| console.pointer_inside = false);
            }
        });
        view.add_controller(motion);

        let buttons = gtk::EventControllerLegacy::new();
        let weak = Rc::downgrade(self);
        buttons.connect_event(move |_, event| match weak.upgrade() {
            Some(app) => app.button(target, event),
            None => glib::Propagation::Proceed,
        });
        view.add_controller(buttons);

        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        let weak = Rc::downgrade(self);
        wheel.connect_scroll(move |_, _, steps| {
            if let Some(app) = weak.upgrade() {
                app.with_console(target, |console| console.scroll(steps));
            }
            glib::Propagation::Stop
        });
        view.add_controller(wheel);
    }

    /// Runs `act` on the console of `target`, if it is open.
    pub(super) fn with_console<R>(&self, target: Target, act: impl FnOnce(&mut Console) -> R) -> Option<R> {
        match target {
            Target::Embedded => match &mut *self.screen.borrow_mut() {
                Screen::Embedded(console) => Some(act(console)),
                _ => None,
            },
            Target::Window(key) => self
                .windows
                .borrow_mut()
                .iter_mut()
                .find(|window| window.key == key)
                .map(|window| act(&mut window.console)),
        }
    }

    /// The selected machine's screen, wherever it is.
    fn selected_target(&self) -> Option<Target> {
        match &*self.screen.borrow() {
            Screen::Embedded(_) => Some(Target::Embedded),
            Screen::Detached(key) => Some(Target::Window(*key)),
            Screen::Closed | Screen::Opening(_) => None,
        }
    }

    fn ctrl_alt_del(self: &Rc<Self>) {
        if let Some(target) = self.selected_target() {
            self.with_console(target, |console| console.ctrl_alt_del());
        }
    }

    /// Brings the screen in line with the selection, the section and the machine's state: the
    /// selected machine's screen is in its own window if it has one; otherwise it is open while
    /// the machine has a QEMU and the Screen section is open, and stays open on its own machine.
    pub(super) fn sync_screen(self: &Rc<Self>) {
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
        let window = self
            .windows
            .borrow()
            .iter()
            .find(|window| window.console.uuid == uuid)
            .map(|window| window.key);
        if let Some(key) = window {
            self.close_screen();
            *self.screen.borrow_mut() = Screen::Detached(key);
            return self.sync_screen_page();
        }
        let current = match &*self.screen.borrow() {
            Screen::Embedded(console) => Some(console.uuid.clone()),
            Screen::Opening(opening) => Some(opening.clone()),
            Screen::Closed | Screen::Detached(_) => None,
        };
        if alive && current.as_ref() == Some(&uuid) {
            return self.sync_screen_page();
        }
        self.close_screen();
        let Some(manager) = manager.filter(|_| alive && matches!(self.section(), Section::Screen | Section::Overview)) else {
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
                let name = self
                    .model
                    .borrow()
                    .machines
                    .iter()
                    .find(|machine| machine.uuid == uuid)
                    .map_or_else(|| uuid.clone(), |machine| machine.name.clone());
                *self.screen.borrow_mut() = Screen::Embedded(Console::new(uuid, name, display));
                self.screen_page.lights.show(Vec::new());
                self.start_timers();
            }
            // Nobody waits for it any more: dropping it closes the connection.
            Ok(_) => {}
            // Still awaited: the list read again tells whether the machine still runs.
            Err(error) if awaited => {
                *self.screen_error_after_list.borrow_mut() = Some((uuid, error));
                self.list();
            }
            // Another machine was selected meanwhile.
            Err(error) => tracing::warn!("the screen of {uuid} not opened: {error}"),
        }
        self.sync_screen_page();
    }

    /// After the list read again: a screen that did not open is the message if it is still
    /// awaited; one whose machine stopped, or another was selected, goes to the journal alone.
    pub(super) fn screen_error_listed(self: &Rc<Self>) {
        let Some((uuid, error)) = self.screen_error_after_list.borrow_mut().take() else { return };
        let awaited = matches!(&*self.screen.borrow(), Screen::Opening(opening) if *opening == uuid);
        if awaited {
            *self.screen.borrow_mut() = Screen::Closed;
            self.show_error(error);
            self.sync_screen_page();
        } else {
            tracing::warn!("the screen of {uuid} not opened: {error}");
        }
    }

    /// The list could not be read again: a screen still awaited closes, and its error goes to
    /// the journal, as the list's error is the message.
    pub(super) fn screen_error_after_list_failed(&self) {
        let Some((uuid, error)) = self.screen_error_after_list.borrow_mut().take() else { return };
        if matches!(&*self.screen.borrow(), Screen::Opening(opening) if *opening == uuid) {
            *self.screen.borrow_mut() = Screen::Closed;
            self.sync_screen_page();
        }
        tracing::warn!("the screen of {uuid} not opened: {error}");
    }

    /// Starts the frame timer and the lights' unless they run; each stops itself when no screen is
    /// open any more.
    fn start_timers(self: &Rc<Self>) {
        if self.frames.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let source = glib::timeout_add_local(FRAME_INTERVAL, move || match weak.upgrade() {
                Some(app) => app.refresh_frames(),
                None => glib::ControlFlow::Break,
            });
            self.frames.replace(Some(source));
        }
        if self.activity.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let source = glib::timeout_add_local(ACTIVITY_INTERVAL, move || match weak.upgrade() {
                Some(app) => app.read_activity(),
                None => glib::ControlFlow::Break,
            });
            self.activity.replace(Some(source));
        }
    }

    /// The last frame of the selected machine's screen, wherever it is.
    pub(super) fn selected_texture(&self) -> Option<gdk::Texture> {
        match &*self.screen.borrow() {
            Screen::Embedded(console) => console.texture.clone(),
            Screen::Detached(key) => self
                .windows
                .borrow()
                .iter()
                .find(|window| window.key == *key)
                .and_then(|window| window.console.texture.clone()),
            Screen::Closed | Screen::Opening(_) => None,
        }
    }

    fn any_console(&self) -> bool {
        matches!(*self.screen.borrow(), Screen::Embedded(_)) || !self.windows.borrow().is_empty()
    }

    fn refresh_frames(&self) -> glib::ControlFlow {
        if !self.any_console() {
            // The source goes away with the Break: nothing to remove later.
            self.frames.take();
            return glib::ControlFlow::Break;
        }
        let embedded = match &mut *self.screen.borrow_mut() {
            Screen::Embedded(console) => {
                let first = console.texture.is_none();
                console.refresh().then(|| (console.texture.clone(), first))
            }
            _ => None,
        };
        if let Some((texture, first)) = embedded {
            self.screen_page.view.set_texture(texture);
            if first {
                self.sync_screen_page();
            }
            self.sync_thumbnail();
        }
        let windows: Vec<(ScreenView, Option<gdk::Texture>)> = self
            .windows
            .borrow_mut()
            .iter_mut()
            .filter_map(|window| window.console.refresh().then(|| (window.view.clone(), window.console.texture.clone())))
            .collect();
        let changed = !windows.is_empty();
        for (view, texture) in windows {
            view.set_texture(texture);
        }
        for window in self.windows.borrow_mut().iter_mut() {
            window.console.follow_area(Some((window.view.width(), window.view.height())));
        }
        if let Screen::Embedded(console) = &mut *self.screen.borrow_mut() {
            console.follow_area(None);
        }
        if changed {
            self.sync_thumbnail();
        }
        glib::ControlFlow::Continue
    }

    /// Asks `DeviceActivity` of the machine of every open screen that has no question under way.
    fn read_activity(self: &Rc<Self>) -> glib::ControlFlow {
        if !self.any_console() {
            self.activity.take();
            return glib::ControlFlow::Break;
        }
        let Some(manager) = self.model.borrow().manager.clone() else {
            return glib::ControlFlow::Continue;
        };
        let mut asked: Vec<String> = Vec::new();
        let mut ask = |console: &mut Console| {
            if !console.devices_pending {
                console.devices_pending = true;
                asked.push(console.uuid.clone());
            }
        };
        if let Screen::Embedded(console) = &mut *self.screen.borrow_mut() {
            ask(console);
        }
        for window in self.windows.borrow_mut().iter_mut() {
            ask(&mut window.console);
        }
        for uuid in asked {
            let app = Rc::clone(self);
            let manager = manager.clone();
            glib::spawn_future_local(async move {
                let machine = uuid.clone();
                let activity =
                    daemon::call(&manager, move |manager| async move { manager.device_activity(&machine).await }).await;
                app.activity_read(&uuid, activity);
            });
        }
        glib::ControlFlow::Continue
    }

    fn activity_read(&self, uuid: &str, activity: Result<Vec<qvirt_lib::stats::DeviceActivity>, String>) {
        let settle = |console: &mut Console| {
            console.devices_pending = false;
            console.devices = match &activity {
                Ok(readings) => devices_after(&console.devices, readings.clone()),
                // A machine that just stopped has no devices to light.
                Err(_) => Vec::new(),
            };
            console.devices.clone()
        };
        let embedded = match &mut *self.screen.borrow_mut() {
            Screen::Embedded(console) if console.uuid == uuid => Some(settle(console)),
            _ => None,
        };
        if let Some(devices) = embedded {
            self.screen_page.lights.show(lights(&devices, &self.selected_cables()));
        }
        let windows: Vec<(Lights, Vec<Light>)> = self
            .windows
            .borrow_mut()
            .iter_mut()
            .filter(|window| window.console.uuid == uuid)
            .map(|window| (window.lights.clone(), lights(&settle(&mut window.console), &window.menu.cables())))
            .collect();
        for (row, lights) in windows {
            row.show(lights);
        }
        if let Err(error) = activity {
            tracing::debug!("no device activity of {uuid}: {error}");
        }
    }

    /// Whether the cable of each card of the selected machine is in; the embedded screen is its.
    fn selected_cables(&self) -> Vec<bool> {
        self.model.borrow().networks.iter().flatten().map(|card| card.link).collect()
    }

    /// The right button on the network's light opens the menu of the cables.
    fn wire_lights(self: &Rc<Self>, row: &Lights, target: Target) {
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, x, y| {
            if let Some(app) = weak.upgrade() {
                app.open_cables(target, x, y);
            }
        });
        row.widget.add_controller(click);
    }

    /// The lights under the screen `target`.
    pub(super) fn lights_of(&self, target: Target) -> Option<Lights> {
        match target {
            Target::Embedded => Some(self.screen_page.lights.clone()),
            Target::Window(key) => self.windows.borrow().iter().find(|window| window.key == key).map(|window| window.lights.clone()),
        }
    }

    /// Drops the embedded display, and the keyboard with it; a detached one stays with its window.
    pub(super) fn close_screen(&self) {
        self.release_keyboard();
        *self.screen.borrow_mut() = Screen::Closed;
        self.screen_page.view.set_texture(None);
        self.screen_page.lights.show(Vec::new());
    }

    /// Moves the embedded screen into a window of its own, on the same connection.
    fn detach(self: &Rc<Self>) {
        self.release_keyboard();
        // Taken first: the scrutinee's borrow would last the whole match.
        let taken = std::mem::replace(&mut *self.screen.borrow_mut(), Screen::Closed);
        let console = match taken {
            Screen::Embedded(console) => console,
            other => {
                *self.screen.borrow_mut() = other;
                return;
            }
        };
        let key = self.next_window.get();
        self.next_window.set(key + 1);

        let view = ScreenView::default();
        view.set_texture(console.texture.clone());
        // The cards as the main window has them, until this one reads its own.
        let menu = WindowMenu::new(self.model.borrow().networks.clone().unwrap_or_default());
        let row = Lights::default();
        row.show(lights(&console.devices, &menu.cables()));
        // The window's status line: the lights of the machine's devices.
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        margins(&status, SPACE_XXS, SPACE_XS);
        status.append(&row.widget);
        // The menus come with the window's first `sync_window_menus`.
        let menu_place = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&menu_place);
        content.append(&view);
        content.append(&status);
        let mut builder = gtk::ApplicationWindow::builder()
            .title(&console.name)
            .icon_name(self.window_icon(&console.uuid))
            .default_width(WINDOW_SIZE.0)
            .default_height(WINDOW_SIZE.1)
            .child(&content);
        if let Some(application) = self.window.application() {
            builder = builder.application(&application);
        }
        let window = builder.build();
        // In a group of its own: a modal message over the main window holds that window alone, not
        // the guest's too, which may lie over the message.
        gtk::WindowGroup::new().add_window(&window);
        window.set_size_request(WINDOW_MIN.0, WINDOW_MIN.1);
        self.write_entry(&console.uuid);
        set_app_id(&window, &console.uuid);
        self.wire_screen(&view, Target::Window(key));
        self.wire_lights(&row, Target::Window(key));

        // Every key that reaches the window is the guest's.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, _, keycode, _| {
            if let (Some(app), Some(code)) = (weak.upgrade(), evdev(keycode)) {
                app.with_console(Target::Window(key), |console| console.key(code, true));
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        keys.connect_key_released(move |_, _, keycode, _| {
            if let (Some(app), Some(code)) = (weak.upgrade(), evdev(keycode)) {
                app.with_console(Target::Window(key), |console| console.key(code, false));
            }
        });
        window.add_controller(keys);
        // A key released elsewhere would stay down in the guest.
        let weak = Rc::downgrade(self);
        window.connect_is_active_notify(move |window| {
            if let Some(app) = weak.upgrade().filter(|_| !window.is_active()) {
                app.with_console(Target::Window(key), Console::release_keys);
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.window_closed(key);
            }
            glib::Propagation::Proceed
        });

        self.windows.borrow_mut().push(ConsoleWindow {
            key,
            window: window.clone(),
            view,
            lights: row,
            console,
            menu_place,
            menu,
        });
        let weak = Rc::downgrade(self);
        window.connect_fullscreened_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.sync_window_menus();
            }
        });
        self.sync_window_menus();
        self.load_window_info();
        self.read_usb();
        *self.screen.borrow_mut() = Screen::Detached(key);
        self.screen_page.view.set_texture(None);
        self.screen_page.lights.show(Vec::new());
        self.sync_screen_page();
        window.present();
    }

    /// Closes the selected machine's screen window: its screen comes back.
    fn attach(self: &Rc<Self>) {
        let Screen::Detached(key) = *self.screen.borrow() else {
            return;
        };
        let window = self.windows.borrow().iter().find(|window| window.key == key).map(|window| window.window.clone());
        if let Some(window) = window {
            window.close();
        }
    }

    /// A screen window closed: the guest gets its held keys back. The selected machine's screen
    /// comes back into the Screen section on the same connection if the machine runs and the
    /// section is open; any other closes its connection.
    fn window_closed(self: &Rc<Self>, key: u32) {
        let closed = {
            let mut windows = self.windows.borrow_mut();
            windows
                .iter()
                .position(|window| window.key == key)
                .map(|index| windows.remove(index))
        };
        let Some(mut closed) = closed else {
            return;
        };
        closed.console.release_keys();
        if !matches!(*self.screen.borrow(), Screen::Detached(detached) if detached == key) {
            return;
        }
        let fits = {
            let model = self.model.borrow();
            model.selected.as_ref() == Some(&closed.console.uuid)
                && model.selected_state().is_some_and(State::alive)
        } && self.section() == Section::Screen;
        if fits {
            closed.console.pointer_inside = false;
            self.screen_page.view.set_texture(closed.console.texture.clone());
            self.screen_page.lights.show(lights(&closed.console.devices, &self.selected_cables()));
            *self.screen.borrow_mut() = Screen::Embedded(closed.console);
        } else {
            *self.screen.borrow_mut() = Screen::Closed;
        }
        self.sync_screen();
    }

    /// Closes the screen windows of machines that no longer run.
    pub(super) fn close_stopped_windows(&self) {
        let gone: Vec<gtk::ApplicationWindow> = {
            let model = self.model.borrow();
            self.windows
                .borrow()
                .iter()
                .filter(|window| {
                    !model
                        .machines
                        .iter()
                        .any(|machine| machine.uuid == window.console.uuid && machine.state().is_some_and(State::alive))
                })
                .map(|window| window.window.clone())
                .collect()
        };
        for window in gone {
            window.close();
        }
    }

    /// The icon of the machine `uuid`'s screen window, QVirt's where the machine has none the
    /// theme draws. On X11 it is the window's own (`_NET_WM_ICON`), which the task bar shows.
    fn window_icon(&self, uuid: &str) -> String {
        let model = self.model.borrow();
        let icon = model.machines.iter().find(|machine| machine.uuid == uuid).map_or("", |machine| machine.icon.as_str());
        machine_icon(icon).unwrap_or_else(|| ICON.to_owned())
    }

    /// The desktop entry of the machine `uuid`, before its screen window opens: a task bar under
    /// Wayland finds the window's name and icon there by its app id. The icon is the system
    /// theme's, else `computer`, as the task bar does not see the window's own.
    fn write_entry(&self, uuid: &str) {
        let Some(dir) = desktop::applications_dir() else { return };
        let (name, icon) = {
            let model = self.model.borrow();
            let Some(machine) = model.machines.iter().find(|machine| machine.uuid == uuid) else { return };
            (machine.name.clone(), machine.icon.clone())
        };
        let themed = !icon.is_empty() && icon_theme().is_some_and(|theme| theme.has_icon(&icon));
        let icon = if themed { icon.as_str() } else { qvirt_lib::icons::FALLBACK };
        if let Err(error) = desktop::write(&dir, uuid, &name, icon, EXEC) {
            tracing::warn!("no desktop entry for machine {uuid} in {}: {error}", dir.display());
        }
    }

    /// Removes the desktop entries of machines the list no longer has, deleted here or elsewhere.
    pub(super) fn prune_entries(&self) {
        let Some(dir) = desktop::applications_dir() else { return };
        let model = self.model.borrow();
        let known: Vec<&str> = model.machines.iter().map(|machine| machine.uuid.as_str()).collect();
        if let Err(error) = desktop::prune(&dir, &known) {
            tracing::warn!("the machines' desktop entries in {} not pruned: {error}", dir.display());
        }
    }

    /// The screen windows' icons after the machines' settings.
    pub(super) fn follow_window_icons(&self) {
        for window in self.windows.borrow().iter() {
            let icon = self.window_icon(&window.console.uuid);
            if window.window.icon_name().as_deref() != Some(icon.as_str()) {
                window.window.set_icon_name(Some(&icon));
            }
        }
    }

    /// A renamed machine's screens take its new name: a screen window in its title and in the
    /// desktop entry the task bar shows it by.
    pub(super) fn follow_window_names(&self) {
        let named = |uuid: &str| {
            let model = self.model.borrow();
            model.machines.iter().find(|machine| machine.uuid == uuid).map(|machine| machine.name.clone())
        };
        let renamed: Vec<(gtk::ApplicationWindow, String, String)> = self
            .windows
            .borrow_mut()
            .iter_mut()
            .filter_map(|window| {
                let name = named(&window.console.uuid).filter(|name| *name != window.console.name)?;
                window.console.name.clone_from(&name);
                Some((window.window.clone(), window.console.uuid.clone(), name))
            })
            .collect();
        for (window, uuid, name) in renamed {
            window.set_title(Some(&name));
            self.write_entry(&uuid);
        }
        if let Screen::Embedded(console) = &mut *self.screen.borrow_mut()
            && let Some(name) = named(&console.uuid)
        {
            console.name = name;
        }
    }

    /// Closes every screen window: the main window is closing.
    pub(super) fn close_windows(&self) {
        let all: Vec<gtk::ApplicationWindow> = self.windows.borrow().iter().map(|window| window.window.clone()).collect();
        for window in all {
            window.close();
        }
    }

    /// The click that grabs the keyboard for the guest; under X11 the window grabs the keyboard,
    /// under Wayland the compositor gives it its own shortcuts as well when it allows that.
    fn capture(&self, event: &gdk::Event) {
        if !matches!(*self.screen.borrow(), Screen::Embedded(_)) || self.model.borrow().captured {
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
    pub(super) fn release_keyboard(&self) {
        if !std::mem::replace(&mut self.model.borrow_mut().captured, false) {
            return;
        }
        if let Screen::Embedded(console) = &mut *self.screen.borrow_mut() {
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

    /// A key of the main window: the guest's while it has the keyboard. The right Ctrl gives the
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
        self.with_console(Target::Embedded, |console| console.key(code, pressed));
        glib::Propagation::Stop
    }

    /// A mouse button on a screen: on the embedded one the left one grabs the keyboard, and the
    /// click goes to the guest as well.
    fn button(&self, target: Target, event: &gdk::Event) -> glib::Propagation {
        let pressed = match event.event_type() {
            gdk::EventType::ButtonPress => true,
            gdk::EventType::ButtonRelease => false,
            _ => return glib::Propagation::Proceed,
        };
        let Some(button) = event.downcast_ref::<gdk::ButtonEvent>().map(gdk::ButtonEvent::button) else {
            return glib::Propagation::Proceed;
        };
        if target == Target::Embedded && pressed && button == gdk::BUTTON_PRIMARY {
            self.capture(event);
        }
        self.with_console(target, |console| console.button(button, pressed));
        glib::Propagation::Stop
    }

    pub(super) fn sync_screen_page(&self) {
        let state = self.model.borrow().selected_state();
        let page = &self.screen_page;
        if state.is_some_and(State::alive) {
            let shown = match &*self.screen.borrow() {
                Screen::Embedded(console) if console.texture.is_some() => "screen",
                Screen::Detached(_) => "detached",
                _ => "waiting",
            };
            page.stack.set_visible_child_name(shown);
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
}

/// The window's own app id under Wayland, the machine's, by which the task bar finds its desktop
/// entry; under X11 the window's own icon stands for it. Once the window is mapped: GDK gives the
/// toplevel the program's id when it shows it, and takes another only for one shown.
fn set_app_id(window: &gtk::ApplicationWindow, uuid: &str) {
    let app_id = desktop::machine_app_id(uuid);
    window.connect_map(move |window| {
        if let Some(toplevel) = window.surface().and_then(|surface| surface.downcast::<gdk_wayland::WaylandToplevel>().ok()) {
            toplevel.set_application_id(&app_id);
        }
    });
}
