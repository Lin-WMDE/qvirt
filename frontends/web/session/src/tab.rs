// SPDX-License-Identifier: GPL-3.0-only

//! One open page: a WebSocket with its own model. What the person does, what the daemon says
//! and what a question to it came to change the model, one after another; after each the regions
//! that differ go to the browser.

mod agents;
mod files;
mod guest_folders;
mod screen;
mod snapshots;
mod usb;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use qvirt_lib::bridge::Bridges;
use qvirt_lib::snapshot::Snapshots;
use qvirt_lib::stats::{self, DeviceActivity, MachineStats};
use qvirt_lib::vbox::ImportPlan;
use qvirt_lib::windows::GuestFolders;
use qvirt_lib::{DriversStatus, GuestInfo, MachineChanges, MachineInfo, ManagerProxy, OUTDATED, describe};
use qvirt_ui::create::Request;
use qvirt_ui::sections::{Outdated, Section};
use qvirt_ui::usb::Devices;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, MissedTickBehavior, interval, timeout};

use crate::daemon::Change;
use crate::form;
use crate::keys::Listed;
use crate::model::{Action, Dialog, Facts, Loads, Model, place};
use crate::password::{Reply, Said};
use crate::settings::Theme;
use crate::shared::Shared;
use crate::store::{Store, Stored};
use crate::upload::Upload;
use crate::view;
use files::Used;
use screen::Place;

/// How many of the machine's last log lines the page shows.
const LOG_LINES: u32 = 200;
/// How often the load is read.
const TICK: Duration = Duration::from_secs(1);
/// How often the lights under the screen are read, as in the windows.
const LIGHTS: Duration = Duration::from_millis(250);
/// How many ticks pass between two pictures of the screen.
const PICTURE_TICKS: u32 = 2;
/// How many ticks pass between two questions to the guest agent: its addresses change seldom,
/// and a guest without an agent costs the daemon a second's wait each time.
const GUEST_TICKS: u32 = 5;
/// How many ticks pass between two questions whether the browser is still there.
const PING_TICKS: u32 = 30;
/// How long a browser may say nothing, or take to take what it is sent, before it counts as gone.
const PATIENCE: Duration = Duration::from_secs(90);

/// What the page sends: what to do, to what and, for a field, what is in it now.
#[derive(Deserialize)]
struct Command {
    act: String,
    #[serde(default)]
    arg: String,
    #[serde(default)]
    value: String,
}

/// What a question to the daemon came to; of a machine, with its uuid.
enum Answer {
    Version(Result<String, String>),
    Machines(Result<Vec<MachineInfo>, String>),
    Facts(String, Result<Box<Facts>, String>),
    Log(String, Result<Vec<String>, String>),
    Drivers(Result<DriversStatus, String>),
    Stats(String, Result<MachineStats, String>),
    Guest(String, Result<GuestInfo, String>),
    Devices(String, Result<Vec<DeviceActivity>, String>),
    Bridges(Result<Bridges, String>),
    Usb(String, Result<Box<Devices>, String>),
    Stored(Store, Stored),
    /// The machines that have the file `name`, asked before it is deleted.
    Used { store: Store, name: String, used: Result<Used, String>, confirmed: bool },
    Deleted(Store, Result<(), String>),
    Snapshots(String, Result<Snapshots, String>),
    GuestFolders(String, Result<GuestFolders, String>),
    /// The guest's folders are to be asked about again, by the number of the last question.
    AskGuestFolders(u32),
    FoldersConnected(String, Result<GuestFolders, String>),
    SnapshotDone { uuid: String, restores: bool, done: Result<(), String> },
    /// What an import would make, by the number of the asking.
    Inspected(u64, Result<Box<ImportPlan>, String>),
    /// The machine of the New or the Import dialog, by the number of the asking: its uuid.
    Made(u64, Result<String, String>),
    /// The daemon took the changes of the form, or not.
    Applied(String, Result<(), String>),
    Keys(Result<Vec<Listed>, String>),
    /// The new key of an agent.
    KeyMade(Result<String, String>),
    Revoked,
    /// A machine did what it was told, or not.
    Done(Result<(), String>),
    /// Something else was done, or went wrong.
    Fine,
    Failed(String),
}

/// A question that is asked again when it was wanted while its answer was on the way, so that an
/// old answer never comes after a new one.
#[derive(Default)]
struct Question {
    asked: bool,
    again: bool,
}

impl Question {
    /// Whether to ask now.
    fn ask(&mut self) -> bool {
        self.again = self.asked;
        !std::mem::replace(&mut self.asked, true)
    }

