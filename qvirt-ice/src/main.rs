// SPDX-License-Identifier: GPL-3.0-only

//! wmde-qvirt, the QVirt window for WMDE. A client of the daemon like every front end: the
//! machines on the left, the chosen one on the right with what can be done to it; "New" opens
//! a dialog, "Screen" a window with the guest's screen.

mod console;
mod create;
mod localize;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cosmic::ApplicationExt;
use cosmic::app::{Chrome, Core, Settings, Task, WindowPreset};
use cosmic::iced::futures::{SinkExt, StreamExt, stream};
use cosmic::iced::keyboard::{self, key};
use cosmic::iced::{Alignment, ContentFit, Length, Limits, Point, Size, Subscription, event, mouse, window};
use cosmic::prelude::*;
use cosmic::widget::{self, nav_bar};

use qvirt_lib::display::Display;
use qvirt_lib::{MachineInfo, ManagerProxy, State, describe};

use crate::console::Console;
use crate::create::Form;

/// Matches the basename of `res/fun.wmde.QVirt.desktop` and its `Icon=`: the toolkit hands
/// this out as the Wayland app id, and that is the only thing tying a window to its entry and
/// icon. The dialog and the screen windows carry it too, so they group with the main window.
const APP_ID: &str = "fun.wmde.QVirt";

const CREATE_WINDOW: WindowPreset = WindowPreset::dialog(Size::new(480.0, 420.0));
const CONSOLE_WINDOW: WindowPreset =
    WindowPreset::utility(Size::new(1024.0, 800.0), Size::new(320.0, 240.0));

/// How often a screen window takes a new frame: at most about 30 times a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

/// A display in a message: messages must be `Debug`.
#[derive(Clone)]
pub struct Opened(Arc<Display>);

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Display")
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Connected(Result<ManagerProxy<'static>, String>),
    Listed(Result<Vec<MachineInfo>, String>),
    /// The daemon says a machine started, stopped, appeared or went.
    Changed,
    Done(Result<(), String>),
    DismissError,

    Start,
    Shutdown,
    PowerOff,
    Delete,
    DeleteConfirmed,
    DeleteCancelled,
    Show,
    DisplayOpened(String, Result<Opened, String>),

    New,
    FormName(String),
    FormDisk(String),
    FormMemory(String),
    FormCpus(String),
    FormChooseIso,
    FormIso(Option<PathBuf>),
    FormSubmit,
    Created(Result<String, String>),

    Tick,
    Key(window::Id, key::Physical, bool),
    Pointer(window::Id, Point),
    PointerInside(window::Id, bool),
    Button(window::Id, mouse::Button, bool),
    Scroll(window::Id, mouse::ScrollDelta),

    WindowClose(window::Id),
    WindowDrag(window::Id),
    WindowMinimize(window::Id),
    WindowMaximize(window::Id),
    WindowClosed(window::Id),
}

struct App {
    core: Core,
    nav: nav_bar::Model,
    machines: Vec<MachineInfo>,
    manager: Option<ManagerProxy<'static>>,
    /// An action is under way; the buttons wait for it.
    busy: bool,
    error: Option<String>,
    confirm_delete: Option<MachineInfo>,
    form: Option<Form>,
    consoles: HashMap<window::Id, Console>,
    /// The machine to select when the list comes back: the one just created.
    select: Option<String>,
    /// Machines whose screen is being opened.
    opening: HashSet<String>,
}

impl App {
    fn selected(&self) -> Option<&MachineInfo> {
        let uuid = self.nav.active_data::<String>()?;
        self.machines.iter().find(|machine| &machine.uuid == uuid)
    }

