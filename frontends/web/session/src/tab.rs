// SPDX-License-Identifier: GPL-3.0-only

//! One open page: a WebSocket with its own model. What the person does, what the daemon says
//! and what a question to it came to change the model, one after another; after each the regions
//! that differ go to the browser.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use qvirt_lib::bridge::Bridges;
use qvirt_lib::stats::{self, MachineStats};
use qvirt_lib::storage::CdInfo;
use qvirt_lib::{DriversStatus, GuestInfo, MachineChanges, MachineInfo, ManagerProxy, OUTDATED, describe};
use qvirt_ui::create::Request;
use qvirt_ui::sections::{Outdated, Section};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{Instant, MissedTickBehavior, interval, timeout};

use crate::daemon::Change;
use crate::form;
use crate::images::{self, Stored};
use crate::model::{Action, Dialog, Facts, Loads, Model, place};
use crate::settings::Theme;
use crate::shared::Shared;
use crate::view;

/// How many of the machine's last log lines the page shows.
const LOG_LINES: u32 = 200;
/// How often the load is read.
const TICK: Duration = Duration::from_secs(1);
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
    Bridges(Result<Bridges, String>),
    Images(Stored),
    /// The machines that have an image in a drive, by the image's name.
    Used(String, Vec<String>),
    ImageDeleted(Result<(), String>),
    /// The machine of the New dialog, by the number of the asking: its uuid.
    Made(u64, Result<String, String>),
    /// The daemon took the changes of the form, or not.
    Applied(String, Result<(), String>),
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
    bridges: Question,
    images: Question,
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
    /// A machine has done what it was told; the others wait for the list that shows it, or for a
    /// moment they would be told by what it was before.
    done: bool,
    /// The changes of the form are the machine's: the fields start over with the next facts.
    applied: bool,
    /// How many machines were asked for, and the asking the open New dialog waits for.
    asked: u64,
    making: Option<u64>,
    /// A machine that is to be shown once it is in the list.
    made: Option<String>,
    /// An image that has come and the field it is for, until the list has it.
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