    /// The answer is there; whether to ask once more.
    fn answered(&mut self) -> bool {
        self.asked = false;
        std::mem::take(&mut self.again)
    }
}

#[derive(Default)]
struct Questions {
    machines: Question,
    facts: Question,
    log: Question,
    drivers: Question,
    stats: Question,
    guest: Question,
    devices: Question,
    bridges: Question,
    usb: Question,
    stored: [Question; Store::ALL.len()],
    snapshots: Question,
    keys: Question,
}

/// The load being read: leaving the Overview, choosing another machine or the machine stopping
/// starts it over, as a curve across a gap would show load that was never measured.
#[derive(Default)]
struct Monitor {
    uuid: Option<String>,
    last: Option<MachineStats>,
    /// The last failure, so that one that repeats every second is logged once.
    error: Option<String>,
    ticks: u32,
}

struct Tab {
    shared: Arc<Shared>,
    /// `None` when there is no session bus: the page says so and does nothing else.
    manager: Option<ManagerProxy<'static>>,
    answers: mpsc::UnboundedSender<Answer>,
    model: Model,
    questions: Questions,
    monitor: Monitor,
    /// Where a question for a password says what it does, and where its answers go while there is one.
    page: mpsc::UnboundedSender<Said>,
    replies: Option<mpsc::UnboundedSender<Reply>>,
    /// What there is of the page for the guest's screen.
    room: Place,
    /// A machine has done what it was told; the others wait for the list that shows it, or for a
    /// moment they would be told by what it was before.
    done: bool,
    /// The changes of the form are the machine's: the fields start over with the next facts.
    applied: bool,
    /// How many answers dialogs have asked for, and the ones they wait for: the New dialog and
    /// the Import dialog.
    asked: u64,
    making: Option<u64>,
    importing: Option<u64>,
    /// A machine that is to be shown once it is in the list.
    made: Option<String>,
    /// A file that has come and the field it is for, until the list has it.
    come: Option<(String, String)>,
    /// A machine that could not be read: an error only if it is still in the list.
    unread: Option<(String, String)>,
    /// The browser shows the page, not another tab of its own.
    visible: bool,
    /// How many commands of the browser were carried out: a field of the page changed by a later
    /// one is not set back to what an earlier one made of it.
    heard: u64,
    sent: Sent,
}

/// What the browser has.
#[derive(Default)]
struct Sent {
    regions: Vec<(&'static str, String)>,
    title: String,
    path: String,
}

/// What goes to the browser: the regions that changed, by the ids of their elements.
#[derive(Serialize)]
struct Update<'a> {
    heard: u64,
    language: &'static str,
    theme: &'static str,
    regions: Vec<(&'static str, &'a str)>,
    title: Option<&'a str>,
    path: Option<&'a str>,
}

/// Serves the page opened at the address `at` until it is closed; the browser knows the server as
/// `origin`.
pub async fn run(shared: Arc<Shared>, mut socket: WebSocket, at: &str, origin: String) {
    let (answers, mut answered) = mpsc::unbounded_channel();
    let (page, mut questions) = mpsc::unbounded_channel();
    let mut settings = shared.settings();
    let mut uploads = shared.uploads.follow();
    // Those of now are news to this page.
    uploads.mark_changed();
    let mut troubles = shared.screens.troubles();
    let mut model = Model::new(shared.account(), at, origin);
    model.troubles.clone_from(&troubles.borrow_and_update());
    let daemon = shared.daemon().await;
    // Without a daemon nobody ever says anything here.
    let (_silent, mut changes) = broadcast::channel(1);
    let manager = match daemon {
        Ok(daemon) => {
            changes = daemon.changes();
            Some(daemon.manager.clone())
        }
        Err(error) => {
            tracing::error!("no session bus: {error}");
            model.dialog = Some(Dialog::Error(describe(&error)));
            None
        }
    };
    let mut tab = Tab {
        room: Place::new(Arc::clone(&shared)),
        shared,
        manager,
        answers,
        model,
        questions: Questions::default(),
        page,
        replies: None,
        monitor: Monitor::default(),
        done: false,
        applied: false,
        asked: 0,
        making: None,
        importing: None,
        made: None,
        come: None,
        unread: None,
        visible: true,
        heard: 0,
        sent: Sent::default(),
    };
    tab.start();
    let mut ticks = interval(TICK);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut lights = interval(LIGHTS);
    lights.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heard = Instant::now();
    let mut quiet: u32 = 0;
    loop {
        tokio::select! {
            message = socket.recv() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => tab.command(text.as_str()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    Some(Ok(_)) => {}
                }
            }
            change = changes.recv() => match change {
                Ok(change) => tab.change(&change),
                // More at once than the channel holds: anything may have changed.
                Err(broadcast::error::RecvError::Lagged(_)) => tab.start(),
                // reason: the daemon's side lives as long as the program.
                Err(broadcast::error::RecvError::Closed) => return,
            },
            Some(answer) = answered.recv() => tab.answer(answer),
            Some(said) = questions.recv() => tab.said(said),
            _ = ticks.tick() => {
                quiet = quiet.wrapping_add(1);
                let gone = quiet.is_multiple_of(PING_TICKS) && (heard.elapsed() > PATIENCE || !send(&mut socket, Message::Ping(Vec::new().into())).await);
                if gone {
                    return;
                }
                tab.tick();
            }
            _ = lights.tick(), if tab.watches_lights() => tab.read_lights(),
            Ok(()) = troubles.changed() => tab.model.troubles.clone_from(&troubles.borrow_and_update()),
            Ok(()) = settings.changed() => tab.model.account = tab.shared.account(),
            Ok(()) = uploads.changed() => {
                let now = uploads.borrow_and_update().clone();
                tab.uploads_changed(now);
            }
        }
        tab.follow_load();
        tab.follow_guest_folders();
        tab.follow_room();
        if let Some(update) = tab.update()
            && !send(&mut socket, Message::Text(update.into())).await
        {
            return;
        }
    }
}

