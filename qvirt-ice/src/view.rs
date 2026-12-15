// SPDX-License-Identifier: GPL-3.0-only

//! What the windows draw: the main window's sections column and content, the dialogs, the
//! New form and a screen in a window of its own.

use std::borrow::Cow;
use std::path::Path;

use cosmic::app::Chrome;
use cosmic::iced::{Alignment, ContentFit, Length, Point, mouse, window};
use cosmic::prelude::*;
use cosmic::widget;
// The stack's grouped sidebar rows, the same as in Files.
use cosmic::wmde_sidebar as sidebar;
use cosmic::wmde_graph::{Kind, Metrics, Strip, Style};

use qvirt_lib::template;
use qvirt_lib::{MachineInfo, State};

use crate::console::Console;
use crate::create::Form;
use crate::fl;
use crate::fields;
use crate::monitor;
use crate::settings::Invalid;
use crate::names;
use crate::{App, CONSOLE_WINDOW, CREATE_EXPERT_WINDOW, CREATE_WINDOW, Message, Screen, Section};

/// The height of a load graph in the Overview.
const GRAPH_HEIGHT: f32 = 64.0;
/// The grid of a load graph: ten seconds a column, a quarter a row, as the small graphs of the
/// task manager.
const GRID_COLS: u16 = 6;
const GRID_ROWS: u16 = 4;
/// The narrowest a Settings column gets before the two stand one under the other.
const SETTINGS_COLUMN: f32 = 380.0;
/// The width of the icon popup in Settings: seven icons a row.
const ICON_POPUP_WIDTH: f32 = 300.0;
/// The width of the sections column.
const SECTIONS_WIDTH: f32 = 180.0;

impl App {
    pub(crate) fn view_main(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        if self.machines.is_empty() {
            return centered(vec![
                widget::text::body(fl!("no-machines")).into(),
                widget::button::standard(fl!("new-machine"))
                    .on_press_maybe(self.manager.as_ref().map(|_| Message::New))
                    .into(),
            ]);
        }
        let list = self.view_list();
        let Some(machine) = self.selected_machine() else {
            return widget::row::with_children(vec![
                list,
                sidebar::rule(),
                centered(vec![widget::text::body(fl!("choose-machine")).into()]),
            ])
            .into();
        };
        // The sections are rows of the same sidebar as the machine list.
        let mut sections = widget::column::with_capacity(Section::ALL.len())
            .spacing(spacing.space_xxxs)
            .padding([spacing.space_xxxs, spacing.space_xxs]);
        for section in Section::ALL {
            let (icon, name) = match section {
                Section::Overview => ("utilities-system-monitor", fl!("section-overview")),
                // The plain blue screen of the theme; `desktop` itself is also a folder icon,
                // and the folder wins the lookup.
                Section::Screen => ("preferences-desktop-wallpaper", fl!("section-screen")),
                Section::Log => ("utilities-log-viewer", fl!("section-log")),
                Section::Settings => ("preferences-system", fl!("section-settings")),
            };
            sections = sections.push(sidebar::entry(
                sidebar::named(icon),
                name,
                self.section == section,
                Message::Section(section),
                None,
            ));
        }
        let sections = widget::container(sections)
            .width(Length::Fixed(SECTIONS_WIDTH))
            .height(Length::Fill);
        let body = match self.section {
            Section::Overview => self.view_overview(),
            Section::Screen => self.view_screen(machine),
            Section::Log => self.view_log(),
            Section::Settings => self.view_settings(machine),
        };
        // The Overview's table stands right against the sections column and the strip above, and
        // Settings have no margin at all; the other sections keep one all round.
        let padding = match self.section {
            Section::Overview => [0, spacing.space_m, spacing.space_m, 0],
            Section::Settings => [0; 4],
            Section::Screen | Section::Log => [spacing.space_m; 4],
        };
        let content = widget::column::with_children(vec![body])
            .spacing(spacing.space_m)
            .padding(padding)
            .width(Length::Fill)
            .height(Length::Fill);
        widget::row::with_children(vec![
            list,
            sidebar::rule(),
            sections.into(),
            sidebar::rule(),
            content.into(),
        ])
        .height(Length::Fill)
        .into()
    }

