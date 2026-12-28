// SPDX-License-Identifier: GPL-3.0-only

//! wmde-qvirt, the QVirt window for WMDE. A client of the daemon like every front end, laid out
//! after VirtualBox and Proxmox: the machines by group on the left, listed like the sidebar of
//! Files, the sections of the chosen
//! machine in the middle, the section with the machine's controls on the right. The screen is
//! a section of the main window and can be detached into a window of its own.

mod console;
mod create;
mod fields;
mod fit;
mod menu_keys;
mod monitor;
mod names;
mod shortcuts;
mod view;

// The interface text and the settings form are the frontends' shared ones.
use qvirt_ui::sections::{Outdated, Section};
use qvirt_ui::{fl, settings};

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cosmic::ApplicationExt;
use cosmic::app::{Core, Settings, Task, WindowAction, WindowType};
use cosmic::cctk::sctk::reexports::csd_frame::WindowState;
use cosmic::iced::event::PlatformSpecific;
use cosmic::iced::event::wayland::{Event as WaylandEvent, WindowEvent};
use cosmic::iced::futures::{SinkExt, StreamExt, stream};
use cosmic::iced::keyboard::{self, key};
use cosmic::iced::{Point, Size, Subscription, event, mouse, window};
use cosmic::prelude::*;
use cosmic::widget;
use cosmic::dialog::file_chooser::FileFilter;
use cosmic::widget::segmented_button;

use qvirt_lib::display::Display;
use qvirt_lib::stats::{DeviceActivity, MachineStats};
use qvirt_lib::network::NetworkInfo;
use qvirt_lib::folder::FolderInfo;
use qvirt_lib::snapshot::Snapshots;
use qvirt_lib::storage::Storage;
use qvirt_lib::windows::{GuestFolders, WINFSP_LINK};
use qvirt_lib::{DriversStatus, GuestInfo, MachineDetails, MachineInfo, ManagerProxy, State, describe, is_by_user};

use crate::console::Console;
use crate::create::Form;
use crate::monitor::Monitor;
use crate::shortcuts::Shortcuts;
use crate::view::Target;
use qvirt_ui::guest_folders::{self, Next, Watch};
use qvirt_ui::usb;
use qvirt_ui::settings::SettingsForm;
use qvirt_ui::snapshots::{self, Question, Request};

/// Matches the basename of `res/fun.wmde.QVirt.desktop` and its `Icon=`: the toolkit hands
/// this out as the Wayland app id, and that is the only thing tying a window to its entry and
/// icon. The dialog and the screen windows carry it too, so they group with the main window.
const APP_ID: &str = "fun.wmde.QVirt";
/// The window's program, which a machine's desktop entry starts.
const EXEC: &str = "wmde-qvirt";
/// The window's program, for a restart that finds no name of its own in `argv`.
const APP_BINARY: &str = "wmde-qvirt";

/// The New dialog in the basic mode and in the expert mode, which has nine fields more.
const CREATE_SIZE: Size = Size::new(520.0, 500.0);
const CREATE_EXPERT_SIZE: Size = Size::new(560.0, 760.0);
const CREATE_WINDOW: WindowType = WindowType::fixed(CREATE_SIZE).without_minimize();
const CREATE_EXPERT_WINDOW: WindowType = WindowType::fixed(CREATE_EXPERT_SIZE).without_minimize();
const IMPORT_WINDOW: WindowType = WindowType::fixed(Size::new(620.0, 680.0)).without_minimize();
/// How many load ticks pass between two questions to the guest agent: its addresses change
/// seldom, and a guest without an agent costs the daemon a second's wait each time.
const GUEST_TICKS: u32 = 5;
/// The main window. Its least height is under the work area of the lowest desktop: 1920x1080 at
/// 200 % is 540 high, 40 of them the panel's.
const MAIN_WINDOW: WindowType = WindowType::normal(Size::new(1280.0, 800.0), Size::new(900.0, 480.0));
/// A machine's screen in a window of its own.
const CONSOLE_WINDOW: WindowType = WindowType::normal(Size::new(1024.0, 800.0), Size::new(320.0, 240.0));

/// How often a screen takes a new frame: at most about 30 times a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// How often an open screen asks what the machine's drives did, for their lights.
const ACTIVITY_INTERVAL: Duration = Duration::from_millis(250);
/// How much of a machine's journal the Log section shows.
const LOG_LINES: u32 = 200;

/// A display in a message: messages must be `Debug`.
#[derive(Clone)]
pub struct Opened(Arc<Display>);

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Display")
    }
}

/// The screen of the selected machine.
enum Screen {
    /// No display is open for it.
    Closed,
    /// `OpenDisplay` is under way for this machine.
    Opening(String),
    Embedded(Box<Console>),
    /// It is in this window of its own.
    Detached(window::Id),
}

/// What the sections of the selected machine show, read at once.
#[derive(Clone, Debug)]
pub struct Loaded {
    details: MachineDetails,
    networks: Vec<NetworkInfo>,
    storage: Storage,
    folders: Vec<FolderInfo>,
}