/// Whether the browser took `message`.
async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(timeout(PATIENCE, socket.send(message)).await, Ok(Ok(())))
}

impl Tab {
    /// Reads everything that does not depend on the selected machine; the rest follows.
    fn start(&mut self) {
        self.ask(|manager| async move { Answer::Version(said(manager.version().await)) });
        self.read_machines();
        self.read_drivers();
    }

    /// Asks the daemon in the background; the answer comes to [`Self::answer`].
    fn ask<F, Fut>(&self, question: F)
    where
        F: FnOnce(ManagerProxy<'static>) -> Fut,
        Fut: Future<Output = Answer> + Send + 'static,
    {
        let Some(manager) = self.manager.clone() else { return };
        self.spawn(question(manager));
    }

    fn spawn(&self, work: impl Future<Output = Answer> + Send + 'static) {
        let answers = self.answers.clone();
        tokio::spawn(async move {
            // The page may be closed by now.
            let _ = answers.send(work.await);
        });
    }

    /// How far the files browsers send are.
    fn uploads_changed(&mut self, now: Vec<Upload>) {
        let fewer = now.len() < self.model.uploads.len();
        self.model.uploads = now;
        // One of them may be there now.
        if fewer {
            self.read_stored(Store::Images);
            if self.model.import.is_some() {
                self.read_stored(Store::Imports);
            }
            if self.model.pick.is_some() {
                self.read_stored(Store::Disks);
            }
        }
    }

    fn read_machines(&mut self) {
        if self.questions.machines.ask() {
            self.ask(|manager| async move { Answer::Machines(said(manager.list_machines().await)) });
        }
    }

    fn read_drivers(&mut self) {
        if self.questions.drivers.ask() {
            self.ask(|manager| async move { Answer::Drivers(said(manager.drivers_status().await)) });
        }
    }

    fn read_facts(&mut self) {
        let Some(uuid) = self.model.selected.clone() else { return };
        if self.questions.facts.ask() {
            self.ask(|manager| async move {
                let facts = read_facts(&manager, &uuid).await;
                Answer::Facts(uuid, said(facts).map(Box::new))
            });
        }
    }

    fn read_log(&mut self) {
        let Some(uuid) = self.model.selected.clone().filter(|_| self.model.section == Section::Log) else { return };
        if self.questions.log.ask() {
            self.ask(|manager| async move {
                let log = manager.log(&uuid, LOG_LINES).await;
                Answer::Log(uuid, said(log))
            });
        }
    }

    fn read_stats(&mut self) {
        let Some(uuid) = self.monitor.uuid.clone() else { return };
        // A slow answer is not asked for twice.
        if !self.questions.stats.asked && self.questions.stats.ask() {
            self.ask(|manager| async move {
                let stats = manager.machine_stats(&uuid).await;
                Answer::Stats(uuid, said(stats))
            });
        }
    }

    fn read_guest(&mut self) {
        let Some(uuid) = self.model.asked().map(str::to_owned) else { return };
        if self.questions.guest.ask() {
            self.ask(|manager| async move {
                let guest = manager.guest_info(&uuid).await;
                Answer::Guest(uuid, said(guest))
            });
        }
    }

    /// What the fields of the open section need beside the machine: whether the guest agent
    /// answers, the bridges and the images there are to choose from.
    fn read_choices(&mut self) {
        match self.model.section {
            Section::Settings => self.read_guest(),
            Section::Hardware => {
                if self.questions.bridges.ask() {
                    self.ask(|manager| async move { Answer::Bridges(said(manager.host_bridges().await)) });
                }
                self.read_stored(Store::Images);
                self.read_usb();
            }
            // For the drives and the devices in its menu.
            Section::Screen => {
                self.read_stored(Store::Images);
                self.read_usb();
            }
            Section::Snapshots => self.read_snapshots(),
            _ => {}
        }
    }

    /// What the selected machine is, its log when that is open, and what its fields need.
    fn read_selected(&mut self) {
        self.read_facts();
        self.read_log();
        self.read_choices();
    }

    fn command(&mut self, text: &str) {
        self.heard += 1;
        let Ok(Command { act, arg, value }) = serde_json::from_str(text) else {
            tracing::warn!("the page sent no command");
            return;
        };
        match act.as_str() {
            "go" => self.go(&arg),
            "visible" => self.visible = arg == "on",
            "refresh" => self.read_log(),
            "close" => self.model.dialog = None,
            "language" => self.set_language(&arg),
            "theme" => self.set_theme(&arg),
            "keep-running" => self.keep_running(arg == "on"),
            "restart" => self.restart(),
            "eject" => self.change_image(&arg, ""),
            "insert" => self.change_image(&arg, &value),
            "cable" => self.turn_cable(&arg),
            "fit" => self.turn_fit(&arg),
            "keys" => self.chord(&arg, &value),
            "room" => self.room.measure(&arg, &value),
            "usb-attach" | "usb-detach" => self.change_usb(&act, &arg),
            "password-give" => self.give_password(&arg, value.into()),
            "password-close" => self.close_password(),
            "edit" => {
                // The machine may have changed its state under the field.
                if !self.edit(&arg, &value) {
                    tracing::debug!("the field {arg:?} did not take {value:?}");
                }
            }
            "device" => {
                self.model.device = form::device(&arg).unwrap_or(self.model.device);
                self.read_choices();
            }
            "device-add" => {
                self.model.add_device(&arg);
                self.open_pick(&arg);
            }
            "folder-choose" => self.open_pick(&arg),
            "folders-connect" => self.connect_folders(),
            "device-remove" => self.model.remove_device(&arg),
            "reset" => self.model.reset_form(),
            "apply" => self.apply(),
            act if act.starts_with("new") => self.new_dialog(act),
            act if act.starts_with("image") || act.starts_with("import") || act.starts_with("upload") || act.starts_with("disk-") || act.starts_with("pick") => self.files(act, arg, value),
            act if act.starts_with("agents") => self.agents(act, &arg),
            act if act.starts_with("snapshot-") => self.snapshot(act.trim_start_matches("snapshot-"), &arg),
            "delete-confirmed" => {
                self.model.dialog = None;
                self.act(Action::Delete, arg);
            }
            act => match Action::of(act) {
                Some(Action::Delete) => {
                    if let Some(name) = self.model.machine(&arg).filter(|_| self.model.takes(Action::Delete, &arg)).map(|machine| machine.name.clone()) {
                        self.model.dialog = Some(Dialog::Delete { uuid: arg, name });
                    }
                }
                Some(action) => self.act(action, arg),
                None => tracing::warn!("the page asked for {act:?}"),
            },
        }
    }

    fn edit(&mut self, field: &str, value: &str) -> bool {
        match field.split_once('/') {
            Some(("new", field)) => self.model.edit_new(field, value),
            Some(("snapshot", field)) => self.model.edit_question(field, value),
            Some(("agent", field)) => self.model.agents.as_mut().is_some_and(|agents| agents.edit(field, value)),
            Some(("password", field)) => self.edit_password(field, value),
            Some(("import", "file")) => {
                self.inspect(value);
                true
            }
            Some(("import", field)) => self.model.edit_import(field, value),
            _ => self.model.edit(field, value),
        }
    }

    /// The New dialog's buttons.
    fn new_dialog(&mut self, act: &str) {
        match act {
            "new" => {
                self.model.open_new();
                self.read_stored(Store::Images);
            }
            "new-mode" => self.model.turn_mode(),
            "new-create" => {
                let Some(Request { name, os, options }) = self.model.submit_new() else { return };
                let asking = self.asking();
                self.making = Some(asking);
                self.ask(|manager| async move { Answer::Made(asking, said(manager.create_machine(&name, &os, options).await)) });
            }
            // A machine that is being made is made all the same.
            "new-close" => (self.model.new, self.making) = (None, None),
            _ => tracing::warn!("the page asked for {act:?}"),
        }
    }

    /// The number of another answer a dialog waits for.
    fn asking(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// The daemon's answer to the asking `asking`: a dialog opened after it is another's.
    fn made(&mut self, asking: u64, made: Result<String, String>) {
        let new = self.making.take_if(|making| *making == asking).is_some();
        let import = self.importing.take_if(|importing| *importing == asking).is_some();
        match made {
            Ok(uuid) => {
                if new {
                    self.model.new = None;
                }
                if import {
                    self.model.import = None;
                }
                if new || import {
                    self.made = Some(uuid);
                }
                self.read_machines();
            }
            Err(error) => {
                // Of another version is no answer about the fields.
                let said = (error != OUTDATED).then(|| error.clone());
                let mut told = false;
                if let Some(form) = self.model.new.as_mut().filter(|_| new) {
                    told = said.is_some();
                    (form.busy, form.error) = (false, said.clone());
                }
                if let Some(form) = self.model.import.as_mut().and_then(|import| import.form.as_mut()).filter(|_| import) {
                    told = said.is_some();
                    form.stop(said);
                }
                if !told {
                    self.fail(error);
                }
            }
        }
    }

    /// Shows the machine and the section of the address `at`; the browser is there already.
    fn go(&mut self, at: &str) {
        at.clone_into(&mut self.sent.path);
        let (uuid, section) = place(at);
        let there = uuid.filter(|uuid| self.model.machine(uuid).is_some());
        self.model.section = section;
        self.model.settle_pick();
        if let Some(there) = there {
            self.select(there);
        }
        self.model.log = None;
        self.read_selected();
    }

    fn select(&mut self, uuid: String) {
        if self.model.selected.as_ref() != Some(&uuid) {
            self.model.selected = Some(uuid);
            self.model.guest = None;
            self.model.form = None;
            self.model.pick = None;
            self.model.drop_question();
            self.applied = false;
            self.model.picture += 1;
        }
    }

    /// Tells the machine `uuid` to do `action`; the others wait for it.
    fn act(&mut self, action: Action, uuid: String) {
        if !self.model.takes(action, &uuid) {
            return;
        }
        self.model.busy = true;
        let shared = Arc::clone(&self.shared);
        let (answers, page) = (self.answers.clone(), self.page.clone());
        self.ask(|manager| async move {
            let start = if action == Action::Start { Some(usb::Start::prepare(shared, &manager, &uuid, page, &answers).await) } else { None };
            let done = match action {
                Action::Start => manager.start(&uuid).await,
                Action::Resume => manager.resume(&uuid).await,
                Action::Pause => manager.pause(&uuid).await,
                Action::Reset => manager.reset(&uuid).await,
                Action::Save => manager.save_state(&uuid).await,
                Action::Shutdown => manager.shutdown(&uuid).await,
                Action::PowerOff => manager.power_off(&uuid).await,
                Action::Discard => manager.discard_state(&uuid).await,
                Action::Delete => manager.delete_machine(&uuid).await,
            };
            if let Some(start) = start.filter(|_| done.is_ok()) {
                start.follow();
            }
            Answer::Done(said(done))
        });
    }

    /// Sends what differs in the form from the machine.
    fn apply(&mut self) {
        if let Some((uuid, changes)) = self.model.apply_form() {
            self.ask(|manager| async move {
                let done = manager.update_machine(&uuid, changes).await;
                Answer::Applied(uuid, said(done))
            });
        }
    }

    /// Which device of the selected machine `<uuid>/<index>` is.
    fn device_of(&self, id: &str) -> Option<usize> {
        let (uuid, index) = id.split_once('/')?;
        index.parse().ok().filter(|_| self.model.selected.as_deref() == Some(uuid))
    }

    /// Puts the image `iso`, one of those the page has, into a drive, `<uuid>/<drive>`, or takes
    /// out what is in it: every drive goes, as the page shows them, with that one changed.
    fn change_image(&mut self, drive: &str, iso: &str) {
        let Some(index) = self.device_of(drive).filter(|_| self.model.takes_images()) else { return };
        if !iso.is_empty() && !self.model.images().iter().any(|image| image.as_os_str() == iso) {
            return;
        }
        let Some(mut cds) = self.model.facts().map(|facts| facts.storage.cds.clone()) else { return };
        let Some(cd) = cds.get_mut(index).filter(|cd| !cd.drivers) else { return };
        iso.clone_into(&mut cd.iso);
        self.update_machine(MachineChanges { cds: Some(cds), ..MachineChanges::default() });
    }

    /// Changes the selected machine; the others wait for it.
    fn update_machine(&mut self, changes: MachineChanges) {
        let Some(uuid) = self.model.selected.clone() else { return };
        self.model.busy = true;
        self.ask(|manager| async move { Answer::Done(said(manager.update_machine(&uuid, changes).await)) });
    }

    /// The program starts itself anew in the other language: the interface text has one for the
    /// whole program.
    fn set_language(&mut self, language: &str) {
        let Some(language) = qvirt_web_text::known(language).filter(|language| *language != self.model.account.language) else { return };
        match self.shared.change(|settings| settings.language = Some(language.to_owned())) {
            Ok(()) => self.shared.restart(),
            Err(error) => self.fail(error),
        }
    }

    /// Every page of the session takes the colours: they follow the settings.
    fn set_theme(&mut self, theme: &str) {
        let Some(theme) = Theme::of(theme) else { return };
        if let Err(error) = self.shared.change(|settings| settings.theme = theme) {
            self.fail(error);
        }
    }

    fn keep_running(&mut self, on: bool) {
        let shared = Arc::clone(&self.shared);
        if let Err(error) = shared.change(|settings| settings.keep_running = on) {
            self.fail(error);
            return;
        }
        self.spawn(async move {
            let done = if on { shared.keep_machines().await } else { shared.release_machines().await };
            done.err().map_or(Answer::Fine, Answer::Failed)
        });
    }

    /// Starts the daemon and this program anew, both from the files an update brought.
    fn restart(&mut self) {
        self.model.dialog = None;
        let shared = Arc::clone(&self.shared);
        self.spawn(async move {
            let status = tokio::task::spawn_blocking(|| {
                std::process::Command::new("systemctl").args(["--user", "restart", "qvirtd.service"]).stdin(std::process::Stdio::null()).status()
            });
            match status.await {
                Ok(Ok(status)) if status.success() => {
                    shared.restart();
                    Answer::Fine
                }
                Ok(Ok(status)) => Answer::Failed(format!("systemctl --user restart qvirtd.service: {status}")),
                Ok(Err(error)) => Answer::Failed(format!("systemctl: {error}")),
                Err(error) => Answer::Failed(error.to_string()),
            }
        });
    }

    fn change(&mut self, change: &Change) {
        match change {
            Change::Machines => self.read_machines(),
            Change::Drivers => self.read_drivers(),
            Change::Folders(uuid) => {
                if self.model.selected.as_ref() == Some(uuid) {
                    self.read_facts();
                }
            }
            Change::Snapshots(uuid) => {
                if self.model.selected.as_ref() == Some(uuid) {
                    self.read_snapshots();
                }
            }
            Change::GuestFolders(uuid) => self.guest_folders_changed(uuid),
            Change::Usb => self.read_usb(),
            Change::Import(path, done, total) => {
                if let Some(form) = self.model.import.as_mut().and_then(|import| import.form.as_mut()) {
                    form.take_progress(path, *done, *total);
                }
            }
            Change::Daemon => self.start(),
        }
    }

    fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Version(Ok(build)) if build != qvirt_lib::BUILD => {
                tracing::warn!("the daemon is of build {build}, this page of {}", qvirt_lib::BUILD);
                self.model.dialog = Some(Dialog::Outdated(Outdated::side()));
            }
            Answer::Version(Ok(_)) | Answer::Fine => {}
            Answer::Version(Err(error)) | Answer::Failed(error) => self.fail(error),
            Answer::Machines(machines) => self.machines_read(machines),
            Answer::Keys(keys) => self.keys_read(keys),
            Answer::KeyMade(made) => self.key_made(made),
            Answer::Revoked => self.read_keys(),
            Answer::Facts(uuid, facts) => self.facts_read(uuid, facts.map(|facts| *facts)),
            Answer::Log(uuid, log) => {
                let again = self.questions.log.answered();
                match log {
                    Ok(lines) => self.model.log = Some((uuid, lines)),
                    Err(error) => self.fail_unless_gone(uuid, error),
                }
                if again {
                    self.read_log();
                }
            }
            Answer::Drivers(status) => {
                let again = self.questions.drivers.answered();
                match status {
                    Ok(status) => self.model.drivers = Some(status),
                    Err(error) => tracing::warn!("no state of the drivers image: {error}"),
                }
                if again {
                    self.read_drivers();
                }
            }
            Answer::Stats(uuid, reading) => {
                self.questions.stats.answered();
                if self.monitor.uuid.as_ref() == Some(&uuid) {
                    self.load_read(&uuid, reading);
                }
            }
            Answer::Guest(uuid, guest) => {
                let again = self.questions.guest.answered();
                self.model.guest = match guest {
                    Ok(guest) => Some((uuid, guest)),
                    Err(error) => {
                        tracing::debug!("no guest information: {error}");
                        None
                    }
                };
                if again {
                    self.read_guest();
                }
            }
            Answer::Devices(uuid, devices) => self.devices_read(uuid, devices),
            Answer::Bridges(bridges) => {
                let again = self.questions.bridges.answered();
                match bridges {
                    Ok(bridges) => self.model.bridges = Some(bridges),
                    // The choice is the card's own bridge alone.
                    Err(error) => tracing::warn!("the bridges are not known: {error}"),
                }
                if again {
                    self.read_choices();
                }
            }
            Answer::Usb(uuid, devices) => self.usb_read(uuid, devices),
            Answer::Stored(store, stored) => self.stored_read(store, stored),
            Answer::Used { store, name, used, confirmed } => self.used(store, name, used, confirmed),
            Answer::GuestFolders(uuid, guest) => self.guest_folders_read(&uuid, guest),
            Answer::AskGuestFolders(turn) => self.guest_folders_again(turn),
            Answer::FoldersConnected(uuid, connected) => self.folders_connected(&uuid, connected),
            Answer::Deleted(store, deleted) => {
                if let Err(error) = deleted {
                    self.fail(error);
                }
                self.read_stored(store);
            }
            Answer::Snapshots(uuid, snapshots) => self.snapshots_read(uuid, snapshots),
            Answer::SnapshotDone { uuid, restores, done } => self.snapshot_done(&uuid, restores, done),
            Answer::Inspected(asking, plan) => self.inspected(asking, plan.map(|plan| *plan)),
            Answer::Made(asking, made) => self.made(asking, made),
            Answer::Applied(uuid, done) => self.applied(&uuid, done),
            Answer::Done(done) => {
                self.done = true;
                if let Err(error) = done {
                    self.fail(error);
                }
                self.read_machines();
            }
        }
    }

