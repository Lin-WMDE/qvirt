// SPDX-License-Identifier: GPL-3.0-only

//! The page: a frame that is sent once, and the regions in it, each drawn whole from the model
//! and sent when it differs from what the browser has. A button names what it does in
//! `data-act` and to what in `data-arg`.

use qvirt_lib::hardware::Board;
use qvirt_lib::network::Mode;
use qvirt_lib::{GuestInfo, MachineInfo, State, group};
use qvirt_ui::sections::{Outdated, Section};
use qvirt_ui::{fl, names, text, units};
use qvirt_web_text::{LANGUAGES, Text};

use crate::graph::{self, Kind};
use crate::form_view;
use crate::html::Html;
use crate::model::{Action, Dialog, Facts, Model, SECTIONS, address};
use crate::settings::Theme;
use crate::{agents_view, import_view, new_view, password_view, pick_view, screen_view, snapshots_view, store_view};

const MIB: u64 = 1024 * 1024;

/// The regions by the ids of their elements, in the order they are sent: the ones in the page's
/// section after the section.
pub fn regions(model: &Model, words: &Text) -> [(&'static str, String); 17] {
    let draw = |region: fn(&mut Html, &Model, &Text)| {
        let mut html = Html::default();
        region(&mut html, model, words);
        html.finish()
    };
    // A window with the screen of a machine has nothing round it.
    let round = |region: fn(&mut Html, &Model, &Text)| if model.alone { String::new() } else { draw(region) };
    [
        ("strip", round(strip)),
        ("account", round(account)),
        ("list", round(list)),
        ("tabs", round(tabs)),
        ("page", draw(page)),
        ("screen", draw(screen)),
        ("load", draw(load)),
        ("lights", draw(screen_view::lights)),
        ("icons", draw(form_view::icon_choice)),
        ("bar", draw(form_view::bar)),
        // One over the other when more than one is open.
        ("new", draw(new_view::dialog)),
        ("images", draw(store_view::dialog)),
        ("import", draw(import_view::dialog)),
        ("pick", draw(pick_view::dialog)),
        ("agents", draw(agents_view::dialog)),
        ("password", draw(password_view::dialog)),
        ("dialog", draw(dialog)),
    ]
}

/// The title of the browser's tab.
pub fn title(model: &Model) -> String {
    model.selected().map_or_else(|| "QVirt".to_owned(), |machine| fl!("window-title", name = machine.name.clone(), state = text::state_name(machine.state())))
}

/// The frame of the page, the same for every address; its script fetches the regions.
pub fn frame(language: &str, theme: Theme, words: &Text) -> String {
    let mut html = Html::default();
    html.tag("html", &[("lang", language), ("data-theme", theme.id())], |html| {
        html.tag("head", &[], |html| {
            html.void("meta", &[("charset", "utf-8")]);
            html.void("meta", &[("name", "viewport"), ("content", "width=device-width, initial-scale=1")]);
            html.words("title", &[], "QVirt");
            html.void("link", &[("rel", "icon"), ("href", "/static/icon/fun.wmde.QVirt.svg")]);
            html.void("link", &[("rel", "stylesheet"), ("href", "/static/app.css")]);
            html.void("link", &[("rel", "stylesheet"), ("href", "/static/icons.css")]);
            html.tag("script", &[("src", "/static/app.js"), ("defer", "")], |_| {});
        });
        html.tag("body", &[], |html| {
            html.tag("header", &[], |html| {
                html.void("img", &[("class", "logo"), ("src", "/static/icon/fun.wmde.QVirt.svg"), ("alt", "QVirt"), ("width", "24"), ("height", "24")]);
                html.tag("div", &[("id", "strip"), ("role", "toolbar")], |_| {});
                html.tag("div", &[("id", "account")], |_| {});
            });
            html.words("p", &[("id", "offline"), ("role", "status")], &words.no_connection());
            html.tag("noscript", &[], |html| {
                html.words("p", &[], &words.no_script());
            });
            html.tag("div", &[("id", "body")], |html| {
                html.tag("nav", &[("id", "list")], |_| {});
                html.tag("main", &[], |html| {
                    html.tag("div", &[("id", "tabs")], |_| {});
                    html.tag("div", &[("id", "page")], |_| {});
                    html.tag("div", &[("id", "bar")], |_| {});
                });
            });
            for id in ["new", "images", "import", "pick", "agents", "password", "dialog"] {
                html.tag("div", &[("id", id)], |_| {});
            }
            // Every button that sends a file opens this one.
            html.void("input", &[("type", "file"), ("id", "file"), ("hidden", "")]);
        });
    });
    format!("<!DOCTYPE html>\n{}", html.finish())
}

/// A symbolic icon in the colour of the text round it.
pub fn symbol(html: &mut Html, name: &str) {
    html.tag("span", &[("class", &format!("icon i-{name}")), ("aria-hidden", "true")], |_| {});
}

/// A machine's icon; the common one for a name that is none.
pub fn machine_icon(html: &mut Html, name: &str, size: &str) {
    let name = if qvirt_lib::icons::known(name) { name } else { qvirt_lib::icons::FALLBACK };
    html.void("img", &[("src", &format!("/static/icon/{name}.svg")), ("alt", ""), ("width", size), ("height", size)]);
}

/// The actions over everything, most of them for the selected machine; the names of the common
/// ones go when the page is narrow.
fn strip(html: &mut Html, model: &Model, words: &Text) {
    let general = |html: &mut Html, act: &str, icon: &str, name: &str| {
        let mut attributes = vec![("class", "flat"), ("data-act", act), ("title", name)];
        // Before the daemon has answered there is nobody to ask for a machine.
        if model.machines.is_none() {
            attributes.push(("disabled", ""));
        }
        html.tag("button", &attributes, |html| {
            symbol(html, icon);
            html.words("span", &[("class", "name")], name);
        });
    };
    general(html, "new", "list-add", &fl!("new-machine"));
    general(html, "import", "document-import", &fl!("import"));
    general(html, "images", "media-optical", &words.images());
    let Some(machine) = model.selected() else { return };
    let action = |html: &mut Html, action: Action, icon: &str, named: bool| {
        let name = action.name();
        let mut attributes = vec![("class", "flat"), ("data-act", action.id()), ("data-arg", machine.uuid.as_str()), ("title", name.as_str())];
        if !model.takes(action, &machine.uuid) {
            attributes.push(("disabled", ""));
        }
        if !named {
            attributes.push(("aria-label", name.as_str()));
        }
        html.tag("button", &attributes, |html| {
            symbol(html, icon);
            if named {
                html.words("span", &[("class", "name")], &name);
            }
        });
    };
    let separator = |html: &mut Html| {
        html.tag("span", &[("class", "separator")], |_| {});
    };
    separator(html);
    let start = if machine.state() == Some(State::Paused) { Action::Resume } else { Action::Start };
    action(html, start, "media-playback-start", true);
    action(html, Action::Pause, "media-playback-pause", true);
    action(html, Action::Save, "document-save", true);
    action(html, Action::Shutdown, "system-shutdown", true);
    separator(html);
    action(html, Action::PowerOff, "process-stop", false);
    action(html, Action::Discard, "edit-clear", false);
    html.tag("span", &[("class", "spring")], |_| {});
    action(html, Action::Delete, "edit-delete", true);
}

/// One of some in the menu, under the heading `name`: what is sent, its words and the language
/// they are in.
fn choice<'a>(html: &mut Html, name: &str, act: &str, chosen: &str, among: impl IntoIterator<Item = (&'a str, String, Option<&'a str>)>) {
    html.tag("div", &[("role", "radiogroup"), ("aria-label", name)], |html| {
        html.words("p", &[("class", "heading"), ("aria-hidden", "true")], name);
        for (id, words, language) in among {
            let checked = if id == chosen { "true" } else { "false" };
            let mut attributes = vec![("class", "flat item"), ("role", "radio"), ("aria-checked", checked), ("data-act", act), ("data-arg", id)];
            attributes.extend(language.map(|language| ("lang", language)));
            html.words("button", &attributes, &words);
        }
    });
    html.void("hr", &[]);
}

