// SPDX-License-Identifier: GPL-3.0-only

//! The Overview section, as in the WMDE window: two columns from the top. On the left the
//! machine's head and under it, scrolled, what the machine is in three lists; on the right its
//! screen and under it its load. The only buttons are those of a CD drive's image: what to do
//! with the machine is on the strip, what to do with its screen in the Screen section.

use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};

use qvirt_lib::folder::FolderInfo;
use qvirt_lib::hardware::Board;
use qvirt_lib::network::{Mode, NetworkInfo};
use qvirt_lib::stats::{self, Load, MachineStats};
use qvirt_lib::storage::Storage;
use qvirt_lib::{GuestInfo, MachineChanges, MachineDetails, MachineInfo, State};
use qvirt_ui::{fl, names, text, units};

use super::{App, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, SPACE_XXXS, Section, WARNING_CLASS, line_tool, machine_image, margins, rows, section_id};
use crate::columns::{Columns, Room};
use crate::daemon;
use crate::graph::{Graph, Kind};
use crate::load::LoadLine;
use crate::screen::ScreenView;

/// The screen in small at the top of the right column, which is as wide at most; narrower, or
/// lower in a low window, the screen keeps its proportions.
const SCREEN_SIZE: (i32, i32) = (480, 270);
/// The column of the names in the lists.
const KEY_WIDTH: i32 = 150;
/// A line is no lower than a line's button: a 16 px icon and its padding.
const LINE_HEIGHT: i32 = 24;
/// The most characters of a value with a file's or a directory's name before it breaks: some
/// 340 px, the WMDE window's width for a shared folder.
const NAME_CHARS: i32 = 40;
/// How often the load is read.
const LOAD_INTERVAL: Duration = Duration::from_secs(1);
/// How many load ticks pass between two questions to the guest agent: its addresses change
/// seldom, and a guest without an agent costs the daemon a second's wait each time.
const GUEST_TICKS: u32 = 5;
const MIB: u64 = 1024 * 1024;

/// The load of the selected machine, read once a second while the Overview shows it with a QEMU.
/// Leaving the Overview, selecting another machine or the machine stopping starts the history
/// over: a curve drawn across a gap would show load that was never measured.
#[derive(Default)]
pub(super) struct Monitor {
    /// The machine the readings are of; `None` while nothing is read.
    uuid: Option<String>,
    last: Option<MachineStats>,
    current: Option<Load>,
    /// A reading is on its way: the next tick does not ask again.
    pending: bool,
    /// The last failure, so that one that repeats every second is logged once.
    error: Option<String>,
    /// Ticks since the last question to the guest agent.
    ticks: u32,
}

/// What the guest agent of the selected machine said last.
#[derive(Default)]
pub(super) struct Guest {
    pub(super) info: Option<(String, GuestInfo)>,
    /// The machine whose agent is being asked.
    pending: Option<String>,
}

pub(super) struct OverviewPage {
    /// `loading` or `page`.
    pub(super) stack: gtk::Stack,
    icon: gtk::Box,
    name: gtk::Label,
    summary: gtk::Label,
    /// The three lists, built anew with every change.
    lists: gtk::Box,
    /// `frame` or `words`.
    screen: gtk::Stack,
    pub(super) thumbnail: ScreenView,
    words: gtk::Label,
    graphs: [Graph; 3],
    load: [LoadLine; 3],
}

impl OverviewPage {
    pub(super) fn new() -> Self {
        let icon = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let name = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        let summary = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        let names = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
        names.set_valign(gtk::Align::Center);
        names.append(&name);
        names.append(&summary);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_S);
        head.append(&icon);
        head.append(&names);

        let lists = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
        // The scrollbar runs in the room before the right column, not over the lists.
        lists.set_margin_end(SPACE_S);
        lists.set_margin_bottom(SPACE_M);
        // The lists' natural width is the column's: a scroll would give its minimum otherwise.
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .vexpand(true)
            .child(&lists)
            .build();
        let left = gtk::Box::new(gtk::Orientation::Vertical, SPACE_M);
        left.set_hexpand(true);
        left.append(&head);
        left.append(&scroll);