    /// The machines like the sidebar of Files: those without a group on top, then each group
    /// under its bold header.
    fn view_list(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(self.machines.len() * 2)
            .spacing(spacing.space_xxxs)
            .padding([spacing.space_xxxs, spacing.space_xxs]);
        for (group, members) in qvirt_lib::group::arrange(&self.machines) {
            if !group.is_empty() {
                column = column.push(sidebar::header(group.to_owned()));
            }
            for machine in members {
                // The state at the end of the row, for every state there is.
                let state = state_icon(machine.state())
                    .map(|name| widget::icon::from_name(name).handle());
                // The machine's own icon, its system's logo unless the user chose another.
                let icon = if machine.icon.is_empty() { qvirt_lib::icons::FALLBACK } else { &machine.icon };
                column = column.push(sidebar::entry_with_end(
                    names::icon_handle(icon),
                    machine.name.clone(),
                    self.selected.as_ref() == Some(&machine.uuid),
                    Message::Select(machine.uuid.clone()),
                    None,
                    state,
                ));
            }
        }
        widget::scrollable(column)
            .height(Length::Fill)
            .width(Length::Fixed(sidebar::WIDTH))
            .into()
    }

    /// The strip under the title: a new machine, then what can be done to the selected one,
    /// as icons with their names in tooltips; deleting stands apart at the right end.
    pub(crate) fn view_strip(&self) -> Vec<Element<'_, Message>> {
        let spacing = cosmic::theme::spacing();
        // No machine, a call under way or a state this window does not know: nothing to do.
        let state = self
            .selected_machine()
            .and_then(MachineInfo::state)
            .filter(|_| !self.busy);
        let when = |states: &[State], message: Message| {
            state.filter(|state| states.contains(state)).map(|_| message)
        };
        // One play button: it starts a stopped or saved machine and lets a paused one go on.
        let (play, play_name) = if state == Some(State::Paused) {
            (Some(Message::Resume), fl!("resume"))
        } else {
            (when(&[State::Stopped, State::Saved], Message::Start), fl!("start"))
        };
        vec![
            tool("list-add-symbolic", fl!("new-machine"), self.manager.as_ref().map(|_| Message::New)),
            widget::Space::new().width(spacing.space_s).into(),
            tool("media-playback-start-symbolic", play_name, play),
            tool(
                "media-playback-pause-symbolic",
                fl!("pause"),
                when(&[State::Running], Message::Pause),
            ),
            tool(
                "document-save-symbolic",
                fl!("save-state"),
                when(&[State::Running, State::Paused], Message::SaveState),
            ),
            tool(
                "system-shutdown-symbolic",
                fl!("shutdown"),
                when(&[State::Running], Message::Shutdown),
            ),
            tool(
                "process-stop-symbolic",
                fl!("power-off"),
                when(&[State::Running, State::Paused], Message::PowerOff),
            ),
            tool(
                "edit-clear-symbolic",
                fl!("discard-state"),
                when(&[State::Saved], Message::DiscardState),
            ),
            widget::space::horizontal().width(Length::Fill).into(),
            tool(
                "edit-delete-symbolic",
                fl!("delete"),
                when(&[State::Stopped, State::Saved], Message::Delete),
            ),
        ]
    }

    fn view_overview(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let Some((_, details)) = &self.details else {
            return widget::text::body(fl!("loading")).into();
        };
        let mib = u64::from(details.memory_mib) * 1024 * 1024;
        let disk = if details.disk_bytes == 0 {
            fl!("unknown")
        } else {
            fl!(
                "disk-usage",
                size = cosmic::units::size(details.disk_bytes),
                used = cosmic::units::size(details.disk_used_bytes)
            )
        };
        let iso = if details.iso.is_empty() {
            fl!("no-iso")
        } else {
            file_name(&details.iso)
        };
        let section = widget::settings::section()
            .add(widget::settings::item(
                fl!("field-os"),
                widget::text::body(template::find(&details.os).map_or_else(|| fl!("unknown"), names::template)),
            ))
            .add(widget::settings::item(
                fl!("field-cpus"),
                widget::text::body(details.cpus.to_string()),
            ))
            .add(widget::settings::item(
                fl!("field-memory-size"),
                widget::text::body(cosmic::units::size(mib)),
            ))
            .add(widget::settings::item(fl!("field-disk-size"), widget::text::body(disk)))
            .add(widget::settings::item(fl!("field-iso"), widget::text::body(iso)))
            .add(widget::settings::item(
                fl!("field-machine-type"),
                widget::text::body(format!("{} {}", details.arch, details.machine_type)),
            ))
            .add(widget::settings::item(
                fl!("field-firmware"),
                // A BIOS machine has no UEFI code: it boots QEMU's SeaBIOS.
                widget::text::body(if details.firmware.is_empty() {
                    "SeaBIOS".to_owned()
                } else {
                    file_name(&details.firmware)
                }),
            ))
            .add(widget::settings::item(
                fl!("field-hardware"),
                widget::text::body(names::hardware(names::details_hardware(details))),
            ));
        // Two thirds for what the machine is, one for how busy it is. The load column is not
        // scrolled: its graphs take their width from `responsive`, and a `responsive` inside a
        // `scrollable` leaves the whole window deaf to clicks.
        widget::row::with_children(vec![
            widget::scrollable(section)
                .width(Length::FillPortion(2))
                .height(Length::Fill)
                .into(),
            // The graphs keep their margin above, the table beside them does not.
            widget::container(self.view_load(details))
                .padding([spacing.space_m, 0, 0, 0])
                .width(Length::FillPortion(1))
                .into(),
        ])
        .spacing(spacing.space_m)
        .into()
    }

    /// The load column of the Overview: a name, the last second and the last minute as a graph
    /// for the processor, memory and disk. A stopped machine has the names and empty graphs.
    // reason: a share of 0..=1 as a whole percent.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn view_load(&self, details: &qvirt_lib::MachineDetails) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let load = self.monitor.current.as_ref();
        let given = u64::from(details.memory_mib) * 1024 * 1024;
        let values = [
            load.map(|load| {
                let percent = (load.cpu * 100.0).round() as u32;
                fl!("percent", value = percent)
            }),
            load.map(|load| {
                fl!(
                    "memory-of",
                    used = cosmic::units::size(load.memory_bytes),
                    total = cosmic::units::size(given)
                )
            }),
            load.map(|load| {
                fl!(
                    "disk-rates",
                    read = cosmic::units::rate(load.disk_read_per_second),
                    write = cosmic::units::rate(load.disk_write_per_second)
                )
            }),
        ];
        let names = [fl!("load-cpu"), fl!("load-memory"), fl!("load-disk")];
        let mut column = widget::column::with_capacity(2 * monitor::GRAPHS.len()).spacing(spacing.space_xxs);
        for (i, ((kind, name), value)) in monitor::GRAPHS.iter().zip(names).zip(values).enumerate() {
            if i > 0 {
                column = column.push(widget::Space::new().height(spacing.space_xs));
            }
            column = column
                .push(
                    widget::row::with_capacity(3)
                        .push(widget::text::body(name))
                        .push(widget::Space::new().width(Length::Fill))
                        .push(widget::text::body(value.unwrap_or_default()))
                        .spacing(spacing.space_xs),
                )
                .push(self.graph(*kind, i));
        }
        column.into()
    }

    /// One graph of the load column, as wide as the column.
    fn graph(&self, kind: Kind, cache: usize) -> Element<'_, Message> {
        let monitor = &self.monitor;
        widget::responsive(move |size| {
            Strip::new(
                &Kind::ALL[kind.index()..=kind.index()],
                &monitor.rings,
                &monitor.colors,
                &monitor.caches[cache],
                Metrics {
                    horizontal: true,
                    length: size.width.max(1.0),
                    thickness: GRAPH_HEIGHT,
                    gap: 0.0,
                },
            )
            // The disk's read and write as lines of their own, read solid and write dashed.
            .style(if kind == Kind::Disk {
                Style::Lines {
                    cols: GRID_COLS,
                    rows: GRID_ROWS,
                }
            } else {
                Style::Curve {
                    cols: GRID_COLS,
                    rows: GRID_ROWS,
                }
            })
            .into()
        })
        .height(Length::Fixed(GRAPH_HEIGHT))
        .into()
    }

    /// The Settings section in two columns: what the machine is and has on the left, its hardware
    /// on the right; one under the other when the window is narrow. What the machine's state does
    /// not let change is text, with a line above saying why.
    #[allow(clippy::too_many_lines)] // one form, field after field
    fn view_settings<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let Some(settings) = self.settings.as_ref().filter(|settings| settings.uuid == machine.uuid) else {
            return widget::text::body(fl!("loading")).into();
        };
        let state = machine.state();
        let alive = state.is_some_and(State::alive);
        let saved = state == Some(State::Saved);
        let idle = !settings.busy;
        let hardware_free = idle && !alive && !saved;
        let iso_free = idle && !saved;
        let input = |value: &'a str, free: bool, on_input: fn(String) -> Message, width: f32| -> Element<'a, Message> {
            if free {
                widget::text_input("", value).on_input(on_input).width(Length::Fixed(width)).into()
            } else {
                widget::text::body(value).into()
            }
        };
        let iso = settings.iso.as_ref().map_or_else(
            || fl!("no-iso"),
            |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
        );
        // The machine's icon before its name; a click opens every icon it may wear, by group,
        // the one it wears marked as a selected row is.
        let mut icon_button = widget::popover(
            widget::tooltip(
                widget::button::custom(widget::icon(names::icon_handle(&settings.icon)).size(24))
                    .padding(spacing.space_xxs)
                    .on_press_maybe(idle.then_some(Message::SettingsIconPicker(!settings.icon_picker)))
                    .class(cosmic::theme::Button::ListItem([2.0; 4])),
                widget::text::body(fl!("field-icon")),
                widget::tooltip::Position::Bottom,
            ),
        )
        .position(widget::popover::Position::Bottom);
        if settings.icon_picker {
            let groups = qvirt_lib::icons::Group::ALL.iter().map(|group| {
                let icons: Vec<Element<'a, Message>> = qvirt_lib::icons::ICONS
                    .iter()
                    .filter(|icon| icon.group == *group)
                    .map(|icon| {
                        let button = widget::button::custom(widget::icon(names::icon_handle(icon.name)).size(24))
                            .padding(spacing.space_xxs)
                            .on_press(Message::SettingsIcon(icon.name))
                            .class(if settings.icon == icon.name {
                                sidebar::selected_style()
                            } else {
                                cosmic::theme::Button::ListItem([2.0; 4])
                            });
                        widget::tooltip(button, widget::text::body(names::icon_name(icon.name)), widget::tooltip::Position::Bottom)
                            .into()
                    })
                    .collect();
                widget::column::with_children(vec![
                    widget::text::heading(names::icon_group(*group)).into(),
                    widget::flex_row(icons)
                        .column_spacing(spacing.space_xxxs)
                        .row_spacing(spacing.space_xxxs)
                        .into(),
                ])
                .spacing(spacing.space_xxs)
                .into()
            });
            icon_button = icon_button
                .popup(
                    widget::container(widget::column::with_children(groups.collect::<Vec<_>>()).spacing(spacing.space_s))
                        .padding(spacing.space_s)
                        .width(Length::Fixed(ICON_POPUP_WIDTH))
                        .class(cosmic::theme::Container::Dropdown),
                )
                .on_close(Message::SettingsIconPicker(false));
        }
        // What the machine is and has, in one card: the margins are gone but between columns.
        let general = widget::settings::section()
            .add(widget::settings::item(
                fl!("field-name"),
                widget::row::with_children(vec![
                    icon_button.into(),
                    input(&settings.name, idle, Message::SettingsName, 200.0),
                ])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center),
            ))
            .add(widget::settings::item(fl!("field-group"), {
                let group: Element<'a, Message> = if idle {
                    widget::text_input(fl!("no-group"), &settings.group)
                        .on_input(Message::SettingsGroup)
                        .width(Length::Fixed(200.0))
                        .into()
                } else {
                    widget::text::body(settings.group.as_str()).into()
                };
                group
            }))
            .add(widget::settings::item(
                fl!("field-iso"),
                // The file's name above its two buttons: in one row they do not fit a column.
                widget::column::with_children(vec![
                    widget::text::body(iso).into(),
                    widget::row::with_children(vec![
                        widget::button::standard(fl!("choose-iso"))
                            .on_press_maybe(iso_free.then_some(Message::SettingsChooseIso))
                            .into(),
                        widget::button::standard(fl!("eject"))
                            .on_press_maybe((iso_free && settings.iso.is_some()).then_some(Message::SettingsEject))
                            .into(),
                    ])
                    .spacing(spacing.space_xs)
                    .into(),
                ])
                .spacing(spacing.space_xxs)
                .align_x(Alignment::End),
            ))
            .add(widget::settings::item(
                fl!("field-memory"),
                input(&settings.memory_mib, hardware_free, Message::SettingsMemory, 120.0),
            ))
            .add(widget::settings::item(
                fl!("field-cpus"),
                input(&settings.cpus, hardware_free, Message::SettingsCpus, 120.0),
            ))
            .add(widget::settings::item(
                fl!("field-disk"),
                input(&settings.disk_gib, hardware_free, Message::SettingsDisk, 120.0),
            ));
        let left = widget::column::with_children(vec![general.into()]).width(Length::Fill);
        let right = widget::column::with_children(vec![
            fields::rows(settings.hardware, hardware_free.then_some(Message::SettingsHardware as fn(_) -> _)).into(),
        ])
        .width(Length::Fill);

        // A line of text gets the room a row of the cards has, the cards none.
        let note = |text: String| -> Element<'a, Message> {
            widget::container(widget::text::body(text)).padding([spacing.space_xs, spacing.space_s]).into()
        };
        let mut content: Vec<Element<'a, Message>> = Vec::new();
        if alive {
            content.push(note(fl!("settings-hint-running")));
        } else if saved {
            content.push(note(fl!("settings-hint-saved")));
        }
        content.push(
            widget::flex_row(vec![left.into(), right.into()])
                .min_item_width(SETTINGS_COLUMN)
                .column_spacing(spacing.space_m)
                .row_spacing(spacing.space_s)
                .width(Length::Fill)
                .into(),
        );
        let changes = settings.changes();
        match changes {
            Err(Invalid::Shrink) => content.push(note(fl!("settings-disk-shrink"))),
            Err(Invalid::Group) => content.push(note(fl!("settings-group-bad"))),
            Err(Invalid::Conflict(_)) => content.push(note(fl!("conflict-uefi-ide"))),
            Err(Invalid::Number) | Ok(_) => {}
        }
        let can_apply = idle && changes.is_ok_and(|changes| changes != qvirt_lib::MachineChanges::default());
        let buttons = widget::row::with_children(vec![
            widget::space::horizontal().into(),
            widget::button::standard(fl!("cancel"))
                .on_press_maybe((idle && settings.dirty()).then_some(Message::SettingsReset))
                .into(),
            widget::button::suggested(fl!("apply"))
                .on_press_maybe(can_apply.then_some(Message::SettingsApply))
                .into(),
        ])
        .spacing(spacing.space_xs)
        .padding(spacing.space_s);
        widget::column::with_children(vec![
            widget::scrollable(widget::column::with_children(content))
                .height(Length::Fill)
                .into(),
            buttons.into(),
        ])
        .into()
    }

    fn view_screen<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        if !machine.state().is_some_and(State::alive) {
            let text = if machine.state() == Some(State::Saved) {
                fl!("machine-saved")
            } else {
                fl!("machine-stopped")
            };
            return centered(vec![
                widget::text::body(text).into(),
                widget::button::suggested(fl!("start"))
                    .on_press_maybe((!self.busy).then_some(Message::Start))
                    .into(),
            ]);
        }
        match &self.screen {
            Screen::Detached(_) => centered(vec![
                widget::text::body(fl!("screen-detached")).into(),
                widget::row::with_children(vec![
                    widget::button::standard(fl!("attach"))
                        .on_press(Message::Attach)
                        .into(),
                    widget::button::standard(fl!("ctrl-alt-del"))
                        .on_press(Message::CtrlAltDel)
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .into(),
            ]),
            Screen::Embedded(console) => {
                let hint = if self.captured {
                    fl!("screen-hint-captured")
                } else {
                    fl!("screen-hint-click")
                };
                // The screen's own tools sit under it, apart from the machine's buttons.
                let tools = widget::row::with_children(vec![
                    widget::text::caption(hint).width(Length::Fill).into(),
                    widget::button::standard(fl!("ctrl-alt-del"))
                        .on_press(Message::CtrlAltDel)
                        .into(),
                    widget::button::standard(fl!("detach"))
                        .on_press(Message::Detach)
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center);
                widget::column::with_children(vec![frame(console, Target::Embedded), tools.into()])
                .spacing(spacing.space_xs)
                .height(Length::Fill)
                .into()
            }
            Screen::Closed | Screen::Opening(_) => {
                centered(vec![widget::text::body(fl!("waiting-screen")).into()])
            }
        }
    }

    fn view_log(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let text = match &self.log {
            None => fl!("loading"),
            Some((_, lines)) if lines.is_empty() => fl!("log-empty"),
            Some((_, lines)) => lines.join("\n"),
        };
        widget::column::with_children(vec![
            widget::row::with_children(vec![
                widget::space::horizontal().into(),
                widget::button::standard(fl!("refresh"))
                    .on_press(Message::RefreshLog)
                    .into(),
            ])
            .into(),
            widget::scrollable(widget::text::monotext(text).width(Length::Fill))
                .height(Length::Fill)
                .into(),
        ])
        .spacing(spacing.space_xs)
        .height(Length::Fill)
        .into()
    }

    pub(crate) fn view_dialog(&self) -> Option<Element<'_, Message>> {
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

    #[allow(clippy::too_many_lines)] // one dialog, field after field
    pub(crate) fn view_form<'a>(&'a self, id: window::Id, form: &'a Form) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let field = |label: String, value: &'a str, on_input: fn(String) -> Message| {
            widget::settings::item(
                label,
                widget::text_input("", value)
                    .on_input(on_input)
                    .width(Length::Fixed(120.0)),
            )
        };
        let iso = form.iso.as_ref().map_or_else(
            || fl!("no-iso"),
            |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
        );
        let system = widget::settings::section()
            .add(widget::settings::item(
                fl!("field-name"),
                widget::text_input("", &form.name)
                    .on_input(Message::FormName)
                    .width(Length::Fixed(240.0)),
            ))
            .add(widget::settings::item(
                fl!("field-iso"),
                widget::row::with_children(vec![
                    widget::text::body(iso).into(),
                    widget::button::standard(fl!("choose-iso"))
                        .on_press_maybe((!form.busy).then_some(Message::FormChooseIso))
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center),
            ))
            .add(widget::settings::item(
                fl!("field-os"),
                widget::dropdown(&form.os_labels, form.template_index(), Message::FormOs)
                    .icons(Cow::Borrowed(&form.os_icons)),
            ))
            .add(widget::settings::item(
                fl!("field-group"),
                widget::text_input(fl!("no-group"), &form.group)
                    .on_input(Message::FormGroup)
                    .width(Length::Fixed(240.0)),
            ));
        let mut content: Vec<Element<'a, Message>> = vec![system.into()];
        if form.expert {
            let hardware = form.hardware;
            content.push(
                widget::settings::section()
                    .add(field(fl!("field-memory"), &form.memory_mib, Message::FormMemory))
                    .add(field(fl!("field-cpus"), &form.cpus, Message::FormCpus))
                    .add(field(fl!("field-disk"), &form.disk_gib, Message::FormDisk))
                    .into(),
            );
            content.push(fields::rows(hardware, Some(Message::FormHardware)).into());
            if form.conflict().is_some() {
                content.push(widget::text::body(fl!("conflict-uefi-ide")).into());
            }
        } else {
            // What the template gives, so the basic mode hides nothing it decides.
            let template = form.template;
            content.push(
                widget::column::with_children(vec![
                    widget::text::caption(fl!(
                        "template-summary",
                        memory = cosmic::units::size(u64::from(template.memory_mib) * 1024 * 1024),
                        cpus = template.cpus,
                        disk = cosmic::units::size(u64::from(template.disk_gib) * 1024 * 1024 * 1024)
                    ))
                    .into(),
                    widget::text::caption(names::hardware(template.hardware)).into(),
                ])
                .spacing(spacing.space_xxxs)
                .into(),
            );
        }
        if let Some(error) = &form.error {
            content.push(widget::text::body(error.as_str()).into());
        }
        let buttons = widget::row::with_children(vec![
            widget::button::text(if form.expert { fl!("basic-mode") } else { fl!("expert-mode") })
                .on_press_maybe((!form.busy).then_some(Message::FormExpert))
                .into(),
            widget::space::horizontal().into(),
            widget::button::standard(fl!("cancel"))
                .on_press(Message::WindowClose(id))
                .into(),
            widget::button::suggested(fl!("create"))
                .on_press_maybe((!form.busy && form.request().is_some()).then_some(Message::FormSubmit))
                .into(),
        ])
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
        let body = widget::column::with_children(vec![
            widget::scrollable(widget::column::with_children(content).spacing(spacing.space_s))
                .height(Length::Fill)
                .into(),
            buttons.into(),
        ])
        .spacing(spacing.space_s)
        .padding(spacing.space_m)
        .height(Length::Fill);
        let preset = if form.expert { CREATE_EXPERT_WINDOW } else { CREATE_WINDOW };
        preset.view(
            &self.core,
            id,
            Chrome::dialog(fl!("create-title"), Message::WindowClose(id), Message::WindowDrag(id)),
            body,
        )
    }

    pub(crate) fn view_console_window<'a>(
        &'a self,
        id: window::Id,
        console: &'a Console,
    ) -> Element<'a, Message> {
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
            frame(console, Target::Window(id)),
        )
    }
}

