// SPDX-License-Identifier: GPL-3.0-only

//! What the windows draw: the main window's machine list, section tabs and content, the
//! dialogs, the New form and a screen in a window of its own.

use std::borrow::Cow;

use cosmic::app::WindowAction;
use cosmic::iced::core::text::Wrapping;
use cosmic::iced::{Alignment, Color, ContentFit, Length, Point, mouse, window};
use cosmic::prelude::*;
use cosmic::widget;
// The stack's grouped sidebar rows, the same as in Files.
use cosmic::wmde_sidebar as sidebar;
use cosmic::wmde_graph::{Kind, Metrics, Strip, Style};

use qvirt_lib::boot::BootDevice;
use qvirt_lib::hardware::{Board, DiskBus, Nic};
use qvirt_lib::network::{self, Mode};
use qvirt_lib::storage;
use qvirt_lib::windows::{WINFSP_LICENSE, WINFSP_LINK, WINFSP_NOTICE};
use qvirt_lib::{MachineInfo, State};

use crate::console::Console;
use crate::create::Form;
use crate::fl;
use crate::fields;
use crate::menu_keys::MenuKeys;
use crate::monitor;
use crate::settings::{BootEdit, CdEdit, Device, DiskEdit, FolderEdit, Invalid, NetworkEdit, SettingsForm};
use crate::names;
use qvirt_ui::guest_folders::Watch;
use qvirt_ui::snapshots::Question;
use qvirt_ui::text::{
    self, device_icon, device_name, disk_line, drivers_text, file_name, network_lines, new_device_hint, new_device_icon,
    new_device_name, os_name, summary,
};
use crate::{App, CONSOLE_WINDOW, CREATE_EXPERT_WINDOW, CREATE_WINDOW, IMPORT_WINDOW, Message, Screen, Section};

/// The height of a load graph in the Overview.
const GRAPH_HEIGHT: f32 = 32.0;
/// The narrowest the Overview's right column gets with the name, the graph and the value of a load
/// on one line; in a narrower one the graph is under them.
const LOAD_LINE_WIDTH: f32 = 370.0;
/// The widths of a load line's name and value, the graph taking the rest. The value holds the
/// longest rates of the disk, so that the line does not turn into two and back as they change.
const LOAD_NAME_WIDTH: f32 = 72.0;
const LOAD_VALUE_WIDTH: f32 = 210.0;
/// The width of the names in the Overview's lists of what the machine is.
const KEY_WIDTH: f32 = 150.0;
/// The narrowest a Settings column gets before the two stand one under the other.
const SETTINGS_COLUMN: f32 = 380.0;
/// The width of the icon popup in Settings: seven icons a row.
const ICON_POPUP_WIDTH: f32 = 300.0;
/// The guest's screen in the Overview's right column at its widest, 16:9; the column narrows
/// with the window and the screen with it.
const SCREEN_WIDTH: f32 = 480.0;
/// The most a value with a file's name or a path takes of a line of the Overview before it breaks.
const VALUE_WIDTH: f32 = 340.0;
const SCREEN_HEIGHT: f32 = 270.0;
/// The size of a symbolic icon in an icon button, libcosmic's for them.
const LINE_ICON: u16 = 16;
/// The protocol column of a port forward in Settings: the dropdown of the wider of TCP and UDP.
const FORWARD_PROTOCOL_WIDTH: f32 = 72.0;
/// The Hardware section's list of devices.
const DEVICE_LIST_WIDTH: f32 = 280.0;
/// The Hardware section's Add menu.
const ADD_MENU_WIDTH: f32 = 300.0;