    fn machines_read(&mut self, machines: Result<Vec<MachineInfo>, String>) {
        if self.questions.machines.answered() {
            // A newer list is wanted already.
            self.read_machines();
            return;
        }
        if std::mem::take(&mut self.done) {
            self.model.busy = false;
        }
        let machines = match machines {
            Ok(machines) => machines,
            Err(error) => {
                self.unread = None;
                self.release_form();
                self.fail(error);
                return;
            }
        };
        if self.model.set_machines(machines) {
            self.applied = false;
        }
        if let Some(made) = self.made.take_if(|made| self.model.machine(made).is_some()) {
            self.select(made);
            self.model.log = None;
        }
        // A picture of a state that is over does not stay.
        self.model.picture += 1;
        if let Some((uuid, error)) = self.unread.take() {
            if self.model.machine(&uuid).is_some() {
                self.fail(error);
            }
            // What cannot be read is not read over and over.
            if self.model.selected.as_ref() == Some(&uuid) {
                return;
            }
        }
        self.read_selected();
    }

    fn facts_read(&mut self, uuid: String, facts: Result<Facts, String>) {
        let again = self.questions.facts.answered();
        match facts {
            Ok(facts) => {
                if self.model.selected.as_ref() == Some(&uuid) {
                    self.model.facts = Some((uuid, facts));
                    // The name comes from the list: the fields wait for the newest of both.
                    if !again && !self.questions.machines.asked {
                        let applied = std::mem::take(&mut self.applied);
                        self.model.follow_form(applied);
                    }
                }
            }
            Err(error) => {
                self.release_form();
                self.fail_unless_gone(uuid, error);
            }
        }
        if again {
            self.read_facts();
        }
    }