#[derive(Clone, Debug)]
pub enum Message {
    Connected(Result<ManagerProxy<'static>, String>),
    Listed(Result<Vec<MachineInfo>, String>),
    /// The daemon says a machine started, stopped, appeared, went or moved.
    Changed,
    Done(Result<(), String>),
    DismissError,

    /// A row of the machine list.
    Select(String),
    Section(Section),
    /// A click on a section's tab.
    Tab(segmented_button::Entity),
    /// The details, the network, the drives and the shared folders, which come together. Boxed:
    /// they are many times the size of any other message.
    Details(String, Result<Box<Loaded>, String>),
    Log(String, Result<Vec<String>, String>),
    RefreshLog,
    /// Time for the next reading of the load the Overview shows.
    LoadTick,
    /// The daemon's build, asked once it is connected.
    DaemonBuild(Result<String, String>),
    /// Restarts this window, and the daemon first when it is the one behind.
    Restart,
    /// Ends the program.
    Quit,
    /// Time for open screens to ask what their machines' drives did.
    ActivityTick,
    Activity(String, Result<Vec<DeviceActivity>, String>),
    Stats(String, Result<MachineStats, String>),
    /// What the guest agent of the machine whose load is read said.
    Guest(String, Result<GuestInfo, String>),
    /// The screen of a saved machine, decoded: width, height and RGBA; `None` when there is
    /// none.
    Screenshot(String, Result<Option<(u32, u32, Vec<u8>)>, String>),
    /// The daemon says the virtio-win image changed: time to ask again.
    DriversChanged,
    Drivers(Result<DriversStatus, String>),
    /// The daemon says the machine with this uuid lost a shared folder: time to ask which.
    FoldersChanged(String),
    Folders(String, Result<Vec<FolderInfo>, String>),
    /// The dialog about a lost folder is read.
    DismissLost,
    /// The daemon began or ended connecting the folders in the Windows guest of this machine.
    GuestFoldersChanged(String),
    /// How the folders of this machine stand in its guest.
    GuestFolders(String, Result<GuestFolders, String>),
    /// The wait of this number for the next question is over.
    GuestFoldersAgain(u32),
    /// Connects the selected machine's folders in its Windows guest.
    ConnectFolders,
    FoldersConnected(String, Result<GuestFolders, String>),
    /// Opens the page of `WinFsp`, which the folders in Windows need.
    WinFspPage,
    /// The daemon says a USB device came or went, or stands differently with a machine.
    UsbChanged,
    /// The USB devices of the host for the machine with this uuid.
    Usb(String, Result<Box<usb::Devices>, String>),
    /// Gives the machine with this uuid a USB device, or takes one away.
    ChangeUsb(String, usb::Request),
    UsbDone(Result<(), String>),
    /// The daemon says a snapshot of the machine with this uuid came or went.
    SnapshotsChanged(String),
    Snapshots(String, Result<Snapshots, String>),
    /// The Snapshots section's buttons: each opens its question; the text is a snapshot's id.
    TakeSnapshot,
    RestoreSnapshot(String),
    DeleteSnapshot(String),
    /// The name in the question about a new snapshot.
    SnapshotName(String),
    /// "Спершу зробити знімок поточного стану" switched.
    SnapshotFirst(bool),
    SnapshotConfirmed,
    SnapshotCancelled,
    /// The answer to what a question had the daemon do to the machine with this uuid, and
    /// whether that was going back.
    SnapshotDone(String, bool, Result<(), String>),
    /// This text goes to the clipboard.
    Copy(String),

    Start,
    Pause,
    Resume,
    SaveState,
    DiscardState,
    Shutdown,
    PowerOff,
    Delete,
    DeleteConfirmed,
    DeleteCancelled,
    CtrlAltDel,
    Detach,
    Attach,
    DisplayOpened(String, Result<Opened, String>),

    New,
    FormName(String),
    FormGroup(String),
    FormDisk(String),
    FormMemory(String),
    FormCpus(String),
    /// A system of the second list, by its position there.
    FormOs(usize),
    /// An architecture of the first list, by its position there.
    FormPlatform(usize),
    FormExpert,
    /// The strip's Import: choose a VirtualBox machine's settings file.
    Import,
    ImportChosen(Option<PathBuf>),
    /// `InspectImport` answered for the settings file.
    ImportPlanned(Result<Box<(PathBuf, qvirt_lib::vbox::ImportPlan)>, String>),
    ImportName(String),
    ImportGroup(String),
    ImportLink(bool),
    ImportSubmit,
    /// `ImportMachine` answered the dialog of this window: the new machine's uuid.
    Imported(window::Id, Result<String, String>),
    /// The daemon's `ImportProgress`: the settings file, bytes copied, bytes in all.
    ImportProgress(String, u64, u64),
    /// The daemon's `HostBridges`, for a card's editor.
    Bridges(Result<qvirt_lib::bridge::Bridges, String>),
    /// "Як створити міст": the help page opens in the browser.
    BridgeHelp,
    /// An item of the menu of a screen's own window, for that window's machine.
    ScreenMenu(window::Id, qvirt_ui::screen_menu::Action),
    /// A menu's title was pressed: the menu opens by itself.
    MenuRoot,
    /// The menu of the network's light under the embedded screen, which has the cables alone.
    EmbeddedMenu(qvirt_ui::screen_menu::Action),
    /// The drives, the hardware and the cards of the machine of a screen's own window, for its
    /// menu.
    WindowInfo(window::Id, Result<Box<(Storage, MachineDetails, Vec<NetworkInfo>)>, String>),
    /// An image chosen for CD drive `usize` of the machine of a screen's own window.
    WindowIsoChosen(window::Id, usize, Option<PathBuf>),
    FormHardware(fields::HardwareField),
    SettingsName(String),
    SettingsGroup(String),
    /// One of `qvirt_lib::icons::ICONS`; it closes the icon popup.
    SettingsIcon(&'static str),
    /// Opens or closes the icon popup.
    SettingsIconPicker(bool),
    /// A device of the Hardware list is chosen; it closes the Add menu.
    Device(settings::Device),
    /// Opens or closes the Add menu of the Hardware section.
    DeviceMenu(bool),
    AddDevice(settings::NewDevice),
    /// The image chosen for a disk to add to the form of the machine with this uuid; `None` when
    /// nothing was chosen.
    ImageChosen(String, Option<PathBuf>),
    /// The directory chosen for the shared folder of this position in the form of the machine
    /// with this uuid, or for one to add; `None` in its place when nothing was chosen.
    FolderChosen(String, Option<usize>, Option<PathBuf>),
    /// The chosen device goes, if it may.
    RemoveDevice,
    SettingsMemory(String),
    SettingsCpus(String),
    /// A change to the disk of this position.
    SettingsDisk(usize, settings::DiskEdit),
    /// A change to the CD drive of this position.
    SettingsCd(usize, settings::CdEdit),
    /// A change to the boot order.
    SettingsBoot(settings::BootEdit),
    /// Opens the file chooser for the image of the CD drive of this position.
    SettingsChooseIso(usize),
    /// The image chosen for the CD drive of this position in the form of the machine with this
    /// uuid; `None` when nothing was chosen.
    SettingsIso(String, usize, Option<PathBuf>),
    SettingsHardware(fields::HardwareField),
    /// "Звіряти час після відновлення" switched.
    SettingsSyncTime(bool),
    /// "Вимикати через агента" switched.
    SettingsAgentShutdown(bool),
    /// A change to the network card of this position.
    SettingsNetwork(usize, settings::NetworkEdit),
    /// A change to the shared folder of this position.
    SettingsFolder(usize, settings::FolderEdit),
    /// Opens the file chooser for the directory of the shared folder of this position.
    SettingsChooseFolder(usize),
    SettingsReset,
    SettingsApply,
    /// The answer to the changes of the machine with this uuid.
    SettingsApplied(String, Result<(), String>),
    FormChooseIso,
    FormIso(Option<PathBuf>),
    /// The Overview's button: an image for the selected machine's CD drive of this position,
    /// put in at once.
    ChooseIso(usize),
    /// The image chosen for the CD drive of this position of the machine with this uuid; `None`
    /// when nothing was chosen.
    IsoChosen(String, usize, Option<PathBuf>),
    /// The Overview's button: the selected machine's CD drive of this position is emptied at once.
    EjectIso(usize),
    FormSubmit,
    /// The answer to the New window with this id.
    Created(window::Id, Result<String, String>),

    Tick,
    Key(window::Id, key::Physical, bool),
    /// The key of the next `Key` is pressed while a menu of this screen is open.
    MenuKey(Target, key::Physical),
    /// The menu of the network's light opened or closed.
    LightMenu(Target, bool),
    Button(window::Id, mouse::Button, bool),
    Focused(window::Id),
    Unfocused(window::Id),
    /// Another window is the active one now, not this. The focus alone does not say so: the
    /// compositor takes it for its own menus and for as long as it moves the window.
    Deactivated(window::Id),
    /// Whether Alt or Win is down.
    Modifiers(bool),
    /// The compositor took its shortcuts back.
    ShortcutsTaken,
    /// A click on a screen: the keyboard goes to its machine.
    Capture(Target),
    ScreenPointer(Point),
    /// The pointer left the embedded screen; a move over it brings it back.
    ScreenOutside,
    ScreenScroll(mouse::ScrollDelta),
    Pointer(window::Id, Point),
    PointerOutside(window::Id),
    Scroll(window::Id, mouse::ScrollDelta),

    /// The title bar of a window of the program's own, or its Cancel.
    Window(window::Id, WindowAction),
    WindowClosed(window::Id),
}

/// What the guest agent of the machine whose load is read said, and when to ask it again.
#[derive(Default)]
struct Guest {
    info: Option<(String, GuestInfo)>,
    /// A question is on its way.
    pending: bool,
    /// Load ticks since the last question.
    ticks: u32,
}

struct App {
    core: Core,
    machines: Vec<MachineInfo>,
    /// The uuid of the selected machine.
    selected: Option<String>,
    section: Section,
    /// The sections' tabs; the active one is always `section`.
    tabs: segmented_button::SingleSelectModel,
    manager: Option<ManagerProxy<'static>>,
    /// An action is under way; the buttons wait for it.
    busy: bool,
    error: Option<String>,
    /// The daemon is of another build; the restart dialog stands over everything.
    outdated: Option<Outdated>,
    confirm_delete: Option<MachineInfo>,
    /// The machine that lost a shared folder and what the dialog about it says.
    folders_lost: Option<(String, String)>,
    form: Option<Form>,
    /// The "Import from VirtualBox" dialog and its window.
    import: Option<(window::Id, qvirt_ui::import::ImportForm)>,
    /// The New dialog opens in the expert mode: the mode it was last left in, while QVirt runs.
    expert_mode: bool,
    details: Option<(String, MachineDetails)>,
    /// The selected machine's network cards, loaded with its details.
    networks: Option<Vec<NetworkInfo>>,
    /// The selected machine's disks and CD drives, loaded with its details.
    storage: Option<Storage>,
    /// The selected machine's shared folders, loaded with its details.
    folders: Option<Vec<FolderInfo>>,
    /// The folders in the guest of the machine whose folder's page is open.
    guest_folders: Watch,
    /// The wait for the next question to that guest.
    guest_folders_wait: Option<u32>,
    /// The USB devices of the host for the machines shown, by their uuids.
    usb: HashMap<String, usb::Devices>,
    /// The selected machine's snapshots, loaded for their section.
    snapshots: Option<Snapshots>,
    /// The question about the selected machine's snapshots that is up.
    snapshot_question: Option<Question>,
    /// The machine whose snapshots the daemon is changing for this window, and what the section
    /// says meanwhile.
    snapshot_progress: Option<(String, String)>,
    log: Option<(String, Vec<String>)>,
    /// The load the Overview draws.
    monitor: Monitor,
    /// The guest agent of the machine whose load is read.
    guest: Guest,
    /// Where the virtio-win image stands.
    drivers: Option<DriversStatus>,
    /// The screen of the selected machine as it was saved.
    screenshot: Option<(String, widget::image::Handle)>,
    /// The Settings section's fields, for the selected machine once its details came.
    settings: Option<SettingsForm>,
    /// The device the Hardware section shows; one the machine lacks shows its disk.
    device: settings::Device,
    screen: Screen,
    /// The screen the keyboard goes to, if to any.
    keyboard: Option<Target>,
    /// The window whose keyboard right Ctrl gave to the host. It stays there until a click on the
    /// screen or until another window has been the active one.
    handed_back: Option<window::Id>,
    /// The compositor's shortcuts, which go there with it.
    shortcuts: Shortcuts,
    /// Screens in windows of their own.
    windows: HashMap<window::Id, Console>,
    /// The machine to select when the list comes back: the one just created.
    select_after_list: Option<String>,
    /// The host's bridges as the daemon last said, for a bridged card's editor.
    bridges: Option<qvirt_lib::bridge::Bridges>,
    /// A machine's details or log that could not be read, shown once the list read again still
    /// has the machine: one deleted meanwhile, by `qvirt delete` or another window, is no error.
    error_after_list: Option<(String, String)>,
    /// A screen that did not open, shown once the list read again still has its machine running
    /// and the screen awaited: one killed meanwhile fails its `OpenDisplay` before its state comes.
    screen_error_after_list: Option<(String, String)>,
    /// What the main window's title says now.
    title: String,
}

impl App {
    fn selected_machine(&self) -> Option<&MachineInfo> {
        let uuid = self.selected.as_ref()?;
        self.machines.iter().find(|machine| &machine.uuid == uuid)
    }

    /// The machine has a QEMU: running or paused.
    fn alive(&self, uuid: &str) -> bool {
        self.machines
            .iter()
            .any(|machine| machine.uuid == uuid && machine.state().is_some_and(State::alive))
    }

    fn call<F, Fut, T>(&self, call: F, done: impl FnOnce(Result<T, String>) -> Message + Send + 'static) -> Task<Message>
    where
        F: FnOnce(ManagerProxy<'static>) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move { done(call(manager).await.map_err(|error| describe(&error))) })
    }

    fn list(&self) -> Task<Message> {
        self.call(|manager| async move { manager.list_machines().await }, Message::Listed)
    }

    /// Runs a call on the selected machine and reports with `Done`.
    fn act<F, Fut>(&mut self, call: F) -> Task<Message>
    where
        F: FnOnce(ManagerProxy<'static>, String) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        let Some(uuid) = self.selected.clone() else {
            return Task::none();
        };
        self.act_on(uuid, call)
    }

    /// As [`App::act`], for the machine `uuid`, which need not be the selected one.
    fn act_on<F, Fut>(&mut self, uuid: String, call: F) -> Task<Message>
    where
        F: FnOnce(ManagerProxy<'static>, String) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        self.busy = true;
        self.call(move |manager| call(manager, uuid), Message::Done)
    }

    fn load_bridges(&self) -> Task<Message> {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move { Message::Bridges(manager.host_bridges().await.map_err(|error| describe(&error))) })
    }

    /// Reads the drives and the hardware of the machine of each screen window, for their menus.
    fn load_window_storage(&self) -> Task<Message> {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        Task::batch(self.windows.iter().map(|(id, console)| {
            let (id, uuid, manager) = (*id, console.uuid.clone(), manager.clone());
            cosmic::task::future(async move {
                let info = async {
                    let storage = manager.machine_storage(&uuid).await?;
                    let details = manager.machine_details(&uuid).await?;
                    let networks = manager.machine_networks(&uuid).await?;
                    Ok::<_, zbus::Error>(Box::new((storage, details, networks)))
                };
                Message::WindowInfo(id, info.await.map_err(|error| describe(&error)))
            })
        }))
    }

    /// Plugs the cable of card `index` of the machine `uuid` in, or pulls it out: every card as
    /// the window read it, this one's cable the other way.
    fn turn_cable(&mut self, uuid: String, mut networks: Vec<NetworkInfo>, index: usize) -> Task<Message> {
        let Some(card) = networks.get_mut(index) else {
            return Task::none();
        };
        card.link = !card.link;
        let changes = qvirt_lib::MachineChanges { networks: Some(networks), ..Default::default() };
        self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await })
    }

    /// The menu of the screen window `id`: an action on its machine.
    fn screen_menu(&mut self, id: window::Id, action: qvirt_ui::screen_menu::Action) -> Task<Message> {
        use qvirt_ui::screen_menu::Action;
        let Some(console) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let uuid = console.uuid.clone();
        match action {
            Action::Pause => self.act_on(uuid, |manager, uuid| async move { manager.pause(&uuid).await }),
            Action::Reset => self.act_on(uuid, |manager, uuid| async move { manager.reset(&uuid).await }),
            Action::Cable(index) => {
                let networks = console.networks.clone();
                self.turn_cable(uuid, networks, index)
            }
            Action::Resume => self.act_on(uuid, |manager, uuid| async move { manager.resume(&uuid).await }),
            Action::SaveState => self.act_on(uuid, |manager, uuid| async move { manager.save_state(&uuid).await }),
            Action::Shutdown => self.act_on(uuid, |manager, uuid| async move { manager.shutdown(&uuid).await }),
            Action::PowerOff => self.act_on(uuid, |manager, uuid| async move { manager.power_off(&uuid).await }),
            Action::Fullscreen => {
                console.fullscreen = !console.fullscreen;
                let mode = if console.fullscreen { window::Mode::Fullscreen } else { window::Mode::Windowed };
                window::set_mode(id, mode)
            }
            Action::FitGuest => {
                // On: the area as it is now goes to the guest once it holds still. The machine
                // keeps the choice for every window that shows its screen.
                console.fit = !console.fit;
                console.follow.again();
                let changes = qvirt_lib::MachineChanges { fit_screen: Some(console.fit), ..Default::default() };
                self.act_on(uuid, move |manager, uuid| async move { manager.update_machine(&uuid, changes).await })
            }
            Action::Keys(keys) => {
                console.chord(&keys.codes());
                Task::none()
            }
            Action::ChooseIso(index) => choose_iso(move |iso| Message::WindowIsoChosen(id, index, iso)),
            Action::EjectIso(index) => self.change_window_iso(id, index, String::new()),
            Action::Usb(line) => match self.usb.get(&uuid).and_then(|usb| usb.request(line)) {
                Some(request) => self.change_usb(uuid, request),
                None => Task::none(),
            },
            Action::Attach => {
                // Closing the window puts its screen back while its machine is the selected one.
                if matches!(self.screen, Screen::Detached(detached) if detached == id) {
                    window::close(id)
                } else {
                    let select = self.select(Some(uuid));
                    Task::batch([select, window::close(id)])
                }
            }
        }
    }

    /// Puts `iso` into CD drive `index` of the machine of the screen window `id`, as
    /// [`App::change_iso`] does with the drives the window read for its menu.
    fn change_window_iso(&mut self, id: window::Id, index: usize, iso: String) -> Task<Message> {
        let Some(console) = self.windows.get(&id) else {
            return Task::none();
        };
        let (uuid, cds) = (console.uuid.clone(), console.cds.clone());
        self.change_cds(uuid, cds, index, iso)
    }

    /// Puts `iso` into CD drive `index` of the machine `uuid` at once, a running machine's too;
    /// an empty `iso` takes the image out. Every drive goes, as the Overview shows them, with
    /// that one changed; the Overview follows on the daemon's `MachinesChanged`.
    fn change_iso(&mut self, uuid: String, index: usize, iso: String) -> Task<Message> {
        let Some(cds) = self
            .storage
            .as_ref()
            .filter(|_| self.selected.as_ref() == Some(&uuid))
            .map(|storage| storage.cds.clone())
        else {
            return Task::none();
        };
        self.change_cds(uuid, cds, index, iso)
    }

    /// The drives `cds` of the machine `uuid` with `iso` in drive `index`, sent.
    fn change_cds(&mut self, uuid: String, mut cds: Vec<qvirt_lib::storage::CdInfo>, index: usize, iso: String) -> Task<Message> {
        let Some(cd) = cds.get_mut(index) else {
            return Task::none();
        };
        cd.iso = iso;
        self.busy = true;
        let changes = qvirt_lib::MachineChanges {
            cds: Some(cds),
            ..Default::default()
        };
        self.call(
            move |manager| async move { manager.update_machine(&uuid, changes).await },
            Message::Done,
        )
    }

    fn load_details(&self) -> Task<Message> {
        let Some(uuid) = self.selected.clone() else {
            return Task::none();
        };
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move {
            let details = async {
                let details = manager.machine_details(&uuid).await?;
                let networks = manager.machine_networks(&uuid).await?;
                let storage = manager.machine_storage(&uuid).await?;
                let folders = manager.machine_folders(&uuid).await?;
                Ok::<_, zbus::Error>(Box::new(Loaded { details, networks, storage, folders }))
            }
            .await
            .map_err(|error| describe(&error));
            Message::Details(uuid, details)
        })
    }

    /// Reads the USB devices for the selected machine and those of the screen windows.
    fn read_usb(&self) -> Task<Message> {
        let shown: std::collections::HashSet<&String> = self.selected.iter().chain(self.windows.values().map(|console| &console.uuid)).collect();
        Task::batch(shown.into_iter().cloned().map(|uuid| {
            let of = uuid.clone();
            let read = move |manager: ManagerProxy<'static>| async move {
                let (host, machine) = (manager.host_usb().await?, manager.machine_usb(&uuid).await?);
                Ok(Box::new(usb::Devices::new(host, machine, &manager.machine_details(&uuid).await?)))
            };
            self.call(read, move |devices| Message::Usb(of, devices))
        }))
    }

    /// Gives the machine a USB device or takes one away. The buttons do not wait for it: a
    /// password window may stand meanwhile. Whoever closes that one, or turns the machine off
    /// under it, is not told of it.
    fn change_usb(&self, uuid: String, request: usb::Request) -> Task<Message> {
        let change = move |manager: ManagerProxy<'static>| async move {
            let changed = match request {
                usb::Request::Attach { port } => manager.attach_usb(&uuid, &port).await,
                usb::Request::Detach { port, id } => manager.detach_usb(&uuid, &port, &id).await,
            };
            if changed.as_ref().is_err_and(is_by_user) { Ok(()) } else { changed }
        };
        self.call(change, Message::UsbDone)
    }

    fn read_folders(&self, uuid: String) -> Task<Message> {
        let of = uuid.clone();
        self.call(move |manager| async move { manager.machine_folders(&uuid).await }, move |folders| Message::Folders(of, folders))
    }

    /// Follows the page on the screen: a folder's asks the guest how the folders stand there.
    fn sync_guest_folders(&mut self) -> Task<Message> {
        let shown = self.section == Section::Hardware
            && matches!(self.device, settings::Device::Folder(index) if self.settings.as_ref().is_some_and(|settings| index < settings.folders.len()));
        let machine = self
            .selected_machine()
            .filter(|_| shown)
            .map(|machine| (machine.uuid.clone(), machine.state() == Some(State::Running)));
        let ask = self.guest_folders.show(machine.as_ref().map(|(uuid, running)| (uuid.as_str(), *running)));
        self.ask_guest_folders(ask)
    }

    /// Asks the guest of the open folder's page, if `ask`.
    fn ask_guest_folders(&self, ask: bool) -> Task<Message> {
        let Some(uuid) = self.guest_folders.machine().filter(|_| ask).map(str::to_owned) else {
            return Task::none();
        };
        let of = uuid.clone();
        self.call(move |manager| async move { manager.guest_folders(&uuid).await }, move |guest| Message::GuestFolders(of, guest))
    }

    fn load_snapshots(&self) -> Task<Message> {
        let Some(uuid) = self.selected.clone() else {
            return Task::none();
        };
        let of = uuid.clone();
        self.call(move |manager| async move { manager.machine_snapshots(&uuid).await }, move |snapshots| Message::Snapshots(of, snapshots))
    }

    /// The page of the selected machine's snapshots, once it and the machine's details came.
    fn snapshots_page(&self) -> Option<snapshots::Page> {
        let uuid = self.selected.as_ref()?;
        let (_, details) = self.details.as_ref().filter(|(of, _)| of == uuid)?;
        Some(snapshots::Page::of(self.snapshots.as_ref()?, &qvirt_ui::names::details_hardware(details), &self.storage.as_ref()?.disks))
    }

    fn load_log(&self) -> Task<Message> {
        let (Some(uuid), Some(manager)) = (self.selected.clone(), self.manager.clone()) else {
            return Task::none();
        };
        cosmic::task::future(async move {
            let log = manager.log(&uuid, LOG_LINES).await.map_err(|error| describe(&error));
            Message::Log(uuid, log)
        })
    }

    /// A dialog is up over the main window (`view_dialog`).
    fn dialog_open(&self) -> bool {
        self.outdated.is_some() || self.error.is_some() || self.folders_lost.is_some() || self.snapshot_question.is_some() || self.confirm_delete.is_some()
    }

    /// A screen window has the focus: Escape and F11 are the guest's there.
    fn console_focused(&self) -> bool {
        self.core.focused_window().is_some_and(|id| self.windows.contains_key(&id))
    }

    /// The Settings and Hardware form, if it is the machine `uuid`'s.
    fn settings_of(&mut self, uuid: &str) -> Option<&mut SettingsForm> {
        self.settings.as_mut().filter(|settings| settings.uuid == uuid)
    }

    /// Makes `uuid` the selected machine and loads what its sections show.
    fn select(&mut self, uuid: Option<String>) -> Task<Message> {
        if self.selected == uuid {
            return Task::none();
        }
        self.release_keyboard(Target::Embedded);
        self.selected = uuid;
        self.details = None;
        self.networks = None;
        self.storage = None;
        self.folders = None;
        self.settings = None;
        self.log = None;
        self.snapshots = None;
        self.snapshot_question = None;
        Task::batch([self.load_section(), self.sync_screen(), self.sync_title()])
    }

    /// The main window's title: the selected machine and its state, then the application, as
    /// `test [Running] - QVirt`; the application alone without a machine.
    fn sync_title(&mut self) -> Task<Message> {
        let title = match self.selected_machine() {
            Some(machine) => fl!(
                "window-title",
                name = machine.name.clone(),
                state = qvirt_ui::text::state_name(machine.state())
            ),
            None => fl!("app-title"),
        };
        if title == self.title {
            return Task::none();
        }
        self.title.clone_from(&title);
        match self.core.main_window_id() {
            Some(id) => self.set_window_title(title, id),
            None => Task::none(),
        }
    }

    /// What the current section needs from the daemon.
    fn load_section(&mut self) -> Task<Message> {
        let section = match self.section {
            Section::Overview => Task::batch([self.load_details(), self.load_screenshot()]),
            Section::Settings => Task::batch([self.load_details(), self.ask_guest()]),
            // The cards' editors offer the host's bridges, read again each time.
            Section::Hardware => Task::batch([self.load_details(), self.load_bridges(), self.read_usb()]),
            Section::Log => self.load_log(),
            // What can have a snapshot taken is told by the machine's hardware and disks.
            Section::Snapshots => Task::batch([self.load_details(), self.load_snapshots()]),
            // The network's light under the screen has the cables of the cards in its menu.
            Section::Screen => self.load_details(),
        };
        Task::batch([section, self.sync_load()])
    }

    /// The screenshot of the selected machine, when it is saved; decoded off the window's
    /// thread.
    fn load_screenshot(&mut self) -> Task<Message> {
        let Some(machine) = self.selected_machine() else {
            return Task::none();
        };
        if machine.state() != Some(State::Saved) {
            self.screenshot = None;
            return Task::none();
        }
        let (uuid, Some(manager)) = (machine.uuid.clone(), self.manager.clone()) else {
            return Task::none();
        };
        cosmic::task::future(async move {
            let decoded = async {
                let png = manager.machine_screenshot(&uuid).await.map_err(|error| describe(&error))?;
                if png.is_empty() {
                    return Ok(None);
                }
                let frame = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                    .map_err(|error| format!("the screenshot is no PNG: {error}"))?
                    .to_rgba8();
                Ok(Some((frame.width(), frame.height(), frame.into_raw())))
            };
            let decoded = decoded.await;
            Message::Screenshot(uuid, decoded)
        })
    }

    /// The machine whose load is read: the selected one, while the Overview shows it with a
    /// QEMU, running or paused.
    fn load_wanted(&self) -> Option<String> {
        let machine = self.selected_machine()?;
        let wanted = self.section == Section::Overview
            && machine.state().is_some_and(State::alive)
            && self.manager.is_some();
        wanted.then(|| machine.uuid.clone())
    }

    /// Starts the load over when what is wanted changed, with a first reading at once.
    fn sync_load(&mut self) -> Task<Message> {
        let wanted = self.load_wanted();
        if self.monitor.uuid == wanted {
            return Task::none();
        }
        self.monitor.reset(wanted);
        self.guest = Guest::default();
        Task::batch([self.read_load(), self.read_guest()])
    }

    /// Asks the guest agent of the machine whose load is read: at once, then every
    /// `GUEST_TICKS` load ticks; one question at a time.
    fn read_guest(&mut self) -> Task<Message> {
        let (Some(uuid), Some(manager)) = (self.monitor.uuid.clone(), self.manager.clone()) else {
            return Task::none();
        };
        if self.guest.pending {
            return Task::none();
        }
        self.guest.pending = true;
        cosmic::task::future(async move {
            let guest = manager.guest_info(&uuid).await.map_err(|error| describe(&error));
            Message::Guest(uuid, guest)
        })
    }

    /// A call's error in the error dialog; one that says the daemon is of another build opens the
    /// restart dialog instead.
    fn show_error(&mut self, error: String) {
        if error == qvirt_lib::OUTDATED {
            self.outdated = Some(Outdated::side());
        } else {
            self.error = Some(error);
        }
    }

    /// One question to the selected machine's guest agent, for the Settings section; a machine
    /// without a QEMU has nobody to ask.
    fn ask_guest(&mut self) -> Task<Message> {
        let Some(uuid) = self.selected.clone().filter(|uuid| self.alive(uuid)) else {
            return Task::none();
        };
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        if self.guest.pending {
            return Task::none();
        }
        self.guest.pending = true;
        cosmic::task::future(async move {
            let guest = manager.guest_info(&uuid).await.map_err(|error| describe(&error));
            Message::Guest(uuid, guest)
        })
    }

    fn read_drivers(&self) -> Task<Message> {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move {
            Message::Drivers(manager.drivers_status().await.map_err(|error| describe(&error)))
        })
    }

    fn read_load(&mut self) -> Task<Message> {
        let (Some(uuid), Some(manager)) = (self.monitor.uuid.clone(), self.manager.clone()) else {
            return Task::none();
        };
        if self.monitor.pending {
            return Task::none();
        }
        self.monitor.pending = true;
        cosmic::task::future(async move {
            let stats = manager.machine_stats(&uuid).await.map_err(|error| describe(&error));
            Message::Stats(uuid, stats)
        })
    }

    /// Brings the screen in line with the selection, the section and the machine's state: opens
    /// the display of a running machine when the Screen section shows it or the Overview shows it
    /// in small, closes a display that belongs to another machine or to a stopped one. Going
    /// from the Overview to the Screen keeps the display open.
    fn sync_screen(&mut self) -> Task<Message> {
        let selected = self
            .selected_machine()
            .map(|machine| (machine.uuid.clone(), machine.state().is_some_and(State::alive)));
        let Some((uuid, running)) = selected else {
            self.close_screen();
            return Task::none();
        };
        if let Some(id) = self
            .windows
            .iter()
            .find(|(_, console)| console.uuid == uuid)
            .map(|(id, _)| *id)
        {
            self.close_screen();
            self.screen = Screen::Detached(id);
            return Task::none();
        }
        let current = match &self.screen {
            Screen::Embedded(console) => Some(console.uuid.as_str()),
            Screen::Opening(opening) => Some(opening.as_str()),
            Screen::Closed | Screen::Detached(_) => None,
        };
        if running && current == Some(uuid.as_str()) {
            return Task::none();
        }
        self.close_screen();
        if !running || !matches!(self.section, Section::Screen | Section::Overview) {
            return Task::none();
        }
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        self.screen = Screen::Opening(uuid.clone());
        cosmic::task::future(async move {
            let opened = async {
                let socket = manager.open_display(&uuid).await?;
                Display::connect(std::os::fd::OwnedFd::from(socket)).await
            };
            let opened = opened
                .await
                .map(|display| Opened(Arc::new(display)))
                .map_err(|error| describe(&error));
            Message::DisplayOpened(uuid, opened)
        })
    }

    /// Drops the embedded display; a detached one stays with its window.
    fn close_screen(&mut self) {
        self.release_keyboard(Target::Embedded);
        self.screen = Screen::Closed;
    }

    /// The keyboard to the machine of `screen`; one that had it lets go of its keys first.
    fn take_keyboard(&mut self, screen: Target) {
        if self.keyboard == Some(screen) || self.console_mut(screen).is_none() {
            return;
        }
        if let Some(other) = self.keyboard {
            self.release_keyboard(other);
        }
        self.keyboard = Some(screen);
        self.handed_back = None;
        self.core.set_keyboard_nav(false);
    }

    /// The keyboard back from `screen`, if it has it, with every key the guest holds let go of.
    fn release_keyboard(&mut self, screen: Target) {
        if self.keyboard != Some(screen) {
            return;
        }
        self.keyboard = None;
        self.core.set_keyboard_nav(true);
        if let Some(console) = self.console_mut(screen) {
            console.release_keys();
        }
    }

    /// The screen a window event is for: a window of its own, or the embedded one for the main
    /// window.
    fn screen_of(&self, id: window::Id) -> Option<Target> {
        if self.windows.contains_key(&id) {
            return Some(Target::Window(id));
        }
        (Some(id) == self.core.main_window_id()).then_some(Target::Embedded)
    }

    fn console_mut(&mut self, screen: Target) -> Option<&mut Console> {
        match screen {
            Target::Embedded => self.embedded(),
            Target::Window(id) => self.windows.get_mut(&id),
        }
    }

    /// Every open screen: the embedded one and those in windows of their own.
    fn consoles(&mut self) -> impl Iterator<Item = &mut Console> {
        let embedded = match &mut self.screen {
            Screen::Embedded(console) => Some(console.as_mut()),
            _ => None,
        };
        self.windows.values_mut().chain(embedded)
    }

    /// Asks the daemon what the devices of every open screen's machine did; a screen whose last
    /// question has no answer yet is skipped.
    fn read_activity(&mut self) -> Task<Message> {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        let tasks: Vec<_> = self
            .consoles()
            .filter(|console| !console.devices_pending)
            .map(|console| {
                console.devices_pending = true;
                let (manager, uuid) = (manager.clone(), console.uuid.clone());
                cosmic::task::future(async move {
                    let activity = manager.device_activity(&uuid).await.map_err(|error| describe(&error));
                    Message::Activity(uuid, activity)
                })
            })
            .collect();
        Task::batch(tasks)
    }

    fn embedded(&mut self) -> Option<&mut Console> {
        match &mut self.screen {
            Screen::Embedded(console) => Some(console.as_mut()),
            _ => None,
        }
    }

    /// The selected machine's screen, wherever it is.
    fn selected_console(&self) -> Option<&Console> {
        match &self.screen {
            Screen::Embedded(console) => Some(console.as_ref()),
            Screen::Detached(id) => self.windows.get(id),
            _ => None,
        }
    }

    fn open_form(&mut self) -> Task<Message> {
        if self.form.is_some() {
            return Task::none();
        }
        let group = self
            .selected_machine()
            .map(|machine| machine.group.clone())
            .unwrap_or_default();
        let dialog = if self.expert_mode { CREATE_EXPERT_WINDOW } else { CREATE_WINDOW };
        let (id, open) = window::open(dialog.settings(APP_ID));
        self.form = Some(Form::new(id, group, self.expert_mode));
        // The title the compositor shows is read once, when the window opens.
        let _ = self.set_window_title(fl!("create-title"), id);
        open.map(|_| cosmic::action::none())
    }

    /// Moves the embedded screen into a window of its own.
    fn detach(&mut self) -> Task<Message> {
        self.release_keyboard(Target::Embedded);
        let Screen::Embedded(console) = std::mem::replace(&mut self.screen, Screen::Closed) else {
            return Task::none();
        };
        // The window is a program of the machine's own on the panel, with the machine's icon, by
        // an app id of its own and a desktop entry by that id written before the panel looks.
        let app_id = qvirt_ui::desktop::machine_app_id(&console.uuid);
        if let (Some(dir), Some(machine)) = (
            qvirt_ui::desktop::applications_dir(),
            self.machines.iter().find(|machine| machine.uuid == console.uuid),
        ) {
            let icon = names::machine_icon_name(view::machine_icon(machine));
            if let Err(error) = qvirt_ui::desktop::write(&dir, &machine.uuid, &machine.name, icon, EXEC) {
                tracing::warn!("the screen window's desktop entry not written: {error}");
            }
        }
        let (id, open) = window::open(CONSOLE_WINDOW.settings(&app_id));
        let _ = self.set_window_title(console.name.clone(), id);
        self.windows.insert(id, *console);
        self.screen = Screen::Detached(id);
        Task::batch([open.map(|_| cosmic::action::none()), self.load_window_storage(), self.read_usb()])
    }

    /// A renamed machine's screens take its new name: a screen window in its title and in the
    /// desktop entry the panel shows it by.
    fn sync_window_names(&mut self) -> Task<Message> {
        let renamed: Vec<(window::Id, qvirt_lib::MachineInfo)> = self
            .windows
            .iter()
            .filter_map(|(id, console)| {
                let machine = self.machines.iter().find(|machine| machine.uuid == console.uuid)?;
                (machine.name != console.name).then(|| (*id, machine.clone()))
            })
            .collect();
        let mut titles = Vec::new();
        for (id, machine) in renamed {
            if let Some(console) = self.windows.get_mut(&id) {
                console.name.clone_from(&machine.name);
            }
            if let Some(dir) = qvirt_ui::desktop::applications_dir() {
                let icon = names::machine_icon_name(view::machine_icon(&machine));
                if let Err(error) = qvirt_ui::desktop::write(&dir, &machine.uuid, &machine.name, icon, EXEC) {
                    tracing::warn!("the screen window's desktop entry not written: {error}");
                }
            }
            titles.push(self.set_window_title(machine.name, id));
        }
        if let Screen::Embedded(console) = &mut self.screen
            && let Some(machine) = self.machines.iter().find(|machine| machine.uuid == console.uuid)
        {
            console.name.clone_from(&machine.name);
        }
        Task::batch(titles)
    }

    /// Closes the screen windows of machines that no longer run.
    fn close_stopped_windows(&self) -> Task<Message> {
        let gone: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, console)| !self.alive(&console.uuid))
            .map(|(id, _)| *id)
            .collect();
        Task::batch(gone.into_iter().map(window::close))
    }

    #[allow(clippy::too_many_lines)] // one arm per message, each a few lines
    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Connected(Ok(manager)) => {
                self.manager = Some(manager);
                let build = self.call(|manager| async move { manager.version().await }, Message::DaemonBuild);
                return Task::batch([build, self.list(), self.read_drivers()]);
            }
            Message::DaemonBuild(Ok(build)) => {
                if build != qvirt_lib::BUILD {
                    tracing::warn!("the daemon is of build {build}, this window of {}", qvirt_lib::BUILD);
                    self.outdated = Some(Outdated::side());
                }
            }
            Message::DaemonBuild(Err(error)) | Message::ImportPlanned(Err(error)) | Message::UsbDone(Err(error)) => self.show_error(error),
            Message::Restart => {
                if self.outdated == Some(Outdated::Daemon) {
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
                self.outdated = None;
                self.error = Some(fl!("restart-failed", error = error.to_string()));
            }
            // Every window of the program; the machines run on in the daemon.
            Message::Quit => return cosmic::iced::exit(),
            Message::Connected(Err(error)) | Message::Done(Err(error)) => {
                self.busy = false;
                self.show_error(error);
            }
            Message::Listed(Ok(machines)) => {
                self.machines = machines;
                // A machine that has ended needs no advice about its lost folder.
                if self.folders_lost.as_ref().is_some_and(|(uuid, _)| !self.alive(uuid)) {
                    self.folders_lost = None;
                }
                // The desktop entries of screen windows of machines that are gone.
                if let Some(dir) = qvirt_ui::desktop::applications_dir() {
                    let known: Vec<&str> = self.machines.iter().map(|machine| machine.uuid.as_str()).collect();
                    if let Err(error) = qvirt_ui::desktop::prune(&dir, &known) {
                        tracing::warn!("desktop entries of machines gone not removed: {error}");
                    }
                }
                // The machine is still there: its error is real, and its section is not read
                // again, which would fail the same way and read the list again.
                let failed = self.error_after_list.take().filter(|(uuid, _)| self.machines.iter().any(|machine| &machine.uuid == uuid));
                let reload = failed.is_none();
                if let Some((_, error)) = failed {
                    self.show_error(error);
                }
                let wanted = self.select_after_list.take().or_else(|| self.selected.clone());
                let keep = wanted.filter(|uuid| self.machines.iter().any(|m| &m.uuid == uuid));
                let first = || {
                    qvirt_lib::group::arrange(&self.machines)
                        .first()
                        .and_then(|(_, members)| members.first())
                        .map(|machine| machine.uuid.clone())
                };
                let next = keep.or_else(first);
                let reselect = next != self.selected;
                let task = if reselect {
                    self.select(next)
                } else if reload {
                    Task::batch([self.load_section(), self.sync_screen()])
                } else {
                    self.sync_screen()
                };
                // A screen nobody waits for any more - its machine stopped, another was
                // selected - goes to the journal alone.
                if let Some((uuid, error)) = self.screen_error_after_list.take() {
                    if matches!(&self.screen, Screen::Opening(opening) if *opening == uuid) {
                        self.screen = Screen::Closed;
                        self.show_error(error);
                    } else {
                        tracing::warn!("the screen of {uuid}, no longer awaited, did not open: {error}");
                    }
                }
                // The state in the title may have changed with the list, the drives of a screen
                // window's machine with an update.
                let names = self.sync_window_names();
                return Task::batch([task, self.close_stopped_windows(), self.sync_title(), names, self.load_window_storage(), self.read_usb()]);
            }
            Message::Listed(Err(error)) => {
                self.error_after_list = None;
                if let Some((uuid, failed)) = self.screen_error_after_list.take() {
                    if matches!(&self.screen, Screen::Opening(opening) if *opening == uuid) {
                        self.screen = Screen::Closed;
                    }
                    tracing::warn!("the screen of {uuid} did not open: {failed}");
                }
                self.show_error(error);
            }
            Message::Details(uuid, Err(error)) | Message::Log(uuid, Err(error)) | Message::Snapshots(uuid, Err(error)) => {
                self.error_after_list = Some((uuid, error));
                return self.list();
            }
            Message::Changed => return self.list(),
            Message::Done(Ok(())) => self.busy = false,
            Message::DismissError => {
                self.error = None;
                // A screen that failed to open gets another try once the error is read.
                return self.sync_screen();
            }

            Message::Select(uuid) => return self.select(Some(uuid)),
            Message::Tab(entity) => {
                if let Some(section) = self.tabs.data::<Section>(entity).copied() {
                    return self.handle(Message::Section(section));
                }
            }
            Message::Section(section) => {
                self.release_keyboard(Target::Embedded);
                self.section = section;
                let tab = self.tabs.iter().find(|tab| self.tabs.data::<Section>(*tab) == Some(&section));
                if let Some(tab) = tab {
                    self.tabs.activate(tab);
                }
                return Task::batch([self.load_section(), self.sync_screen()]);
            }
            Message::Details(uuid, Ok(loaded)) => {
                let Loaded { details, networks, storage, folders } = *loaded;
                if self.selected.as_ref() == Some(&uuid) {
                    // The fields follow the machine unless someone is editing them.
                    let keep = self
                        .settings
                        .as_ref()
                        .is_some_and(|settings| settings.uuid == uuid && (settings.busy || settings.dirty()));
                    if keep {
                        if let Some(settings) = self.settings.as_mut() {
                            settings.follow_folders(&folders);
                        }
                    } else {
                        let (name, icon) = self
                            .selected_machine()
                            .map(|machine| (machine.name.clone(), machine.icon.clone()))
                            .unwrap_or_default();
                        self.settings = Some(SettingsForm::new(uuid.clone(), name, icon, &details, &networks, &storage, &folders));
                    }
                    self.details = Some((uuid, details));
                    self.networks = Some(networks);
                    self.storage = Some(storage);
                    self.folders = Some(folders);
                }
            }
            Message::Log(uuid, Ok(lines)) => {
                if self.selected.as_ref() == Some(&uuid) {
                    self.log = Some((uuid, lines));
                }
            }
            Message::RefreshLog => return self.load_log(),
            Message::LoadTick => {
                self.guest.ticks += 1;
                if self.guest.ticks >= GUEST_TICKS {
                    self.guest.ticks = 0;
                    return Task::batch([self.read_load(), self.read_guest()]);
                }
                return self.read_load();
            }
            Message::Guest(uuid, guest) => {
                self.guest.pending = false;
                if self.monitor.uuid.as_ref() == Some(&uuid) || self.selected.as_ref() == Some(&uuid) {
                    self.guest.info = match guest {
                        Ok(guest) => Some((uuid, guest)),
                        Err(error) => {
                            tracing::debug!("no guest information: {error}");
                            None
                        }
                    };
                }
            }
            Message::Screenshot(uuid, screenshot) => {
                if self.selected.as_ref() == Some(&uuid) {
                    self.screenshot = match screenshot {
                        Ok(frame) => frame.map(|(width, height, rgba)| {
                            (uuid, widget::image::Handle::from_rgba(width, height, rgba))
                        }),
                        Err(error) => {
                            tracing::warn!("no screenshot: {error}");
                            None
                        }
                    };
                }
            }
            Message::DriversChanged => return self.read_drivers(),
            Message::Drivers(Ok(status)) => self.drivers = Some(status),
            Message::Drivers(Err(error)) => tracing::warn!("no state of the drivers image: {error}"),
            Message::FoldersChanged(uuid) => return self.read_folders(uuid),
            Message::Folders(uuid, Ok(folders)) => {
                let name = self.machines.iter().find(|machine| machine.uuid == uuid).map(|machine| machine.name.clone());
                if let Some(text) = name.and_then(|name| qvirt_ui::text::folders_lost(&name, &folders)) {
                    self.folders_lost = Some((uuid.clone(), text));
                }
                if let Some(settings) = self.settings_of(&uuid) {
                    settings.follow_folders(&folders);
                }
                if self.selected.as_ref() == Some(&uuid) {
                    self.folders = Some(folders);
                }
            }
            Message::Folders(uuid, Err(error)) => tracing::warn!("no state of the shared folders of {uuid}: {error}"),
            Message::DismissLost => self.folders_lost = None,
            Message::GuestFoldersChanged(uuid) => {
                let ask = self.guest_folders.changed(&uuid);
                return self.ask_guest_folders(ask);
            }
            Message::GuestFolders(uuid, guest) => match self.guest_folders.answered(&uuid, guest) {
                Next::Ask => return self.ask_guest_folders(true),
                Next::Wait(turn) => self.guest_folders_wait = Some(turn),
                Next::Nothing => self.guest_folders_wait = None,
            },
            Message::GuestFoldersAgain(turn) => {
                self.guest_folders_wait = None;
                let ask = self.guest_folders.again(turn);
                return self.ask_guest_folders(ask);
            }
            Message::ConnectFolders => {
                if let Some(uuid) = self.guest_folders.machine().map(str::to_owned) {
                    self.guest_folders.connecting();
                    let of = uuid.clone();
                    return self.call(move |manager| async move { manager.connect_folders(&uuid).await }, move |done| Message::FoldersConnected(of, done));
                }
            }
            // The same as the next question would bring, only sooner.
            Message::FoldersConnected(uuid, Ok(guest)) => return self.handle(Message::GuestFolders(uuid, Ok(guest))),
            // A refusal has no signal.
            Message::FoldersConnected(uuid, Err(error)) => {
                self.show_error(error);
                let ask = self.guest_folders.changed(&uuid);
                return self.ask_guest_folders(ask);
            }
            Message::WinFspPage => open_url(WINFSP_LINK),
            Message::UsbChanged => return self.read_usb(),
            Message::Usb(uuid, Ok(devices)) => {
                self.usb.insert(uuid, *devices);
            }
            // A machine just gone, or an older daemon: there is no menu then.
            Message::Usb(uuid, Err(error)) => {
                tracing::debug!("the USB devices of {uuid} not read: {error}");
                self.usb.remove(&uuid);
            }
            Message::ChangeUsb(uuid, request) => return self.change_usb(uuid, request),
            Message::SnapshotsChanged(uuid) => {
                if self.section == Section::Snapshots && self.selected.as_ref() == Some(&uuid) {
                    return self.load_snapshots();
                }
            }
            Message::Snapshots(uuid, Ok(snapshots)) => {
                if self.selected.as_ref() == Some(&uuid) {
                    self.snapshots = Some(snapshots);
                }
            }
            Message::TakeSnapshot => {
                self.snapshot_question = self.snapshots.as_ref().map(Question::take);
                return Task::batch([
                    widget::text_input::focus(view::snapshot_name_id()),
                    widget::text_input::select_all(view::snapshot_name_id()),
                ]);
            }
            Message::RestoreSnapshot(id) => {
                let can_take = self.snapshots_page().is_some_and(|page| page.can_take());
                self.snapshot_question = self.snapshots.as_ref().and_then(|snapshots| Question::restore(snapshots, &id, can_take));
            }
            Message::DeleteSnapshot(id) => {
                self.snapshot_question = self.snapshots.as_ref().and_then(|snapshots| Question::delete(snapshots, &id));
            }
            Message::SnapshotName(typed) => {
                if let Some(Question::Take { name }) = &mut self.snapshot_question {
                    *name = typed;
                }
            }
            Message::SnapshotFirst(on) => {
                if let Some(Question::Restore { first, .. }) = &mut self.snapshot_question {
                    *first = Some(on);
                }
            }
            Message::SnapshotCancelled => self.snapshot_question = None,
            Message::SnapshotConfirmed => {
                let request = self.snapshot_question.as_ref().zip(self.snapshots.as_ref()).and_then(|(question, snapshots)| question.request(snapshots));
                // Enter in the field of a name that will not do.
                let (Some(request), Some(uuid), Some(manager)) = (request, self.selected.clone(), self.manager.clone()) else {
                    return Task::none();
                };
                self.snapshot_question = None;
                self.busy = true;
                let state = self.selected_machine().and_then(MachineInfo::state);
                self.snapshot_progress = Some((uuid.clone(), request.progress(state)));
                let restores = matches!(request, Request::Restore { .. });
                return cosmic::task::future(async move {
                    let done = request.run(&manager, &uuid).await;
                    Message::SnapshotDone(uuid, restores, done)
                });
            }
            Message::SnapshotDone(uuid, restored, done) => {
                self.busy = false;
                self.snapshot_progress = None;
                if let Err(error) = done {
                    self.show_error(error);
                }
                // What was being changed in the form was of the machine as it is no more; one that
                // went back and did not start is an error too.
                if restored && self.settings_of(&uuid).is_some() {
                    self.settings = None;
                    return self.load_section();
                }
            }
            Message::Copy(text) => return cosmic::iced::clipboard::write(text),
            Message::Stats(uuid, stats) => {
                if self.monitor.uuid.as_ref() == Some(&uuid) {
                    match stats {
                        Ok(reading) => {
                            let details = self
                                .details
                                .as_ref()
                                .filter(|(of, _)| *of == uuid)
                                .map(|(_, details)| details);
                            self.monitor.push(reading, details);
                        }
                        Err(error) => self.monitor.failed(error),
                    }
                }
            }

            Message::Start => return self.act(|manager, uuid| async move { manager.start(&uuid).await }),
            Message::Pause => return self.act(|manager, uuid| async move { manager.pause(&uuid).await }),
            Message::Resume => return self.act(|manager, uuid| async move { manager.resume(&uuid).await }),
            Message::SaveState => {
                return self.act(|manager, uuid| async move { manager.save_state(&uuid).await });
            }
            Message::DiscardState => {
                return self.act(|manager, uuid| async move { manager.discard_state(&uuid).await });
            }
            Message::Shutdown => {
                return self.act(|manager, uuid| async move { manager.shutdown(&uuid).await });
            }
            Message::PowerOff => {
                return self.act(|manager, uuid| async move { manager.power_off(&uuid).await });
            }
            Message::Delete => self.confirm_delete = self.selected_machine().cloned(),
            Message::DeleteCancelled => self.confirm_delete = None,
            Message::DeleteConfirmed => {
                let Some(machine) = self.confirm_delete.take() else {
                    return Task::none();
                };
                self.busy = true;
                return self.call(
                    move |manager| async move { manager.delete_machine(&machine.uuid).await },
                    Message::Done,
                );
            }
            Message::CtrlAltDel => {
                if let Some(console) = self.selected_console() {
                    console.ctrl_alt_del();
                }
            }
            Message::Detach => return self.detach(),
            Message::Attach => {
                if let Screen::Detached(id) = self.screen {
                    return window::close(id);
                }
            }
            Message::DisplayOpened(uuid, opened) => {
                let wanted = matches!(&self.screen, Screen::Opening(opening) if *opening == uuid);
                match opened {
                    Ok(Opened(display)) if wanted => {
                        let name = self
                            .machines
                            .iter()
                            .find(|machine| machine.uuid == uuid)
                            .map_or_else(|| uuid.clone(), |machine| machine.name.clone());
                        self.screen = Screen::Embedded(Box::new(Console::new(uuid, name, display)));
                    }
                    // Opened for a machine no longer shown: dropping it closes the connection.
                    Ok(_) => {}
                    // Still awaited: the list read again tells whether the machine still runs.
                    Err(error) if wanted => {
                        self.screen_error_after_list = Some((uuid, error));
                        return self.list();
                    }
                    // Another machine was selected meanwhile.
                    Err(error) => tracing::warn!("the screen of {uuid}, no longer awaited, did not open: {error}"),
                }
            }

            Message::New => return self.open_form(),
            Message::Import => {
                let filter = qvirt_ui::import::PATTERNS.iter().fold(FileFilter::new(&fl!("import-filter")), |filter, pattern| filter.glob(pattern));
                return choose_file_of(fl!("choose-import-title"), Some(filter), Message::ImportChosen);
            }
            Message::ImportChosen(Some(path)) => {
                return self.call(
                    move |manager| async move {
                        let plan = manager.inspect_import(&path.to_string_lossy()).await?;
                        Ok(Box::new((path, plan)))
                    },
                    Message::ImportPlanned,
                );
            }
            Message::ImportPlanned(Ok(planned)) => {
                let (path, plan) = *planned;
                // One dialog at a time: a second file takes the open one's place.
                let close = self.import.take().map_or_else(Task::none, |(id, _)| window::close(id));
                let (id, open) = window::open(IMPORT_WINDOW.settings(APP_ID));
                let _ = self.set_window_title(fl!("import-title"), id);
                self.import = Some((id, qvirt_ui::import::ImportForm::new(path, plan)));
                return Task::batch([close, open.map(|_| cosmic::action::none())]);
            }
            Message::ImportName(text) => {
                if let Some((_, form)) = self.import.as_mut() {
                    form.name = text;
                }
            }
            Message::ImportGroup(text) => {
                if let Some((_, form)) = self.import.as_mut() {
                    form.group = text;
                }
            }
            Message::ImportLink(on) => {
                if let Some((_, form)) = self.import.as_mut() {
                    form.link = on;
                }
            }
            Message::ImportSubmit => {
                let Some((_, form)) = self.import.as_mut() else {
                    return Task::none();
                };
                let Some(options) = form.options() else {
                    return Task::none();
                };
                let path = form.path.to_string_lossy().into_owned();
                form.start();
                // The answer goes to the dialog that asked, by its window: one closed or replaced
                // since takes nothing of it.
                let (Some(manager), Some((id, _))) = (self.manager.clone(), self.import.as_ref()) else {
                    return Task::none();
                };
                let id = *id;
                return cosmic::task::future(async move {
                    Message::Imported(id, manager.import_machine(&path, options).await.map_err(|error| describe(&error)))
                });
            }
            Message::Imported(id, Ok(uuid)) => {
                // The machine is made whether its dialog is still open or not.
                if self.import.as_ref().is_some_and(|(window, _)| *window == id) {
                    self.import = None;
                    self.select_after_list = Some(uuid);
                    return Task::batch([window::close(id), self.list()]);
                }
                return self.list();
            }
            Message::Imported(id, Err(error)) => {
                if let Some((_, form)) = self.import.as_mut().filter(|(window, _)| *window == id) {
                    if error == qvirt_lib::OUTDATED {
                        form.stop(None);
                        self.outdated = Some(Outdated::side());
                    } else {
                        form.stop(Some(error));
                    }
                } else {
                    // The dialog was closed while the import went on: the refusal is told all
                    // the same.
                    self.show_error(error);
                }
            }
            Message::Bridges(Ok(bridges)) => self.bridges = Some(bridges),
            // An older daemon, or none: the editor offers the card's own bridge alone.
            Message::Bridges(Err(error)) => tracing::debug!("the host's bridges not read: {error}"),
            Message::BridgeHelp => open_url(qvirt_ui::bridges::help_url()),
            Message::ScreenMenu(id, action) => return self.screen_menu(id, action),
            Message::EmbeddedMenu(action) => {
                if let (qvirt_ui::screen_menu::Action::Cable(index), Some(uuid), Some(networks)) =
                    (action, self.selected.clone(), self.networks.clone())
                {
                    return self.turn_cable(uuid, networks, index);
                }
            }
            Message::WindowInfo(id, Ok(info)) => {
                if let Some(console) = self.windows.get_mut(&id) {
                    let (storage, details, networks) = *info;
                    console.cds = storage.cds;
                    console.networks = networks;
                    console.fit_supported = qvirt_ui::screen_menu::fit_supported(&details);
                    // The machine's choice; turned on, the area goes to the guest afresh.
                    if details.fit_screen != console.fit {
                        console.fit = details.fit_screen;
                        console.follow.again();
                    }
                }
            }
            // A machine just gone: its window closes with it.
            Message::WindowInfo(_, Err(error)) => tracing::debug!("a screen window's machine not read: {error}"),
            Message::WindowIsoChosen(id, index, Some(iso)) => {
                return self.change_window_iso(id, index, iso.to_string_lossy().into_owned());
            }
            Message::ImportProgress(path, done, total) => {
                if let Some((_, form)) = self.import.as_mut() {
                    form.take_progress(&path, done, total);
                }
            }
            Message::FormName(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.name = text;
                }
            }
            Message::FormGroup(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.group = text;
                }
            }
            Message::FormDisk(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.disk_gib = text;
                }
            }
            Message::FormMemory(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.memory_mib = text;
                }
            }
            Message::FormCpus(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.cpus = text;
                }
            }
            Message::FormOs(index) => {
                if let Some(form) = self.form.as_mut() {
                    form.set_template_at(index);
                }
            }
            Message::FormPlatform(index) => {
                if let Some(form) = self.form.as_mut() {
                    form.set_platform(index);
                }
            }
            Message::FormExpert => {
                let Some(form) = self.form.as_mut() else {
                    return Task::none();
                };
                form.expert = !form.expert;
                self.expert_mode = form.expert;
                let size = if form.expert { CREATE_EXPERT_SIZE } else { CREATE_SIZE };
                // A dialog's minimum and maximum are its size: both let go, the size changes,
                // both are set to the new one.
                let id = form.window;
                return window::set_max_size(id, None)
                    .chain(window::set_min_size(id, None))
                    .chain(window::resize(id, size))
                    .chain(window::set_min_size(id, Some(size)))
                    .chain(window::set_max_size(id, Some(size)));
            }
            Message::FormHardware(field) => {
                if let Some(form) = self.form.as_mut() {
                    field.apply(&mut form.hardware);
                }
            }
            Message::SettingsName(text) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.name = text;
                }
            }
            Message::SettingsGroup(text) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.group = text;
                }
            }
            Message::SettingsIcon(icon) => {
                if let Some(settings) = self.settings.as_mut() {
                    icon.clone_into(&mut settings.icon);
                    settings.icon_picker = false;
                }
            }
            Message::Device(device) => {
                self.device = device;
                if let Some(settings) = self.settings.as_mut() {
                    settings.device_menu = false;
                }
            }
            Message::DeviceMenu(open) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.device_menu = open;
                }
            }
            Message::AddDevice(settings::NewDevice::Image) => {
                // The image goes to the form it is chosen for, while that form is still open.
                if let Some(settings) = self.settings.as_mut() {
                    settings.device_menu = false;
                    let uuid = settings.uuid.clone();
                    return choose_image(move |path| Message::ImageChosen(uuid, path));
                }
            }
            Message::AddDevice(settings::NewDevice::Folder) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.device_menu = false;
                    let uuid = settings.uuid.clone();
                    return choose_folder(move |path| Message::FolderChosen(uuid, None, path));
                }
            }
            Message::AddDevice(device) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.device_menu = false;
                    if let Some(added) = settings.add(device) {
                        self.device = added;
                    }
                }
            }
            Message::ImageChosen(uuid, Some(path)) => {
                if let Some(added) = self.settings_of(&uuid).and_then(|settings| settings.add_image(&path)) {
                    self.device = added;
                }
            }
            Message::FolderChosen(uuid, None, Some(path)) => {
                if let Some(added) = self.settings_of(&uuid).and_then(|settings| settings.add_folder(&path)) {
                    self.device = added;
                }
            }
            Message::FolderChosen(uuid, Some(index), Some(path)) => {
                if let Some(settings) = self.settings_of(&uuid) {
                    settings.edit_folder(index, settings::FolderEdit::Path(path));
                }
            }
            Message::SettingsChooseFolder(index) => {
                if let Some(uuid) = self.settings.as_ref().map(|settings| settings.uuid.clone()) {
                    return choose_folder(move |path| Message::FolderChosen(uuid, Some(index), path));
                }
            }
            Message::SettingsFolder(index, edit) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.edit_folder(index, edit);
                }
            }
            Message::RemoveDevice => {
                if let Some(settings) = self.settings.as_mut()
                    && self.device.optional()
                {
                    settings.remove(self.device);
                    self.device = settings::Device::Memory;
                }
            }
            Message::SettingsIconPicker(open) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.icon_picker = open;
                }
            }
            Message::SettingsMemory(text) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.memory_mib = text;
                }
            }
            Message::SettingsCpus(text) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.cpus = text;
                }
            }
            Message::SettingsDisk(index, edit) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.edit_disk(index, edit);
                }
            }
            Message::SettingsCd(index, edit) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.edit_cd(index, edit);
                }
            }
            Message::SettingsBoot(edit) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.edit_boot(edit);
                }
            }
            Message::SettingsChooseIso(index) => {
                if let Some(uuid) = self.settings.as_ref().map(|settings| settings.uuid.clone()) {
                    return choose_iso(move |iso| Message::SettingsIso(uuid, index, iso));
                }
            }
            Message::SettingsIso(uuid, index, Some(iso)) => {
                if let Some(settings) = self.settings_of(&uuid) {
                    settings.edit_cd(index, settings::CdEdit::Iso(Some(iso)));
                }
            }
            Message::SettingsNetwork(card, edit) => {
                if let Some(fields) = self.settings.as_mut().and_then(|settings| settings.networks.get_mut(card)) {
                    edit.apply(fields);
                    qvirt_ui::bridges::settle(fields, self.bridges.as_ref());
                }
            }
            Message::SettingsHardware(field) => {
                if let Some(settings) = self.settings.as_mut() {
                    field.apply(&mut settings.hardware);
                }
            }
            Message::SettingsSyncTime(on) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.agent.sync_time = on;
                }
            }
            Message::SettingsAgentShutdown(on) => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.agent.shutdown = on;
                }
            }
            Message::SettingsReset => {
                if let Some(settings) = self.settings.as_mut() {
                    settings.reset();
                }
            }
            Message::SettingsApply => {
                let Some(settings) = self.settings.as_mut() else {
                    return Task::none();
                };
                let Ok(changes) = settings.changes() else {
                    return Task::none();
                };
                if settings.busy || changes == qvirt_lib::MachineChanges::default() {
                    return Task::none();
                }
                settings.busy = true;
                let uuid = settings.uuid.clone();
                let answered = uuid.clone();
                return self.call(
                    move |manager| async move { manager.update_machine(&uuid, changes).await },
                    move |result| Message::SettingsApplied(answered, result),
                );
            }
            // The answer is the form's of that machine alone: another may be open by now.
            Message::SettingsApplied(uuid, Ok(())) => {
                // Applied: the fields start over from the machine as it is now.
                if self.settings_of(&uuid).is_some() {
                    self.settings = None;
                    return self.load_details();
                }
            }
            Message::SettingsApplied(uuid, Err(error)) => {
                // Refused: the fields stay as typed, to be put right.
                if let Some(settings) = self.settings_of(&uuid) {
                    settings.busy = false;
                }
                self.show_error(error);
            }
            Message::FormChooseIso => return choose_file(fl!("choose-system-image-title"), Message::FormIso),
            Message::FormIso(Some(path)) => {
                if let Some(form) = self.form.as_mut() {
                    form.set_image(path);
                }
            }
            Message::ChooseIso(index) => {
                // The image goes to the machine the chooser was opened for; it is put in only
                // while that machine is still the selected one, whose drives the window knows.
                let Some(uuid) = self.selected.clone() else {
                    return Task::none();
                };
                return choose_iso(move |iso| Message::IsoChosen(uuid, index, iso));
            }
            Message::IsoChosen(uuid, index, Some(iso)) => {
                return self.change_iso(uuid, index, iso.to_string_lossy().into_owned());
            }
            Message::EjectIso(index) => {
                if let Some(uuid) = self.selected.clone() {
                    return self.change_iso(uuid, index, String::new());
                }
            }
            // Nothing chosen in the file chooser; a menu's title, whose menu opens by itself.
            Message::MenuRoot
            | Message::UsbDone(Ok(()))
            | Message::WindowIsoChosen(_, _, None)
            | Message::FormIso(None)
            | Message::SettingsIso(_, _, None)
            | Message::IsoChosen(_, _, None)
            | Message::ImageChosen(_, None)
            | Message::FolderChosen(_, _, None)
            | Message::ImportChosen(None) => {}
            Message::FormSubmit => {
                let Some(form) = self.form.as_mut() else {
                    return Task::none();
                };
                let Some(request) = form.request() else {
                    return Task::none();
                };
                form.busy = true;
                form.error = None;
                let window = form.window;
                return self.call(
                    move |manager| async move {
                        manager
                            .create_machine(&request.name, &request.os, request.options)
                            .await
                    },
                    move |result| Message::Created(window, result),
                );
            }
            // The answer is the New window's that asked, which may be closed, or another by now:
            // the machine is made whether its window is still open or not.
            Message::Created(id, Ok(uuid)) => {
                if self.form.as_ref().is_some_and(|form| form.window == id) {
                    self.form = None;
                    self.select_after_list = Some(uuid);
                    return Task::batch([window::close(id), self.list()]);
                }
                return self.list();
            }
            Message::Created(id, Err(error)) => {
                if error == qvirt_lib::OUTDATED {
                    self.outdated = Some(Outdated::side());
                }
                match self.form.as_mut().filter(|form| form.window == id) {
                    Some(form) => {
                        form.busy = false;
                        if error != qvirt_lib::OUTDATED {
                            form.error = Some(error);
                        }
                    }
                    // Its window is gone: the refusal is told all the same.
                    None => self.show_error(error),
                }
            }

            Message::ActivityTick => return self.read_activity(),
            Message::Activity(uuid, activity) => {
                for console in self.consoles().filter(|console| console.uuid == uuid) {
                    console.devices_pending = false;
                    console.devices = match &activity {
                        Ok(readings) => console::devices_after(&console.devices, readings.clone()),
                        // A machine that just stopped has no devices to light.
                        Err(_) => Vec::new(),
                    };
                }
                if let Err(error) = activity {
                    tracing::debug!("no device activity of {uuid}: {error}");
                }
            }
            Message::Tick => {
                // The application's own zoom, not the output's scale: the guest gets the
                // desktop's logical pixels (`guest_size`).
                let scale = self.core.scale_factor();
                for console in self.windows.values_mut() {
                    console.refresh();
                    console.fit(Some(scale));
                }
                if let Some(console) = self.embedded() {
                    console.refresh();
                    console.fit(None);
                }
            }
            Message::Key(id, physical, pressed) => {
                let Some(screen) = self.screen_of(id).filter(|screen| self.keyboard == Some(*screen)) else {
                    return Task::none();
                };
                // Right Ctrl is the window's own key while the keyboard is in the machine.
                if physical == key::Physical::Code(key::Code::ControlRight) {
                    if pressed {
                        self.release_keyboard(screen);
                        self.handed_back = Some(id);
                    }
                    return Task::none();
                }
                if let Some(console) = self.console_mut(screen) {
                    console.key(physical, pressed);
                }
                return shortcuts::request(self.shortcuts.key(physical, pressed));
            }
            Message::MenuKey(screen, physical) => {
                // Without the keyboard a screen hears no key, nor its release.
                if self.keyboard == Some(screen)
                    && let Some(console) = self.console_mut(screen)
                {
                    console.menu_key(physical);
                }
            }
            Message::LightMenu(screen, open) => {
                if let Some(console) = self.console_mut(screen) {
                    console.light_menu = open;
                }
            }
            Message::Button(id, button, pressed) => {
                // The main window under a dialog takes no click: the dialog's layer has it, and the
                // screen hears no pointer leave meanwhile. A release goes, for a press before it.
                if pressed && Some(id) == self.core.main_window_id() && self.dialog_open() {
                    return Task::none();
                }
                if let Some(console) = self.screen_of(id).and_then(|screen| self.console_mut(screen)) {
                    console.button(button, pressed);
                }
            }
            Message::Focused(id) => {
                self.shortcuts.focused();
                // A window of its own gives the guest the keyboard without a click.
                if self.windows.contains_key(&id) && self.handed_back != Some(id) {
                    self.take_keyboard(Target::Window(id));
                }
            }
            Message::Deactivated(id) => {
                if self.handed_back == Some(id) {
                    self.handed_back = None;
                }
            }
            Message::Modifiers(held) => return shortcuts::request(self.shortcuts.modifiers(held)),
            Message::ShortcutsTaken => {
                tracing::info!("the compositor took its shortcuts back");
                self.shortcuts.taken_back();
            }
            Message::Unfocused(id) => {
                if let Some(screen) = self.screen_of(id) {
                    self.release_keyboard(screen);
                }
            }
            Message::Capture(screen) => self.take_keyboard(screen),
            Message::ScreenPointer(point) => {
                if let Some(console) = self.embedded() {
                    console.pointer_inside = true;
                    console.pointer(point.x, point.y);
                }
            }
            Message::ScreenOutside => {
                if let Some(console) = self.embedded() {
                    console.pointer_inside = false;
                }
            }
            Message::ScreenScroll(delta) => {
                if let Some(console) = self.embedded() {
                    console.scroll(delta);
                }
            }
            Message::Pointer(id, point) => {
                if let Some(console) = self.windows.get_mut(&id) {
                    console.pointer_inside = true;
                    console.pointer(point.x, point.y);
                }
            }
            Message::PointerOutside(id) => {
                if let Some(console) = self.windows.get_mut(&id) {
                    console.pointer_inside = false;
                }
            }
            Message::Scroll(id, delta) => {
                if let Some(console) = self.windows.get(&id) {
                    console.scroll(delta);
                }
            }

            Message::Window(id, action) => return self.core.window_action(id, action),
            Message::WindowClosed(id) => {
                if self.form.as_ref().is_some_and(|form| form.window == id) {
                    self.form = None;
                }
                if self.import.as_ref().is_some_and(|(window, _)| *window == id) {
                    self.import = None;
                }
                self.release_keyboard(Target::Window(id));
                if let Some(mut console) = self.windows.remove(&id)
                    && matches!(self.screen, Screen::Detached(detached) if detached == id)
                {
                    // Back into the main window, on the same connection, if it still fits.
                    let fits = self.selected.as_ref() == Some(&console.uuid)
                        && self.alive(&console.uuid)
                        && self.section == Section::Screen;
                    self.screen = if fits {
                        console.pointer_inside = false;
                        Screen::Embedded(Box::new(console))
                    } else {
                        Screen::Closed
                    };
                    return self.sync_screen();
                }
            }
        }
        Task::none()
    }
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;

    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, (): Self::Flags) -> (Self, Task<Self::Message>) {
        let mut app = App {
            core,
            machines: Vec::new(),
            selected: None,
            section: Section::Overview,
            tabs: Section::ALL
                .into_iter()
                .fold(segmented_button::Model::builder(), |tabs, section| {
                    tabs.insert(move |tab| {
                        let tab = tab.text(section.name()).data(section);
                        if section == Section::Overview { tab.activate() } else { tab }
                    })
                })
                .build(),
            manager: None,
            busy: false,
            error: None,
            outdated: None,
            confirm_delete: None,
            folders_lost: None,
            usb: HashMap::new(),
            form: None,
            import: None,
            expert_mode: false,
            details: None,
            networks: None,
            storage: None,
            folders: None,
            guest_folders: Watch::default(),
            guest_folders_wait: None,
            snapshots: None,
            snapshot_question: None,
            snapshot_progress: None,
            log: None,
            monitor: Monitor::default(),
            guest: Guest::default(),
            drivers: None,
            screenshot: None,
            settings: None,
            device: settings::Device::Disk(0),
            screen: Screen::Closed,
            keyboard: None,
            handed_back: None,
            shortcuts: Shortcuts::default(),
            windows: HashMap::new(),
            select_after_list: None,
            bridges: None,
            error_after_list: None,
            screen_error_after_list: None,
            title: String::new(),
        };
        let title = app.sync_title();
        let connect = cosmic::task::future(async {
            let connected = async {
                let connection = zbus::Connection::session().await?;
                ManagerProxy::new(&connection).await
            };
            Message::Connected(connected.await.map_err(|error| describe(&error)))
        });
        (app, Task::batch([title, connect]))
    }

    fn header_strip(&self) -> Vec<Element<'_, Self::Message>> {
        self.view_strip()
    }

    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        self.view_dialog()
    }

    /// Escape, and closing a dialog's window, answer the dialog as its Cancel does, the error and
    /// the lost folder as their OK and the notice of an update as its Close, which ends the program. In a console
    /// window Escape is the guest's key.
    fn on_escape(&mut self) -> Task<Self::Message> {
        if self.console_focused() {
            return Task::none();
        }
        if self.outdated.is_some() {
            return self.handle(Message::Quit);
        }
        if self.error.is_some() {
            return self.handle(Message::DismissError);
        }
        if self.folders_lost.is_some() {
            return self.handle(Message::DismissLost);
        }
        if self.snapshot_question.is_some() {
            return self.handle(Message::SnapshotCancelled);
        }
        if self.confirm_delete.is_some() {
            return self.handle(Message::DeleteCancelled);
        }
        Task::none()
    }

    /// F11 maximizes the main window or brings it back, but in a screen window, where the key is
    /// the guest's.
    fn on_fullscreen(&mut self) -> Task<Self::Message> {
        if self.console_focused() {
            return Task::none();
        }
        self.core.toggle_maximize(None)
    }

    fn update(&mut self, message: Self::Message) -> Task<Self::Message> {
        let task = self.handle(message);
        // A key pressed at a dialog is the dialog's, not the guest's behind it.
        if self.dialog_open() {
            self.release_keyboard(Target::Embedded);
        }
        // Here alone, whatever took the keyboard or gave it back.
        let shortcuts = shortcuts::request(self.shortcuts.follow(self.keyboard));
        Task::batch([task, shortcuts, self.sync_guest_folders()])
    }

    fn view(&self) -> Element<'_, Self::Message> {
        self.view_main()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Self::Message> {
        if let Some(console) = self.windows.get(&id) {
            return self.view_console_window(id, console);
        }
        if let Some(form) = self.form.as_ref().filter(|form| form.window == id) {
            return self.view_form(id, form);
        }
        if let Some((_, form)) = self.import.as_ref().filter(|(window, _)| *window == id) {
            return self.view_import(id, form);
        }
        widget::space::horizontal().into()
    }

    /// Called once the window is gone: only tidying up is left.
    fn on_close_requested(&self, id: window::Id) -> Option<Self::Message> {
        Some(Message::WindowClosed(id))
    }

    fn subscription(&self) -> Subscription<Self::Message> {
        let mut subscriptions = vec![
            Subscription::run(daemon_signals),
            event::listen_with(|event, _status, id| match event {
                cosmic::iced::Event::Keyboard(keyboard::Event::KeyPressed { physical_key, .. }) => {
                    Some(Message::Key(id, physical_key, true))
                }
                cosmic::iced::Event::Keyboard(keyboard::Event::KeyReleased { physical_key, .. }) => {
                    Some(Message::Key(id, physical_key, false))
                }
                cosmic::iced::Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                    Some(Message::Button(id, button, true))
                }
                cosmic::iced::Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                    Some(Message::Button(id, button, false))
                }
                cosmic::iced::Event::Window(window::Event::Focused) => Some(Message::Focused(id)),
                cosmic::iced::Event::Window(window::Event::Unfocused) => Some(Message::Unfocused(id)),
                cosmic::iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                    Some(Message::Modifiers(modifiers.alt() || modifiers.logo()))
                }
                cosmic::iced::Event::PlatformSpecific(PlatformSpecific::Wayland(WaylandEvent::Window(WindowEvent::WindowState(state))))
                    if !state.contains(WindowState::ACTIVATED) =>
                {
                    Some(Message::Deactivated(id))
                }
                cosmic::iced::Event::PlatformSpecific(PlatformSpecific::Wayland(WaylandEvent::ShortcutsInhibited(false))) => {
                    Some(Message::ShortcutsTaken)
                }
                _ => None,
            }),
        ];
        if !self.windows.is_empty() || matches!(self.screen, Screen::Embedded(_)) {
            subscriptions.push(cosmic::iced::time::every(FRAME_INTERVAL).map(|_| Message::Tick));
            subscriptions.push(cosmic::iced::time::every(ACTIVITY_INTERVAL).map(|_| Message::ActivityTick));
        }
        if self.monitor.uuid.is_some() {
            subscriptions.push(cosmic::iced::time::every(monitor::INTERVAL).map(|_| Message::LoadTick));
        }
        if let Some(turn) = self.guest_folders_wait {
            subscriptions.push(cosmic::iced::time::every(guest_folders::INTERVAL).with(turn).map(|(turn, _)| Message::GuestFoldersAgain(turn)));
        }
        Subscription::batch(subscriptions)
    }
}