/// The field of a new snapshot's name.
pub(crate) fn snapshot_name_id() -> widget::Id {
    widget::Id::new("snapshot-name")
}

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
        let body = match self.section {
            Section::Overview => self.view_overview(machine),
            Section::Screen => self.view_screen(machine),
            Section::Log => self.view_log(),
            Section::Settings => self.view_settings(machine),
            Section::Hardware => self.view_hardware(machine),
            Section::Snapshots => self.view_snapshots(machine),
        };
        // Every section keeps the same margin all round. The Overview and Settings keep it inside,
        // so that their scrollbar runs in the margin and the bar of changes from edge to edge.
        let padding = match self.section {
            Section::Overview | Section::Settings | Section::Hardware | Section::Snapshots => 0,
            Section::Screen | Section::Log => spacing.space_m,
        };
        // The tabs at their own width right by the list's rule, and the tab bar's line under them,
        // 1 px of the accent text colour, drawn on to the window's edge.
        let tab_line = widget::container(widget::space::horizontal())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .class(cosmic::theme::Container::custom(|theme| cosmic::iced::widget::container::Style {
                background: Some(cosmic::iced::Background::Color(theme.cosmic().accent_text_color().into())),
                // Snapped as the tab bar's own line is, so that the two meet without a seam.
                snap: true,
                ..cosmic::iced::widget::container::Style::default()
            }));
        let content = widget::column::with_children(vec![
            widget::row::with_children(vec![
                widget::tab_bar::horizontal(&self.tabs)
                    .on_activate(Message::Tab)
                    .width(Length::Shrink)
                    .into(),
                tab_line.into(),
            ])
            .align_y(Alignment::End)
            .into(),
            widget::container(body)
                .padding(padding)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        ])
        .width(Length::Fill)
        .height(Length::Fill);
        widget::row::with_children(vec![list, sidebar::rule(), content.into()])
            .height(Length::Fill)
            .into()
    }

    /// The machines like the sidebar of Files: those without a group on top, then each group
    /// under its bold header.
    fn view_list(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(self.machines.len() * 2)
            .spacing(spacing.space_xxxs)
            .padding(sidebar::column_padding());
        for (group, members) in qvirt_lib::group::arrange(&self.machines) {
            if !group.is_empty() {
                column = column.push(sidebar::header(group.to_owned()));
            }
            for machine in members {
                column = column.push(sidebar::entry_with_detail(
                    names::machine_icon_handle(machine_icon(machine)),
                    machine.name.clone(),
                    summary(machine),
                    self.selected.as_ref() == Some(&machine.uuid),
                    Message::Select(machine.uuid.clone()),
                ));
            }
        }
        widget::scrollable(column)
            .height(Length::Fill)
            .width(Length::Fixed(sidebar::WIDTH))
            .into()
    }

    /// The strip under the title: a new machine, then what can be done to the selected one. The
    /// common actions carry their names while they fit, the rare ones are always icons with their
    /// names in tooltips; deleting stands apart at the right end. A window too narrow for the
    /// names has all of them as icons (`fit::Fit`), so that no button runs past its edge.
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
        let separator = || -> Element<'static, Message> {
            widget::container(widget::divider::vertical::default())
                .height(Length::Fixed(f32::from(spacing.space_s)))
                .into()
        };
        // The strip with the common actions named, or with them as icons too.
        let strip = |named: bool| -> Element<'static, Message> {
            let common = |icon, name, on_press| {
                if named { action(icon, name, on_press) } else { tool(icon, name, on_press) }
            };
            // The row libcosmic lays the strip's elements in: the same spacing and alignment.
            widget::row::with_children(vec![
                common("list-add-symbolic", fl!("new-machine"), self.manager.as_ref().map(|_| Message::New)),
                common("document-import-symbolic", fl!("import"), self.manager.as_ref().map(|_| Message::Import)),
                separator(),
                common("media-playback-start-symbolic", play_name.clone(), play.clone()),
                common(
                    "media-playback-pause-symbolic",
                    fl!("pause"),
                    when(&[State::Running], Message::Pause),
                ),
                common(
                    "document-save-symbolic",
                    fl!("save-state"),
                    when(&[State::Running, State::Paused], Message::SaveState),
                ),
                common(
                    "system-shutdown-symbolic",
                    fl!("shutdown"),
                    when(&[State::Running], Message::Shutdown),
                ),
                separator(),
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
                common(
                    "edit-delete-symbolic",
                    fl!("delete"),
                    when(&[State::Stopped, State::Saved], Message::Delete),
                ),
            ])
            .spacing(spacing.space_xxs)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
        };
        vec![crate::fit::Fit::new(strip(true), strip(false)).into()]
    }

    /// The Overview in two columns from the top: the machine's name and under it what the machine
    /// is on the left, scrolled; its screen and load on the right. The right column is not
    /// scrolled: the graphs take their width from `responsive`, and a `responsive` inside a
    /// `scrollable` leaves the whole window deaf to clicks. What to do with the machine is on the
    /// strip under the title; what to do with its screen, in the Screen section.
    #[allow(clippy::too_many_lines)] // three lists of what the machine is, line after line
    fn view_overview<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let Some((_, details)) = &self.details else {
            return widget::container(widget::text::body(fl!("loading")))
                .padding(spacing.space_m)
                .into();
        };
        let hardware = names::details_hardware(details);
        let mib = u64::from(details.memory_mib) * 1024 * 1024;
        // A BIOS machine has no UEFI code: it boots QEMU's SeaBIOS.
        let firmware_file = if details.firmware.is_empty() {
            "SeaBIOS".to_owned()
        } else {
            file_name(&details.firmware)
        };
        let mut system_lines = texts(vec![(fl!("field-os"), os_name(&details.os))]);
        // The guest's addresses, from its agent; a guest without one has no line.
        if let Some((_, guest)) = self.guest.info.as_ref().filter(|(of, guest)| *of == machine.uuid && !guest.addresses.is_empty()) {
            system_lines.extend(texts(vec![(fl!("field-addresses"), guest.addresses.join(", "))]));
        }
        let board = hardware.board != Board::Generic;
        system_lines.extend(texts(vec![
            (fl!("field-cpus"), details.cpus.to_string()),
            (fl!("field-memory-size"), qvirt_ui::units::size(mib)),
        ]));
        if board {
            // A board starts the kernel on its card and has no TPM.
            system_lines.extend(texts(vec![
                (fl!("field-board"), names::board(hardware.board).to_owned()),
                (fl!("field-firmware"), fl!("boot-from-card")),
            ]));
        } else {
            system_lines.push((fl!("field-firmware"), breaking(format!("{}, {firmware_file}", names::firmware(hardware.firmware)))));
            system_lines.extend(texts(vec![
                (fl!("field-machine-type"), format!("{} {}", details.arch, details.machine_type)),
                ("TPM 2.0".to_owned(), if details.tpm { fl!("on") } else { fl!("off") }),
            ]));
        }
        // An image changes here at once, as in a real drive, a running machine's too; a saved
        // machine keeps the ones it was saved with.
        let iso_free = !self.busy && matches!(machine.state(), Some(State::Stopped | State::Running | State::Paused));
        let mut storage_lines = Vec::new();
        if let Some(storage) = &self.storage {
            if storage.disks.is_empty() {
                storage_lines.extend(texts(vec![(fl!("field-disk-size"), fl!("no-disk"))]));
            }
            for (index, disk) in storage.disks.iter().enumerate() {
                let label = if storage.disks.len() > 1 {
                    fl!("device-disk-n", number = (index + 1).to_string())
                } else {
                    fl!("field-disk-size")
                };
                storage_lines.push((label, breaking(disk_line(disk))));
            }
            for (index, cd) in storage.cds.iter().enumerate() {
                let label = if storage.cds.len() > 1 {
                    fl!("device-cd-n", number = (index + 1).to_string())
                } else {
                    fl!("field-iso")
                };
                if cd.drivers {
                    storage_lines.extend(texts(vec![(label, drivers_text(self.drivers.as_ref()))]));
                    continue;
                }
                let iso = if cd.iso.is_empty() { fl!("no-iso") } else { file_name(&cd.iso) };
                let iso_line = widget::row::with_children(vec![
                    breaking(iso),
                    widget::row::with_children(vec![
                        line_tool("media-optical-symbolic", fl!("iso-choose"), iso_free.then_some(Message::ChooseIso(index))),
                        line_tool(
                            "media-eject-symbolic",
                            fl!("iso-eject"),
                            (iso_free && !cd.iso.is_empty()).then_some(Message::EjectIso(index)),
                        ),
                    ])
                    .into(),
                ])
                .spacing(spacing.space_xxs)
                .align_y(Alignment::Center);
                storage_lines.push((label, iso_line.into()));
            }
        }
        for line in text::folder_lines(self.folders.as_deref().unwrap_or_default()) {
            let mut value = widget::row::with_children(vec![breaking(line.value)])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center);
            if let Some(problem) = line.problem {
                value = value.push(widget::text::body(problem).class(warning_text()));
            }
            storage_lines.push((line.label, value.into()));
        }
        let groups = widget::column::with_children(vec![
            facts(fl!("group-system"), system_lines),
            facts(fl!("group-storage"), storage_lines),
            facts(
                fl!("group-devices"),
                texts({
                    let mut lines = Vec::new();
                    if let Some(cards) = &self.networks {
                        if cards.is_empty() {
                            lines.push((fl!("field-network"), names::network_mode(Mode::None)));
                        }
                        for (index, info) in cards.iter().enumerate() {
                            let label = if cards.len() > 1 {
                                fl!("field-network-n", number = (index + 1).to_string())
                            } else {
                                fl!("field-network")
                            };
                            lines.extend(network_lines(info, label, board));
                        }
                    }
                    if !board {
                        lines.extend([
                            (fl!("field-video"), names::video(hardware.video).to_owned()),
                            (fl!("field-usb"), names::usb(hardware.usb).to_owned()),
                        ]);
                    }
                    lines
                }),
            ),
        ])
        .spacing(spacing.space_m);
        // The details keep their natural width, so that no value is cut or broken; the screen and
        // the load take what is left, up to their own width, at the right end, and give way first.
        // In a low window the load keeps its height and the screen takes the rest, in the middle.
        let right = widget::column::with_children(vec![self.view_screen_small(machine), self.view_load(details)])
            .spacing(spacing.space_s)
            .padding([0, 0, spacing.space_m, 0])
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .max_width(SCREEN_WIDTH);
        let left = widget::column::with_children(vec![
            header(machine),
            // The scrollbar runs in the room before the right column, not over the lists. Shrink:
            // a Fill one in a shrinking column would be held to the header's width. Nothing in it
            // may fill either: a scrollable gives such a child all the room there is.
            widget::scrollable(widget::container(groups).padding([0, spacing.space_s, spacing.space_m, 0]))
                .width(Length::Shrink)
                .height(Length::Fill)
                .into(),
        ])
        .spacing(spacing.space_m)
        .width(Length::Shrink);
        let right = widget::container(right).width(Length::Fill).align_x(Alignment::End);
        widget::row::with_children(vec![left.into(), right.into()])
            .spacing(spacing.space_m)
            .padding([spacing.space_m, spacing.space_m, 0, spacing.space_m])
            .into()
    }

    /// The guest's screen at the top of the Overview's right column; a click opens the Screen
    /// section. A saved machine shows its screen as it was saved; without either, the words for
    /// why.
    fn view_screen_small<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let state = machine.state();
        let alive = state.is_some_and(State::alive);
        let frame = self
            .selected_console()
            .filter(|_| alive)
            .map(Console::layers)
            .filter(|layers| !layers.is_empty());
        let saved = self
            .screenshot
            .as_ref()
            .filter(|(of, _)| state == Some(State::Saved) && *of == machine.uuid)
            .map(|(_, handle)| vec![handle.clone()]);
        // The screen on black, as the guest draws it.
        let screen: Element<'a, Message> = if let Some(layers) = frame.or(saved) {
            widget::container(layered(
                layers
                    .into_iter()
                    .map(|handle| {
                        widget::image(handle)
                            .content_fit(ContentFit::Contain)
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into()
                    })
                    .collect(),
            ))
            .class(cosmic::theme::Container::custom(|_| cosmic::iced::widget::container::Style {
                background: Some(Color::BLACK.into()),
                ..cosmic::iced::widget::container::Style::default()
            }))
            .into()
        } else {
            let why = match state {
                Some(State::Saved) => fl!("machine-saved"),
                _ if alive => fl!("waiting-screen"),
                _ => fl!("machine-stopped"),
            };
            widget::container(widget::text::caption(why))
                .center(Length::Fill)
                .class(cosmic::theme::Container::List)
                .into()
        };
        // As wide as the column, which narrows with the window, or as high as the load leaves it, and
        // always 16:9.
        let button = widget::button::custom(screen)
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press_maybe(alive.then_some(Message::Section(Section::Screen)))
            .class(cosmic::theme::Button::Image);
        widget::aspect_ratio::aspect_ratio_container(button, SCREEN_WIDTH / SCREEN_HEIGHT)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// How busy the machine is: for the processor, memory and disk each the name, the last minute as
    /// a graph and the last second in words, on one line; in a column too narrow for that the graph
    /// takes a line of its own under the words. A stopped machine has empty graphs and no words, in
    /// as much room, so that nothing moves when it starts.
    // reason: a share of 0..=1 as a whole percent.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn view_load(&self, details: &qvirt_lib::MachineDetails) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let load = self.monitor.current.as_ref();
        let given = u64::from(details.memory_mib) * 1024 * 1024;
        let percent = load.map(|load| {
            let percent = (load.cpu * 100.0).round() as u32;
            fl!("percent", value = percent)
        });
        let memory = load.map(|load| {
            fl!(
                "memory-of",
                used = qvirt_ui::units::size(load.memory_bytes),
                total = qvirt_ui::units::size(given)
            )
        });
        let rates = load.map(|load| {
            (
                qvirt_ui::units::rate(load.disk_read_per_second),
                qvirt_ui::units::rate(load.disk_write_per_second),
            )
        });
        widget::responsive(move |size| {
            let one_line = size.width >= LOAD_LINE_WIDTH;
            // On one line a value wider than its room, in a wider font, breaks rather than runs over
            // the graph.
            let wrapping = if one_line { Wrapping::default() } else { Wrapping::None };
            let disk = match &rates {
                Some((read, write)) if one_line => {
                    vec![fl!("disk-rates", read = read.as_str(), write = write.as_str())]
                }
                Some((read, write)) => {
                    vec![fl!("disk-read", read = read.as_str()), fl!("disk-write", write = write.as_str())]
                }
                None if one_line => vec![String::new()],
                None => vec![String::new(), String::new()],
            };
            let loads = [
                (fl!("load-cpu"), vec![percent.clone().unwrap_or_default()]),
                (fl!("load-memory"), vec![memory.clone().unwrap_or_default()]),
                (fl!("load-disk"), disk),
            ];
            let lines = monitor::GRAPHS.iter().zip(loads).enumerate().map(|(i, (kind, (name, value)))| {
                let name = widget::text::body(name);
                let value = widget::column::with_children(
                    value
                        .into_iter()
                        .map(|line| widget::text::body(line).wrapping(wrapping).align_x(Alignment::End).into())
                        .collect::<Vec<_>>(),
                )
                .align_x(Alignment::End);
                if one_line {
                    widget::row::with_children(vec![
                        name.width(Length::Fixed(LOAD_NAME_WIDTH)).into(),
                        self.graph(*kind, i),
                        value.width(Length::Fixed(LOAD_VALUE_WIDTH)).into(),
                    ])
                    .spacing(spacing.space_s)
                    .align_y(Alignment::Center)
                    .into()
                } else {
                    widget::column::with_children(vec![
                        widget::row::with_children(vec![name.width(Length::Fill).into(), value.into()])
                            .spacing(spacing.space_xxs)
                            .into(),
                        self.graph(*kind, i),
                    ])
                    .spacing(spacing.space_xxxs)
                    .into()
                }
            });
            widget::column::with_children(lines.collect::<Vec<_>>()).spacing(spacing.space_xs).into()
        })
        .height(Length::Shrink)
        .into()
    }

    /// One graph of the load, as wide as the room it is given.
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
            // The disk's read and write as lines of their own, read solid and write dashed. One
            // cell, so no grid: a graph a line high has no room for one.
            .style(if kind == Kind::Disk {
                Style::Lines { cols: 1, rows: 1 }
            } else {
                Style::Curve { cols: 1, rows: 1 }
            })
            .into()
        })
        .height(Length::Fixed(GRAPH_HEIGHT))
        .into()
    }

    /// The Settings section: what the machine is rather than what it has, in four cards in two
    /// columns - the general, the clock and the guest agent on the left, the boot on the right;
    /// one under the other when the window is narrow. The devices are in the Hardware section.
    /// What the machine's state does not let change is text, with a line above saying why.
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
        let input = |value: &'a str, free: bool, on_input: fn(String) -> Message, width: f32| -> Element<'a, Message> {
            if free {
                widget::text_input("", value).on_input(on_input).width(Length::Fixed(width)).into()
            } else {
                widget::text::body(value).into()
            }
        };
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
        let on_hardware = hardware_free.then_some(Message::SettingsHardware as fn(_) -> _);
        let hardware = |part| fields::item(part, settings.hardware, on_hardware);
        let general = widget::settings::section()
            .title(fl!("group-general"))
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
            }));
        let general = general.add(widget::settings::item(fl!("field-os"), widget::text::body(os_name(&machine.os))));
        let board = settings.hardware.board;
        let boot = if board == Board::Generic {
            widget::settings::section()
                .title(fl!("group-boot"))
                .add(hardware(fields::Part::Firmware))
                .add(hardware(fields::Part::Hyperv))
        } else {
            fields::board_rows(board).title(fl!("group-boot"))
        };
        // The agent's switches change in any state: they are not hardware.
        let switch = |label: String, on: bool, message: fn(bool) -> Message| -> Element<'a, Message> {
            let control: Element<'a, Message> = if idle {
                widget::toggler(on).on_toggle(message).into()
            } else {
                widget::text::body(if on { fl!("on") } else { fl!("off") }).into()
            };
            widget::settings::item(label, control).into()
        };
        let clock = widget::settings::section()
            .title(fl!("group-clock"))
            .add(hardware(fields::Part::Clock))
            .add(switch(fl!("field-sync-time"), settings.agent.sync_time, Message::SettingsSyncTime));
        let boot_order = self.boot_order(settings, hardware_free);
        // What the guest agent said last; the Settings section asks it once when it opens.
        let agent_state = match self.guest.info.as_ref().filter(|(of, _)| *of == machine.uuid) {
            _ if !alive => fl!("agent-off"),
            Some((_, guest)) if guest.agent => fl!("agent-answers", host = guest.hostname.clone()),
            Some(_) => fl!("agent-silent"),
            None => fl!("agent-unknown"),
        };
        let agent = widget::settings::section()
            .title(fl!("group-agent"))
            .add(widget::settings::item(fl!("field-agent-state"), widget::text::body(agent_state)))
            .add(switch(fl!("field-agent-shutdown"), settings.agent.shutdown, Message::SettingsAgentShutdown));
        let column = |cards: Vec<Element<'a, Message>>| -> Element<'a, Message> {
            widget::column::with_children(cards)
                .spacing(spacing.space_m)
                .width(Length::Fill)
                .into()
        };
        let mut content = state_hint(alive, saved);
        content.push(
            widget::flex_row(vec![
                column(vec![general.into(), clock.into(), agent.into()]),
                column(if board == Board::Generic {
                    vec![boot.into(), boot_order.into(), widget::text::caption(fl!("settings-devices-hint")).into()]
                } else {
                    // A board starts its card and nothing else.
                    vec![boot.into(), widget::text::caption(fl!("settings-devices-hint")).into()]
                }),
            ])
            .min_item_width(SETTINGS_COLUMN)
            .column_spacing(spacing.space_m)
            .row_spacing(spacing.space_m)
            .width(Length::Fill)
            .into(),
        );
        let body = widget::scrollable(
            widget::column::with_children(content)
                .spacing(spacing.space_m)
                .padding(spacing.space_m),
        )
        .height(Length::Fill);
        with_changes_bar(settings, body.into())
    }

    /// The boot order of Settings: a row a device, first the ones the machine boots from in their
    /// order, then the rest; a switch for whether it boots and Up and Down for its place. It
    /// changes only while the machine is stopped.
    fn boot_order<'a>(&'a self, settings: &'a SettingsForm, free: bool) -> widget::settings::Section<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let rows = settings.boot_rows();
        let booting = rows.iter().filter(|(_, on)| *on).count();
        let mut section = widget::settings::section().title(fl!("group-boot-order"));
        for (place, (device, on)) in rows.into_iter().enumerate() {
            let shown = match device {
                BootDevice::Disk(index) => Device::Disk(index),
                BootDevice::Cd(index) => Device::Cd(index),
                BootDevice::Network(index) => Device::Network(index),
            };
            let check = widget::checkbox(on).on_toggle_maybe(free.then_some(move |on| Message::SettingsBoot(BootEdit::Boot(device, on))));
            let row = widget::row::with_children(vec![
                check.into(),
                widget::icon::from_name(device_icon(shown)).size(LINE_ICON).into(),
                widget::column::with_children(vec![
                    widget::text::body(device_name(shown, settings)).into(),
                    widget::text::caption(text::device_detail(settings, shown, self.drivers.as_ref())).into(),
                ])
                .width(Length::Fill)
                .into(),
                line_tool("go-up-symbolic", fl!("boot-up"), (free && on && place > 0).then_some(Message::SettingsBoot(BootEdit::Up(device)))),
                line_tool(
                    "go-down-symbolic",
                    fl!("boot-down"),
                    (free && on && place + 1 < booting).then_some(Message::SettingsBoot(BootEdit::Down(device))),
                ),
            ])
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);
            section = section.add(widget::container(row).padding([spacing.space_xxs, spacing.space_s]));
        }
        section
    }

    /// The Hardware section: the machine's devices as the fields have them in a list on the left,
    /// with Add and Remove under it, and the chosen device's fields on the right. It edits the
    /// same form as Settings and shares its bar of changes.
    #[allow(clippy::too_many_lines)] // the list, its menu and the details
    fn view_hardware<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let Some(settings) = self.settings.as_ref().filter(|settings| settings.uuid == machine.uuid) else {
            return widget::container(widget::text::body(fl!("loading"))).padding(spacing.space_m).into();
        };
        let state = machine.state();
        let alive = state.is_some_and(State::alive);
        let saved = state == Some(State::Saved);
        let idle = !settings.busy;
        let hardware_free = idle && !alive && !saved;
        let devices = settings.devices();
        let device = if devices.contains(&self.device) { self.device } else { Device::Memory };
        let rows: Vec<Element<'a, Message>> = devices
            .iter()
            .map(|each| {
                sidebar::entry_with_detail(
                    widget::icon::from_name(device_icon(*each)).handle(),
                    device_name(*each, settings),
                    text::device_detail(settings, *each, self.drivers.as_ref()),
                    *each == device,
                    Message::Device(*each),
                )
            })
            .collect();
        // Add offers what the machine lacks. The menu is hung by the button's top left corner: at the
        // bottom of the window it has no room below and opens upwards, its left edge at the button's,
        // so that it stays off the list of machines.
        let addable = settings.addable();
        let mut add = widget::popover(
            widget::button::standard(fl!("device-add"))
                .on_press_maybe((hardware_free && !addable.is_empty()).then_some(Message::DeviceMenu(!settings.device_menu))),
        )
        .position(widget::popover::Position::Point(Point::ORIGIN));
        if settings.device_menu && hardware_free {
            let items: Vec<Element<'a, Message>> = addable
                .iter()
                .map(|each| {
                    widget::button::custom(
                        widget::row::with_children(vec![
                            widget::icon::from_name(new_device_icon(*each)).size(LINE_ICON).into(),
                            widget::column::with_children(vec![
                                widget::text::body(new_device_name(*each)).into(),
                                widget::text::caption(new_device_hint(*each)).into(),
                            ])
                            .spacing(spacing.space_xxxs)
                            .into(),
                        ])
                        .spacing(spacing.space_xs)
                        .align_y(Alignment::Center),
                    )
                    .padding([spacing.space_xxs, spacing.space_s])
                    .width(Length::Fill)
                    .class(cosmic::theme::Button::MenuItem)
                    .on_press(Message::AddDevice(*each))
                    .into()
                })
                .collect();
            add = add
                .popup(
                    widget::container(widget::column::with_children(items))
                        .padding([spacing.space_xxs, 0])
                        .width(Length::Fixed(ADD_MENU_WIDTH))
                        .class(cosmic::theme::Container::Dropdown),
                )
                .on_close(Message::DeviceMenu(false));
        }
        let remove = widget::button::standard(fl!("device-remove"))
            .on_press_maybe((hardware_free && device.optional()).then_some(Message::RemoveDevice));
        let list = widget::column::with_children(vec![
            widget::scrollable(widget::column::with_children(rows).spacing(spacing.space_xxxs).padding(spacing.space_xs))
                .height(Length::Fill)
                .into(),
            widget::divider::horizontal::default().into(),
            widget::container(widget::row::with_children(vec![add.into(), remove.into()]).spacing(spacing.space_xs))
                .padding(spacing.space_xs)
                .into(),
        ])
        .width(Length::Fixed(DEVICE_LIST_WIDTH));
        let mut content = state_hint(alive, saved);
        content.extend(self.device_details(settings, device, hardware_free));
        let details = widget::scrollable(
            widget::column::with_children(content)
                .spacing(spacing.space_m)
                .padding(spacing.space_m),
        )
        .height(Length::Fill)
        .width(Length::Fill);
        let body = widget::row::with_children(vec![list.into(), sidebar::rule(), details.into()]).height(Length::Fill);
        with_changes_bar(settings, body.into())
    }


    /// The chosen device's fields: its name and line, then its cards. What the machine's state
    /// does not let change is text, as in Settings.
    #[allow(clippy::too_many_lines)] // one arm per device
    fn device_details<'a>(&'a self, settings: &'a SettingsForm, device: Device, stopped: bool) -> Vec<Element<'a, Message>> {
        let spacing = cosmic::theme::spacing();
        let idle = !settings.busy;
        let saved = self.selected_machine().and_then(MachineInfo::state) == Some(State::Saved);
        let iso_free = idle && !saved;
        let input = |value: &'a str, on_input: fn(String) -> Message| -> Element<'a, Message> {
            if stopped {
                widget::text_input("", value).on_input(on_input).width(Length::Fixed(120.0)).into()
            } else {
                widget::text::body(value).into()
            }
        };
        let on_hardware = stopped.then_some(Message::SettingsHardware as fn(_) -> _);
        let hardware = |part| fields::item(part, settings.hardware, on_hardware);
        let fixed_size = settings.hardware.board != Board::Generic;
        let head: Element<'a, Message> = widget::row::with_children(vec![
            widget::icon::from_name(device_icon(device)).size(32).into(),
            widget::column::with_children(vec![
                widget::text::title4(device_name(device, settings)).into(),
                widget::text::body(text::device_detail(settings, device, self.drivers.as_ref())).into(),
            ])
            .spacing(spacing.space_xxxs)
            .into(),
        ])
        .spacing(spacing.space_s)
        .align_y(Alignment::Center)
        .into();
        let card = |title: String| widget::settings::section().title(title);
        let cards: Vec<widget::settings::Section<'a, Message>> = match device {
            // A board's are the board's.
            Device::Memory => vec![card(device_name(device, settings)).add(widget::settings::item(
                fl!("field-memory"),
                if fixed_size { widget::text::body(settings.memory_mib.as_str()).into() } else { input(&settings.memory_mib, Message::SettingsMemory) },
            ))],
            Device::Cpus => vec![card(device_name(device, settings)).add(widget::settings::item(
                fl!("field-cpus"),
                if fixed_size { widget::text::body(settings.cpus.as_str()).into() } else { input(&settings.cpus, Message::SettingsCpus) },
            ))],
            Device::Disk(index) => disk_sections(settings, index, stopped),
            Device::Cd(index) => cd_sections(settings, index, stopped, iso_free, self.drivers.as_ref()),
            Device::Network(card) => network_sections(settings, card, stopped, idle, self.bridges.as_ref()),
            Device::Folder(index) => {
                let os = self.details.as_ref().map_or("", |(_, details)| details.os.as_str());
                folder_sections(settings, index, stopped, os, &self.guest_folders)
            }
            Device::Video => vec![card(device_name(device, settings)).add(hardware(fields::Part::Video))],
            Device::Usb => {
                let mut cards = vec![card(device_name(device, settings)).add(hardware(fields::Part::Usb))];
                if let Some(usb) = self.usb.get(&settings.uuid) {
                    cards.extend(usb_sections(&settings.uuid, usb, &self.machines));
                }
                cards
            }
            Device::Tpm => vec![card(device_name(device, settings)).add(widget::settings::item(
                fl!("field-tpm-kind"),
                widget::text::body(fl!("device-tpm-detail")),
            ))],
        };
        let mut details = vec![head];
        details.extend(cards.into_iter().map(Into::into));
        details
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
                // The screen's own tools sit under it, apart from the machine's buttons.
                let tools = widget::row::with_children(vec![
                    self.keyboard_hint(Target::Embedded),
                    self.lights(console, Target::Embedded),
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

    /// The machine's snapshots, the newest on top, each with its buttons; over them the button
    /// that takes one, and why it does not when it cannot.
    fn view_snapshots<'a>(&'a self, machine: &'a MachineInfo) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let Some(page) = self.snapshots_page() else {
            return widget::container(widget::text::body(fl!("loading"))).padding(spacing.space_m).into();
        };
        let idle = !self.busy;
        let progress = self.snapshot_progress.as_ref().filter(|(of, _)| *of == machine.uuid).map(|(_, text)| text.clone());
        let can_take = idle && page.can_take();
        let mut content: Vec<Element<'a, Message>> = vec![
            widget::row::with_children(vec![
                widget::text::body(progress.or(page.obstacle).unwrap_or_default()).width(Length::Fill).into(),
                widget::button::standard(fl!("snapshot-take")).on_press_maybe(can_take.then_some(Message::TakeSnapshot)).into(),
            ])
            .spacing(spacing.space_s)
            .align_y(Alignment::Center)
            .into(),
        ];
        content.extend(page.unfinished.map(|text| widget::text::body(text).class(warning_text()).into()));
        if page.lines.is_empty() {
            content.push(widget::text::body(fl!("snapshots-empty")).into());
        } else {
            let list = page.lines.into_iter().fold(widget::settings::section(), |list, line| {
                let restore = idle.then(|| Message::RestoreSnapshot(line.id.clone()));
                let delete = (idle && line.deletable).then_some(Message::DeleteSnapshot(line.id));
                list.add(
                    widget::settings::item::builder(line.name).description(line.text).control(
                        widget::row::with_children(vec![
                            widget::button::standard(fl!("snapshot-restore")).on_press_maybe(restore).into(),
                            tool("edit-delete-symbolic", fl!("delete"), delete),
                        ])
                        .spacing(spacing.space_xxs)
                        .align_y(Alignment::Center),
                    ),
                )
            });
            content.push(list.into());
        }
        widget::scrollable(widget::column::with_children(content).spacing(spacing.space_s).padding(spacing.space_m))
            .height(Length::Fill)
            .into()
    }

    /// The question about the selected machine's snapshots: the name of a new one, whether to
    /// take one before going back, or whether to delete one.
    fn view_snapshot_question<'a>(&'a self, question: &'a Question) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let snapshots = self.snapshots.as_ref();
        let ready = snapshots.is_some_and(|snapshots| question.request(snapshots).is_some());
        let mut dialog = widget::dialog().title(question.title());
        if let Some(body) = question.body(self.selected_machine().and_then(MachineInfo::state)) {
            dialog = dialog.body(body);
        }
        dialog = match question {
            Question::Take { name } => {
                let mut field = widget::column::with_capacity(2).spacing(spacing.space_xxs).push(
                    widget::text_input("", name.as_str())
                        .id(snapshot_name_id())
                        .on_input(Message::SnapshotName)
                        .on_submit(|_| Message::SnapshotConfirmed),
                );
                if let Some(problem) = snapshots.and_then(|snapshots| question.problem(snapshots)) {
                    field = field.push(widget::text::caption(problem));
                }
                dialog.control(field)
            }
            Question::Restore { first: Some(first), .. } => {
                dialog.control(widget::checkbox(*first).label(fl!("snapshot-restore-first")).on_toggle(Message::SnapshotFirst))
            }
            Question::Restore { .. } | Question::Delete { .. } => dialog,
        };
        let confirm = match question {
            Question::Delete { .. } => widget::button::destructive(question.confirm()),
            Question::Take { .. } | Question::Restore { .. } => widget::button::suggested(question.confirm()),
        };
        dialog
            .primary_action(confirm.on_press_maybe(ready.then_some(Message::SnapshotConfirmed)))
            .secondary_action(widget::button::standard(fl!("cancel")).on_press(Message::SnapshotCancelled))
            .into()
    }

    pub(crate) fn view_dialog(&self) -> Option<Element<'_, Message>> {
        // A daemon of another build answers nothing this window understands: the program starts
        // anew or ends.
        if let Some(outdated) = self.outdated {
            let body = match outdated {
                crate::Outdated::Window => fl!("outdated-window"),
                crate::Outdated::Daemon => fl!("outdated-daemon"),
            };
            return Some(
                widget::dialog()
                    .title(fl!("outdated-title"))
                    .body(body)
                    .primary_action(widget::button::suggested(fl!("restart")).on_press(Message::Restart))
                    .secondary_action(widget::button::standard(fl!("close")).on_press(Message::Quit))
                    .into(),
            );
        }
        if let Some(error) = &self.error {
            return Some(widget::alert(fl!("error-title"), Message::DismissError).body(error.as_str()).into());
        }
        if let Some((_, text)) = &self.folders_lost {
            return Some(widget::alert(fl!("folder-lost-title"), Message::DismissLost).body(text.as_str()).into());
        }
        if let Some(question) = &self.snapshot_question {
            return Some(self.view_snapshot_question(question));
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
        let iso = form.iso.as_ref().or(form.image.as_ref()).map_or_else(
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
                fl!("field-image"),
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
                fl!("field-arch"),
                widget::dropdown(&form.platform_labels, form.platform_index(), Message::FormPlatform),
            ))
            .add(widget::settings::item(
                fl!("field-os"),
                widget::dropdown(&form.os_labels, form.template_index(), Message::FormOs)
                    .icons(Cow::Borrowed(form.os_icons())),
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
            // A board's memory and processors are the board's.
            let fixed = |label: String, value: &'a str| widget::settings::item(label, widget::text::body(value));
            let (memory, cpus) = if form.board() {
                (fixed(fl!("field-memory"), &form.memory_mib), fixed(fl!("field-cpus"), &form.cpus))
            } else {
                (field(fl!("field-memory"), &form.memory_mib, Message::FormMemory), field(fl!("field-cpus"), &form.cpus, Message::FormCpus))
            };
            content.push(
                widget::settings::section()
                    .add(memory)
                    .add(cpus)
                    .add(field(fl!("field-disk"), &form.disk_gib, Message::FormDisk))
                    .into(),
            );
            content.push(fields::rows(hardware, Some(Message::FormHardware)).into());
        } else {
            // What the template gives, so the basic mode hides nothing it decides.
            let template = form.template;
            content.push(
                widget::column::with_children(vec![
                    widget::text::caption(fl!(
                        "template-summary",
                        memory = qvirt_ui::units::size(u64::from(template.memory_mib) * 1024 * 1024),
                        cpus = template.cpus,
                        disk = qvirt_ui::units::size(u64::from(template.disk_gib) * 1024 * 1024 * 1024)
                    ))
                    .into(),
                    widget::text::caption(names::hardware(template.hardware)).into(),
                ])
                .spacing(spacing.space_xxxs)
                .into(),
            );
        }
        let buttons = widget::row::with_children(vec![
            widget::button::text(if form.expert { fl!("basic-mode") } else { fl!("expert-mode") })
                .on_press_maybe((!form.busy).then_some(Message::FormExpert))
                .into(),
            widget::space::horizontal().into(),
            widget::button::standard(fl!("cancel"))
                .on_press(Message::Window(id, WindowAction::Close))
                .into(),
            widget::button::suggested(fl!("create"))
                .on_press_maybe((!form.busy && form.request().is_some()).then_some(Message::FormSubmit))
                .into(),
        ])
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
        let mut body: Vec<Element<'a, Message>> =
            vec![widget::scrollable(widget::column::with_children(content).spacing(spacing.space_s)).height(Length::Fill).into()];
        // Why "Створити" is gray and the daemon's refusal: over the buttons, where they are seen
        // however far the fields are scrolled.
        body.extend(form.obstacle().map(|obstacle| widget::text::body(obstacle).width(Length::Fill).into()));
        body.extend(form.error.as_deref().map(|error| widget::text::body(error).width(Length::Fill).into()));
        body.push(buttons.into());
        let body = widget::column::with_children(body)
        .spacing(spacing.space_s)
        .padding(spacing.space_m)
        .height(Length::Fill);
        let window = if form.expert { CREATE_EXPERT_WINDOW } else { CREATE_WINDOW };
        window.view(&self.core, id, fl!("create-title"), move |action| Message::Window(id, action), body)
    }

    /// The "Import from VirtualBox" dialog: the name, the group and whether the disks are
    /// copied, what comes along, a name and its value a line, and the notes on what does not.
    pub(crate) fn view_import<'a>(&'a self, id: window::Id, form: &'a qvirt_ui::import::ImportForm) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let free = !form.busy;
        let input = |value: &'a str, on_input: fn(String) -> Message| -> Element<'a, Message> {
            let field = widget::text_input("", value).width(Length::Fixed(260.0));
            if free { field.on_input(on_input).into() } else { field.into() }
        };
        let mut choices = widget::settings::section()
            .title(form.file_name())
            .add(widget::settings::item(fl!("field-name"), input(&form.name, Message::ImportName)))
            .add(widget::settings::item(fl!("field-group"), input(&form.group, Message::ImportGroup)));
        // An appliance's disks are always copied.
        if form.can_link() {
            choices = choices.add(widget::settings::item(
                fl!("import-link"),
                widget::toggler(form.link).on_toggle_maybe(free.then_some(Message::ImportLink as fn(bool) -> Message)),
            ));
        }
        let copy_total = fl!("import-copy-total", size = qvirt_ui::units::size(form.copy_size()));
        let summary = form
            .lines()
            .into_iter()
            .fold(widget::settings::section(), |section, (label, value)| section.add(widget::settings::item(label, widget::text::body(value))));
        let mut content: Vec<Element<'a, Message>> = vec![
            choices.into(),
            widget::text::caption(if !form.can_link() {
                copy_total
            } else if form.link {
                fl!("import-link-hint")
            } else {
                format!("{copy_total} {}", fl!("import-link-hint"))
            })
            .into(),
            summary.into(),
        ];
        let notes = form.notes();
        if !notes.is_empty() {
            let mut list = vec![widget::text::heading(fl!("import-notes")).into()];
            list.extend(notes.into_iter().map(|note| widget::text::body(format!("- {note}")).into()));
            content.push(widget::column::with_children(list).spacing(spacing.space_xxs).into());
        }
        let buttons = widget::row::with_children(vec![
            widget::space::horizontal().into(),
            widget::button::standard(fl!("cancel")).on_press(Message::Window(id, WindowAction::Close)).into(),
            widget::button::suggested(fl!("import-confirm"))
                .on_press_maybe((free && form.options().is_some()).then_some(Message::ImportSubmit))
                .into(),
        ])
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
        // The scrollbar runs in the room on the right, not over the text; the daemon's refusal
        // stands over the buttons, where it is seen however far the list is scrolled.
        let mut body = vec![
            widget::scrollable(
                widget::container(widget::column::with_children(content).spacing(spacing.space_s)).padding([0, spacing.space_s, 0, 0]),
            )
            .height(Length::Fill)
            .into(),
        ];
        if form.busy {
            // A bar of the copy once the daemon says how far it is; a busy one before, and with
            // `link`, where nothing is copied.
            let bar: Element<'a, Message> = match form.fraction() {
                Some(fraction) => widget::progress_bar::determinate_linear(fraction).width(Length::Fill).into(),
                None => widget::progress_bar::indeterminate_linear().width(Length::Fill).into(),
            };
            body.push(widget::column::with_children(vec![bar, widget::text::caption(form.progress_text()).into()]).spacing(spacing.space_xxs).into());
        } else if let Some(error) = &form.error {
            body.push(widget::text::body(error.as_str()).into());
        }
        body.push(buttons.into());
        let body = widget::column::with_children(body)
        .spacing(spacing.space_s)
        .padding(spacing.space_m)
        .height(Length::Fill);
        IMPORT_WINDOW.view(&self.core, id, fl!("import-title"), move |action| Message::Window(id, action), body)
    }

    pub(crate) fn view_console_window<'a>(
        &'a self,
        id: window::Id,
        console: &'a Console,
    ) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let screen = Target::Window(id);
        // As under the embedded screen: who has the keyboard, then the lights of the devices.
        let status = widget::row::with_children(vec![self.keyboard_hint(screen), self.lights(console, screen)])
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center)
            .padding([spacing.space_xxs, spacing.space_xs]);
        CONSOLE_WINDOW.view(
            &self.core,
            id,
            console.name.as_str(),
            move |action| Message::Window(id, action),
            widget::column::with_children(vec![
                self.screen_menu_bar(id, console),
                frame(console, screen),
                status.into(),
            ]),
        )
    }
}