    /// The daemon's answer to the changes of the form of `uuid`.
    fn applied(&mut self, uuid: &str, done: Result<(), String>) {
        let ours = self.model.form().is_some_and(|form| form.uuid == uuid);
        match done {
            Ok(()) => {
                self.applied = ours;
                self.read_machines();
            }
            Err(error) => {
                if ours {
                    self.release_form();
                }
                self.fail(error);
            }
        }
    }

    fn release_form(&mut self) {
        self.applied = false;
        self.model.release_form();
    }

    fn load_read(&mut self, uuid: &str, reading: Result<MachineStats, String>) {
        let reading = match reading {
            Ok(reading) => reading,
            Err(error) => {
                // The machine may be stopping, so this is no message.
                if self.monitor.error.as_ref() != Some(&error) {
                    tracing::warn!("no load for {uuid}: {error}");
                    self.monitor.error = Some(error);
                }
                return;
            }
        };
        self.monitor.error = None;
        let previous = self.monitor.last.replace(reading);
        let given = self.model.facts().map(|facts| (facts.details.cpus, facts.details.memory_mib));
        // A restart sends the counters back: the reading only starts the next interval.
        if let Some(load) = previous.zip(given).and_then(|(previous, (cpus, memory))| stats::load(&previous, &reading, cpus, memory)) {
            self.model.loads.push(load);
        }
    }