/// Who is signed in, and behind it a menu: the language, the colours, the machines after the
/// sign-out and the sign-out.
fn account(html: &mut Html, model: &Model, words: &Text) {
    let account = &model.account;
    let who = format!("{}@{}", account.user, account.host);
    html.tag("button", &[("class", "flat"), ("popovertarget", "menu"), ("title", &words.account())], |html| {
        html.words("span", &[("class", "name")], &who);
        symbol(html, "go-down");
    });
    html.tag("div", &[("id", "menu"), ("popover", "auto")], |html| {
        choice(html, &words.language(), "language", account.language, LANGUAGES.map(|(id, name)| (id, name.to_owned(), Some(id))));
        let theme = |theme: Theme| match theme {
            Theme::Browser => words.theme_browser(),
            Theme::Light => words.theme_light(),
            Theme::Dark => words.theme_dark(),
        };
        choice(html, &words.theme(), "theme", account.theme.id(), Theme::ALL.map(|known| (known.id(), theme(known), None)));
        if let Some(keep) = account.keep_running {
            let (now, next) = if keep { ("true", "off") } else { ("false", "on") };
            html.words(
                "button",
                &[("class", "flat item"), ("role", "checkbox"), ("aria-checked", now), ("data-act", "keep-running"), ("data-arg", next)],
                &words.keep_running(),
            );
            html.void("hr", &[]);
        }
        html.words("button", &[("class", "flat item"), ("data-act", "agents")], &words.agents());
        html.void("hr", &[]);
        html.tag("form", &[("method", "post"), ("action", "/logout")], |html| {
            html.words("button", &[("class", "flat item")], &words.sign_out());
        });
    });
}