impl App {
    /// Who has the keyboard, the machine of `screen` or the host, and how to change it.
    fn keyboard_hint(&self, screen: Target) -> Element<'static, Message> {
        let hint = if self.keyboard == Some(screen) { fl!("screen-hint-captured") } else { fl!("screen-hint-click") };
        widget::text::caption(hint).width(Length::Fill).into()
    }

    /// The lights of the machine's devices, `qvirt_ui::lights`: the icon in the text colour when
    /// idle, in the colour of accent text, which stands out on a dark theme too, while the device
    /// is busy; its name in a tooltip. The right button on the network's opens the menu of the
    /// cables.
    fn lights(&self, console: &Console, screen: Target) -> Element<'static, Message> {
        use cosmic::widget::menu;
        use qvirt_ui::screen_menu;
        let spacing = cosmic::theme::spacing();
        let cards = match screen {
            Target::Embedded => self.networks.as_deref().unwrap_or_default(),
            Target::Window(_) => &console.networks,
        };
        let cables: Vec<bool> = cards.iter().map(|card| card.link).collect();
        let known = self.machines.iter().any(|machine| machine.uuid == console.uuid && machine.state().is_some());
        let lights = qvirt_ui::lights::lights(&console.devices, &cables).into_iter().map(|light| -> Element<'static, Message> {
            let mut icon = widget::icon::from_name(light.icon).size(LINE_ICON).icon();
            if light.busy {
                icon = icon.class(cosmic::theme::Svg::custom(|theme| widget::svg::Style {
                    color: Some(theme.cosmic().accent_text_color().into()),
                }));
            }
            let named = widget::tooltip(icon, widget::text::body(light.name), widget::tooltip::Position::Top);
            if light.cables {
                let items = menu_items(screen, screen_menu::cables(&cables, known && !self.busy));
                let named = widget::context_menu(named, Some(menu::items(&std::collections::HashMap::new(), items)))
                    .on_open(Message::LightMenu(screen, true))
                    .on_close(Message::LightMenu(screen, false));
                MenuKeys::new(named, console.light_menu, move |key| Message::MenuKey(screen, key)).into()
            } else {
                named.into()
            }
        });
        widget::row::with_children(lights)
            .spacing(spacing.space_xxs)
            .align_y(Alignment::Center)
            .into()
    }

    /// The menu bar of a screen's own window: `qvirt_ui::screen_menu`'s menus for its machine.
    fn screen_menu_bar<'a>(&'a self, id: window::Id, console: &'a Console) -> Element<'a, Message> {
        use cosmic::widget::menu::{self, ItemHeight, ItemWidth};
        use qvirt_ui::screen_menu::{Fit, ScreenMenu};
        let state = self.machines.iter().find(|machine| machine.uuid == console.uuid).and_then(MachineInfo::state);
        let fit = match (console.fit_supported, console.fit) {
            (false, _) => Fit::Unsupported,
            (true, true) => Fit::On,
            (true, false) => Fit::Off,
        };
        let cables: Vec<bool> = console.networks.iter().map(|card| card.link).collect();
        let usb = self.usb.get(&console.uuid);
        let menus = ScreenMenu { state, busy: self.busy, fullscreen: console.fullscreen, fit, cds: &console.cds, cables: &cables, usb }.menus();
        let no_keys = std::collections::HashMap::new();
        let roots = menus
            .into_iter()
            .map(|each| {
                // A title without a message would be drawn as a disabled button.
                let title = menu::root(each.title).on_press(Message::MenuRoot);
                menu::Tree::with_children(Element::from(title), menu::items(&no_keys, menu_items(Target::Window(id), each.items)))
            })
            .collect();
        let bar = menu::bar(roots)
            .item_height(ItemHeight::Dynamic(20))
            .item_width(ItemWidth::Uniform(400))
            .spacing(cosmic::theme::spacing().space_xxxs.into());
        widget::container(MenuKeys::new(bar, true, move |key| Message::MenuKey(Target::Window(id), key)))
        .padding([0, cosmic::theme::spacing().space_xxs])
        .into()
    }
}

