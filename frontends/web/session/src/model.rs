// SPDX-License-Identifier: GPL-3.0-only

//! What one page knows and shows: the machines, the chosen one and its section. The same rules
//! as the windows have, without anything of how it is drawn or read.

use std::collections::BTreeSet;

use qvirt_lib::bridge::Bridges;
use qvirt_lib::folder::FolderInfo;
use qvirt_lib::group::arrange;
use qvirt_lib::network::NetworkInfo;
use qvirt_lib::snapshot::Snapshots;
use qvirt_lib::stats::Load;
use qvirt_lib::storage::Storage;
use qvirt_lib::{DriversStatus, GuestInfo, MachineDetails, MachineInfo, State};
use qvirt_ui::create;
use qvirt_ui::fl;
use qvirt_ui::guest_folders::Watch;
use qvirt_ui::lights;
use qvirt_ui::screen_menu::{self, Fit, Menu, ScreenMenu};
use qvirt_ui::sections::{Outdated, Section};
use qvirt_ui::settings::{Device, SettingsForm};
use qvirt_ui::snapshots::Question;
use qvirt_ui::usb;

use crate::agents_view::Agents;
use crate::graph::Samples;
use crate::import::Import;
use crate::password::Shown;
use crate::pick::Pick;
use crate::screen::Trouble;
use crate::settings::Theme;
use crate::store::{Store, Stored};
use crate::upload::Upload;

/// The sections the page has, left to right, by their names in its address.
pub const SECTIONS: [(Section, &str); 6] = [
    (Section::Overview, "overview"),
    (Section::Screen, "screen"),
    (Section::Log, "log"),
    (Section::Settings, "settings"),
    (Section::Hardware, "hardware"),
    (Section::Snapshots, "snapshots"),
];

/// The Screen section alone, in a window of the browser, by its name in the address.
const WINDOW: &str = "window";

/// What a machine can be told to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Resume,
    Pause,
    Reset,
    Save,
    Shutdown,
    PowerOff,
    Discard,
    Delete,
}

impl Action {
    pub const ALL: [Action; 9] =
        [Action::Start, Action::Resume, Action::Pause, Action::Reset, Action::Save, Action::Shutdown, Action::PowerOff, Action::Discard, Action::Delete];

    /// Its name in what the page and the server say to each other.
    pub fn id(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Resume => "resume",
            Self::Pause => "pause",
            Self::Reset => "reset-machine",
            Self::Save => "save",
            Self::Shutdown => "shutdown",
            Self::PowerOff => "power-off",
            Self::Discard => "discard",
            Self::Delete => "delete",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    /// The states of a machine that takes it.
    pub fn states(self) -> &'static [State] {
        match self {
            Self::Start | Self::Delete => &[State::Stopped, State::Saved],
            Self::Resume => &[State::Paused],
            Self::Pause | Self::Shutdown => &[State::Running],
            Self::Reset | Self::Save | Self::PowerOff => &[State::Running, State::Paused],
            Self::Discard => &[State::Saved],
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Start => fl!("start"),
            Self::Resume => fl!("resume"),
            Self::Pause => fl!("pause"),
            Self::Reset => fl!("menu-reset"),
            Self::Save => fl!("save-state"),
            Self::Shutdown => fl!("shutdown"),
            Self::PowerOff => fl!("power-off"),
            Self::Discard => fl!("discard-state"),
            Self::Delete => fl!("delete"),
        }
    }
}

/// What the page shows of a machine beside its line in the list.
pub struct Facts {
    pub details: MachineDetails,
    pub networks: Vec<NetworkInfo>,
    pub storage: Storage,
    pub folders: Vec<FolderInfo>,
}

/// A question or a message over the page; one at a time, the newest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    Delete { uuid: String, name: String },
    /// A file, with the names of the machines that have it in a drive. One that is a machine's
    /// disk, now or in a snapshot, is not deleted.
    DeleteFile { store: Store, name: String, used: Vec<String>, disk_of: Vec<String> },
    /// Of the selected machine.
    Snapshot(Question),
    /// A key of an agent, by its file.
    Revoke { id: String, name: String },
    Error(String),
    Outdated(Outdated),
}

/// The load of the chosen machine: the last second's, and the last minute in the graphs of the
/// processor, the memory and the disk.
#[derive(Default)]
pub struct Loads {
    pub current: Option<Load>,
    pub graphs: [Samples; 3],
}

impl Loads {
    pub fn push(&mut self, load: Load) {
        let [cpu, memory, disk] = &mut self.graphs;
        cpu.push([load.cpu, 0.0]);
        memory.push([load.memory, 0.0]);
        // reason: a rate for drawing; f32 holds any disk speed to well under a pixel.
        #[allow(clippy::cast_possible_truncation)]
        disk.push([load.disk_read_per_second as f32, load.disk_write_per_second as f32]);
        self.current = Some(load);
    }
}

