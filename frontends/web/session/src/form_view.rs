// SPDX-License-Identifier: GPL-3.0-only

//! The Settings and the Hardware section, as the windows have them: cards of rows, a row the name of
//! a field and its control. A control names its field in `data-edit`; a field that cannot change
//! now is words, with a line above saying why.

use qvirt_lib::hardware::{Board, Clock, DiskBus, Firmware, Nic, Usb, Video};
use qvirt_lib::network::{self, Mode};
use qvirt_lib::windows::{WINFSP_LICENSE, WINFSP_LINK, WINFSP_NOTICE};
use qvirt_lib::{MachineChanges, MachineInfo, State, icons, storage};
use qvirt_ui::sections::Section;
use qvirt_ui::settings::{Device, Invalid, NetworkFields, SettingsForm};
use qvirt_ui::usb::{Devices, Line, Request};
use qvirt_ui::{bridges, fl, names, text, units};
use qvirt_web_text::Text;

use crate::form::{MODES, booting, device_id};
use crate::html::Html;
use crate::model::Model;
use crate::pick::is_kept;
use crate::store::Store;
use crate::store_view::{choice, uploads};
use crate::view::{machine_icon, symbol};

/// How wide a text field is, by its class.
pub const WIDE: &str = "wide";
pub const NUMBER: &str = "number";
const PORT: &str = "port";

fn on_off(on: bool) -> String {
    if on { fl!("on") } else { fl!("off") }
}

fn card(html: &mut Html, title: &str, rows: impl FnOnce(&mut Html)) {
    html.tag("section", &[("class", "card")], |html| {
        html.words("h2", &[], title);
        html.tag("div", &[("class", "rows")], rows);
    });
}

/// A row of the field `field`: its name, a line under it saying more, and what `control` draws.
pub fn row(html: &mut Html, element: &'static str, field: &str, name: &str, more: Option<&str>, control: impl FnOnce(&mut Html)) {
    html.tag(element, &[("class", "row"), ("id", &format!("row-{}", field.replace('/', "-")))], |html| {
        html.tag("span", &[("class", "about")], |html| {
            html.words("span", &[], name);
            if let Some(more) = more {
                html.words("span", &[("class", "quiet")], more);
            }
        });
        control(html);
    });
}

pub fn words(html: &mut Html, field: &str, name: &str, value: &str) {
    row(html, "div", field, name, None, |html| {
        html.words("span", &[("class", "value")], value);
    });
}

pub fn input(html: &mut Html, field: &str, name: &str, value: &str, hint: &str, width: &str) {
    let keys = if width == WIDE { "text" } else { "numeric" };
    html.void(
        "input",
        &[("type", "text"), ("class", width), ("data-edit", field), ("value", value), ("placeholder", hint), ("aria-label", name), ("inputmode", keys), ("autocomplete", "off"), ("spellcheck", "false")],
    );
}

/// The controls of the form: each is words when its field cannot change now.
struct Fields<'a> {
    model: &'a Model,
    form: &'a SettingsForm,
}

impl Fields<'_> {
    fn text(&self, html: &mut Html, field: &str, name: &str, value: &str, hint: &str, width: &str) {
        if self.model.open(field) {
            row(html, "label", field, name, None, |html| input(html, field, name, value, hint, width));
        } else {
            words(html, field, name, value);
        }
    }

    fn switch(&self, html: &mut Html, field: &str, name: &str, on: bool) {
        if !self.model.open(field) {
            words(html, field, name, &on_off(on));
            return;
        }
        row(html, "label", field, name, None, |html| {
            let mut attributes = vec![("type", "checkbox"), ("role", "switch"), ("data-edit", field)];
            if on {
                attributes.push(("checked", ""));
            }
            html.void("input", &attributes);
        });
    }

    /// A choice among `options`, each what is sent and its words.
    fn choice(&self, html: &mut Html, field: &str, name: &str, more: Option<&str>, options: &[(String, String)], chosen: Option<usize>) {
        if !self.model.open(field) || options.is_empty() {
            row(html, "div", field, name, more, |html| {
                html.words("span", &[("class", "value")], chosen.and_then(|chosen| options.get(chosen)).map_or("", |(_, words)| words));
            });
            return;
        }
        row(html, "label", field, name, more, |html| {
            select(html, field, name, options, chosen);
        });
    }

    /// A choice among `all`, sent as the place in it.
    fn among<T: Copy + PartialEq>(&self, html: &mut Html, field: &str, name: &str, all: &[T], chosen: T, words: impl Fn(T) -> String) {
        self.choice(html, field, name, None, &places(all.iter().map(|each| words(*each))), all.iter().position(|each| *each == chosen));
    }
}

pub fn places(names: impl Iterator<Item = String>) -> Vec<(String, String)> {
    names.enumerate().map(|(place, name)| (place.to_string(), name)).collect()
}