        // The screen on black, as the guest draws it; or a tile with the words for why not.
        let thumbnail = ScreenView::default();
        let words = gtk::Label::builder().wrap(true).build();
        let tile = gtk::Frame::builder().child(&words).build();
        let screen = gtk::Stack::builder().vexpand(false).build();
        screen.add_named(&thumbnail, Some("frame"));
        screen.add_named(&tile, Some("words"));

        let graphs = [Graph::new(Kind::Cpu), Graph::new(Kind::Memory), Graph::new(Kind::Disk)];
        let [cpu, memory, disk] = &graphs;
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let load = [
            LoadLine::new(&fl!("load-cpu"), cpu, &names),
            LoadLine::new(&fl!("load-memory"), memory, &names),
            LoadLine::new(&fl!("load-disk"), disk, &names),
        ];
        let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XS);
        for line in &load {
            lines.append(line);
        }
        let right = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        right.append(&Room::new(&screen, SCREEN_SIZE.0, SCREEN_SIZE.1));
        right.append(&lines);
        // In a window too low for both the screen gives way, down to this room under the load.
        right.set_margin_bottom(SPACE_M);

        // 24 above and at the sides; below, the lists scroll to the window's edge. The details
        // keep their natural width, the right column narrows first (`Columns`).
        let page = Columns::new(&left, &right, SPACE_M, SCREEN_SIZE.0);
        page.set_margin_top(SPACE_M);
        page.set_margin_start(SPACE_M);
        page.set_margin_end(SPACE_M);

        let loading = gtk::Label::builder().label(fl!("loading")).xalign(0.0).valign(gtk::Align::Start).build();
        margins(&loading, SPACE_M, SPACE_M);
        let stack = gtk::Stack::new();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&page, Some("page"));
        Self {
            stack,
            icon,
            name,
            summary,
            lists,
            screen,
            thumbnail,
            words,
            graphs,
            load,
        }
    }
}