/// An item of a screen's menu: where the screen is and what to do.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MenuAct(Target, qvirt_ui::screen_menu::Action);

impl cosmic::widget::menu::Action for MenuAct {
    type Message = Message;

    fn message(&self) -> Message {
        match self.0 {
            Target::Embedded => Message::EmbeddedMenu(self.1),
            Target::Window(id) => Message::ScreenMenu(id, self.1),
        }
    }
}

/// `qvirt_ui::screen_menu`'s items as libcosmic's.
fn menu_items(screen: Target, items: Vec<qvirt_ui::screen_menu::Item>) -> Vec<cosmic::widget::menu::Item<MenuAct, String>> {
    use cosmic::widget::menu::{Entry, Item};
    use qvirt_ui::screen_menu::Item as Of;
    items
        .into_iter()
        .map(|item| match item {
            Of::Button { label, action, enabled } => Item::Entry(Entry::new(label, MenuAct(screen, action)).enabled(enabled)),
            Of::Check { label, action, checked, enabled } => {
                Item::Entry(Entry::new(label, MenuAct(screen, action)).checked(checked).enabled(enabled))
            }
            Of::Divider => Item::Divider,
            Of::Folder { label, items } => Item::Folder(label, menu_items(screen, items)),
        })
        .collect()
}