pub fn select(html: &mut Html, field: &str, name: &str, options: &[(String, String)], chosen: Option<usize>) {
    html.tag("select", &[("data-edit", field), ("aria-label", name)], |html| {
        for (place, (value, words)) in options.iter().enumerate() {
            // An empty value is one too: without the attribute it would be the words.
            let mut attributes = vec![("value", value.as_str())];
            if Some(place) == chosen {
                attributes.push(("selected", ""));
            }
            html.words("option", &attributes, words);
        }
    });
}

/// A small button that changes `field`.
fn tool(html: &mut Html, field: &str, value: &str, icon: &str, name: &str, on: bool) {
    let mut attributes = vec![("class", "flat"), ("data-act", "edit"), ("data-arg", field), ("data-value", value), ("title", name), ("aria-label", name)];
    if !on {
        attributes.push(("disabled", ""));
    }
    html.tag("button", &attributes, |html| symbol(html, icon));
}

/// A device's icon, its name and its line.
fn device_lines(html: &mut Html, model: &Model, form: &SettingsForm, device: Device) {
    symbol(html, text::device_icon(device).trim_end_matches("-symbolic"));
    html.tag("span", &[("class", "about")], |html| {
        html.words("span", &[("class", "line")], &text::device_name(device, form));
        html.words("span", &[("class", "line quiet")], &text::device_detail(form, device, model.drivers.as_ref()));
    });
}

/// Why some of the fields are words, for a machine that runs or has a saved state.
fn hint(html: &mut Html, machine: &MachineInfo) {
    let words = match machine.state() {
        Some(state) if state.alive() => fl!("settings-hint-running"),
        Some(State::Saved) => fl!("settings-hint-saved"),
        _ => return,
    };
    html.words("p", &[("class", "hint")], &words);
}

/// The Settings: that the machine exists, not what it has.
pub fn settings(html: &mut Html, model: &Model, machine: &MachineInfo, form: &SettingsForm) {
    let fields = Fields { model, form };
    let board = form.hardware.board;
    html.tag("div", &[("class", "sheet"), ("id", &format!("settings-{}", form.uuid))], |html| {
        hint(html, machine);
        html.tag("div", &[("class", "columns")], |html| {
            html.tag("div", &[], |html| {
                card(html, &fl!("group-general"), |html| general(html, &fields, machine));
                card(html, &fl!("group-clock"), |html| {
                    fields.among(html, "clock", &fl!("field-clock"), Clock::ALL, form.hardware.clock, names::clock);
                    fields.switch(html, "sync-time", &fl!("field-sync-time"), form.agent.sync_time);
                });
                card(html, &fl!("group-agent"), |html| {
                    words(html, "agent-state", &fl!("field-agent-state"), &agent(model, machine));
                    fields.switch(html, "agent-shutdown", &fl!("field-agent-shutdown"), form.agent.shutdown);
                });
            });
            html.tag("div", &[], |html| {
                card(html, &fl!("group-boot"), |html| {
                    if board == Board::Generic {
                        fields.among(html, "firmware", &fl!("field-firmware"), Firmware::ALL, form.hardware.firmware, |firmware| names::firmware(firmware).to_owned());
                        fields.switch(html, "hyperv", &fl!("field-hyperv"), form.hardware.hyperv);
                    } else {
                        words(html, "board", &fl!("field-board"), names::board(board));
                        words(html, "firmware", &fl!("field-firmware"), &fl!("boot-from-card"));
                    }
                });
                // A board starts its card and nothing else.
                if board == Board::Generic {
                    card(html, &fl!("group-boot-order"), |html| boot_order(html, model, form));
                }
                html.words("p", &[], &fl!("settings-devices-hint"));
            });
        });
    });
}

fn general(html: &mut Html, fields: &Fields, machine: &MachineInfo) {
    let (form, name) = (fields.form, fl!("field-name"));
    if fields.model.open("name") {
        row(html, "div", "name", &name, None, |html| {
            let icon = fl!("field-icon");
            html.tag("button", &[("class", "flat"), ("popovertarget", "icons"), ("title", &icon), ("aria-label", &icon)], |html| machine_icon(html, &form.icon, "24"));
            input(html, "name", &name, &form.name, "", WIDE);
        });
        // A region of its own: it is long and changes with the icon alone.
        html.tag("div", &[("id", "icons"), ("class", "popup"), ("popover", "auto"), ("data-own", "")], |_| {});
    } else {
        words(html, "name", &name, &form.name);
    }
    fields.text(html, "group", &fl!("field-group"), &form.group, &fl!("no-group"), WIDE);
    words(html, "os", &fl!("field-os"), &text::os_name(&machine.os));
}

/// Every icon the machine may wear, by group.
pub fn icon_choice(html: &mut Html, model: &Model, _: &Text) {
    let Some(form) = model.form().filter(|_| model.section == Section::Settings) else { return };
    for group in icons::Group::ALL {
        html.words("h2", &[], &names::icon_group(group));
        html.tag("div", &[("class", "icons")], |html| {
            for icon in icons::ICONS.iter().filter(|icon| icon.group == group) {
                let (name, worn) = (names::icon_name(icon.name), if icon.name == form.icon { "true" } else { "false" });
                html.tag(
                    "button",
                    &[("class", "flat"), ("data-act", "edit"), ("data-arg", "icon"), ("data-value", icon.name), ("title", &name), ("aria-label", &name), ("aria-pressed", worn), ("popovertarget", "icons"), ("popovertargetaction", "hide")],
                    |html| machine_icon(html, icon.name, "24"),
                );
            }
        });
    }
}