/// Where a screen is drawn, which decides the messages its pointer sends.
#[derive(Clone, Copy)]
enum Target {
    Embedded,
    Window(window::Id),
}

impl Target {
    fn pointer(self, point: Point) -> Message {
        match self {
            Self::Embedded => Message::ScreenPointer(point),
            Self::Window(id) => Message::Pointer(id, point),
        }
    }

    fn inside(self, inside: bool) -> Message {
        match self {
            Self::Embedded => Message::ScreenInside(inside),
            Self::Window(id) => Message::PointerInside(id, inside),
        }
    }

    fn scroll(self, delta: mouse::ScrollDelta) -> Message {
        match self {
            Self::Embedded => Message::ScreenScroll(delta),
            Self::Window(id) => Message::Scroll(id, delta),
        }
    }
}

/// The guest's frame scaled to fit with its proportions kept, and the pointer over it.
fn frame(console: &Console, target: Target) -> Element<'_, Message> {
    let Some((handle, width, height)) = &console.image else {
        return centered(vec![widget::text::body(fl!("waiting-screen")).into()]);
    };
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
        let mut area = widget::mouse_area(image)
            .on_move(move |point| target.pointer(Point::new(point.x / scale, point.y / scale)))
            .on_enter(target.inside(true))
            .on_exit(target.inside(false))
            .on_scroll(move |delta| target.scroll(delta));
        if matches!(target, Target::Embedded) {
            area = area.on_press(Message::Capture);
        }
        widget::container(area).center(Length::Fill).into()
    })
    .into()
}

fn centered(children: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    let spacing = cosmic::theme::spacing();
    widget::container(
        widget::column::with_children(children)
            .spacing(spacing.space_s)
            .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .into()
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// An icon button of the strip under the title, its name in a tooltip; `None` greys it out.
fn tool(icon: &'static str, name: String, on_press: Option<Message>) -> Element<'static, Message> {
    widget::tooltip(
        widget::button::icon(widget::icon::from_name(icon))
            .on_press_maybe(on_press)
            .padding(8),
        widget::text::body(name),
        widget::tooltip::Position::Bottom,
    )
    .into()
}

/// The mark of a state at the end of a machine's row, the icon of the button that leads to it.
/// A state the window does not know yet has none.
fn state_icon(state: Option<State>) -> Option<&'static str> {
    match state? {
        State::Running => Some("media-playback-start-symbolic"),
        State::Paused => Some("media-playback-pause-symbolic"),
        State::Saved => Some("document-save-symbolic"),
        State::Stopped => Some("media-playback-stop-symbolic"),
    }
}
