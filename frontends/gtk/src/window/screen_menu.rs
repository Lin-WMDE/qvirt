// SPDX-License-Identifier: GPL-3.0-only

//! The menu bar of a screen in a window of its own, as in the WMDE window: qvirt-ui's
//! `screen_menu` drawn as a `gtk::PopoverMenuBar` over a `gio::Menu`, each item an action of the
//! window's group `screen`, carried out on the window's machine, whichever is selected in the
//! list. The menu of the network's light under a screen, wherever it is, has its cables alone.
//! And the guest's screen following the window's size (QEMU's `SetUIInfo`).

use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};

use qvirt_lib::display::Input;
use qvirt_lib::network::NetworkInfo;
use qvirt_lib::storage::CdInfo;
use qvirt_lib::{MachineChanges, MachineInfo, describe};
use qvirt_ui::fl;
use qvirt_ui::screen_menu::{Action, Fit, Item, Menu, ScreenMenu, cables, fit_supported, guest_size};

use super::App;
use super::overview::choose_file_for;
use super::screens::Target;
use crate::daemon;

/// The group the menu's actions are in, on the screen window or on the row of the lights.
const GROUP: &str = "screen";
/// How long the frame's area holds still before the guest is asked to take it: a window being
/// dragged would otherwise flood the guest with modes.
const FIT_SETTLE: Duration = Duration::from_millis(500);

/// A size for the guest's screen: pixels, then millimetres.
type GuestSize = (u32, u32, u16, u16);

/// What a screen window's menu and its fitting keep.
#[derive(Default)]
pub(super) struct WindowMenu {
    /// The menus the bar shows now, to build it anew only when they change.
    shown: Option<Vec<Menu>>,
    /// The machine's CD drives, read for the menu.
    cds: Vec<CdInfo>,
    /// The machine's network cards, read for the menu's cables.
    networks: Vec<NetworkInfo>,
    /// The guest's screen follows the window's size: the machine's choice (`fit_screen`).
    fit: bool,
    /// The machine's video adapter takes a size (`screen_menu::fit_supported`).
    fit_supported: bool,
    /// The size last asked of the guest, and one waiting to settle since when.
    fit_sent: Option<GuestSize>,
    fit_pending: Option<(GuestSize, Instant)>,
}

impl WindowMenu {
    pub(super) fn new(networks: Vec<NetworkInfo>) -> Self {
        Self { networks, ..Self::default() }
    }

    /// Whether the cable of each card is in.
    pub(super) fn cables(&self) -> Vec<bool> {
        self.networks.iter().map(|card| card.link).collect()
    }
}

impl App {
    /// The menu bar of every screen window anew from what it depends on, where that changed.
    pub(super) fn sync_window_menus(self: &Rc<Self>) {
        let mut built = Vec::new();
        let model = self.model.borrow();
        for window in self.windows.borrow_mut().iter_mut() {
            let state = model.machines.iter().find(|machine| machine.uuid == window.console.uuid).and_then(MachineInfo::state);
            let fit = match (window.menu.fit_supported, window.menu.fit) {
                (false, _) => Fit::Unsupported,
                (true, true) => Fit::On,
                (true, false) => Fit::Off,
            };
            let cables = window.menu.cables();
            let usb = model.usb.get(&window.console.uuid).and_then(|read| read.devices.as_ref());
            let menu = ScreenMenu { state, busy: model.busy, fullscreen: window.window.is_fullscreen(), fit, cds: &window.menu.cds, cables: &cables, usb };
            let menus = menu.menus();
            if window.menu.shown.as_ref() != Some(&menus) {
                built.push((window.key, window.window.clone(), window.bar.clone(), menus.clone()));
                window.menu.shown = Some(menus);
            }
        }
        drop(model);
        // Built with no window borrowed: an action's closure borrows them when it runs.
        for (key, window, bar, menus) in built {
            let group = gio::SimpleActionGroup::new();
            let model = gio::Menu::new();
            let mut count = 0;
            for menu in &menus {
                model.append_submenu(Some(&mnemonic_free(&menu.title)), &self.menu_model(Target::Window(key), &menu.items, &group, &mut count));
            }
            window.insert_action_group(GROUP, Some(&group));
            bar.set_menu_model(Some(&model));
        }
    }