fn agent(model: &Model, machine: &MachineInfo) -> String {
    match model.guest() {
        _ if !machine.state().is_some_and(State::alive) => fl!("agent-off"),
        Some(guest) if guest.agent => fl!("agent-answers", host = guest.hostname.clone()),
        Some(_) => fl!("agent-silent"),
        None => fl!("agent-unknown"),
    }
}

/// The devices the machine boots from in their order, then the rest.
fn boot_order(html: &mut Html, model: &Model, form: &SettingsForm) {
    let rows = form.boot_rows();
    let boots = rows.iter().filter(|(_, on)| *on).count();
    for (place, (device, on)) in rows.into_iter().enumerate() {
        let device = booting(device);
        let field = format!("boot/{}", device_id(device));
        let free = model.open(&field);
        html.tag("div", &[("class", "row"), ("id", &format!("row-{}", field.replace('/', "-")))], |html| {
            html.tag("label", &[("class", "device")], |html| {
                let mut attributes = vec![("type", "checkbox"), ("data-edit", field.as_str())];
                attributes.extend(on.then_some(("checked", "")));
                attributes.extend((!free).then_some(("disabled", "")));
                html.void("input", &attributes);
                device_lines(html, model, form, device);
            });
            tool(html, &field, "up", "go-up", &fl!("boot-up"), free && on && place > 0);
            tool(html, &field, "down", "go-down", &fl!("boot-down"), free && on && place + 1 < boots);
        });
    }
}

/// The Hardware: the machine's devices on the left, the chosen one's fields on the right.
pub fn hardware(html: &mut Html, model: &Model, page: &Text, machine: &MachineInfo, form: &SettingsForm) {
    let shown = model.device();
    html.tag("div", &[("class", "hardware")], |html| {
        html.tag("div", &[("class", "devices")], |html| {
            html.tag("div", &[("class", "list")], |html| {
                for device in form.devices() {
                    let id = device_id(device);
                    let mut attributes = vec![("class", "flat device"), ("id", ""), ("data-act", "device"), ("data-arg", id.as_str())];
                    let element = format!("device-{id}");
                    attributes[1].1 = &element;
                    attributes.extend((device == shown).then_some(("aria-current", "true")));
                    html.tag("button", &attributes, |html| device_lines(html, model, form, device));
                }
            });
            add_and_remove(html, model, shown);
        });
        html.tag("div", &[("class", "sheet"), ("id", &format!("{}-{}", device_id(shown), form.uuid))], |html| {
            hint(html, machine);
            html.tag("div", &[("class", "head")], |html| {
                symbol(html, text::device_icon(shown).trim_end_matches("-symbolic"));
                html.tag("div", &[], |html| {
                    html.words("h1", &[], &text::device_name(shown, form));
                    html.words("p", &[], &text::device_detail(form, shown, model.drivers.as_ref()));
                });
            });
            device_cards(html, &Fields { model, form }, page, machine, shown);
        });
    });
}

fn add_and_remove(html: &mut Html, model: &Model, shown: Device) {
    let (free, addable) = (model.takes_devices(), model.addable());
    html.tag("div", &[("class", "buttons")], |html| {
        let mut attributes = vec![("popovertarget", "add")];
        attributes.extend((!free || addable.is_empty()).then_some(("disabled", "")));
        html.words("button", &attributes, &fl!("device-add"));
        let id = device_id(shown);
        let mut attributes = vec![("data-act", "device-remove"), ("data-arg", id.as_str())];
        attributes.extend((!free || !shown.optional()).then_some(("disabled", "")));
        html.words("button", &attributes, &fl!("device-remove"));
    });
    html.tag("div", &[("id", "add"), ("class", "popup"), ("popover", "auto")], |html| {
        for (device, id) in addable {
            html.tag("button", &[("class", "flat device"), ("data-act", "device-add"), ("data-arg", id), ("popovertarget", "add"), ("popovertargetaction", "hide")], |html| {
                symbol(html, text::new_device_icon(device).trim_end_matches("-symbolic"));
                html.tag("span", &[("class", "about")], |html| {
                    html.words("span", &[], &text::new_device_name(device));
                    html.words("span", &[("class", "quiet")], &text::new_device_hint(device));
                });
            });
        }
    });
}