/// Serves the page opened at the address `at` until it is closed.
pub async fn run(shared: Arc<Shared>, mut socket: WebSocket, at: &str) {
    let (answers, mut answered) = mpsc::unbounded_channel();
    let mut settings = shared.settings();
    let mut uploads = shared.uploads.follow();
    // Those of now are news to this page.
    uploads.mark_changed();
    let mut model = Model::new(shared.account(), at);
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
        shared,
        manager,
        answers,
        model,
        questions: Questions::default(),
        monitor: Monitor::default(),
        done: false,
        applied: false,
        asked: 0,
        making: None,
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
            _ = ticks.tick() => {
                quiet = quiet.wrapping_add(1);
                let gone = quiet.is_multiple_of(PING_TICKS) && (heard.elapsed() > PATIENCE || !send(&mut socket, Message::Ping(Vec::new().into())).await);
                if gone {
                    return;
                }
                tab.tick();
            }
            Ok(()) = settings.changed() => tab.model.account = tab.shared.account(),
            Ok(()) = uploads.changed() => {
                let now = uploads.borrow_and_update().clone();
                let fewer = now.len() < tab.model.uploads.len();
                tab.model.uploads = now;
                // One of them may be an image now.
                if fewer {
                    tab.read_images();
                }
            }
        }
        tab.follow_load();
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
                self.read_images();
            }
            _ => {}
        }
    }

    fn read_images(&mut self) {
        if self.questions.images.ask() {
            self.spawn(async {
                let directory = images::directory();
                let read = tokio::task::spawn_blocking(|| images::read(&images::directory())).await;
                Answer::Images(read.map_err(io::Error::other).and_then(|read| read).unwrap_or_else(|error| {
                    tracing::warn!("{}: {error}", directory.display());
                    Stored::default()
                }))
            });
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
            "eject" => self.eject(&arg),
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
            "device-add" => self.model.add_device(&arg),
            "device-remove" => self.model.remove_device(&arg),
            "reset" => self.model.reset_form(),
            "apply" => self.apply(),
            act if act.starts_with("new") => self.new_dialog(act),
            act if act.starts_with("image") || act.starts_with("upload") => self.store(act, arg, value),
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
        match field.strip_prefix("new/") {
            Some(field) => self.model.edit_new(field, value),
            None => self.model.edit(field, value),
        }
    }

    /// The New dialog's buttons.
    fn new_dialog(&mut self, act: &str) {
        match act {
            "new" => {
                self.model.open_new();
                self.read_images();
            }
            "new-mode" => self.model.turn_mode(),
            "new-create" => {
                let Some(Request { name, os, options }) = self.model.submit_new() else { return };
                self.asked += 1;
                self.making = Some(self.asked);
                let asking = self.asked;
                self.ask(|manager| async move { Answer::Made(asking, said(manager.create_machine(&name, &os, options).await)) });
            }
            // A machine that is being made is made all the same.
            "new-close" => (self.model.new, self.making) = (None, None),
            _ => tracing::warn!("the page asked for {act:?}"),
        }
    }

    /// The daemon's answer to the asking `asking`: a dialog opened after it is another's.
    fn made(&mut self, asking: u64, made: Result<String, String>) {
        let ours = self.making == Some(asking);
        if ours {
            self.making = None;
        }
        match made {
            Ok(uuid) => {
                if ours {
                    self.model.new = None;
                    self.made = Some(uuid);
                }
                self.read_machines();
            }
            Err(error) => match self.model.new.as_mut().filter(|_| ours) {
                Some(form) => {
                    form.busy = false;
                    // Of another version is no answer about the fields.
                    if error == OUTDATED {
                        self.fail(error);
                    } else {
                        form.error = Some(error);
                    }
                }
                None => self.fail(error),
            },
        }
    }

    /// The images of `~/.qvirt/iso`: the list, and what the browser says of a file it sent.
    fn store(&mut self, act: &str, arg: String, value: String) {
        match act {
            "images" => {
                self.model.store = true;
                self.read_images();
            }
            "images-close" => self.model.store = false,
            "image-delete" => {
                if let Some(path) = self.model.stored.find(&arg).map(|image| image.path.clone()) {
                    self.ask(|manager| async move { Answer::Used(arg, used(&manager, path).await) });
                }
            }
            "image-delete-confirmed" => {
                self.model.dialog = None;
                self.spawn(async move {
                    let deleted = tokio::task::spawn_blocking(move || images::delete(&images::directory(), &arg)).await;
                    Answer::ImageDeleted(deleted.map_err(io::Error::other).and_then(|deleted| deleted).map_err(|error| error.to_string()))
                });
            }
            "uploaded" => {
                self.come = Some((arg, value));
                self.read_images();
            }
            "upload-failed" => {
                if self.shared.uploads.is_lost(&arg) {
                    self.fail(self.shared.words().image_lost(&arg));
                } else if self.model.uploads.iter().any(|upload| upload.name == arg) && self.model.new.is_none() && self.model.section != Section::Hardware {
                    // Its line says why, and nothing that is open has it.
                    self.model.store = true;
                }
            }
            "upload-stop" => {
                if let Ok(id) = arg.parse() {
                    self.shared.uploads.remove(id);
                }
            }
            _ => tracing::warn!("the page asked for {act:?}"),
        }
    }

    fn images_read(&mut self, stored: Stored) {
        let again = self.questions.images.answered();
        self.model.set_stored(stored);
        if again {
            // What has come since may not be among these.
            self.read_images();
            return;
        }
        let Some((field, name)) = self.come.take() else { return };
        if field.starts_with("new/") {
            self.edit(&field, &name);
        } else if let Some((uuid, field)) = field.split_once('/')
            // The person may be at another machine by now.
            && self.model.selected.as_deref() == Some(uuid)
            && let Some(path) = self.model.stored.find(&name).map(|image| image.path.to_string_lossy().into_owned())
        {
            self.edit(field, &path);
        }
    }

    /// Shows the machine and the section of the address `at`; the browser is there already.
    fn go(&mut self, at: &str) {
        at.clone_into(&mut self.sent.path);
        let (uuid, section) = place(at);
        let there = uuid.filter(|uuid| self.model.machine(uuid).is_some());
        self.model.section = section;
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
        let answers = self.answers.clone();
        self.ask(|manager| async move {
            if action == Action::Start
                && let Err(error) = shared.keep_machines().await
            {
                // The machine starts all the same.
                let _ = answers.send(Answer::Failed(error));
            }
            let done = match action {
                Action::Start => manager.start(&uuid).await,
                Action::Resume => manager.resume(&uuid).await,
                Action::Pause => manager.pause(&uuid).await,
                Action::Save => manager.save_state(&uuid).await,
                Action::Shutdown => manager.shutdown(&uuid).await,
                Action::PowerOff => manager.power_off(&uuid).await,
                Action::Discard => manager.discard_state(&uuid).await,
                Action::Delete => manager.delete_machine(&uuid).await,
            };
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

    /// Takes the image out of a drive, `<uuid>/<drive>`: every drive goes, as the page shows
    /// them, with that one empty.
    fn eject(&mut self, drive: &str) {
        let Some((uuid, index)) = drive.split_once('/').and_then(|(uuid, index)| Some((uuid.to_owned(), index.parse::<usize>().ok()?))) else { return };
        if self.model.selected.as_ref() != Some(&uuid) || !self.model.takes_images() {
            return;
        }
        let Some(mut cds) = self.model.facts().map(|facts| facts.storage.cds.clone()) else { return };
        let Some(cd) = cds.get_mut(index) else { return };
        cd.iso.clear();
        self.model.busy = true;
        self.ask(|manager| async move {
            let changes = MachineChanges { cds: Some(cds), ..MachineChanges::default() };
            Answer::Done(said(manager.update_machine(&uuid, changes).await))
        });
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
            Answer::Images(stored) => self.images_read(stored),
            Answer::Used(name, used) => self.model.dialog = Some(Dialog::DeleteImage { name, used }),
            Answer::ImageDeleted(deleted) => {
                if let Err(error) = deleted {
                    self.fail(error);
                }
                self.read_images();
            }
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

/// The machines that have `image` in a drive. One that cannot be read is passed over: the answer
/// is a word of warning.
async fn used(manager: &ManagerProxy<'static>, image: PathBuf) -> Vec<String> {
    let mut drives = Vec::new();
    for machine in manager.list_machines().await.unwrap_or_default() {
        if let Ok(storage) = manager.machine_storage(&machine.uuid).await {
            drives.push((machine.name, storage.cds));
        }
    }
    // By where they lead: a link on the way makes two names of one file.
    let same = move || {
        let image = image.canonicalize().unwrap_or(image);
        let has = |cds: &[CdInfo]| cds.iter().any(|cd| !cd.iso.is_empty() && Path::new(&cd.iso).canonicalize().is_ok_and(|iso| iso == image));
        drives.into_iter().filter(|(_, cds)| has(cds)).map(|(name, _)| name).collect()
    };
    tokio::task::spawn_blocking(same).await.unwrap_or_default()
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