/// Who is signed in, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub user: String,
    pub host: String,
    pub language: &'static str,
    pub theme: Theme,
    /// Whether machines go on running after the sign-out; `None` in a session of the desktop,
    /// whose end is not the page's business.
    pub keep_running: Option<bool>,
}

// reason: each is a fact of its own.
#[allow(clippy::struct_excessive_bools)]
pub struct Model {
    pub account: Account,
    /// `None` until the daemon answered.
    pub machines: Option<Vec<MachineInfo>>,
    pub selected: Option<String>,
    pub section: Section,
    /// The page is a window with the screen of the selected machine and nothing else.
    pub alone: bool,
    /// Of the machine named with them, as are the guest and the log.
    pub facts: Option<(String, Facts)>,
    pub guest: Option<(String, GuestInfo)>,
    pub log: Option<(String, Vec<String>)>,
    pub drivers: Option<DriversStatus>,
    /// Of the machine named with them, as is what is being done to them, in words.
    pub snapshots: Option<(String, Snapshots)>,
    pub snapshot_progress: Option<(String, String)>,
    /// The fields of the Settings and the Hardware section, see `form.rs`.
    pub form: Option<SettingsForm>,
    /// The device chosen in the Hardware section.
    pub device: Device,
    /// The host's bridges, once the daemon has said.
    pub bridges: Option<Bridges>,
    /// What there is in the directories of `store.rs`, in the order of [`Store::ALL`], and what is
    /// on its way there.
    stored: [Stored; Store::ALL.len()],
    pub uploads: Vec<Upload>,
    /// The list of the images is open.
    pub store: bool,
    /// The New dialog while it is open, see `new.rs`.
    pub new: Option<create::Form>,
    /// What is being chosen for the Hardware section, see `pick.rs`.
    pub pick: Option<Pick>,
    /// How the shared folders stand in a Windows guest, while one of them is shown.
    pub guest_folders: Watch,
    /// The USB devices of the host for the machine named with them.
    pub usb: Option<(String, usb::Devices)>,
    /// The question for an administrator's password while it is asked here.
    pub password: Option<Shown>,
    /// The mode the next New dialog opens in: that of the last one.
    pub expert: bool,
    /// The Import dialog while it is open, see `import.rs`.
    pub import: Option<Import>,
    /// The dialog with the keys of agents while it is open.
    pub agents: Option<Agents>,
    /// The address of the server, as the browser has it.
    pub origin: String,
    pub loads: Loads,
    /// What the devices of the machine named with them did at the last look.
    pub devices: Option<(String, Vec<lights::Device>)>,
    /// What is wrong with the screens of machines.
    pub troubles: BTreeSet<(String, Trouble)>,
    /// Moves when the picture of the screen is to be read again.
    pub picture: u64,
    /// A machine was told something and has not done it yet.
    pub busy: bool,
    pub dialog: Option<Dialog>,
}

impl Model {
    /// A page opened at the address `path` of the server `origin`.
    pub fn new(account: Account, path: &str, origin: String) -> Self {
        let (selected, section) = place(path);
        Self {
            account,
            machines: None,
            selected,
            section,
            alone: path.split('/').nth(3) == Some(WINDOW),
            facts: None,
            guest: None,
            log: None,
            drivers: None,
            snapshots: None,
            snapshot_progress: None,
            form: None,
            device: Device::Memory,
            bridges: None,
            stored: std::array::from_fn(|_| Stored::default()),
            uploads: Vec::new(),
            store: false,
            new: None,
            pick: None,
            guest_folders: Watch::default(),
            usb: None,
            password: None,
            expert: false,
            import: None,
            agents: None,
            origin,
            loads: Loads::default(),
            devices: None,
            troubles: BTreeSet::new(),
            picture: 0,
            busy: false,
            dialog: None,
        }
    }

    pub fn stored(&self, store: Store) -> &Stored {
        &self.stored[store as usize]
    }

    /// What `store` has now; the dialogs that chose from it follow.
    pub fn set_stored(&mut self, store: Store, stored: Stored) {
        self.stored[store as usize] = stored;
        match store {
            Store::Images => self.images_changed(),
            Store::Imports => self.imports_changed(),
            Store::Disks | Store::Folders => {}
        }
    }

    pub fn machine(&self, uuid: &str) -> Option<&MachineInfo> {
        self.machines.as_ref()?.iter().find(|machine| machine.uuid == uuid)
    }

    pub fn selected(&self) -> Option<&MachineInfo> {
        self.machine(self.selected.as_ref()?)
    }