fn device_cards(html: &mut Html, fields: &Fields, page: &Text, machine: &MachineInfo, device: Device) {
    let form = fields.form;
    let title = text::device_name(device, form);
    match device {
        Device::Memory | Device::Cpus => card(html, &title, |html| {
            let (field, name, value) = if device == Device::Memory { ("memory", fl!("field-memory"), &form.memory_mib) } else { ("cpus", fl!("field-cpus"), &form.cpus) };
            // A board's are the board's.
            if form.hardware.board == Board::Generic {
                fields.text(html, field, &name, value, "", NUMBER);
            } else {
                words(html, field, &name, value);
            }
        }),
        Device::Disk(index) => disk(html, fields, index),
        Device::Cd(index) => drive(html, fields, page, index),
        Device::Network(index) => network_card(html, fields, index),
        Device::Folder(index) => folder(html, fields, page, machine, index),
        Device::Video => card(html, &title, |html| {
            let names = places(Video::ALL.iter().map(|video| names::video(*video).to_owned()));
            let chosen = Video::ALL.iter().position(|video| *video == form.hardware.video);
            fields.choice(html, "video", &fl!("field-video"), Some(&fl!("video-fit-hint")), &names, chosen);
        }),
        Device::Usb => {
            card(html, &title, |html| {
                fields.among(html, "usb", &fl!("field-usb"), Usb::ALL, form.hardware.usb, |usb| names::usb(usb).to_owned());
            });
            if let Some(devices) = fields.model.usb() {
                usb_devices(html, fields.model, page, &machine.uuid, devices);
            }
        }
        Device::Tpm => card(html, &title, |html| words(html, "tpm", &fl!("field-tpm-kind"), &fl!("device-tpm-detail"))),
    }
}

/// What the page sends to have `request` done for the machine `uuid`: what to do, and to what.
pub fn usb_command(uuid: &str, request: &Request) -> (&'static str, String) {
    match request {
        Request::Attach { port } => ("usb-attach", format!("{uuid}/{port}")),
        Request::Detach { port, id } => ("usb-detach", format!("{uuid}/{port}/{id}")),
    }
}

/// The USB devices of the host the machine is given, and those it can be given. What is chosen is
/// done at once: it is no change of the form.
fn usb_devices(html: &mut Html, model: &Model, page: &Text, uuid: &str, devices: &Devices) {
    let line = |html: &mut Html, list: &str, line: &Line, button: &str| {
        // One that is chosen moves to the other list, and the focus with it. By its id its button
        // does not become the one of the next device meanwhile.
        let device = format!("{}, {}", line.name, line.place);
        let id = format!("{list}-{}", line.place.replace(' ', "-"));
        html.tag("div", &[("class", "row"), ("id", &id), ("role", "group"), ("aria-label", &device), ("tabindex", "-1"), ("data-line", &line.place)], |html| {
            html.tag("span", &[("class", "about")], |html| {
                html.words("span", &[], &line.name);
                html.words("span", &[("class", "quiet")], &line.place);
                if !line.detail.is_empty() {
                    html.words("span", &[("class", if line.warning { "warning" } else { "quiet" })], &line.detail);
                }
            });
            let name = format!("{button}: {device}");
            let command = line.request.as_ref().map(|request| usb_command(uuid, request));
            let attributes = match &command {
                Some((act, arg)) => vec![("aria-label", name.as_str()), ("data-act", *act), ("data-arg", arg.as_str())],
                None => vec![("aria-label", name.as_str()), ("disabled", "")],
            };
            html.words("button", &attributes, button);
        });
    };
    let hint = |html: &mut Html, words: &str| {
        html.words("p", &[("class", "row")], words);
    };
    let given = devices.given();
    card(html, &fl!("group-usb-given"), |html| {
        for each in &given {
            line(html, "given", each, &fl!("device-remove"));
        }
        hint(html, &if given.is_empty() { fl!("usb-given-none") } else { fl!("usb-given-hint") });
    });
    let offered = devices.offered(model.machines.as_deref().unwrap_or_default());
    card(html, &fl!("group-usb-offered"), |html| {
        if devices.full() {
            hint(html, &fl!("usb-full"));
        } else if offered.is_empty() {
            hint(html, &fl!("usb-none"));
        }
        for each in &offered {
            line(html, "offered", each, &fl!("usb-connect"));
        }
        // Whoever has a browser on another computer looks for the ports of that one.
        hint(html, &page.usb_ports(&model.account.host));
    });
}

/// A disk: the medium - its file, format, size and what it takes - and the connection.
fn disk(html: &mut Html, fields: &Fields, index: usize) {
    let Some(disk) = fields.form.disks.get(index) else { return };
    let field = |name: &str| format!("{}/{name}", device_id(Device::Disk(index)));
    card(html, &fl!("group-medium"), |html| {
        words(html, &field("file"), &fl!("field-disk-file"), &if disk.file.is_empty() { fl!("disk-file-new") } else { disk.file.clone() });
        words(html, &field("format"), &fl!("field-disk-format"), &disk.format.map_or_else(|| fl!("format-unknown"), |format| names::disk_format(format).to_owned()));
        let known = |bytes: u64| if bytes > 0 { units::size(bytes) } else { fl!("unknown") };
        if disk.sized() && fields.model.open(&field("size")) {
            fields.text(html, &field("size"), &fl!("field-disk"), &disk.size_gib, "", NUMBER);
        } else {
            words(html, &field("size"), &fl!("field-disk"), &known(disk.size));
        }
        if !disk.new {
            words(html, &field("used"), &fl!("field-disk-used"), &known(disk.used));
        }
    });
    card(html, &fl!("group-connection"), |html| {
        fields.among(html, &field("bus"), &fl!("field-disk-bus"), &fields.form.bus_choices(index), disk.bus, |bus| names::disk_bus(bus).to_owned());
        if disk.bus == DiskBus::Virtio {
            fields.switch(html, &field("read-only"), &fl!("field-read-only"), disk.read_only);
        } else {
            words(html, &field("read-only"), &fl!("field-read-only"), &on_off(disk.read_only));
        }
    });
}