/// Where a screen is drawn, which decides the messages its pointer and its menus send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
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

    fn outside(self) -> Message {
        match self {
            Self::Embedded => Message::ScreenOutside,
            Self::Window(id) => Message::PointerOutside(id),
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
    let Some((_, width, height)) = &console.image else {
        return centered(vec![widget::text::body(fl!("waiting-screen")).into()]);
    };
    let (layers, width, height) = (console.layers(), *width, *height);
    widget::responsive(move |size| {
        // The area the guest's screen may take, when it follows the window.
        console.area.set((size.width, size.height));
        // reason: frame sizes of a few thousand pixels are exact in f32.
        #[allow(clippy::cast_precision_loss)]
        let (width, height) = (width as f32, height as f32);
        let scale = (size.width / width).min(size.height / height);
        let image = layered(
            layers
                .iter()
                .map(|handle| {
                    widget::image(handle.clone())
                        .width(width * scale)
                        .height(height * scale)
                        .content_fit(ContentFit::Fill)
                        .into()
                })
                .collect(),
        );
        // No `on_enter`: the move that brings the pointer in would publish only it and not the
        // position, and a click right after would land where the guest's pointer was before.
        // A move over the picture says the pointer is inside.
        let area = widget::mouse_area(image)
            .on_press(Message::Capture(target))
            .on_move(move |point| target.pointer(Point::new(point.x / scale, point.y / scale)))
            .on_exit(target.outside())
            .on_scroll(move |delta| target.scroll(delta));
        widget::container(area).center(Length::Fill).into()
    })
    .into()
}

/// Pictures one over the other, the first under the rest and giving the size: a guest's frame
/// over the one before it (`Console::layers`).
fn layered(layers: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    cosmic::iced::widget::Stack::with_children(layers).into()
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


/// A button of the strip under the title with its icon and name; `None` greys it out.
fn action(icon: &'static str, name: String, on_press: Option<Message>) -> Element<'static, Message> {
    widget::button::text(name)
        .leading_icon(widget::icon::from_name(icon).handle())
        .on_press_maybe(on_press)
        // The icon buttons' colours: a name in the ink of the strip, not in the accent.
        .class(cosmic::theme::Button::Icon)
        .into()
}

/// An icon button of the strip under the title, its name in a tooltip; `None` greys it out. An
/// icon the theme has not gives the button its name instead, as a text button of the strip.
fn tool(icon: &'static str, name: String, on_press: Option<Message>) -> Element<'static, Message> {
    if !names::has_icon(icon) {
        return widget::button::text(name).on_press_maybe(on_press).class(cosmic::theme::Button::Icon).into();
    }
    widget::tooltip(
        widget::button::icon(widget::icon::from_name(icon))
            .on_press_maybe(on_press)
            .padding(8),
        widget::text::body(name),
        widget::tooltip::Position::Bottom,
    )
    .into()
}

/// The network card's cards in the Hardware section: the adapter (`nic`, the card's model row,
/// then the MAC address, the cable and the recording), what it is plugged into, and for NAT the
/// port forwards. The model, the mode, the addresses, the internal network, the tunnel and the
/// MAC address change with the machine stopped (`stopped`); the forwards, the cable and the
/// recording whenever nothing waits (`idle`), on a running machine at once on Apply. No network
/// is the card removed, so the mode list holds the three modes with a card.
#[allow(clippy::too_many_lines)] // three cards, field after field
fn network_sections<'a>(
    settings: &'a SettingsForm,
    card: usize,
    stopped: bool,
    idle: bool,
    bridges: Option<&qvirt_lib::bridge::Bridges>,
) -> Vec<widget::settings::Section<'a, Message>> {
    let spacing = cosmic::theme::spacing();
    let Some(fields) = settings.networks.get(card) else {
        return Vec::new();
    };
    let edit = move |edit: NetworkEdit| Message::SettingsNetwork(card, edit);
    // A text field, or the value as text where it cannot change now.
    let field = move |value: &String, free: bool, placeholder: String, width: f32, make: fn(String) -> NetworkEdit| -> Element<'static, Message> {
        if free {
            widget::text_input(placeholder, value.clone())
                .on_input(move |text| Message::SettingsNetwork(card, make(text)))
                .width(Length::Fixed(width))
                .into()
        } else {
            widget::text::body(value.clone()).into()
        }
    };
    let switch = move |label: String, on: bool, make: fn(bool) -> NetworkEdit| {
        let control: Element<'_, Message> = if idle {
            widget::toggler(on).on_toggle(move |on| Message::SettingsNetwork(card, make(on))).into()
        } else {
            widget::text::body(if on { fl!("on") } else { fl!("off") }).into()
        };
        widget::settings::item(label, control)
    };
    let nic: Element<'_, Message> = if settings.hardware.board != Board::Generic {
        widget::text::body(names::BOARD_NIC).into()
    } else if stopped {
        widget::dropdown(
            names::list(Nic::ALL, names::nic),
            Nic::ALL.iter().position(|nic| *nic == fields.nic),
            move |index| Message::SettingsNetwork(card, NetworkEdit::Nic(index)),
        )
        .into()
    } else {
        widget::text::body(names::nic(fields.nic)).into()
    };
    let mut adapter = widget::settings::section()
        .title(fl!("group-adapter"))
        .add(widget::settings::item(fl!("field-nic"), nic))
        .add(widget::settings::item(
            fl!("field-mac"),
            field(&fields.mac, stopped, network::default_mac_for(&settings.uuid, card), 160.0, NetworkEdit::Mac),
        ))
        .add(switch(fl!("field-link"), fields.link, NetworkEdit::Link))
        .add(switch(fl!("field-capture"), fields.capture, NetworkEdit::Capture));
    if fields.capture {
        adapter = adapter.add(widget::settings::item(
            fl!("field-capture-file"),
            widget::text::caption(settings.capture_files.get(card).cloned().unwrap_or_default()),
        ));
    }
    // The modes with a card, the bridge after NAT as VirtualBox lists them; an edit names the
    // mode by its place in `Mode::ALL`.
    let with_card = [Mode::Nat, Mode::Bridge, Mode::Internal, Mode::Tunnel];
    let modes: Vec<String> = with_card.iter().map(|mode| names::network_mode(*mode)).collect();
    let mode: Element<'_, Message> = if stopped {
        widget::dropdown(modes, with_card.iter().position(|mode| *mode == fields.mode), move |index| {
            let all = with_card.get(index).and_then(|mode| Mode::ALL.iter().position(|each| each == mode)).unwrap_or(0);
            Message::SettingsNetwork(card, NetworkEdit::Mode(all))
        })
        .into()
    } else {
        widget::text::body(names::network_mode(fields.mode)).into()
    };
    let mut connection = widget::settings::section()
        .title(fl!("group-connection"))
        .add(widget::settings::item(fl!("field-network-mode"), mode));
    let mut cards = Vec::new();
    match fields.mode {
        Mode::Nat => {
            connection = connection.add(widget::settings::item(
                fl!("field-nat-net"),
                field(&fields.nat_net, stopped, network::DEFAULT_NAT_NET.to_owned(), 160.0, NetworkEdit::NatNet),
            ));
            let mut forwards = widget::settings::section().title(fl!("field-forwards")).add(widget::settings::item(
                fl!("forward-list"),
                widget::button::standard(fl!("forward-add")).on_press_maybe(idle.then(|| edit(NetworkEdit::AddForward))),
            ));
            for (index, row) in fields.forwards.iter().enumerate() {
                let protocols = vec!["TCP", "UDP"];
                let protocol: Element<'_, Message> = if idle {
                    widget::dropdown(protocols, Some(usize::from(row.udp)), move |protocol| {
                        Message::SettingsNetwork(card, NetworkEdit::ForwardProtocol(index, protocol))
                    })
                    .into()
                } else {
                    widget::text::body(if row.udp { "UDP" } else { "TCP" }).into()
                };
                // One width for TCP and UDP, so the fields of every rule stand in columns.
                let protocol = widget::container(protocol).width(Length::Fixed(FORWARD_PROTOCOL_WIDTH));
                let text = |value: &String, placeholder: String, width: f32, make: fn(usize, String) -> NetworkEdit| -> Element<'static, Message> {
                    if idle {
                        widget::text_input(placeholder, value.clone())
                            .on_input(move |text| Message::SettingsNetwork(card, make(index, text)))
                            .width(Length::Fixed(width))
                            .into()
                    } else {
                        widget::text::body(value.clone()).into()
                    }
                };
                forwards = forwards.add(widget::settings::item_row(vec![
                    protocol.into(),
                    text(&row.host_addr, "127.0.0.1".to_owned(), 110.0, NetworkEdit::ForwardAddr),
                    text(&row.host_port, fl!("forward-host-port"), 72.0, NetworkEdit::ForwardHostPort),
                    widget::text::body("->").into(),
                    text(&row.guest_port, fl!("forward-guest-port"), 72.0, NetworkEdit::ForwardGuestPort),
                    widget::space::horizontal().width(Length::Fill).into(),
                    widget::tooltip(
                        widget::button::icon(widget::icon::from_name("edit-delete-symbolic"))
                            .padding(spacing.space_xxxs)
                            .on_press_maybe(idle.then(|| edit(NetworkEdit::RemoveForward(index)))),
                        widget::text::body(fl!("forward-remove")),
                        widget::tooltip::Position::Bottom,
                    )
                    .into(),
                ]));
            }
            cards.push(adapter);
            cards.push(connection);
            cards.push(forwards);
            return cards;
        }
        Mode::Internal => {
            connection = connection.add(widget::settings::item(
                fl!("field-internal"),
                field(&fields.internal, stopped, String::new(), 160.0, NetworkEdit::Internal),
            ));
        }
        Mode::Bridge => {
            let choice = qvirt_ui::bridges::choice(bridges, &fields.bridge);
            let control: Element<'_, Message> = if stopped && !choice.names.is_empty() {
                let names = choice.names.clone();
                widget::dropdown(choice.names.clone(), choice.selected, move |index| {
                    edit(NetworkEdit::Bridge(names.get(index).cloned().unwrap_or_default()))
                })
                .into()
            } else {
                widget::text::body(fields.bridge.clone()).into()
            };
            connection = connection.add(widget::settings::item::builder(fl!("field-bridge")).description(fl!("bridge-wifi-hint")).control(control));
            if let Some(problem) = choice.problem {
                connection = connection.add(widget::settings::item_row(vec![widget::text::caption(problem).width(Length::Fill).into()]));
            }
            if choice.help {
                connection = connection.add(widget::settings::item_row(vec![
                    widget::space::horizontal().width(Length::Fill).into(),
                    widget::button::link(fl!("bridge-help")).on_press(Message::BridgeHelp).into(),
                ]));
            }
        }
        Mode::Tunnel => {
            connection = connection
                .add(widget::settings::item(
                    fl!("field-tunnel-port"),
                    field(&fields.tunnel_port, stopped, String::new(), 100.0, NetworkEdit::TunnelPort),
                ))
                .add(widget::settings::item(
                    fl!("field-tunnel-remote"),
                    field(&fields.tunnel_remote, stopped, "HOST:PORT".to_owned(), 160.0, NetworkEdit::TunnelRemote),
                ));
        }
        Mode::None => {}
    }
    cards.push(adapter);
    cards.push(connection);
    cards
}