/// The machines by their groups.
fn list(html: &mut Html, model: &Model, _: &Text) {
    let Some(machines) = &model.machines else { return };
    for (name, members) in group::arrange(machines) {
        if !name.is_empty() {
            html.words("h2", &[], name);
        }
        for machine in members {
            let selected = model.selected.as_ref() == Some(&machine.uuid);
            let (id, at) = (format!("machine-{}", machine.uuid), address(&machine.uuid, model.section));
            let mut attributes = vec![("id", id.as_str()), ("href", at.as_str()), ("title", machine.name.as_str())];
            if selected {
                attributes.push(("aria-current", "page"));
            }
            html.tag("a", &attributes, |html| {
                machine_icon(html, &machine.icon, "24");
                html.tag("span", &[], |html| {
                    html.words("span", &[("class", "line")], &machine.name);
                    html.words("span", &[("class", "line quiet")], &text::summary(machine));
                });
            });
        }
    }
}

fn tabs(html: &mut Html, model: &Model, _: &Text) {
    let Some(machine) = model.selected() else { return };
    for (section, _) in SECTIONS {
        let at = address(&machine.uuid, section);
        let mut attributes = vec![("href", at.as_str())];
        if section == model.section {
            attributes.push(("aria-current", "page"));
        }
        html.words("a", &attributes, &section.name());
    }
}

fn page(html: &mut Html, model: &Model, words: &Text) {
    let loading = |html: &mut Html| {
        html.words("p", &[("class", "alone")], &fl!("loading"));
    };
    let Some(machine) = model.selected() else {
        if model.machines.is_some() && model.alone {
            html.words("p", &[("class", "alone middle")], &words.machine_gone());
        } else if model.machines.is_some() {
            html.tag("div", &[("class", "alone middle")], |html| {
                html.words("p", &[], &fl!("no-machines"));
                html.words("button", &[("data-act", "new")], &fl!("new-machine"));
            });
        } else {
            loading(html);
        }
        return;
    };
    match (model.section, model.facts(), model.form()) {
        (Section::Log, ..) => log(html, model, machine),
        (Section::Screen, ..) => screen_view::section(html, model, words, machine),
        (Section::Settings, _, Some(form)) => form_view::settings(html, model, machine, form),
        (Section::Hardware, _, Some(form)) => form_view::hardware(html, model, words, machine, form),
        (Section::Overview, Some(facts), _) => overview(html, model, machine, facts),
        (Section::Snapshots, ..) if snapshots_view::section(html, model, machine) => {}
        _ => loading(html),
    }
}

fn log(html: &mut Html, model: &Model, machine: &MachineInfo) {
    html.tag("div", &[("class", "log")], |html| {
        html.words("button", &[("data-act", "refresh"), ("data-arg", &machine.uuid)], &fl!("refresh"));
        let lines = match model.log() {
            None => fl!("loading"),
            Some([]) => fl!("log-empty"),
            Some(lines) => lines.join("\n"),
        };
        html.words("pre", &[("data-end", ""), ("tabindex", "0")], &lines);
    });
}