/// The daemon's user unit, which a restart of a daemon behind this window restarts.
const DAEMON_UNIT: &str = "qvirtd.service";

/// Starts this window's program anew in place of the running one: its windows close, the machines
/// run on in the daemon. A program an update replaced on disk starts as the new one. Returns only
/// when it cannot.
fn restart_window() -> std::io::Error {
    let mut args = std::env::args_os();
    let program = args.next().unwrap_or_else(|| APP_BINARY.into());
    tracing::info!("restarting {}", program.to_string_lossy());
    std::process::Command::new(program).args(args).exec()
}

/// Asks for an installation image through the file chooser portal; `done` gets the path, or
/// `None` when nothing was chosen.
/// Opens `url` in the browser: through GIO, as the desktop's own handlers have it, else
/// `xdg-open`.
fn open_url(url: &str) {
    let opened = std::process::Command::new("gio")
        .args(["open", url])
        .spawn()
        .or_else(|_| std::process::Command::new("xdg-open").arg(url).spawn());
    if let Err(error) = opened {
        tracing::warn!("{url} not opened: {error}");
    }
}

fn choose_iso(done: impl FnOnce(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    choose_file(fl!("choose-iso-title"), done)
}

/// Asks for a disk image to give the machine, as `choose_iso` asks for an ISO.
fn choose_image(done: impl FnOnce(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    choose_file(fl!("choose-image-title"), done)
}

/// Asks for a directory to share with a guest, as `choose_iso` asks for an ISO.
fn choose_folder(done: impl FnOnce(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    cosmic::task::future(async move {
        let dialog = cosmic::dialog::file_chooser::open::Dialog::new().title(fl!("choose-folder-title")).modal(true);
        done(dialog.open_folder().await.ok().and_then(|response| response.url().to_file_path().ok()))
    })
}

fn choose_file(title: String, done: impl FnOnce(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    choose_file_of(title, None, done)
}

/// [`choose_file`] offering the files of `filter`.
fn choose_file_of(title: String, filter: Option<FileFilter>, done: impl FnOnce(Option<PathBuf>) -> Message + Send + 'static) -> Task<Message> {
    cosmic::task::future(async move {
        let mut dialog = cosmic::dialog::file_chooser::open::Dialog::new().title(title).modal(true);
        if let Some(filter) = filter {
            dialog = dialog.filter(filter);
        }
        let chosen = dialog
            .open_file()
            .await
            .ok()
            .and_then(|response| response.url().to_file_path().ok());
        done(chosen)
    })
}


/// `Changed` on every `StateChanged` and `MachinesChanged` of the daemon, `DriversChanged` on its
/// `DriversChanged`, `FoldersChanged` on its `FoldersChanged`, `GuestFoldersChanged` on its
/// `GuestFoldersChanged`, `SnapshotsChanged` on its `SnapshotsChanged`, `UsbChanged` on its
/// `UsbChanged`.
fn daemon_signals() -> impl stream::Stream<Item = Message> {
    cosmic::iced::stream::channel(8, async |mut output| {
        let subscribed = async {
            let connection = zbus::Connection::session().await?;
            let manager = ManagerProxy::new(&connection).await?;
            let states = manager.receive_state_changed().await?;
            let sets = manager.receive_machines_changed().await?;
            let drivers = manager.receive_drivers_changed().await?;
            let imports = manager.receive_import_progress().await?;
            let folders = manager.receive_folders_changed().await?;
            let guests = manager.receive_guest_folders_changed().await?;
            let snapshots = manager.receive_snapshots_changed().await?;
            let usb = manager.receive_usb_changed().await?;
            let machines = stream::select(states.map(|_| Message::Changed), sets.map(|_| Message::Changed));
            let imports = imports.filter_map(|signal| {
                let message = signal.args().ok().map(|args| Message::ImportProgress(args.path.to_owned(), args.done, args.total));
                std::future::ready(message)
            });
            let folders = folders.filter_map(|signal| {
                std::future::ready(signal.args().ok().map(|args| Message::FoldersChanged(args.uuid.to_owned())))
            });
            let guests = guests.filter_map(|signal| {
                std::future::ready(signal.args().ok().map(|args| Message::GuestFoldersChanged(args.uuid.to_owned())))
            });
            let snapshots = snapshots.filter_map(|signal| {
                std::future::ready(signal.args().ok().map(|args| Message::SnapshotsChanged(args.uuid.to_owned())))
            });
            let folders = stream::select(stream::select(folders, guests), stream::select(snapshots, usb.map(|_| Message::UsbChanged)));
            let others = stream::select(stream::select(drivers.map(|_| Message::DriversChanged), folders), imports);
            Ok::<_, zbus::Error>((connection, stream::select(machines, others)))
        };
        let (_connection, mut changes) = match subscribed.await {
            Ok(subscribed) => subscribed,
            Err(error) => {
                tracing::error!("no signals from the daemon: {error}");
                return;
            }
        };
        while let Some(message) = changes.next().await {
            if output.send(message).await.is_err() {
                break;
            }
        }
    })
}

fn main() -> cosmic::iced::Result {
    // Warnings by default, so that what goes "to the journal alone" gets there, but not usvg's
    // about the attributes of theme icons it skips, dozens a minute.
    qvirt_ui::log::init("warn,usvg=error");
    qvirt_ui::localize::localize();

    cosmic::app::run::<App>(Settings::default().window_type(MAIN_WINDOW), ())
}