/// The line over a form that says why some of its fields are text.
fn state_hint<'a>(alive: bool, saved: bool) -> Vec<Element<'a, Message>> {
    if alive {
        vec![widget::text::body(fl!("settings-hint-running")).into()]
    } else if saved {
        vec![widget::text::body(fl!("settings-hint-saved")).into()]
    } else {
        Vec::new()
    }
}

/// A form section's body with, from the first change until they are applied or cancelled, the bar
/// of changes under it: what is wrong with them, or that they wait. Settings and Hardware share it.
fn with_changes_bar<'a>(settings: &'a SettingsForm, body: Element<'a, Message>) -> Element<'a, Message> {
    let spacing = cosmic::theme::spacing();
    let idle = !settings.busy;
    let mut page = vec![body];
    if settings.dirty() || settings.busy {
        let changes = settings.changes();
        let text = match changes {
            Err(Invalid::Shrink) => fl!("settings-disk-shrink"),
            Err(Invalid::Group) => fl!("settings-group-bad"),
            Err(Invalid::Conflict(conflict)) => names::conflict(conflict),
            Err(Invalid::Network) => fl!("settings-network-bad"),
            Err(Invalid::Storage) => fl!("settings-storage-bad"),
            Err(Invalid::Folder) => fl!("settings-folder-bad"),
            Err(Invalid::Boot) => fl!("settings-boot-bad"),
            Err(Invalid::Number) | Ok(_) => fl!("settings-unsaved"),
        };
        let can_apply = idle && changes.is_ok_and(|changes| changes != qvirt_lib::MachineChanges::default());
        page.push(widget::divider::horizontal::default().into());
        page.push(
            widget::container(
                widget::row::with_children(vec![
                    widget::text::body(text).width(Length::Fill).into(),
                    widget::button::standard(fl!("cancel"))
                        .on_press_maybe(idle.then_some(Message::SettingsReset))
                        .into(),
                    widget::button::suggested(fl!("apply"))
                        .on_press_maybe(can_apply.then_some(Message::SettingsApply))
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center),
            )
            .padding([spacing.space_s, spacing.space_m])
            .width(Length::Fill)
            .class(cosmic::theme::Container::Primary)
            .into(),
        );
    }
    widget::column::with_children(page).into()
}







/// A disk's cards in the Hardware section: its medium - the file, the format, the size and
/// what it takes on the host - and how it is connected - the bus and whether the guest may
/// write it. The size changes for a disk to be made and for one that grows; read-only is for a
/// virtio disk.
fn disk_sections(settings: &SettingsForm, index: usize, stopped: bool) -> Vec<widget::settings::Section<'_, Message>> {
    let Some(disk) = settings.disks.get(index) else {
        return Vec::new();
    };
    let file = if disk.file.is_empty() { fl!("disk-file-new") } else { disk.file.clone() };
    let format = disk.format.map_or_else(|| fl!("format-unknown"), |format| names::disk_format(format).to_owned());
    let size: Element<'_, Message> = if stopped && disk.sized() {
        widget::text_input("", disk.size_gib.clone())
            .on_input(move |text| Message::SettingsDisk(index, DiskEdit::Size(text)))
            .width(Length::Fixed(120.0))
            .into()
    } else if disk.size > 0 {
        widget::text::body(qvirt_ui::units::size(disk.size)).into()
    } else {
        widget::text::body(fl!("unknown")).into()
    };
    let mut medium = widget::settings::section()
        .title(fl!("group-medium"))
        .add(widget::settings::item(fl!("field-disk-file"), widget::text::caption(file)))
        .add(widget::settings::item(fl!("field-disk-format"), widget::text::body(format)))
        .add(widget::settings::item(fl!("field-disk"), size));
    if !disk.new {
        let used = if disk.used > 0 { qvirt_ui::units::size(disk.used) } else { fl!("unknown") };
        medium = medium.add(widget::settings::item(fl!("field-disk-used"), widget::text::body(used)));
    }
    let choices = settings.bus_choices(index);
    let bus: Element<'_, Message> = if stopped {
        let position = choices.iter().position(|bus| *bus == disk.bus);
        let names = names::list(&choices, names::disk_bus);
        widget::dropdown(names, position, move |picked| Message::SettingsDisk(index, DiskEdit::Bus(choices[picked]))).into()
    } else {
        widget::text::body(names::disk_bus(disk.bus)).into()
    };
    let read_only: Element<'_, Message> = if stopped && disk.bus == DiskBus::Virtio {
        widget::toggler(disk.read_only).on_toggle(move |on| Message::SettingsDisk(index, DiskEdit::ReadOnly(on))).into()
    } else {
        widget::text::body(if disk.read_only { fl!("on") } else { fl!("off") }).into()
    };
    let connection = widget::settings::section()
        .title(fl!("group-connection"))
        .add(widget::settings::item(fl!("field-disk-bus"), bus))
        .add(widget::settings::item(fl!("field-read-only"), read_only));
    vec![medium, connection]
}