/// The Overview: what the machine is on the left, its screen and its load on the right.
fn overview(html: &mut Html, model: &Model, machine: &MachineInfo, facts: &Facts) {
    html.tag("div", &[("class", "overview")], |html| {
        html.tag("div", &[("class", "facts")], |html| {
            html.tag("div", &[("class", "head")], |html| {
                machine_icon(html, &machine.icon, "48");
                html.tag("div", &[], |html| {
                    html.words("h1", &[], &machine.name);
                    html.words("p", &[], &text::summary(machine));
                });
            });
            section(html, &fl!("group-system"), |html| system(html, model.guest(), facts));
            section(html, &fl!("group-storage"), |html| storage(html, model, machine, facts));
            section(html, &fl!("group-devices"), |html| devices(html, facts));
        });
        html.tag("div", &[("class", "live")], |html| {
            // Regions of their own, which change every second or so.
            html.tag("div", &[("id", "screen"), ("data-own", "")], |_| {});
            html.tag("div", &[("id", "load"), ("data-own", "")], |_| {});
        });
    });
}

fn section(html: &mut Html, title: &str, lines: impl FnOnce(&mut Html)) {
    html.words("h2", &[], title);
    html.tag("dl", &[], lines);
}

fn line(html: &mut Html, name: &str, value: &str) {
    html.words("dt", &[], name);
    html.words("dd", &[], value);
}

fn is_board(facts: &Facts) -> bool {
    names::details_hardware(&facts.details).board != Board::Generic
}

fn system(html: &mut Html, guest: Option<&GuestInfo>, facts: &Facts) {
    let details = &facts.details;
    let hardware = names::details_hardware(details);
    line(html, &fl!("field-os"), &text::os_name(&details.os));
    // The guest's addresses, from its agent; a guest without one has no line.
    if let Some(guest) = guest.filter(|guest| !guest.addresses.is_empty()) {
        line(html, &fl!("field-addresses"), &guest.addresses.join(", "));
    }
    line(html, &fl!("field-cpus"), &details.cpus.to_string());
    line(html, &fl!("field-memory-size"), &units::size(u64::from(details.memory_mib) * MIB));
    if is_board(facts) {
        // A board starts the kernel on its card and has no TPM.
        line(html, &fl!("field-board"), names::board(hardware.board));
        line(html, &fl!("field-firmware"), &fl!("boot-from-card"));
        return;
    }
    // A BIOS machine has no UEFI code: it boots QEMU's SeaBIOS.
    let file = if details.firmware.is_empty() { "SeaBIOS".to_owned() } else { text::file_name(&details.firmware) };
    line(html, &fl!("field-firmware"), &format!("{}, {file}", names::firmware(hardware.firmware)));
    line(html, &fl!("field-machine-type"), &format!("{} {}", details.arch, details.machine_type));
    line(html, "TPM 2.0", &if details.tpm { fl!("on") } else { fl!("off") });
}

fn storage(html: &mut Html, model: &Model, machine: &MachineInfo, facts: &Facts) {
    let drives = &facts.storage;
    if drives.disks.is_empty() {
        line(html, &fl!("field-disk-size"), &fl!("no-disk"));
    }
    for (index, disk) in drives.disks.iter().enumerate() {
        let label = if drives.disks.len() > 1 { fl!("device-disk-n", number = (index + 1).to_string()) } else { fl!("field-disk-size") };
        line(html, &label, &text::disk_line(disk));
    }
    for (index, cd) in drives.cds.iter().enumerate() {
        let label = if drives.cds.len() > 1 { fl!("device-cd-n", number = (index + 1).to_string()) } else { fl!("field-iso") };
        if cd.drivers {
            line(html, &label, &text::drivers_text(model.drivers.as_ref()));
            continue;
        }
        if cd.iso.is_empty() {
            line(html, &label, &fl!("no-iso"));
            continue;
        }
        html.words("dt", &[], &label);
        html.tag("dd", &[], |html| {
            html.text(&text::file_name(&cd.iso));
            let (name, drive) = (fl!("iso-eject"), format!("{}/{index}", machine.uuid));
            let mut attributes = vec![("class", "flat small"), ("data-act", "eject"), ("data-arg", drive.as_str()), ("title", name.as_str()), ("aria-label", name.as_str())];
            if !model.takes_images() {
                attributes.push(("disabled", ""));
            }
            html.tag("button", &attributes, |html| symbol(html, "media-eject"));
        });
    }
    for folder in text::folder_lines(&facts.folders) {
        html.words("dt", &[], &folder.label);
        html.tag("dd", &[], |html| {
            html.text(&folder.value);
            if let Some(problem) = folder.problem {
                html.text(" ");
                html.words("span", &[("class", "warning")], &problem);
            }
        });
    }
}