    /// `items` as a menu model, its actions added to `group` as `a<count>`; a divider ends a
    /// section, as a menu model draws one between sections.
    fn menu_model(self: &Rc<Self>, target: Target, items: &[Item], group: &gio::SimpleActionGroup, count: &mut usize) -> gio::Menu {
        let model = gio::Menu::new();
        let mut section = gio::Menu::new();
        for item in items {
            match item {
                Item::Divider => {
                    model.append_section(None, &section);
                    section = gio::Menu::new();
                }
                Item::Folder { label, items } => {
                    section.append_submenu(Some(&mnemonic_free(label)), &self.menu_model(target, items, group, count));
                }
                Item::Button { label, action, enabled } | Item::Check { label, action, enabled, .. } => {
                    let name = format!("a{count}");
                    *count += 1;
                    let simple = match item {
                        Item::Check { checked, .. } => gio::SimpleAction::new_stateful(&name, None, &checked.to_variant()),
                        _ => gio::SimpleAction::new(&name, None),
                    };
                    simple.set_enabled(*enabled);
                    let (weak, action) = (Rc::downgrade(self), *action);
                    simple.connect_activate(move |_, _| {
                        if let Some(app) = weak.upgrade() {
                            match (target, action) {
                                (Target::Window(key), action) => app.screen_menu(key, action),
                                (Target::Embedded, Action::Cable(index)) => app.turn_cable(target, index),
                                // The embedded screen has the menu of the cables alone.
                                (Target::Embedded, _) => {}
                            }
                        }
                    });
                    group.add_action(&simple);
                    section.append(Some(&mnemonic_free(label)), Some(&format!("{GROUP}.{name}")));
                }
            }
        }
        model.append_section(None, &section);
        model
    }