/// A CD drive: the image in it, or the drivers image, and the controller it is on.
fn drive(html: &mut Html, fields: &Fields, page: &Text, index: usize) {
    let Some(cd) = fields.form.cds.get(index) else { return };
    let field = |name: &str| format!("{}/{name}", device_id(Device::Cd(index)));
    card(html, &fl!("group-medium"), |html| {
        if cd.drivers {
            words(html, &field("image"), &fl!("field-drivers-image"), &text::drivers_text(fields.model.drivers.as_ref()));
        } else {
            let images = fields.model.images();
            let chosen = cd.iso.as_ref().map_or(Some(0), |iso| images.iter().position(|image| image == iso).map(|place| place + 1));
            let options: Vec<(String, String)> = std::iter::once((String::new(), fl!("no-iso")))
                .chain(images.iter().map(|image| (image.to_string_lossy().into_owned(), text::file_name(&image.to_string_lossy()))))
                .collect();
            let (name, field) = (fl!("field-iso"), field("iso"));
            if fields.model.open(&field) {
                choice(html, fields.model, page, &field, &name, &options, chosen, &format!("{}/{field}", fields.form.uuid));
            } else {
                fields.choice(html, &field, &name, None, &options, chosen);
            }
        }
        fields.switch(html, &field("drivers"), &fl!("field-drivers"), cd.drivers);
    });
    uploads(html, fields.model, page, Store::Images);
    card(html, &fl!("group-connection"), |html| {
        words(html, &field("bus"), &fl!("field-disk-bus"), names::cd_bus(storage::controller(&fields.form.effective_hardware())));
    });
}

/// A network card: the adapter, the connection by its mode, and for NAT the forwards.
fn network_card(html: &mut Html, fields: &Fields, index: usize) {
    let form = fields.form;
    let Some(card_fields) = form.networks.get(index) else { return };
    let field = |name: &str| format!("{}/{name}", device_id(Device::Network(index)));
    card(html, &fl!("group-adapter"), |html| {
        if form.hardware.board == Board::Generic {
            fields.among(html, &field("nic"), &fl!("field-nic"), Nic::ALL, card_fields.nic, |nic| names::nic(nic).to_owned());
        } else {
            words(html, &field("nic"), &fl!("field-nic"), names::BOARD_NIC);
        }
        fields.text(html, &field("mac"), &fl!("field-mac"), &card_fields.mac, &network::default_mac_for(&form.uuid, index), WIDE);
        fields.switch(html, &field("link"), &fl!("field-link"), card_fields.link);
        fields.switch(html, &field("capture"), &fl!("field-capture"), card_fields.capture);
        if card_fields.capture {
            words(html, &field("file"), &fl!("field-capture-file"), form.capture_files.get(index).map_or("", String::as_str));
        }
    });
    card(html, &fl!("group-connection"), |html| {
        fields.among(html, &field("mode"), &fl!("field-network-mode"), &MODES, card_fields.mode, names::network_mode);
        match card_fields.mode {
            Mode::Nat => fields.text(html, &field("nat-net"), &fl!("field-nat-net"), &card_fields.nat_net, network::DEFAULT_NAT_NET, WIDE),
            Mode::Internal => fields.text(html, &field("internal"), &fl!("field-internal"), &card_fields.internal, "", WIDE),
            Mode::Tunnel => {
                fields.text(html, &field("tunnel-port"), &fl!("field-tunnel-port"), &card_fields.tunnel_port, "", NUMBER);
                fields.text(html, &field("tunnel-remote"), &fl!("field-tunnel-remote"), &card_fields.tunnel_remote, "HOST:PORT", WIDE);
            }
            Mode::Bridge => bridge(html, fields, &field("bridge"), &card_fields.bridge),
            Mode::None => {}
        }
    });
    if card_fields.mode == Mode::Nat {
        card(html, &fl!("field-forwards"), |html| forwards(html, fields, card_fields, &field));
    }
}

fn bridge(html: &mut Html, fields: &Fields, field: &str, current: &str) {
    let choice = bridges::choice(fields.model.bridges.as_ref(), current);
    let mut options: Vec<(String, String)> = choice.names.into_iter().map(|name| (name.clone(), name)).collect();
    let mut chosen = choice.selected;
    if chosen.is_none() && !options.is_empty() {
        // None yet: a browser would show the first as if it were chosen.
        options.insert(0, (String::new(), String::new()));
        chosen = Some(0);
    }
    fields.choice(html, field, &fl!("field-bridge"), Some(&fl!("bridge-wifi-hint")), &options, chosen);
    if let Some(problem) = choice.problem {
        html.words("p", &[("class", "row warning")], &problem);
    }
    if choice.help {
        html.tag("p", &[("class", "row")], |html| {
            html.words("a", &[("class", "link"), ("href", bridges::help_url()), ("target", "_blank"), ("rel", "noreferrer")], &fl!("bridge-help"));
        });
    }
}