    fn list(&self) -> Task<Message> {
        let Some(manager) = self.manager.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move {
            Message::Listed(manager.list_machines().await.map_err(|error| describe(&error)))
        })
    }

    /// Runs a call on the selected machine and reports with `Done`.
    fn act<F, Fut>(&mut self, call: F) -> Task<Message>
    where
        F: FnOnce(ManagerProxy<'static>, String) -> Fut + Send + 'static,
        Fut: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        let (Some(manager), Some(machine)) = (self.manager.clone(), self.selected()) else {
            return Task::none();
        };
        let uuid = machine.uuid.clone();
        self.busy = true;
        cosmic::task::future(async move {
            Message::Done(call(manager, uuid).await.map_err(|error| describe(&error)))
        })
    }

    /// Rebuilds the navigation from `machines`, keeping the selection by uuid.
    fn set_machines(&mut self, machines: Vec<MachineInfo>, select: Option<String>) {
        let keep = select.or_else(|| self.nav.active_data::<String>().cloned());
        self.nav.clear();
        let mut active = None;
        for machine in &machines {
            let id = self
                .nav
                .insert()
                .text(machine.name.clone())
                .data(machine.uuid.clone())
                .id();
            if keep.as_ref() == Some(&machine.uuid) || active.is_none() {
                active = Some(id);
            }
        }
        if let Some(id) = active {
            self.nav.activate(id);
        }
        self.machines = machines;
    }

    fn view_form<'a>(&'a self, id: window::Id, form: &'a Form) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let field = |label: String, value: &'a str, on_input: fn(String) -> Message| {
            widget::settings::item(label, widget::text_input("", value).on_input(on_input).width(Length::Fixed(160.0)))
        };
        let iso = form.iso.as_ref().map_or_else(
            || fl!("no-iso"),
            |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
        );
        let mut content = vec![
            widget::settings::item(
                fl!("field-name"),
                widget::text_input("", &form.name)
                    .on_input(Message::FormName)
                    .width(Length::Fixed(240.0)),
            )
            .into(),
            widget::settings::item(
                fl!("field-iso"),
                widget::row::with_children(vec![
                    widget::text::body(iso).into(),
                    widget::button::standard(fl!("choose-iso"))
                        .on_press_maybe((!form.busy).then_some(Message::FormChooseIso))
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center),
            )
            .into(),
            field(fl!("field-disk"), &form.disk_gib, Message::FormDisk).into(),
            field(fl!("field-memory"), &form.memory_mib, Message::FormMemory).into(),
            field(fl!("field-cpus"), &form.cpus, Message::FormCpus).into(),
        ];
        if let Some(error) = &form.error {
            content.push(widget::text::body(error.as_str()).into());
        }
        content.push(widget::space::vertical().into());
        content.push(
            widget::row::with_children(vec![
                widget::space::horizontal().into(),
                widget::button::standard(fl!("cancel"))
                    .on_press(Message::WindowClose(id))
                    .into(),
                widget::button::suggested(fl!("create"))
                    .on_press_maybe(
                        (!form.busy && form.request().is_some()).then_some(Message::FormSubmit),
                    )
                    .into(),
            ])
            .spacing(spacing.space_xs)
            .into(),
        );
        let body = widget::column::with_children(content)
            .spacing(spacing.space_s)
            .padding(spacing.space_m)
            .height(Length::Fill);
        CREATE_WINDOW.view(
            &self.core,
            id,
            Chrome::dialog(fl!("create-title"), Message::WindowClose(id), Message::WindowDrag(id)),
            body,
        )
    }

    fn view_console<'a>(&'a self, id: window::Id, console: &'a Console) -> Element<'a, Message> {
        let body: Element<'a, Message> = match &console.image {
            None => widget::container(widget::text::body(fl!("waiting-screen")))
                .center(Length::Fill)
                .into(),
            Some((handle, width, height)) => {
                let (handle, width, height) = (handle.clone(), *width, *height);
                widget::responsive(move |size| {
                    // reason: frame sizes of a few thousand pixels are exact in f32.
                    #[allow(clippy::cast_precision_loss)]
                    let (width, height) = (width as f32, height as f32);
                    let scale = (size.width / width).min(size.height / height);
                    let image = widget::image(handle.clone())
                        .width(width * scale)
                        .height(height * scale)
                        .content_fit(ContentFit::Fill);
                    let area = widget::mouse_area(image)
                        .on_move(move |point| {
                            Message::Pointer(id, Point::new(point.x / scale, point.y / scale))
                        })
                        .on_enter(Message::PointerInside(id, true))
                        .on_exit(Message::PointerInside(id, false))
                        .on_scroll(move |delta| Message::Scroll(id, delta));
                    widget::container(area).center(Length::Fill).into()
                })
                .into()
            }
        };
        CONSOLE_WINDOW.view(
            &self.core,
            id,
            Chrome::normal(
                console.name.as_str(),
                Message::WindowClose(id),
                Message::WindowDrag(id),
                Message::WindowMinimize(id),
                Message::WindowMaximize(id),
            ),
            body,
        )
    }

    fn open_form(&mut self) -> Task<Message> {
        if self.form.is_some() {
            return Task::none();
        }
        let (id, open) = window::open(CREATE_WINDOW.settings(APP_ID));
        self.form = Some(Form::new(id));
        // The title the compositor shows is read once, when the window opens.
        let _ = self.set_window_title(fl!("create-title"), id);
        open.map(|_| cosmic::action::none())
    }

    fn open_console(&mut self, uuid: String, display: Arc<Display>) -> Task<Message> {
        let name = self
            .machines
            .iter()
            .find(|machine| machine.uuid == uuid)
            .map_or_else(|| uuid.clone(), |machine| machine.name.clone());
        let (id, open) = window::open(CONSOLE_WINDOW.settings(APP_ID));
        let _ = self.set_window_title(name.clone(), id);
        self.consoles.insert(id, Console::new(uuid, name, display));
        open.map(|_| cosmic::action::none())
    }

    /// Closes the screen windows of machines that no longer run.
    fn close_stopped_consoles(&mut self) -> Task<Message> {
        let running = |uuid: &str| {
            self.machines
                .iter()
                .any(|machine| machine.uuid == uuid && machine.state() == Some(State::Running))
        };
        let gone: Vec<window::Id> = self
            .consoles
            .iter()
            .filter(|(_, console)| !running(&console.uuid))
            .map(|(id, _)| *id)
            .collect();
        Task::batch(gone.into_iter().map(window::close))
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

    fn init(mut core: Core, (): Self::Flags) -> (Self, Task<Self::Message>) {
        core.window.title_bar = cosmic::app::TitleBar::Normal;
        let mut app = App {
            core,
            nav: nav_bar::Model::default(),
            machines: Vec::new(),
            manager: None,
            busy: false,
            error: None,
            confirm_delete: None,
            form: None,
            consoles: HashMap::new(),
            select: None,
            opening: HashSet::new(),
        };
        let title = match app.core.main_window_id() {
            Some(id) => app.set_window_title(fl!("app-title"), id),
            None => Task::none(),
        };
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
        vec![
            widget::button::text(fl!("new-machine"))
                .on_press_maybe(self.manager.as_ref().map(|_| Message::New))
                .into(),
        ]
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        (!self.machines.is_empty()).then_some(&self.nav)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> Task<Self::Message> {
        self.nav.activate(id);
        Task::none()
    }

    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        if let Some(error) = &self.error {
            return Some(
                widget::dialog()
                    .title(fl!("error-title"))
                    .body(error.as_str())
                    .primary_action(widget::button::standard(fl!("ok")).on_press(Message::DismissError))
                    .into(),
            );
        }
        let machine = self.confirm_delete.as_ref()?;
        Some(
            widget::dialog()
                .title(fl!("delete-title", name = machine.name.as_str()))
                .body(fl!("delete-body"))
                .primary_action(
                    widget::button::destructive(fl!("delete")).on_press(Message::DeleteConfirmed),
                )
                .secondary_action(
                    widget::button::standard(fl!("cancel")).on_press(Message::DeleteCancelled),
                )
                .into(),
        )
    }

    #[allow(clippy::too_many_lines)] // one arm per message, each a few lines
    fn update(&mut self, message: Self::Message) -> Task<Self::Message> {
        match message {
            Message::Connected(Ok(manager)) => {
                self.manager = Some(manager);
                return self.list();
            }
            Message::Connected(Err(error)) | Message::Done(Err(error)) => {
                self.busy = false;
                self.error = Some(error);
            }
            Message::Listed(Ok(machines)) => {
                let select = self.select.take();
                self.set_machines(machines, select);
                return self.close_stopped_consoles();
            }
            Message::Listed(Err(error)) => self.error = Some(error),
            Message::Changed => return self.list(),
            Message::Done(Ok(())) => self.busy = false,
            Message::DismissError => self.error = None,

            Message::Start => return self.act(|manager, uuid| async move { manager.start(&uuid).await }),
            Message::Shutdown => {
                return self.act(|manager, uuid| async move { manager.shutdown(&uuid).await });
            }
            Message::PowerOff => {
                return self.act(|manager, uuid| async move { manager.power_off(&uuid).await });
            }
            Message::Delete => self.confirm_delete = self.selected().cloned(),
            Message::DeleteCancelled => self.confirm_delete = None,
            Message::DeleteConfirmed => {
                let (Some(manager), Some(machine)) = (self.manager.clone(), self.confirm_delete.take())
                else {
                    return Task::none();
                };
                self.busy = true;
                return cosmic::task::future(async move {
                    Message::Done(
                        manager
                            .delete_machine(&machine.uuid)
                            .await
                            .map_err(|error| describe(&error)),
                    )
                });
            }
            Message::Show => {
                let (Some(manager), Some(machine)) = (self.manager.clone(), self.selected()) else {
                    return Task::none();
                };
                let uuid = machine.uuid.clone();
                if self.opening.contains(&uuid) || self.consoles.values().any(|console| console.uuid == uuid) {
                    return Task::none();
                }
                self.opening.insert(uuid.clone());
                return cosmic::task::future(async move {
                    let opened = async {
                        let socket = manager.open_display(&uuid).await?;
                        Display::connect(std::os::fd::OwnedFd::from(socket)).await
                    };
                    let opened = opened
                        .await
                        .map(|display| Opened(Arc::new(display)))
                        .map_err(|error| describe(&error));
                    Message::DisplayOpened(uuid, opened)
                });
            }
            Message::DisplayOpened(uuid, opened) => {
                self.opening.remove(&uuid);
                match opened {
                    Ok(Opened(display)) => return self.open_console(uuid, display),
                    Err(error) => self.error = Some(error),
                }
            }

            Message::New => return self.open_form(),
            Message::FormName(text) => {
                if let Some(form) = self.form.as_mut() {
                    form.name = text;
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
            Message::FormChooseIso => {
                return cosmic::task::future(async {
                    let chosen = cosmic::dialog::file_chooser::open::Dialog::new()
                        .title(fl!("choose-iso-title"))
                        .modal(true)
                        .open_file()
                        .await
                        .ok()
                        .and_then(|response| response.url().to_file_path().ok());
                    Message::FormIso(chosen)
                });
            }
            Message::FormIso(Some(iso)) => {
                if let Some(form) = self.form.as_mut() {
                    form.iso = Some(iso);
                }
            }
            Message::FormIso(None) => {}
            Message::FormSubmit => {
                let (Some(manager), Some(form)) = (self.manager.clone(), self.form.as_mut()) else {
                    return Task::none();
                };
                let Some(request) = form.request() else {
                    return Task::none();
                };
                form.busy = true;
                form.error = None;
                return cosmic::task::future(async move {
                    Message::Created(
                        manager
                            .create_machine(
                                &request.name,
                                &request.iso,
                                request.disk_gib,
                                request.memory_mib,
                                request.cpus,
                            )
                            .await
                            .map_err(|error| describe(&error)),
                    )
                });
            }
            Message::Created(Ok(uuid)) => {
                let close = self
                    .form
                    .take()
                    .map_or_else(Task::none, |form| window::close(form.window));
                self.select = Some(uuid);
                return Task::batch([close, self.list()]);
            }
            Message::Created(Err(error)) => {
                if let Some(form) = self.form.as_mut() {
                    form.busy = false;
                    form.error = Some(error);
                }
            }

            Message::Tick => self.consoles.values_mut().for_each(Console::refresh),
            Message::Key(id, physical, pressed) => {
                if let Some(console) = self.consoles.get(&id) {
                    console.key(physical, pressed);
                }
            }
            Message::Pointer(id, point) => {
                if let Some(console) = self.consoles.get(&id) {
                    console.pointer(point.x, point.y);
                }
            }
            Message::PointerInside(id, inside) => {
                if let Some(console) = self.consoles.get_mut(&id) {
                    console.pointer_inside = inside;
                }
            }
            Message::Button(id, button, pressed) => {
                if let Some(console) = self.consoles.get(&id) {
                    console.button(button, pressed);
                }
            }
            Message::Scroll(id, delta) => {
                if let Some(console) = self.consoles.get(&id) {
                    console.scroll(delta);
                }
            }

            Message::WindowClose(id) => return window::close(id),
            Message::WindowDrag(id) => return self.core.drag(Some(id)),
            Message::WindowMinimize(id) => return self.core.minimize(Some(id)),
            Message::WindowMaximize(id) => return self.core.toggle_maximize(Some(id)),
            Message::WindowClosed(id) => {
                self.consoles.remove(&id);
                if self.form.as_ref().is_some_and(|form| form.window == id) {
                    self.form = None;
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Self::Message> {
        let spacing = cosmic::theme::spacing();
        let Some(machine) = self.selected() else {
            return widget::container(
                widget::column::with_children(vec![
                    widget::text::body(fl!("no-machines")).into(),
                    widget::button::standard(fl!("new-machine"))
                        .on_press_maybe(self.manager.as_ref().map(|_| Message::New))
                        .into(),
                ])
                .spacing(spacing.space_s)
                .align_x(Alignment::Center),
            )
            .center(Length::Fill)
            .into();
        };
        let running = machine.state() == Some(State::Running);
        let idle = !self.busy;
        let state = if running {
            fl!("state-running")
        } else {
            fl!("state-stopped")
        };
        let actions = widget::row::with_children(vec![
            widget::button::suggested(fl!("show-screen"))
                .on_press_maybe((idle && running).then_some(Message::Show))
                .into(),
            widget::button::standard(fl!("start"))
                .on_press_maybe((idle && !running).then_some(Message::Start))
                .into(),
            widget::button::standard(fl!("shutdown"))
                .on_press_maybe((idle && running).then_some(Message::Shutdown))
                .into(),
            widget::button::standard(fl!("power-off"))
                .on_press_maybe((idle && running).then_some(Message::PowerOff))
                .into(),
            widget::button::destructive(fl!("delete"))
                .on_press_maybe((idle && !running).then_some(Message::Delete))
                .into(),
        ])
        .spacing(spacing.space_xs);
        widget::column::with_children(vec![
            widget::text::title3(machine.name.as_str()).into(),
            widget::text::body(state).into(),
            actions.into(),
        ])
        .spacing(spacing.space_m)
        .padding(spacing.space_l)
        .width(Length::Fill)
        .into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Self::Message> {
        if let Some(console) = self.consoles.get(&id) {
            return self.view_console(id, console);
        }
        if let Some(form) = self.form.as_ref().filter(|form| form.window == id) {
            return self.view_form(id, form);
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
                _ => None,
            }),
        ];
        if !self.consoles.is_empty() {
            subscriptions.push(cosmic::iced::time::every(FRAME_INTERVAL).map(|_| Message::Tick));
        }
        Subscription::batch(subscriptions)
    }
}

/// `Changed` on every `StateChanged` and `MachinesChanged` of the daemon.
fn daemon_signals() -> impl stream::Stream<Item = Message> {
    cosmic::iced::stream::channel(8, async |mut output| {
        let subscribed = async {
            let connection = zbus::Connection::session().await?;
            let manager = ManagerProxy::new(&connection).await?;
            let states = manager.receive_state_changed().await?;
            let sets = manager.receive_machines_changed().await?;
            Ok::<_, zbus::Error>((connection, stream::select(states.map(|_| ()), sets.map(|_| ()))))
        };
        let (_connection, mut changes) = match subscribed.await {
            Ok(subscribed) => subscribed,
            Err(error) => {
                tracing::error!("no signals from the daemon: {error}");
                return;
            }
        };
        while changes.next().await.is_some() {
            if output.send(Message::Changed).await.is_err() {
                break;
            }
        }
    })
}

fn main() -> cosmic::iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    localize::localize();

    let settings = Settings::default()
        .size(Size::new(900.0, 600.0))
        .size_limits(Limits::NONE.min_width(480.0).min_height(320.0));
    cosmic::app::run::<App>(settings, ())
}