impl App {
    /// A click on the screen in small, or on the words in its place, opens the Screen section
    /// while the machine runs.
    pub(super) fn connect_overview(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            let Some(app) = weak.upgrade() else { return };
            if app.model.borrow().selected_state().is_some_and(State::alive) {
                app.sections.set_visible_child_name(section_id(Section::Screen));
            }
        });
        self.overview.screen.add_controller(click);
    }

    /// The details, cards, drives and shared folders of the selected machine, in one task; the
    /// Overview, the Settings and the Hardware show them.
    pub(super) fn load_details(self: &Rc<Self>) {
        let (Some(manager), Some(uuid)) = ({
            let model = self.model.borrow();
            (model.manager.clone(), model.selected.clone())
        }) else {
            return;
        };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let loaded = daemon::call(&manager, move |manager| async move {
                let details = manager.machine_details(&asked).await?;
                let networks = manager.machine_networks(&asked).await?;
                let storage = manager.machine_storage(&asked).await?;
                let folders = manager.machine_folders(&asked).await?;
                Ok((details, networks, storage, folders))
            })
            .await;
            match loaded {
                Ok((details, networks, storage, folders)) => app.details_loaded(uuid, details, networks, storage, folders),
                Err(error) => app.error_after_list(uuid, error),
            }
        });
    }

    fn details_loaded(self: &Rc<Self>, uuid: String, details: MachineDetails, networks: Vec<NetworkInfo>, storage: Storage, folders: Vec<FolderInfo>) {
        if self.model.borrow().selected.as_ref() != Some(&uuid) {
            return;
        }
        self.follow_form(&uuid, &details, &networks, &storage, &folders);
        {
            let mut model = self.model.borrow_mut();
            model.details = Some((uuid, details));
            model.networks = Some(networks);
            model.storage = Some(storage);
            model.folders = Some(folders);
        }
        self.sync_overview();
        self.sync_snapshots();
    }

    /// The screenshot of the selected machine, when it is saved.
    pub(super) fn load_screenshot(self: &Rc<Self>) {
        let (manager, machine) = {
            let model = self.model.borrow();
            (model.manager.clone(), model.selected_machine().map(|machine| (machine.uuid.clone(), machine.state())))
        };
        let Some((uuid, state)) = machine else { return };
        if state != Some(State::Saved) {
            self.model.borrow_mut().screenshot = None;
            return;
        }
        let Some(manager) = manager else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let png = daemon::call(&manager, move |manager| async move { manager.machine_screenshot(&asked).await }).await;
            let picture = match png {
                Ok(png) if png.is_empty() => None,
                Ok(png) => match gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)) {
                    Ok(texture) => Some(texture),
                    Err(error) => {
                        tracing::warn!("no screenshot: the screenshot is no PNG: {error}");
                        None
                    }
                },
                Err(error) => {
                    tracing::warn!("no screenshot: {error}");
                    None
                }
            };
            if app.model.borrow().selected.as_ref() == Some(&uuid) {
                app.model.borrow_mut().screenshot = picture.map(|texture| (uuid, texture));
                app.sync_thumbnail();
            }
        });
    }

    /// The state of the virtio-win image: at connecting and on every `DriversChanged`.
    pub(super) fn read_drivers(self: &Rc<Self>) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            match daemon::call(&manager, |manager| async move { manager.drivers_status().await }).await {
                Ok(status) => {
                    app.model.borrow_mut().drivers = Some(status);
                    app.sync_overview();
                    app.follow_drivers();
                }
                Err(error) => tracing::warn!("no state of the drivers image: {error}"),
            }
        });
    }

    /// The machine whose load is read: the selected one, while the Overview shows it with a
    /// QEMU, running or paused.
    fn load_wanted(&self) -> Option<String> {
        let model = self.model.borrow();
        let machine = model.selected_machine()?;
        let wanted = self.section() == Section::Overview && machine.state().is_some_and(State::alive) && model.manager.is_some();
        wanted.then(|| machine.uuid.clone())
    }

    /// Starts the load over when what is wanted changed, with a first reading at once.
    pub(super) fn sync_load(self: &Rc<Self>) {
        let wanted = self.load_wanted();
        if self.model.borrow().monitor.uuid == wanted {
            return;
        }
        {
            let mut model = self.model.borrow_mut();
            model.monitor = Monitor {
                uuid: wanted.clone(),
                ..Monitor::default()
            };
            model.guest = Guest::default();
        }
        for graph in &self.overview.graphs {
            graph.clear();
        }
        self.sync_load_values();
        if let Some(source) = self.load_timer.take() {
            source.remove();
        }
        if wanted.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local(LOAD_INTERVAL, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let ask = {
                let mut model = app.model.borrow_mut();
                model.monitor.ticks += 1;
                let ask = model.monitor.ticks >= GUEST_TICKS;
                if ask {
                    model.monitor.ticks = 0;
                }
                ask
            };
            app.read_load();
            if ask {
                app.read_guest();
            }
            glib::ControlFlow::Continue
        });
        self.load_timer.replace(Some(source));
        self.read_load();
        self.read_guest();
    }

    fn read_load(self: &Rc<Self>) {
        let (Some(uuid), Some(manager)) = ({
            let model = self.model.borrow();
            (model.monitor.uuid.clone(), model.manager.clone())
        }) else {
            return;
        };
        if std::mem::replace(&mut self.model.borrow_mut().monitor.pending, true) {
            return;
        }
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let reading = daemon::call(&manager, move |manager| async move { manager.machine_stats(&asked).await }).await;
            app.load_read(&uuid, reading);
        });
    }

    fn load_read(&self, uuid: &str, reading: Result<MachineStats, String>) {
        let load = {
            let mut model = self.model.borrow_mut();
            if model.monitor.uuid.as_deref() != Some(uuid) {
                return;
            }
            model.monitor.pending = false;
            let reading = match reading {
                Ok(reading) => reading,
                Err(error) => {
                    // The machine may be stopping, so this is no error dialog.
                    if model.monitor.error.as_ref() != Some(&error) {
                        tracing::warn!("no load for {uuid}: {error}");
                        model.monitor.error = Some(error);
                    }
                    return;
                }
            };
            model.monitor.error = None;
            let previous = model.monitor.last.replace(reading);
            let details = model.details.as_ref().filter(|(of, _)| of == uuid).map(|(_, details)| (details.cpus, details.memory_mib));
            // A restart sends the counters back: the reading only starts the next interval.
            let Some(load) = previous
                .zip(details)
                .and_then(|(previous, (cpus, memory))| stats::load(&previous, &reading, cpus, memory))
            else {
                return;
            };
            model.monitor.current = Some(load);
            load
        };
        let [cpu, memory, disk] = &self.overview.graphs;
        cpu.push([load.cpu, 0.0]);
        memory.push([load.memory, 0.0]);
        // reason: a rate for drawing; f32 holds any disk speed to well under a pixel.
        #[allow(clippy::cast_possible_truncation)]
        disk.push([load.disk_read_per_second as f32, load.disk_write_per_second as f32]);
        self.sync_load_values();
    }

    /// The last second's load in words, beside the graphs and for a narrow column over them;
    /// empty while there is none, the disk's two lines too, so that nothing moves at a start.
    // reason: a share of 0..=1 as a whole percent.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sync_load_values(&self) {
        let model = self.model.borrow();
        let given = model.details.as_ref().map_or(0, |(_, details)| u64::from(details.memory_mib) * MIB);
        let [cpu, memory, disk] = &self.overview.load;
        let Some(load) = &model.monitor.current else {
            cpu.set_value("", "");
            memory.set_value("", "");
            disk.set_value("", "\n");
            return;
        };
        let percent = fl!("percent", value = ((load.cpu * 100.0).round() as u32));
        cpu.set_value(&percent, &percent);
        let used = fl!("memory-of", used = units::size(load.memory_bytes), total = units::size(given));
        memory.set_value(&used, &used);
        let (read, write) = (units::rate(load.disk_read_per_second), units::rate(load.disk_write_per_second));
        disk.set_value(
            &fl!("disk-rates", read = read.as_str(), write = write.as_str()),
            &format!("{}\n{}", fl!("disk-read", read = read.as_str()), fl!("disk-write", write = write.as_str())),
        );
    }

    /// Asks the guest agent of the machine whose load is read; one question at a time.
    fn read_guest(self: &Rc<Self>) {
        let uuid = self.model.borrow().monitor.uuid.clone();
        if let Some(uuid) = uuid {
            self.ask_guest_of(uuid);
        }
    }

    /// One question to the selected machine's guest agent, for the Settings section; a machine
    /// without a QEMU has nobody to ask.
    pub(super) fn ask_guest(self: &Rc<Self>) {
        let uuid = {
            let model = self.model.borrow();
            model
                .selected_machine()
                .filter(|machine| machine.state().is_some_and(State::alive))
                .map(|machine| machine.uuid.clone())
        };
        if let Some(uuid) = uuid {
            self.ask_guest_of(uuid);
        }
    }

    fn ask_guest_of(self: &Rc<Self>, uuid: String) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        // One question at a time a machine; another machine, chosen meanwhile, is asked too.
        if self.model.borrow().guest.pending.as_ref() == Some(&uuid) {
            return;
        }
        self.model.borrow_mut().guest.pending = Some(uuid.clone());
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let guest = daemon::call(&manager, move |manager| async move { manager.guest_info(&asked).await }).await;
            {
                let mut model = app.model.borrow_mut();
                if model.guest.pending.as_ref() == Some(&uuid) {
                    model.guest.pending = None;
                }
                if model.monitor.uuid.as_ref() == Some(&uuid) || model.selected.as_ref() == Some(&uuid) {
                    model.guest.info = match guest {
                        Ok(guest) => Some((uuid, guest)),
                        Err(error) => {
                            tracing::debug!("no guest information: {error}");
                            None
                        }
                    };
                }
            }
            app.sync_overview();
            app.sync_settings_agent();
        });
    }

    /// Puts `iso` into CD drive `index` of the machine `uuid` at once, a running machine's too;
    /// an empty `iso` takes the image out. Every drive goes, as the Overview shows them, with
    /// that one changed; the Overview follows on the daemon's `MachinesChanged`.
    pub(super) fn change_iso(self: &Rc<Self>, uuid: String, index: usize, iso: String) {
        let cds = {
            let model = self.model.borrow();
            model
                .storage
                .as_ref()
                .filter(|_| model.selected.as_ref() == Some(&uuid))
                .map(|storage| storage.cds.clone())
        };
        let Some(mut cds) = cds else { return };
        let Some(cd) = cds.get_mut(index) else { return };
        cd.iso = iso;
        let changes = MachineChanges {
            cds: Some(cds),
            ..MachineChanges::default()
        };
        self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await });
    }

    /// Asks for an installation image for drive `index`; the image goes to the machine the
    /// chooser was opened for, and only while that machine is still the selected one, whose
    /// drives the window knows.
    fn choose_iso(self: &Rc<Self>, index: usize) {
        let Some(uuid) = self.model.borrow().selected.clone() else { return };
        let app = Rc::clone(self);
        self.choose_file(fl!("choose-iso-title"), move |path| {
            app.change_iso(uuid, index, path.to_string_lossy().into_owned());
        });
    }

    /// The modal file chooser of the desktop; `done` gets the file, nothing when none was chosen.
    pub(super) fn choose_file(&self, title: String, done: impl FnOnce(std::path::PathBuf) + 'static) {
        choose_file_for(self.window.upcast_ref(), title, done);
    }

    /// As [`App::choose_file`], for a directory.
    pub(super) fn choose_directory(&self, title: String, done: impl FnOnce(std::path::PathBuf) + 'static) {
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            if let Some(path) = chosen.ok().and_then(|directory| directory.path()) {
                done(path);
            }
        });
    }

    /// The Overview anew from the model.
    pub(super) fn sync_overview(self: &Rc<Self>) {
        let page = &self.overview;
        let machine = self.model.borrow().selected_machine().cloned();
        let Some(machine) = machine else { return };
        let loaded = self
            .model
            .borrow()
            .details
            .as_ref()
            .is_some_and(|(of, _)| *of == machine.uuid);
        page.stack.set_visible_child_name(if loaded { "page" } else { "loading" });
        if !loaded {
            return;
        }
        while let Some(child) = page.icon.first_child() {
            page.icon.remove(&child);
        }
        page.icon.append(&machine_image(&machine.icon, 48));
        // WMDE's title3: twice the body's size, bold.
        page.name.set_markup(&format!("<span size=\"200%\" weight=\"bold\">{}</span>", glib::markup_escape_text(&machine.name)));
        page.summary.set_text(&text::summary(&machine));
        while let Some(child) = page.lists.first_child() {
            page.lists.remove(&child);
        }
        for (title, lines) in self.overview_lists(&machine) {
            page.lists.append(&facts(&title, lines));
        }
        self.sync_thumbnail();
        self.sync_load_values();
    }

    /// The three lists of what the machine is.
    #[allow(clippy::too_many_lines)] // three lists, line after line
    fn overview_lists(self: &Rc<Self>, machine: &MachineInfo) -> Vec<(String, Vec<(String, gtk::Widget)>)> {
        let model = self.model.borrow();
        let Some((_, details)) = &model.details else {
            return Vec::new();
        };
        let hardware = names::details_hardware(details);
        let board = hardware.board != Board::Generic;
        // A BIOS machine has no UEFI code: it boots QEMU's SeaBIOS.
        let firmware_file = if details.firmware.is_empty() {
            "SeaBIOS".to_owned()
        } else {
            text::file_name(&details.firmware)
        };
        let mut system = vec![(fl!("field-os"), text::os_name(&details.os))];
        // The guest's addresses, from its agent; a guest without one has no line.
        if let Some((_, guest)) = model
            .guest
            .info
            .as_ref()
            .filter(|(of, guest)| *of == machine.uuid && !guest.addresses.is_empty())
        {
            system.push((fl!("field-addresses"), guest.addresses.join(", ")));
        }
        system.extend([
            (fl!("field-cpus"), details.cpus.to_string()),
            (fl!("field-memory-size"), units::size(u64::from(details.memory_mib) * MIB)),
        ]);
        let texts = |lines: Vec<(String, String)>| -> Vec<(String, gtk::Widget)> {
            lines.into_iter().map(|(name, value)| (name, words(&value).upcast())).collect()
        };
        let mut system = texts(system);
        if board {
            // A board starts the kernel on its card and has no TPM.
            system.extend(texts(vec![
                (fl!("field-board"), names::board(hardware.board).to_owned()),
                (fl!("field-firmware"), fl!("boot-from-card")),
            ]));
        } else {
            let firmware = words(&format!("{}, {firmware_file}", names::firmware(hardware.firmware)));
            break_name(&firmware);
            system.push((fl!("field-firmware"), firmware.upcast()));
            system.extend(texts(vec![
                (fl!("field-machine-type"), format!("{} {}", details.arch, details.machine_type)),
                ("TPM 2.0".to_owned(), if details.tpm { fl!("on") } else { fl!("off") }),
            ]));
        }

        // An image changes here at once, as in a real drive, a running machine's too; a saved
        // machine keeps the ones it was saved with.
        let iso_free = !model.busy && matches!(machine.state(), Some(State::Stopped | State::Running | State::Paused));
        let mut storage: Vec<(String, gtk::Widget)> = Vec::new();
        if let Some(drives) = &model.storage {
            if drives.disks.is_empty() {
                storage.push((fl!("field-disk-size"), words(&fl!("no-disk")).upcast()));
            }
            for (index, disk) in drives.disks.iter().enumerate() {
                let label = if drives.disks.len() > 1 {
                    fl!("device-disk-n", number = (index + 1).to_string())
                } else {
                    fl!("field-disk-size")
                };
                let value = words(&text::disk_line(disk));
                // The line of an image the machine was given names its file.
                if !disk.own {
                    break_name(&value);
                }
                storage.push((label, value.upcast()));
            }
            for (index, cd) in drives.cds.iter().enumerate() {
                let label = if drives.cds.len() > 1 {
                    fl!("device-cd-n", number = (index + 1).to_string())
                } else {
                    fl!("field-iso")
                };
                if cd.drivers {
                    storage.push((label, words(&text::drivers_text(model.drivers.as_ref())).upcast()));
                    continue;
                }
                let iso = if cd.iso.is_empty() { fl!("no-iso") } else { text::file_name(&cd.iso) };
                let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
                let image = gtk::Label::builder().label(iso).xalign(0.0).wrap(true).build();
                break_name(&image);
                line.append(&image);
                let choose = line_tool("media-optical-symbolic", &fl!("iso-choose"));
                choose.set_sensitive(iso_free);
                let weak = Rc::downgrade(self);
                choose.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.choose_iso(index);
                    }
                });
                let eject = line_tool("media-eject-symbolic", &fl!("iso-eject"));
                eject.set_sensitive(iso_free && !cd.iso.is_empty());
                let weak = Rc::downgrade(self);
                eject.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        let uuid = app.model.borrow().selected.clone();
                        if let Some(uuid) = uuid {
                            app.change_iso(uuid, index, String::new());
                        }
                    }
                });
                // The two buttons side by side, 8 after the image's name.
                let tools = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                tools.append(&choose);
                tools.append(&eject);
                line.append(&tools);
                storage.push((label, line.upcast()));
            }
        }

        for folder in model.folders.as_deref().map(text::folder_lines).unwrap_or_default() {
            let value = words(&folder.value);
            break_name(&value);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
            line.append(&value);
            if let Some(problem) = folder.problem {
                line.append(&gtk::Label::builder().label(problem).css_classes([WARNING_CLASS]).build());
            }
            storage.push((folder.label, line.upcast()));
        }

        let mut devices = Vec::new();
        if let Some(cards) = &model.networks {
            if cards.is_empty() {
                devices.push((fl!("field-network"), names::network_mode(Mode::None)));
            }
            for (index, info) in cards.iter().enumerate() {
                let label = if cards.len() > 1 {
                    fl!("field-network-n", number = (index + 1).to_string())
                } else {
                    fl!("field-network")
                };
                devices.extend(text::network_lines(info, label, board));
            }
        }
        if !board {
            devices.extend([
                (fl!("field-video"), names::video(hardware.video).to_owned()),
                (fl!("field-usb"), names::usb(hardware.usb).to_owned()),
            ]);
        }
        vec![
            (fl!("group-system"), system),
            (fl!("group-storage"), storage),
            (fl!("group-devices"), texts(devices)),
        ]
    }

    /// The screen in small: the selected machine's frame while it has a QEMU, its screenshot
    /// when it is saved, else the words for why there is none.
    pub(super) fn sync_thumbnail(&self) {
        let model = self.model.borrow();
        let Some(machine) = model.selected_machine() else { return };
        let state = machine.state();
        let alive = state.is_some_and(State::alive);
        let frame = if alive { self.selected_texture() } else { None };
        let saved = model
            .screenshot
            .as_ref()
            .filter(|(of, _)| state == Some(State::Saved) && *of == machine.uuid)
            .map(|(_, texture)| texture.clone());
        let page = &self.overview;
        if let Some(texture) = frame.or(saved) {
            page.thumbnail.set_texture(Some(texture));
            page.screen.set_visible_child_name("frame");
        } else {
            page.words.set_text(&match state {
                Some(State::Saved) => fl!("machine-saved"),
                _ if alive => fl!("waiting-screen"),
                _ => fl!("machine-stopped"),
            });
            page.screen.set_visible_child_name("words");
        }
    }
}