/// The rules of a card on NAT. They change while the machine runs, too.
fn forwards(html: &mut Html, fields: &Fields, card: &NetworkFields, field: &dyn Fn(&str) -> String) {
    let free = fields.model.open(&field("forwards"));
    row(html, "div", &field("forwards"), &fl!("forward-list"), None, |html| {
        let add = field("forwards");
        let mut attributes = vec![("data-act", "edit"), ("data-arg", add.as_str())];
        attributes.extend((!free).then_some(("disabled", "")));
        html.words("button", &attributes, &fl!("forward-add"));
    });
    for (index, rule) in card.forwards.iter().enumerate() {
        let field = |name: &str| field(&format!("forward-{index}/{name}"));
        html.tag("div", &[("class", "row rule")], |html| {
            if free {
                select(html, &field("protocol"), &fl!("field-forwards"), &places(["TCP", "UDP"].map(str::to_owned).into_iter()), Some(usize::from(rule.udp)));
                input(html, &field("address"), "IP", &rule.host_addr, "127.0.0.1", "wide address");
                input(html, &field("host"), &fl!("forward-host-port"), &rule.host_port, &fl!("forward-host-port"), PORT);
                html.words("span", &[], "->");
                input(html, &field("guest"), &fl!("forward-guest-port"), &rule.guest_port, &fl!("forward-guest-port"), PORT);
            } else {
                let protocol = if rule.udp { "UDP" } else { "TCP" };
                html.words("span", &[], &format!("{protocol} {}:{} -> {}", rule.host_addr, rule.host_port, rule.guest_port));
            }
            html.tag("span", &[("class", "spring")], |_| {});
            tool(html, &field("remove"), "", "edit-delete", &fl!("forward-remove"), free);
        });
    }
}

/// The folder `tag` as a drive of a Windows guest, and the button that connects all of the
/// machine's.
fn windows_folder(html: &mut Html, model: &Model, tag: &str) {
    let state = text::windows_folder(model.guest_folders.answer(), tag);
    card(html, &fl!("group-folder-windows"), |html| {
        html.tag("div", &[("class", "row")], |html| {
            html.tag("span", &[("class", "about"), ("role", "status")], |html| {
                html.words("span", &[], &fl!("field-folder-state"));
                html.words("span", &[("class", if state.problem { "warning" } else { "quiet" })], &state.line);
            });
            let mut attributes = vec![("data-act", "folders-connect")];
            attributes.extend((!state.connect).then_some(("disabled", "")));
            html.words("button", &attributes, &fl!("folders-connect"));
        });
        html.words("p", &[("class", "row")], &fl!("folders-connect-hint"));
        // WinFsp's licence asks for its notice and its link wherever it is offered.
        html.tag("div", &[("class", "row stacked")], |html| {
            html.words("span", &[], &fl!("winfsp-installs", license = WINFSP_LICENSE));
            html.words("span", &[], WINFSP_NOTICE);
            html.words("a", &[("class", "link"), ("href", WINFSP_LINK), ("target", "_blank"), ("rel", "noreferrer")], WINFSP_LINK);
        });
    });
}

/// A shared folder: its directory, its name in the guest, how it stands, and how the guest gets
/// it.
fn folder(html: &mut Html, fields: &Fields, page: &Text, machine: &MachineInfo, index: usize) {
    let Some(folder) = fields.form.folders.get(index) else { return };
    let id = device_id(Device::Folder(index));
    let field = |name: &str| format!("{id}/{name}");
    card(html, &fl!("group-folder"), |html| {
        row(html, "div", &field("path"), &fl!("field-folder-path"), None, |html| {
            html.words("span", &[("class", "value")], &folder.path);
            if fields.model.takes_devices() {
                html.words("button", &[("data-act", "folder-choose"), ("data-arg", &id)], &fl!("choose-iso"));
            }
        });
        fields.text(html, &field("tag"), &fl!("field-folder-name"), &folder.tag, "", WIDE);
        if folder.read_only && is_kept(&folder.path) {
            row(html, "div", &field("read-only"), &fl!("field-read-only"), Some(&page.folder_kept()), |html| {
                html.words("span", &[("class", "value")], &fl!("on"));
            });
        } else {
            fields.switch(html, &field("read-only"), &fl!("field-read-only"), folder.read_only);
        }
        let state = fields.form.folder_state(index);
        html.tag("div", &[("class", "row stacked")], |html| {
            html.words("span", &[], &fl!("field-folder-state"));
            html.words("span", &[("class", if text::folder_problem(state).is_some() { "warning" } else { "quiet" })], &text::folder_state(state));
        });
    });
    if fields.model.guest_folders.is_windows(&machine.os) {
        windows_folder(html, fields.model, &folder.tag);
        return;
    }
    let commands = text::folder_commands(&machine.os, &folder.tag);
    if commands.is_empty() {
        return;
    }
    card(html, &fl!("group-folder-guest"), |html| {
        for (name, command) in commands {
            html.tag("div", &[("class", "row stacked")], |html| {
                html.words("span", &[], &name);
                html.words("code", &[("tabindex", "0")], &command);
            });
        }
        html.words("p", &[("class", "row")], &text::folder_access(folder.read_only));
    });
}