/// A CD drive's cards in the Hardware section: the image in it, with Choose and Eject, or the
/// drivers image of the drivers drive and the switch that makes the drive one; the controller
/// it is on.
fn cd_sections<'a>(
    settings: &'a SettingsForm,
    index: usize,
    stopped: bool,
    iso_free: bool,
    drivers: Option<&qvirt_lib::DriversStatus>,
) -> Vec<widget::settings::Section<'a, Message>> {
    let spacing = cosmic::theme::spacing();
    let Some(cd) = settings.cds.get(index) else {
        return Vec::new();
    };
    let mut medium = widget::settings::section().title(fl!("group-medium"));
    if cd.drivers {
        medium = medium.add(widget::settings::item(fl!("field-drivers-image"), widget::text::body(drivers_text(drivers))));
    } else {
        let iso = cd.iso.as_ref().map_or_else(
            || fl!("no-iso"),
            |iso| iso.file_name().unwrap_or(iso.as_os_str()).to_string_lossy().into_owned(),
        );
        medium = medium.add(widget::settings::item(
            fl!("field-iso"),
            // The file's name above its two buttons: in one row they do not fit a column.
            widget::column::with_children(vec![
                widget::text::body(iso).into(),
                widget::row::with_children(vec![
                    widget::button::standard(fl!("choose-iso"))
                        .on_press_maybe(iso_free.then_some(Message::SettingsChooseIso(index)))
                        .into(),
                    widget::button::standard(fl!("eject"))
                        .on_press_maybe((iso_free && cd.iso.is_some()).then_some(Message::SettingsCd(index, CdEdit::Iso(None))))
                        .into(),
                ])
                .spacing(spacing.space_xs)
                .into(),
            ])
            .spacing(spacing.space_xxs)
            .align_x(Alignment::End),
        ));
    }
    let switch: Element<'a, Message> = if stopped {
        widget::toggler(cd.drivers).on_toggle(move |on| Message::SettingsCd(index, CdEdit::Drivers(on))).into()
    } else {
        widget::text::body(if cd.drivers { fl!("on") } else { fl!("off") }).into()
    };
    medium = medium.add(widget::settings::item(fl!("field-drivers"), switch));
    let controller = storage::controller(&settings.effective_hardware());
    let connection = widget::settings::section()
        .title(fl!("group-connection"))
        .add(widget::settings::item(fl!("field-disk-bus"), widget::text::body(names::cd_bus(controller))));
    vec![medium, connection]
}