    /// The load of the machine the page shows now, from the beginning when that is another one.
    fn follow_load(&mut self) {
        let wanted = self.model.live().filter(|_| self.visible).map(str::to_owned);
        if self.monitor.uuid != wanted {
            self.monitor = Monitor { uuid: wanted, ..Monitor::default() };
            self.model.loads = Loads::default();
            self.read_stats();
            self.read_guest();
        }
    }

    fn tick(&mut self) {
        // An agent uses its key, another page makes one.
        self.read_keys();
        if self.monitor.uuid.is_none() {
            return;
        }
        self.monitor.ticks += 1;
        self.read_stats();
        if self.monitor.ticks.is_multiple_of(PICTURE_TICKS) {
            self.model.picture += 1;
        }
        if self.monitor.ticks.is_multiple_of(GUEST_TICKS) {
            self.read_guest();
        }
    }

    fn fail(&mut self, error: String) {
        self.model.dialog = Some(if error == OUTDATED { Dialog::Outdated(Outdated::side()) } else { Dialog::Error(error) });
    }

    /// A machine could not be read: the list is read again, and the error shown only if the
    /// machine is still in it.
    fn fail_unless_gone(&mut self, uuid: String, error: String) {
        self.unread = Some((uuid, error));
        self.read_machines();
    }