/// A titled list of what the machine is: a name and its value a line, the names in a column of
/// their own. A line is at least as tall as a line's button, so a line with buttons stands like
/// the others.
fn facts(title: &str, lines: Vec<(String, gtk::Widget)>) -> gtk::Widget {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let heading = gtk::Label::builder().xalign(0.0).margin_bottom(SPACE_XXXS).build();
    heading.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(title)));
    list.append(&heading);
    for (name, value) in lines {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_S);
        line.set_height_request(LINE_HEIGHT);
        let name = gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .width_request(KEY_WIDTH)
            .valign(gtk::Align::Center)
            .build();
        value.set_valign(gtk::Align::Center);
        value.set_hexpand(true);
        line.append(&name);
        line.append(&value);
        list.append(&line);
    }
    list.upcast()
}

/// A value of words in a list.
fn words(value: &str) -> gtk::Label {
    gtk::Label::builder().label(value).xalign(0.0).wrap(true).selectable(true).build()
}

/// Lets a value with a file's or a directory's name break: the name may be of any length, with
/// nowhere to break it, and would squeeze the screen otherwise.
fn break_name(value: &gtk::Label) {
    value.set_max_width_chars(NAME_CHARS);
    rows::break_anywhere(value);
    // GTK gives a label in a row the narrowest width that fits the row's height, and two lines of
    // some fonts fit beside a button. A short value asks for its whole width.
    if i32::try_from(value.text().chars().count()).is_ok_and(|count| count <= NAME_CHARS) {
        value.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
    }
}

/// As [`App::choose_file`], over the window `parent`.
pub(super) fn choose_file_for(parent: &gtk::Window, title: String, done: impl FnOnce(std::path::PathBuf) + 'static) {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    dialog.open(Some(parent), gio::Cancellable::NONE, move |chosen| {
        if let Some(path) = chosen.ok().and_then(|file| file.path()) {
            done(path);
        }
    });
}