    /// An item of the menu of the screen window `key`: an action on its machine.
    fn screen_menu(self: &Rc<Self>, key: u32, action: Action) {
        let Some((uuid, window)) = self.windows.borrow().iter().find(|window| window.key == key).map(|window| (window.console.uuid.clone(), window.window.clone()))
        else {
            return;
        };
        match action {
            Action::Pause => self.act_on(uuid, |manager, uuid| async move { manager.pause(&uuid).await }),
            Action::Reset => self.act_on(uuid, |manager, uuid| async move { manager.reset(&uuid).await }),
            Action::Resume => self.act_on(uuid, |manager, uuid| async move { manager.resume(&uuid).await }),
            Action::SaveState => self.act_on(uuid, |manager, uuid| async move { manager.save_state(&uuid).await }),
            Action::Shutdown => self.act_on(uuid, |manager, uuid| async move { manager.shutdown(&uuid).await }),
            Action::PowerOff => self.act_on(uuid, |manager, uuid| async move { manager.power_off(&uuid).await }),
            // The menu follows the window's `fullscreened`.
            Action::Fullscreen => {
                if window.is_fullscreen() {
                    window.unfullscreen();
                } else {
                    window.fullscreen();
                }
            }
            Action::FitGuest => {
                // On: the area as it is now goes to the guest once it holds still. The machine
                // keeps the choice for every window that shows its screen.
                let fit = self.windows.borrow_mut().iter_mut().find(|window| window.key == key).map(|window| {
                    window.menu.fit = !window.menu.fit;
                    (window.menu.fit_sent, window.menu.fit_pending) = (None, None);
                    window.menu.fit
                });
                self.sync_window_menus();
                if let Some(fit) = fit {
                    let changes = MachineChanges { fit_screen: Some(fit), ..MachineChanges::default() };
                    self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await });
                }
            }
            Action::Cable(index) => self.turn_cable(Target::Window(key), index),
            Action::Usb(line) => self.choose_usb(uuid, line),
            Action::Keys(keys) => {
                self.with_console(Target::Window(key), |console| console.chord(&keys.codes()));
            }
            Action::ChooseIso(index) => {
                let app = Rc::clone(self);
                choose_file_for(window.upcast_ref(), fl!("choose-iso-title"), move |path| {
                    app.change_window_iso(key, index, path.to_string_lossy().into_owned());
                });
            }
            Action::EjectIso(index) => self.change_window_iso(key, index, String::new()),
            Action::Attach => {
                // Closing the window puts its screen back while its machine is the selected one.
                if self.model.borrow().selected.as_deref() != Some(uuid.as_str()) {
                    self.select(Some(uuid));
                }
                window.close();
            }
        }
    }

    /// The machine of the screen `target` and its network cards, as the window read them last.
    fn cards(&self, target: Target) -> Option<(String, Vec<NetworkInfo>)> {
        match target {
            Target::Embedded => {
                let model = self.model.borrow();
                Some((model.selected.clone()?, model.networks.clone()?))
            }
            Target::Window(key) => {
                self.windows.borrow().iter().find(|window| window.key == key).map(|window| (window.console.uuid.clone(), window.menu.networks.clone()))
            }
        }
    }

    /// Plugs the cable of card `index` in or pulls it out: every card as the window read it, this
    /// one's cable the other way.
    fn turn_cable(self: &Rc<Self>, target: Target, index: usize) {
        let Some((uuid, mut networks)) = self.cards(target) else { return };
        let Some(card) = networks.get_mut(index) else { return };
        card.link = !card.link;
        let changes = MachineChanges { networks: Some(networks), ..MachineChanges::default() };
        self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await });
    }

    /// The menu of the light at this point of the row under the screen `target`, if that light has
    /// one: the cables, as in the window's own menu.
    pub(super) fn open_cables(self: &Rc<Self>, target: Target, x: f64, y: f64) {
        let Some(lights) = self.lights_of(target).filter(|lights| lights.cables_at(x, y)) else { return };
        let Some((uuid, networks)) = self.cards(target) else { return };
        let idle = {
            let model = self.model.borrow();
            !model.busy && model.machines.iter().any(|machine| machine.uuid == uuid && machine.state().is_some())
        };
        // GTK's menu takes the keyboard, under X11 from the grab too, which would not come back.
        if target == Target::Embedded {
            self.release_keyboard();
        }
        let plugged: Vec<bool> = networks.iter().map(|card| card.link).collect();
        let group = gio::SimpleActionGroup::new();
        let model = self.menu_model(target, &cables(&plugged, idle), &group, &mut 0);
        lights.open_menu(GROUP, &group, &model, x, y);
    }

    /// Puts `iso` into CD drive `index` of the machine of the screen window `key`, with the
    /// drives the window read for its menu; the window reads them again on the list's change.
    fn change_window_iso(self: &Rc<Self>, key: u32, index: usize, iso: String) {
        let Some((uuid, mut cds)) = self.windows.borrow().iter().find(|window| window.key == key).map(|window| (window.console.uuid.clone(), window.menu.cds.clone()))
        else {
            return;
        };
        let Some(cd) = cds.get_mut(index) else { return };
        cd.iso = iso;
        let changes = MachineChanges { cds: Some(cds), ..MachineChanges::default() };
        self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await });
    }

    /// Reads the drives, the hardware and the cards of the machine of each screen window, for its
    /// menu.
    pub(super) fn load_window_info(self: &Rc<Self>) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let windows: Vec<(u32, String)> = self.windows.borrow().iter().map(|window| (window.key, window.console.uuid.clone())).collect();
        for (key, uuid) in windows {
            let app = Rc::clone(self);
            let manager = manager.clone();
            glib::spawn_future_local(async move {
                let info = daemon::run(async move {
                    let storage = manager.machine_storage(&uuid).await?;
                    let details = manager.machine_details(&uuid).await?;
                    let networks = manager.machine_networks(&uuid).await?;
                    Ok::<_, zbus::Error>((storage, details, networks))
                })
                .await;
                match info {
                    Ok((storage, details, networks)) => {
                        if let Some(window) = app.windows.borrow_mut().iter_mut().find(|window| window.key == key) {
                            window.menu.cds = storage.cds;
                            window.menu.networks = networks;
                            window.menu.fit_supported = fit_supported(&details);
                            // The machine's choice; turned on, the area goes to the guest afresh.
                            if details.fit_screen != window.menu.fit {
                                window.menu.fit = details.fit_screen;
                                (window.menu.fit_sent, window.menu.fit_pending) = (None, None);
                            }
                        }
                        app.sync_window_menus();
                    }
                    // A machine just gone: its window closes with it.
                    Err(error) => tracing::debug!("a screen window's machine not read: {}", describe(&error)),
                }
            });
        }
    }

    /// Asks the guest's screen of each window that follows its size to take the frame's area,
    /// once that area has held still for `FIT_SETTLE`; with the frames' tick.
    pub(super) fn fit_windows(&self) {
        for window in self.windows.borrow_mut().iter_mut() {
            let menu = &mut window.menu;
            if !(menu.fit && menu.fit_supported) {
                continue;
            }
            // The guest takes the area's logical size, as from the WMDE window: a guest at its
            // own 100% would be drawn small on the host's physical pixels.
            // reason: a widget's size, a few thousand at most.
            #[allow(clippy::cast_precision_loss)]
            let (width, height) = (window.view.width() as f32, window.view.height() as f32);
            let Some(wanted) = guest_size(width, height, 1.0) else { continue };
            if menu.fit_sent == Some(wanted) {
                menu.fit_pending = None;
                continue;
            }
            match menu.fit_pending {
                Some((pending, since)) if pending == wanted => {
                    if since.elapsed() >= FIT_SETTLE {
                        let (width, height, width_mm, height_mm) = wanted;
                        tracing::debug!("the guest's screen of {} asked to take {width}x{height}", window.console.uuid);
                        window.console.send(Input::ScreenSize(width, height, width_mm, height_mm));
                        menu.fit_sent = Some(wanted);
                        menu.fit_pending = None;
                    }
                }
                _ => menu.fit_pending = Some((wanted, Instant::now())),
            }
        }
    }
}

/// A label as a menu model draws it: an underscore there marks a mnemonic, and a file's name has
/// them.
fn mnemonic_free(label: &str) -> String {
    label.replace('_', "__")
}