    /// The selected machine's facts, once they are there.
    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, facts)| facts)
    }

    pub fn log(&self) -> Option<&[String]> {
        self.log.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, lines)| lines.as_slice())
    }

    pub fn guest(&self) -> Option<&GuestInfo> {
        self.guest.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, guest)| guest)
    }

    /// The USB devices of the host for the selected machine, once they are known.
    pub fn usb(&self) -> Option<&usb::Devices> {
        self.usb.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, devices)| devices)
    }

    /// What the devices of the selected machine did, once it is known.
    pub fn lights(&self) -> &[lights::Device] {
        self.devices.as_ref().filter(|(of, _)| Some(of) == self.lit()).map_or(&[], |(_, devices)| devices)
    }

    /// Whether the cable of each network card of the selected machine is in.
    pub fn cables(&self) -> Vec<bool> {
        self.facts().map(|facts| facts.networks.iter().map(|card| card.link).collect()).unwrap_or_default()
    }

    /// Whether the screen of the selected machine is to follow the page.
    pub fn fit(&self) -> Fit {
        match self.facts().map(|facts| &facts.details) {
            Some(details) if screen_menu::fit_supported(details) => if details.fit_screen { Fit::On } else { Fit::Off },
            _ => Fit::Unsupported,
        }
    }

    /// The menus over the screen of `machine`, the selected one, without what a page cannot do.
    pub fn menus(&self, machine: &MachineInfo) -> Vec<Menu> {
        let cds = self.facts().map(|facts| facts.storage.cds.as_slice()).unwrap_or_default();
        let menu = ScreenMenu { state: machine.state(), busy: self.busy, fullscreen: false, fit: self.fit(), cds, cables: &self.cables(), usb: self.usb() };
        let mut menus = menu.menus();
        if !self.alone {
            // There is no window to bring back.
            for menu in &mut menus {
                if let Some(attach) = menu.items.iter().position(|item| matches!(item, screen_menu::Item::Button { action: screen_menu::Action::Attach, enabled: true, .. })) {
                    menu.items.truncate(attach.saturating_sub(1));
                }
            }
        }
        menus
    }

    /// The list as the daemon has it now. The chosen machine stays while it is there, else the
    /// first of the list is chosen; whether another one is.
    pub fn set_machines(&mut self, machines: Vec<MachineInfo>) -> bool {
        if self.alone {
            self.machines = Some(machines);
            return false;
        }
        let there = |uuid: &String| machines.iter().any(|machine| machine.uuid == *uuid);
        let selected = self.selected.clone().filter(there).or_else(|| arrange(&machines).first().and_then(|(_, members)| members.first()).map(|machine| machine.uuid.clone()));
        self.machines = Some(machines);
        let changed = selected != self.selected;
        if changed {
            self.drop_question();
        }
        self.selected = selected;
        self.settle_pick();
        changed
    }

    /// Another machine is selected: a question about the one before is over.
    pub fn drop_question(&mut self) {
        self.dialog.take_if(|dialog| matches!(dialog, Dialog::Snapshot(_)));
    }

    /// Whether the machine `uuid` takes `action` now.
    pub fn takes(&self, action: Action, uuid: &str) -> bool {
        !self.busy && self.machine(uuid).and_then(MachineInfo::state).is_some_and(|state| action.states().contains(&state))
    }

    /// Whether an image can be taken out of a drive of the selected machine: a running one's too,
    /// as of a real drive; a saved machine keeps the ones it was saved with.
    pub fn takes_images(&self) -> bool {
        !self.busy && matches!(self.selected().and_then(MachineInfo::state), Some(State::Stopped | State::Running | State::Paused))
    }

    /// The machine whose devices the page watches: it has a QEMU and its screen is open.
    pub fn lit(&self) -> Option<&String> {
        self.selected().filter(|machine| self.section == Section::Screen && machine.state().is_some_and(State::alive)).map(|machine| &machine.uuid)
    }

    /// The machine whose load and screen in small the page shows: it has a QEMU and the Overview is open.
    pub fn live(&self) -> Option<&str> {
        let machine = self.selected().filter(|machine| self.section == Section::Overview && machine.state().is_some_and(State::alive))?;
        Some(&machine.uuid)
    }

    /// The machine whose guest agent the page asks: beside a live one, that of the Settings.
    pub fn asked(&self) -> Option<&str> {
        self.live().or_else(|| {
            let machine = self.selected().filter(|machine| self.section == Section::Settings && machine.state().is_some_and(State::alive))?;
            Some(&machine.uuid)
        })
    }

    /// The address of what the page shows.
    pub fn path(&self) -> String {
        match &self.selected {
            Some(uuid) if self.alone => format!("/m/{uuid}/{WINDOW}"),
            Some(uuid) if self.machines.is_some() => address(uuid, self.section),
            _ => "/".to_owned(),
        }
    }
}