fn devices(html: &mut Html, facts: &Facts) {
    let board = is_board(facts);
    let cards = &facts.networks;
    if cards.is_empty() {
        line(html, &fl!("field-network"), &names::network_mode(Mode::None));
    }
    for (index, info) in cards.iter().enumerate() {
        let label = if cards.len() > 1 { fl!("field-network-n", number = (index + 1).to_string()) } else { fl!("field-network") };
        for (name, value) in text::network_lines(info, label, board) {
            line(html, &name, &value);
        }
    }
    if !board {
        let hardware = names::details_hardware(&facts.details);
        line(html, &fl!("field-video"), names::video(hardware.video));
        line(html, &fl!("field-usb"), names::usb(hardware.usb));
    }
}

/// The machine's screen in small, over the words for why there is none.
fn screen(html: &mut Html, model: &Model, _: &Text) {
    let Some(machine) = model.selected().filter(|_| model.section == Section::Overview && model.facts().is_some()) else { return };
    let (words, picture) = match machine.state() {
        Some(State::Running | State::Paused) => (fl!("waiting-screen"), Some("live")),
        Some(State::Saved) => (fl!("machine-saved"), Some("saved")),
        Some(State::Stopped) | None => (fl!("machine-stopped"), None),
    };
    html.words("p", &[], &words);
    let Some(kind) = picture else { return };
    let source = format!("/shot/{}/{kind}?{}", machine.uuid, model.picture);
    let picture = |html: &mut Html| {
        html.void("img", &[("src", &source), ("alt", &fl!("section-screen"))]);
    };
    if kind == "live" {
        // The one to use is a section of its own.
        html.tag("a", &[("href", &address(&machine.uuid, Section::Screen)), ("title", &fl!("section-screen"))], picture);
    } else {
        picture(html);
    }
}

/// The last second's load in words and the last minute's in graphs; empty while there is none.
fn load(html: &mut Html, model: &Model, _: &Text) {
    let Some(facts) = model.facts().filter(|_| model.section == Section::Overview) else { return };
    let current = model.loads.current.as_ref();
    let words = |words: &dyn Fn(&qvirt_lib::stats::Load) -> Vec<String>| current.map(words).unwrap_or_default();
    // reason: a share of 0..=1 as a whole percent.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cpu = words(&|load| vec![fl!("percent", value = ((load.cpu * 100.0).round() as u32))]);
    let given = u64::from(facts.details.memory_mib) * MIB;
    let memory = words(&|load| vec![fl!("memory-of", used = units::size(load.memory_bytes), total = units::size(given))]);
    let disk = words(&|load| {
        let (read, write) = (units::rate(load.disk_read_per_second), units::rate(load.disk_write_per_second));
        vec![format!("{},", fl!("disk-read", read = read)), fl!("disk-write", write = write)]
    });
    let lines = [(fl!("load-cpu"), Kind::Cpu, cpu), (fl!("load-memory"), Kind::Memory, memory), (fl!("load-disk"), Kind::Disk, disk)];
    for ((name, kind, values), samples) in lines.into_iter().zip(&model.loads.graphs) {
        html.tag("div", &[("class", "line")], |html| {
            html.words("span", &[], &name);
            graph::draw(html, kind, samples);
            html.words("span", &[("class", "value")], &values.join(" "));
        });
    }
}