/// The bar of changes under both sections: from the first edit on and while the daemon takes them,
/// what is wrong with them or that they are not applied, Cancel and Apply.
pub fn bar(html: &mut Html, model: &Model, _: &Text) {
    let Some(form) = model.form().filter(|form| matches!(model.section, Section::Settings | Section::Hardware) && (form.busy || form.dirty())) else { return };
    let changes = form.changes();
    let words = match &changes {
        Err(Invalid::Shrink) => fl!("settings-disk-shrink"),
        Err(Invalid::Group) => fl!("settings-group-bad"),
        Err(Invalid::Conflict(conflict)) => names::conflict(*conflict),
        Err(Invalid::Network) => fl!("settings-network-bad"),
        Err(Invalid::Storage) => fl!("settings-storage-bad"),
        Err(Invalid::Boot) => fl!("settings-boot-bad"),
        Err(Invalid::Folder) => fl!("settings-folder-bad"),
        Err(Invalid::Number) | Ok(_) => fl!("settings-unsaved"),
    };
    html.words("p", &[("role", "status")], &words);
    let mut button = |act: &str, class: &str, on: bool, name: &str| {
        let mut attributes = vec![("data-act", act), ("class", class)];
        attributes.extend((!on).then_some(("disabled", "")));
        html.words("button", &attributes, name);
    };
    button("reset", "", !form.busy, &fl!("cancel"));
    button("apply", "suggested", !form.busy && changes.is_ok_and(|changes| changes != MachineChanges::default()), &fl!("apply"));
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_lib::usb::{HostDevice, LinkState, MachineDevice};
    use qvirt_lib::windows::{GuestFolders, GuestFoldersState};
    use qvirt_ui::sections::Section;
    use qvirt_ui::settings::Device;
    use qvirt_ui::usb::Devices;
    use qvirt_web_text::Text;

    use super::MODES;
    use crate::form::tests::{formed, stored, stored_in};
    use crate::model::Model;
    use crate::store::Store;
    use crate::view::regions;

    fn region(model: &Model, id: &str) -> String {
        regions(model, &Text::new("en")).into_iter().find(|(known, _)| *known == id).expect("a region").1
    }

    /// The fields a page has controls for, each with a value it takes.
    fn controls(html: &str) -> Vec<(String, String)> {
        let value = |tag: &str, name: &str| tag.split_once(&format!(" {name}=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(value, _)| value.to_owned());
        html.split('<')
            .filter(|tag| !tag.contains(" disabled"))
            .filter_map(|tag| {
                let field = value(tag, "data-edit").or_else(|| value(tag, "data-arg").filter(|_| tag.contains("data-act=\"edit\"")))?;
                // Of a choice the first, which for a drive is no image.
                let first = if field.ends_with("/iso") { "" } else { "0" };
                Some((field, value(tag, "data-value").or_else(|| value(tag, "value")).unwrap_or_else(|| first.to_owned())))
            })
            .collect()
    }

    #[test]
    fn every_control_is_a_field_of_the_form() {
        let mut seen = 0;
        for state in [State::Stopped, State::Running, State::Saved] {
            let mut model = formed(state);
            model.section = Section::Settings;
            let settings = region(&model, "page") + &region(&model, "icons");
            let mut pages = vec![settings];
            model.section = Section::Hardware;
            model.edit("network-0/forwards", "");
            for device in model.form().expect("the form").devices() {
                model.device = device;
                pages.push(region(&model, "page"));
            }
            for mode in 0..MODES.len() {
                model.device = Device::Network(0);
                model.edit("network-0/mode", &mode.to_string());
                pages.push(region(&model, "page"));
            }
            for (field, value) in pages.iter().flat_map(|page| controls(page)) {
                let mut model = formed(state);
                model.edit("network-0/forwards", "");
                assert!(model.edit(&field, &value), "{state:?}: {field} = {value}");
                seen += 1;
            }
        }
        assert!(seen > 100, "{seen}");
    }

    #[test]
    fn a_field_that_cannot_change_is_words() {
        let mut model = formed(State::Running);
        let page = region(&model, "page");
        assert!(page.contains("id=\"row-memory\"") && !page.contains("data-edit") && page.contains("The machine is running"), "{page}");
        model.device = Device::Cd(0);
        let page = region(&model, "page");
        assert!(page.contains("data-edit=\"cd-0/iso\"") && !page.contains("data-edit=\"cd-0/drivers\""), "{page}");
        assert!(page.contains("<option value=\"/srv/alpine.iso\" selected>alpine.iso<") && page.contains(">arch.iso<"), "{page}");
        // Nothing comes or goes while it runs.
        assert!(page.contains("<button popovertarget=\"add\" disabled>"), "{page}");
    }

    #[test]
    fn the_bar_is_there_from_the_first_edit_and_says_what_is_wrong() {
        let mut model = formed(State::Stopped);
        assert_eq!(region(&model, "bar"), "");
        model.edit("disk-0/size", "24");
        let bar = region(&model, "bar");
        assert!(bar.contains("unsaved") && !bar.contains("disabled"), "{bar}");
        model.edit("disk-0/size", "2");
        let bar = region(&model, "bar");
        assert!(bar.contains("only grow") && bar.contains("class=\"suggested\" disabled"), "{bar}");
        // It belongs to its two sections, and nothing is pressed twice.
        model.section = Section::Overview;
        assert_eq!(region(&model, "bar"), "");
        model.section = Section::Settings;
        model.edit("disk-0/size", "24");
        model.apply_form().expect("changes");
        assert_eq!(region(&model, "bar").matches(" disabled").count(), 2);
    }

    #[test]
    fn a_folder_says_how_the_guest_gets_it() {
        let mut model = formed(State::Stopped);
        model.device = Device::Folder(0);
        let page = region(&model, "page");
        assert!(page.contains("mount -t virtiofs") && page.contains("data-edit=\"folder-0/read-only\"") && page.contains("data-act=\"folder-choose\""), "{page}");
        // One of QVirt's own directories is for reading, and the page says so.
        model.set_stored(Store::Folders, stored_in(Store::Folders, &["docs"]));
        model.open_pick("folder-0");
        model.take_pick("docs");
        let page = region(&model, "page");
        assert!(page.contains("/.qvirt/shared/docs") && page.contains("only read") && !page.contains("data-edit=\"folder-0/read-only\""), "{page}");
        // Windows has a drive in place of the commands, connected while it runs.
        let connect = |state: State, guest: GuestFoldersState| {
            let mut model = formed(state);
            model.device = Device::Folder(0);
            let _ = model.guest_folders.show(Some(("uuid-a", state == State::Running)));
            let _ = model.guest_folders.answered("uuid-a", Ok(GuestFolders::of(guest, Vec::new())));
            let page = region(&model, "page");
            assert!(page.contains("github.com/winfsp") && !page.contains("virtiofs") && !page.contains("folder-choose"), "{page}");
            !page.contains("data-act=\"folders-connect\" disabled")
        };
        assert!(connect(State::Running, GuestFoldersState::Unconnected) && !connect(State::Running, GuestFoldersState::Connecting));
    }

    #[test]
    fn the_devices_of_the_host_are_given_and_taken_away() {
        let mut model = formed(State::Running);
        model.device = Device::Usb;
        // Until they are known, the controller alone.
        assert_eq!(region(&model, "page").matches("class=\"card\"").count(), 1);
        let device = |port: &str, name: &str, held| HostDevice { port: port.into(), id: "0951:1666".into(), name: name.into(), held, ..HostDevice::default() };
        let host = vec![device("1-6.3", "<Stick>", false), device("1-7", "Camera", true), device("1-8", "Phone", false)];
        let given = vec![MachineDevice { port: "1-8".into(), id: "0951:1666".into(), name: "Phone".into(), state: LinkState::Failed.as_str().into(), reason: "no <password>".into() }];
        let details = model.facts().expect("the machine").details.clone();
        model.usb = Some(("uuid-a".to_owned(), Devices::new(host, given, &details)));
        let page = region(&model, "page");
        assert!(page.contains("&lt;Stick&gt;, Port 1-6.3, 0951:1666\" data-act=\"usb-attach\" data-arg=\"uuid-a/1-6.3\">"), "{page}");
        // One that failed is in both lists: it can be tried again and taken away.
        assert!(page.contains("data-act=\"usb-attach\" data-arg=\"uuid-a/1-8\"") && page.contains("data-act=\"usb-detach\" data-arg=\"uuid-a/1-8/0951:1666\""), "{page}");
        assert!(page.contains("id=\"given-Port-1-8,-0951:1666\"") && page.contains("id=\"offered-Port-1-8,-0951:1666\""), "{page}");
        assert!(page.contains("class=\"warning\">Not connected: no &lt;password&gt;<") && !page.contains("uuid-a/1-7") && page.contains("USB ports of server"), "{page}");
        // They are of the machine they were read for.
        model.usb.as_mut().expect("the devices").0 = "uuid-b".to_owned();
        assert!(!region(&model, "page").contains("usb-attach"));
    }

    #[test]
    fn what_a_machine_is_called_stays_words_in_its_fields() {
        let mut model = formed(State::Stopped);
        let name = "\"><img src=x onerror=alert(1)>";
        for field in ["name", "group", "memory", "network-0/mac", "folder-0/tag"] {
            assert!(model.edit(field, name));
        }
        model.set_stored(Store::Images, stored(&[name]));
        for section in [Section::Settings, Section::Hardware] {
            model.section = section;
            for device in model.form().expect("the form").devices() {
                model.device = device;
                let page = region(&model, "page");
                assert!(!page.contains("<img src=x"), "{page}");
            }
        }
    }
}