/// A shared folder's cards in the Hardware section: the directory, its name in the guest,
/// read-only and how it stands; then for a Windows guest its drive there and the button that makes
/// it one, for another that mounts it by a command, the command, the line of `/etc/fstab` and who
/// in the guest may write it.
fn folder_sections<'a>(settings: &'a SettingsForm, index: usize, stopped: bool, os: &str, guest: &Watch) -> Vec<widget::settings::Section<'a, Message>> {
    let spacing = cosmic::theme::spacing();
    let Some(folder) = settings.folders.get(index) else {
        return Vec::new();
    };
    // The path above its button, as the image of a CD drive.
    let mut path = widget::column::with_children(vec![widget::text::body(folder.path.as_str()).into()])
        .spacing(spacing.space_xxs)
        .align_x(Alignment::End);
    if stopped {
        path = path.push(widget::button::standard(fl!("choose-iso")).on_press(Message::SettingsChooseFolder(index)));
    }
    let name: Element<'a, Message> = if stopped {
        widget::text_input("", folder.tag.as_str())
            .on_input(move |text| Message::SettingsFolder(index, FolderEdit::Tag(text)))
            .width(Length::Fixed(160.0))
            .into()
    } else {
        widget::text::body(folder.tag.as_str()).into()
    };
    let read_only: Element<'a, Message> = if stopped {
        widget::toggler(folder.read_only).on_toggle(move |on| Message::SettingsFolder(index, FolderEdit::ReadOnly(on))).into()
    } else {
        widget::text::body(if folder.read_only { fl!("on") } else { fl!("off") }).into()
    };
    let state = settings.folder_state(index);
    let mut standing = widget::text::caption(text::folder_state(state)).width(Length::Fill);
    if text::folder_problem(state).is_some() {
        standing = standing.class(warning_text());
    }
    let shared = widget::settings::section()
        .title(fl!("group-folder"))
        .add(widget::settings::item(fl!("field-folder-path"), path))
        .add(widget::settings::item(fl!("field-folder-name"), name))
        .add(widget::settings::item(fl!("field-read-only"), read_only))
        .add(widget::settings::item_row(vec![
            widget::column::with_children(vec![widget::text::body(fl!("field-folder-state")).into(), standing.into()])
                .spacing(spacing.space_xxxs)
                .width(Length::Fill)
                .into(),
        ]));
    if guest.is_windows(os) {
        return vec![shared, windows_section(text::windows_folder(guest.answer(), &folder.tag))];
    }
    let commands = text::folder_commands(os, &folder.tag);
    if commands.is_empty() {
        return vec![shared];
    }
    let guest = commands.into_iter().fold(widget::settings::section().title(fl!("group-folder-guest")), |section, (label, command)| {
        section.add(widget::settings::item_row(vec![
            widget::column::with_children(vec![
                widget::text::body(label).into(),
                widget::text::monotext(command.clone()).width(Length::Fill).into(),
            ])
            .spacing(spacing.space_xxxs)
            .width(Length::Fill)
            .into(),
            line_tool("edit-copy-symbolic", fl!("copy"), Some(Message::Copy(command))),
        ]))
    });
    // Root and uid 1000 are a Linux guest's too.
    let access = widget::text::caption(text::folder_access(folder.read_only)).width(Length::Fill);
    vec![shared, guest.add(widget::settings::item_row(vec![access.into()]))]
}

/// How a shared folder stands in a Windows guest, the button that connects them all, and `WinFsp`,
/// which it installs there: its author, licence and page, as its licence asks.
fn windows_section<'a>(folder: text::WindowsFolder) -> widget::settings::Section<'a, Message> {
    let spacing = cosmic::theme::spacing();
    let mut line = widget::text::caption(folder.line).width(Length::Fill);
    if folder.problem {
        line = line.class(warning_text());
    }
    let lines = |lines: Vec<Element<'a, Message>>| widget::column::with_children(lines).spacing(spacing.space_xxxs).width(Length::Fill);
    widget::settings::section()
        .title(fl!("group-folder-windows"))
        .add(widget::settings::item_row(vec![
            lines(vec![widget::text::body(fl!("field-folder-state")).into(), line.into()]).into(),
            widget::button::standard(fl!("folders-connect"))
                .on_press_maybe(folder.connect.then_some(Message::ConnectFolders))
                .into(),
        ]))
        .add(widget::settings::item_row(vec![widget::text::caption(fl!("folders-connect-hint")).width(Length::Fill).into()]))
        .add(widget::settings::item_row(vec![
            lines(vec![
                widget::text::caption(fl!("winfsp-installs", license = WINFSP_LICENSE)).width(Length::Fill).into(),
                widget::text::caption(WINFSP_NOTICE).width(Length::Fill).into(),
                widget::button::link(WINFSP_LINK).padding(0).on_press(Message::WinFspPage).into(),
            ])
            .into(),
        ]))
}

/// The USB devices of the host the machine is given, and those it can be given.
fn usb_sections<'a>(uuid: &str, usb: &qvirt_ui::usb::Devices, machines: &[MachineInfo]) -> [widget::settings::Section<'a, Message>; 2] {
    let line = |line: qvirt_ui::usb::Line, button: String| {
        let mut texts = vec![widget::text::body(line.name).into(), widget::text::caption(line.place).into()];
        if !line.detail.is_empty() {
            let detail = widget::text::caption(line.detail);
            texts.push(if line.warning { detail.class(warning_text()) } else { detail }.into());
        }
        widget::settings::item_row(vec![
            widget::column::with_children(texts).spacing(cosmic::theme::spacing().space_xxxs).width(Length::Fill).into(),
            widget::button::standard(button)
                .on_press_maybe(line.request.map(|request| Message::ChangeUsb(uuid.to_owned(), request)))
                .into(),
        ])
    };
    let caption = |text: String| widget::settings::item_row(vec![widget::text::caption(text).width(Length::Fill).into()]);
    let given = usb.given();
    let hint = if given.is_empty() { fl!("usb-given-none") } else { fl!("usb-given-hint") };
    let given = given
        .into_iter()
        .fold(widget::settings::section().title(fl!("group-usb-given")), |section, each| section.add(line(each, fl!("device-remove"))))
        .add(caption(hint));
    let mut offered = widget::settings::section().title(fl!("group-usb-offered"));
    let devices = usb.offered(machines);
    if usb.full() {
        offered = offered.add(caption(fl!("usb-full")));
    } else if devices.is_empty() {
        offered = offered.add(caption(fl!("usb-none")));
    }
    let offered = devices.into_iter().fold(offered, |section, each| section.add(line(each, fl!("usb-connect"))));
    [given, offered]
}

/// The colour of words about something wrong that the user can put right.
fn warning_text() -> cosmic::theme::Text {
    cosmic::theme::Text::Custom(|theme| cosmic::iced::widget::text::Style {
        color: Some(theme.cosmic().warning_text_color().into()),
        ..Default::default()
    })
}

/// A small icon button at the end of a line of `facts`, its name in a tooltip; `None` greys it
/// out. It is as tall as the line. An icon the theme has not gives it its name instead.
fn line_tool(icon: &'static str, name: String, on_press: Option<Message>) -> Element<'static, Message> {
    if !names::has_icon(icon) {
        return widget::button::text(name).on_press_maybe(on_press).class(cosmic::theme::Button::Icon).into();
    }
    widget::tooltip(
        widget::button::icon(widget::icon::from_name(icon))
            .on_press_maybe(on_press)
            .padding(cosmic::theme::spacing().space_xxxs),
        widget::text::body(name),
        widget::tooltip::Position::Bottom,
    )
    .into()
}

/// The machine's own icon, its system's logo unless the user chose another.
pub(crate) fn machine_icon(machine: &MachineInfo) -> &str {
    if machine.icon.is_empty() {
        qvirt_lib::icons::FALLBACK
    } else {
        &machine.icon
    }
}


/// The head of the Overview: the machine's icon, its name and under it its state and system.
fn header(machine: &MachineInfo) -> Element<'_, Message> {
    let spacing = cosmic::theme::spacing();
    widget::row::with_children(vec![
        widget::icon(names::machine_icon_handle(machine_icon(machine))).size(48).into(),
        widget::column::with_children(vec![
            widget::text::title3(machine.name.as_str()).into(),
            widget::text::body(summary(machine)).into(),
        ])
        .spacing(spacing.space_xxxs)
        .into(),
    ])
    .spacing(spacing.space_s)
    .align_y(Alignment::Center)
    .into()
}


/// A titled list of what the machine is: a name and its value a line, the names in a column of
/// their own. A line is at least as tall as a [`line_tool`], so a line with buttons stands
/// like the others.
fn facts(title: String, lines: Vec<(String, Element<'static, Message>)>) -> Element<'static, Message> {
    let spacing = cosmic::theme::spacing();
    let height = f32::from(LINE_ICON + 2 * spacing.space_xxxs);
    let mut column = widget::column::with_capacity(lines.len() + 1)
        .push(widget::container(widget::text::heading(title)).padding([0, 0, spacing.space_xxxs, 0]));
    for (name, value) in lines {
        let name = widget::row::with_children(vec![
            widget::space::vertical().height(Length::Fixed(height)).into(),
            widget::text::body(name).into(),
        ])
        .align_y(Alignment::Center)
        .width(Length::Fixed(KEY_WIDTH));
        column = column.push(
            widget::row::with_children(vec![name.into(), value])
                .spacing(spacing.space_s)
                .align_y(Alignment::Center),
        );
    }
    column.into()
}

/// A value of `facts` with a file's name or a path in it, which may be of any length: it breaks
/// rather than push the screen out.
fn breaking(value: String) -> Element<'static, Message> {
    widget::container(widget::text::body(value).wrapping(Wrapping::WordOrGlyph)).max_width(VALUE_WIDTH).into()
}

/// Lines of `facts` whose values are words.
fn texts(lines: Vec<(String, String)>) -> Vec<(String, Element<'static, Message>)> {
    lines
        .into_iter()
        .map(|(name, value)| (name, widget::text::body(value).into()))
        .collect()
}