    /// What differs from what the browser has, as it takes it.
    fn update(&mut self) -> Option<String> {
        let regions = view::regions(&self.model, self.shared.words());
        let (title, path) = (view::title(&self.model), self.model.path());
        let had = |id: &str| self.sent.regions.iter().find(|(known, _)| *known == id).map(|(_, html)| html.as_str());
        let update = Update {
            heard: self.heard,
            language: self.shared.language(),
            theme: self.model.account.theme.id(),
            regions: regions.iter().filter(|(id, html)| had(id) != Some(html.as_str())).map(|(id, html)| (*id, html.as_str())).collect(),
            title: (title != self.sent.title).then_some(title.as_str()),
            // The address stays what the person opened until there is a list to look it up in.
            path: (self.model.machines.is_some() && path != self.sent.path).then_some(path.as_str()),
        };
        if update.regions.is_empty() && update.title.is_none() && update.path.is_none() {
            return None;
        }
        // reason: strings and nothing else.
        let text = serde_json::to_string(&update).expect("an update is JSON");
        self.sent = Sent { regions: regions.into(), title, path };
        Some(text)
    }
}

async fn read_facts(manager: &ManagerProxy<'static>, uuid: &str) -> zbus::Result<Facts> {
    Ok(Facts {
        details: manager.machine_details(uuid).await?,
        networks: manager.machine_networks(uuid).await?,
        storage: manager.machine_storage(uuid).await?,
        folders: manager.machine_folders(uuid).await?,
    })
}

/// The daemon's refusal in words for a person.
fn said<T>(answer: zbus::Result<T>) -> Result<T, String> {
    answer.map_err(|error| describe(&error))
}

#[cfg(test)]
mod tests {
    use super::Question;

    #[test]
    fn a_question_asked_twice_is_answered_by_the_last() {
        let mut question = Question::default();
        assert!(question.ask());
        assert!(!question.ask() && !question.ask());
        assert!(question.answered());
        assert!(question.ask());
        assert!(!question.answered());
    }
}