/// `/m/<uuid>/<section>`
pub fn address(uuid: &str, section: Section) -> String {
    let id = SECTIONS.iter().find(|(known, _)| *known == section).map_or(SECTIONS[0].1, |(_, id)| id);
    format!("/m/{uuid}/{id}")
}

/// The machine and the section an address names; the first section for one the page has not.
pub fn place(path: &str) -> (Option<String>, Section) {
    let mut parts = path.strip_prefix("/m/").unwrap_or_default().split('/');
    let uuid = parts.next().filter(|uuid| !uuid.is_empty()).map(str::to_owned);
    let section = match parts.next() {
        Some(WINDOW) => Section::Screen,
        id => id.and_then(|id| SECTIONS.iter().find(|(_, known)| *known == id)).map_or(SECTIONS[0].0, |(section, _)| *section),
    };
    (uuid, section)
}

#[cfg(test)]
pub mod tests {
    use qvirt_lib::{MachineInfo, State};
    use qvirt_ui::sections::Section;

    use crate::settings::Theme;

    use super::{Account, Action, Model, address, place};

    pub fn machine(name: &str, state: State, group: &str) -> MachineInfo {
        MachineInfo {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            state: state.as_str().to_owned(),
            group: group.to_owned(),
            os: String::new(),
            icon: "computer".to_owned(),
        }
    }

    pub fn model(path: &str) -> Model {
        Model::new(Account { user: "olha".into(), host: "server".into(), language: "en", theme: Theme::Browser, keep_running: Some(true) }, path, String::new())
    }

    #[test]
    fn an_address_names_a_machine_and_its_section() {
        assert_eq!(place("/m/5f0c/log"), (Some("5f0c".to_owned()), Section::Log));
        assert_eq!(place("/m/5f0c"), (Some("5f0c".to_owned()), Section::Overview));
        assert_eq!(place("/m/5f0c/nothing"), (Some("5f0c".to_owned()), Section::Overview));
        assert_eq!(place("/"), (None, Section::Overview));
        assert_eq!(place("/m/5f0c/screen"), (Some("5f0c".to_owned()), Section::Screen));
        // The same alone, in a window of its own.
        assert_eq!(place("/m/5f0c/window"), (Some("5f0c".to_owned()), Section::Screen));
        assert!(model("/m/5f0c/window").alone && !model("/m/5f0c/screen").alone);
        assert_eq!(address("5f0c", Section::Log), "/m/5f0c/log");
    }

    #[test]
    fn a_machine_that_goes_gives_its_place_to_the_first_of_the_list() {
        let mut model = model("/m/uuid-web/log");
        assert_eq!(model.path(), "/");
        let machines = vec![machine("db", State::Stopped, "Servers"), machine("desk", State::Running, ""), machine("web", State::Running, "Servers")];
        assert!(!model.set_machines(machines.clone()));
        assert_eq!(model.path(), "/m/uuid-web/log");
        assert!(model.set_machines(machines[..2].to_vec()));
        // The machines without a group are on top.
        assert_eq!(model.path(), "/m/uuid-desk/log");
        assert!(model.set_machines(Vec::new()));
        assert_eq!((model.path().as_str(), model.selected()), ("/", None));
    }

    #[test]
    fn a_machine_takes_what_its_state_allows() {
        let mut model = model("/");
        let states = [State::Stopped, State::Running, State::Paused, State::Saved];
        model.set_machines(states.iter().map(|state| machine(state.as_str(), *state, "")).collect());
        let takes = |model: &Model, state: State| -> Vec<&str> {
            Action::ALL.into_iter().filter(|action| model.takes(*action, &format!("uuid-{}", state.as_str()))).map(Action::id).collect()
        };
        assert_eq!(takes(&model, State::Stopped), ["start", "delete"]);
        assert_eq!(takes(&model, State::Running), ["pause", "reset-machine", "save", "shutdown", "power-off"]);
        assert_eq!(takes(&model, State::Paused), ["resume", "reset-machine", "save", "power-off"]);
        assert_eq!(takes(&model, State::Saved), ["start", "discard", "delete"]);
        assert!(!model.takes(Action::Start, "uuid-gone"));
        model.busy = true;
        assert_eq!(takes(&model, State::Running), [] as [&str; 0]);
    }

    #[test]
    fn only_an_open_overview_of_a_machine_that_runs_is_live() {
        let mut model = model("/m/uuid-a/overview");
        model.set_machines(vec![machine("a", State::Running, "")]);
        assert_eq!(model.live(), Some("uuid-a"));
        model.section = Section::Log;
        assert_eq!((model.live(), model.asked()), (None, None));
        // The Settings say whether the guest agent answers.
        model.section = Section::Settings;
        assert_eq!((model.live(), model.asked()), (None, Some("uuid-a")));
        model.section = Section::Overview;
        model.set_machines(vec![machine("a", State::Saved, "")]);
        assert_eq!(model.live(), None);
    }
}