fn dialog(html: &mut Html, model: &Model, words: &Text) {
    let Some(dialog) = &model.dialog else { return };
    let (title, body) = match dialog {
        Dialog::Delete { name, .. } => (fl!("delete-title", name = name.clone()), fl!("delete-body")),
        Dialog::Snapshot(question) => {
            snapshots_view::question(html, model, question);
            return;
        }
        Dialog::Revoke { id, name } => {
            agents_view::revoke(html, words, id, name);
            return;
        }
        Dialog::DeleteFile { name, disk_of, .. } if !disk_of.is_empty() => (words.disk_busy(name), words.disk_used(&disk_of.join(", "))),
        Dialog::DeleteFile { name, used, .. } => {
            let body = words.image_delete(&model.account.host);
            let body = if used.is_empty() { body } else { format!("{body}\n\n{}", words.image_used(&used.join(", "))) };
            (fl!("delete-title", name = name.clone()), body)
        }
        Dialog::Error(error) => (fl!("error-title"), error.clone()),
        Dialog::Outdated(Outdated::Window) => (fl!("outdated-title"), words.outdated_page()),
        Dialog::Outdated(Outdated::Daemon) => (fl!("outdated-title"), words.outdated_daemon()),
    };
    html.tag("dialog", &[("aria-labelledby", "dialog-title"), ("data-close", "close")], |html| {
        html.words("h1", &[("id", "dialog-title")], &title);
        html.words("p", &[], &body);
        html.tag("div", &[("class", "buttons")], |html| {
            let mut button = |class: &str, act: &str, arg: &str, name: &str| {
                html.words("button", &[("class", class), ("data-act", act), ("data-arg", arg)], name);
            };
            match dialog {
                Dialog::Delete { uuid, .. } => {
                    button("", "close", "", &fl!("cancel"));
                    button("destructive", "delete-confirmed", uuid, &fl!("delete"));
                }
                Dialog::DeleteFile { disk_of, .. } if !disk_of.is_empty() => button("suggested", "close", "", &fl!("close")),
                Dialog::DeleteFile { store, name, .. } => {
                    button("", "close", "", &fl!("cancel"));
                    button("destructive", &format!("{}-delete-confirmed", store.id()), name, &fl!("delete"));
                }
                // Drawn by its own.
                Dialog::Snapshot(_) | Dialog::Revoke { .. } => {}
                Dialog::Error(_) => button("suggested", "close", "", &fl!("ok")),
                Dialog::Outdated(_) => button("suggested", "restart", "", &fl!("restart")),
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_ui::sections::Section;
    use qvirt_web_text::Text;

    use super::{frame, regions, title};
    use crate::model::Dialog;
    use crate::settings::Theme;
    use crate::model::tests::{machine, model};

    #[test]
    fn every_region_has_its_place_in_the_page() {
        let model = model("/");
        let page = frame("en", Theme::Dark, &Text::new("en"));
        for (id, _) in regions(&model, &Text::new("en")) {
            // The Overview brings the places of its own two, the Screen that of the lights, the
            // Settings that of the icons.
            assert!(page.contains(&format!("id=\"{id}\"")) != matches!(id, "screen" | "load" | "lights" | "icons"), "{id}");
        }
        assert!(page.starts_with("<!DOCTYPE html>") && page.contains("lang=\"en\" data-theme=\"dark\""));
    }

    #[test]
    fn the_menu_marks_what_is_chosen() {
        let mut model = model("/");
        model.account.theme = Theme::Dark;
        let html = regions(&model, &Text::new("uk")).into_iter().find(|(id, _)| *id == "account").expect("the menu").1;
        let chosen: Vec<_> = html.split("<button").filter(|button| button.contains("role=\"radio\"") && button.contains("aria-checked=\"true\"")).collect();
        assert!(chosen.len() == 2 && chosen[0].contains("data-arg=\"en\"") && chosen[1].contains("data-act=\"theme\" data-arg=\"dark\">Темна<"), "{html}");
    }

    #[test]
    fn a_machine_s_name_stays_words_everywhere() {
        let mut model = model("/");
        let name = "<img src=x onerror=alert(1)>";
        model.set_machines(vec![machine(name, State::Stopped, name)]);
        model.section = Section::Log;
        model.log = Some((format!("uuid-{name}"), vec![name.to_owned()]));
        model.dialog = Some(Dialog::Delete { uuid: name.to_owned(), name: name.to_owned() });
        for (id, html) in regions(&model, &Text::new("en")) {
            assert!(!html.contains("<img src=x"), "{id}: {html}");
        }
        assert_eq!(title(&model), format!("{name} [Stopped] - QVirt"));
    }

    #[test]
    fn a_button_a_machine_does_not_take_is_off() {
        let mut model = model("/");
        model.set_machines(vec![machine("a", State::Stopped, "")]);
        let strip = |model: &_| regions(model, &Text::new("en"))[0].1.clone();
        let off = |html: &str, act: &str| html.split("<button").find(|button| button.contains(&format!("data-act=\"{act}\""))).is_some_and(|button| button.contains(" disabled"));
        let html = strip(&model);
        assert!(!off(&html, "start") && off(&html, "pause") && !off(&html, "delete"), "{html}");
        model.set_machines(vec![machine("a", State::Paused, "")]);
        let html = strip(&model);
        assert!(!html.contains("data-act=\"start\"") && !off(&html, "resume") && off(&html, "delete"), "{html}");
    }
}
