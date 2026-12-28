// SPDX-License-Identifier: GPL-3.0-only

//! The Screen section, and the same screen alone in a window of the browser. The picture itself
//! is the browser's: `screen.js` puts noVNC in the element with `data-screen`. What only the
//! browser can do, as filling the display, is named in `data-view`.

use qvirt_lib::{MachineInfo, State};
use qvirt_ui::screen_menu::{self, Action as Does, Item, Keys};
use qvirt_ui::{fl, lights, text};
use qvirt_web_text::Text;

use crate::form_view::usb_command;
use crate::html::Html;
use crate::model::{Action, Model};
use crate::screen::Trouble;
use crate::view::symbol;

/// The chords a browser or the system under it takes for itself, with their W3C codes: beside
/// those of the windows' menu, which have no such trouble.
const TAKEN: [(&str, &str); 7] = [
    ("Win", "MetaLeft"),
    ("Esc", "Escape"),
    ("Alt+Tab", "AltLeft Tab"),
    ("Alt+F4", "AltLeft F4"),
    ("Ctrl+W", "ControlLeft KeyW"),
    ("Ctrl+T", "ControlLeft KeyT"),
    ("Ctrl+N", "ControlLeft KeyN"),
];

/// The menu of the keys.
const INPUT: &str = "menu-input";

pub fn section(html: &mut Html, model: &Model, words: &Text, machine: &MachineInfo) {
    let alive = machine.state().is_some_and(State::alive);
    html.tag("div", &[("class", "screen")], |html| {
        // Over the picture in a window of its own, and while it fills the display.
        if alive || model.alone {
            menus(html, model, machine);
        }
        if !alive {
            html.tag("div", &[("class", "alone middle")], |html| {
                html.words("p", &[], &if machine.state() == Some(State::Saved) { fl!("machine-saved") } else { fl!("machine-stopped") });
                let mut attributes = vec![("class", "suggested"), ("data-act", Action::Start.id()), ("data-arg", machine.uuid.as_str())];
                attributes.extend((!model.takes(Action::Start, &machine.uuid)).then_some(("disabled", "")));
                html.words("button", &attributes, &fl!("start"));
            });
            return;
        }
        html.tag("div", &[("class", "picture")], |html| {
            html.words("p", &[], &fl!("waiting-screen"));
            html.tag("div", &[("id", "console"), ("data-own", ""), ("data-screen", &machine.uuid)], |_| {});
        });
        html.tag("div", &[("class", "under")], |html| {
            html.tag("p", &[("class", "quiet"), ("role", "status")], |html| {
                let is = |trouble| model.troubles.contains(&(machine.uuid.clone(), trouble));
                if is(Trouble::Large) {
                    html.words("span", &[("class", "warning")], &words.screen_large());
                } else if is(Trouble::Lost) {
                    html.words("span", &[("class", "warning")], &words.screen_lost());
                } else {
                    html.words("span", &[("class", "free")], &fl!("screen-hint-click"));
                    html.words("span", &[("class", "held")], &fl!("screen-hint-captured"));
                }
            });
            // A region of its own: it changes four times a second.
            html.tag("div", &[("id", "lights"), ("data-own", "")], |_| {});
            if !model.cables().is_empty() {
                popup(html, "cables", |html| items(html, model, machine, "cables", &screen_menu::cables(&model.cables(), !model.busy)));
            }
            // A window of its own has them in its menus.
            if !model.alone {
                let codes = Keys::CtrlAltDel.codes().join(" ");
                html.words("button", &[("data-act", "keys"), ("data-arg", &machine.uuid), ("data-value", &codes)], &fl!("ctrl-alt-del"));
                html.words("button", &[("popovertarget", INPUT)], &fl!("menu-input"));
                html.words("button", &[("data-view", "fullscreen")], &fl!("menu-fullscreen"));
                html.words("button", &[("data-view", "detach")], &fl!("detach"));
            }
        });
    });
}

/// What the machine's devices do, as the windows show it under the screen.
pub fn lights(html: &mut Html, model: &Model, _: &Text) {
    for light in lights::lights(model.lights(), &model.cables()) {
        let class = if light.busy { "light busy" } else { "light" };
        let icon = light.icon.trim_end_matches("-symbolic");
        if light.cables {
            html.tag("button", &[("class", &format!("flat {class}")), ("popovertarget", "cables"), ("title", &light.name), ("aria-label", &light.name)], |html| symbol(html, icon));
        } else {
            html.tag("span", &[("class", class), ("role", "img"), ("title", &light.name), ("aria-label", &light.name)], |html| symbol(html, icon));
        }
    }
}

fn popup(html: &mut Html, id: &str, inner: impl FnOnce(&mut Html)) {
    html.tag("div", &[("id", id), ("class", "popup menu"), ("popover", "auto")], inner);
}

/// The line of the menus and, beside it, what is in them: the page has a button for one of them
/// where the line is not seen.
fn menus(html: &mut Html, model: &Model, machine: &MachineInfo) {
    let menus = model.menus(machine);
    let menus = || menus.iter().zip(["menu-machine", "menu-view", INPUT, "menu-devices"]);
    html.tag("div", &[("class", "menus"), ("role", "toolbar"), ("aria-label", &fl!("section-screen"))], |html| {
        for (menu, id) in menus() {
            html.words("button", &[("class", "flat"), ("popovertarget", id)], &menu.title);
        }
    });
    for (menu, id) in menus() {
        popup(html, id, |html| {
            items(html, model, machine, id, &menu.items);
            if id == INPUT {
                html.void("hr", &[]);
                for (label, codes) in TAKEN {
                    item(html, id, label, None, true, &[("data-act", "keys"), ("data-arg", &machine.uuid), ("data-value", codes)]);
                }
            }
        });
    }
}

/// One line of the menu `menu`, which closes with it.
fn item(html: &mut Html, menu: &str, label: &str, checked: Option<bool>, enabled: bool, does: &[(&'static str, &str)]) {
    let mut attributes = vec![("class", "flat item"), ("popovertarget", menu), ("popovertargetaction", "hide")];
    if let Some(checked) = checked {
        attributes.extend([("role", "checkbox"), ("aria-checked", if checked { "true" } else { "false" })]);
    }
    attributes.extend(does);
    attributes.extend((!enabled).then_some(("disabled", "")));
    html.words("button", &attributes, label);
}

fn items(html: &mut Html, model: &Model, machine: &MachineInfo, menu: &str, list: &[Item]) {
    let uuid = machine.uuid.as_str();
    for each in list {
        let (label, action, checked, enabled) = match each {
            Item::Divider => {
                html.void("hr", &[]);
                continue;
            }
            Item::Folder { label, items: list } => {
                html.tag("details", &[], |html| {
                    html.words("summary", &[], label);
                    items(html, model, machine, menu, list);
                });
                continue;
            }
            Item::Button { label, action, enabled } => (label, *action, None, *enabled),
            Item::Check { label, action, checked, enabled } => (label, *action, Some(*checked), *enabled),
        };
        let mut line = |does: &[(&'static str, &str)]| item(html, menu, label, checked, enabled, does);
        match action {
            Does::Pause => line(&[("data-act", Action::Pause.id()), ("data-arg", uuid)]),
            Does::Resume => line(&[("data-act", Action::Resume.id()), ("data-arg", uuid)]),
            Does::Reset => line(&[("data-act", Action::Reset.id()), ("data-arg", uuid)]),
            Does::SaveState => line(&[("data-act", Action::Save.id()), ("data-arg", uuid)]),
            Does::Shutdown => line(&[("data-act", Action::Shutdown.id()), ("data-arg", uuid)]),
            Does::PowerOff => line(&[("data-act", Action::PowerOff.id()), ("data-arg", uuid)]),
            Does::Fullscreen => line(&[("data-view", "fullscreen")]),
            // The item of the drives that are not there has it too.
            Does::Attach => line(&[("data-view", "attach")]),
            Does::FitGuest => line(&[("data-act", "fit"), ("data-arg", uuid)]),
            Does::Keys(keys) => line(&[("data-act", "keys"), ("data-arg", uuid), ("data-value", &keys.codes().join(" "))]),
            Does::EjectIso(index) => line(&[("data-act", "eject"), ("data-arg", &format!("{uuid}/{index}"))]),
            Does::Cable(index) => line(&[("data-act", "cable"), ("data-arg", &format!("{uuid}/{index}"))]),
            // There is no file of the user's computer to choose, but the images the page has.
            Does::ChooseIso(index) => {
                let images = model.images();
                if images.is_empty() {
                    item(html, menu, label, None, false, &[]);
                }
                let there = model.facts().and_then(|facts| facts.storage.cds.get(index)).map(|cd| cd.iso.as_str());
                for image in images {
                    let image = image.to_string_lossy();
                    let does = [("data-act", "insert"), ("data-arg", &*format!("{uuid}/{index}")), ("data-value", &*image)];
                    item(html, menu, &text::file_name(&image), Some(there == Some(&*image)), enabled, &does);
                }
            }
            // The item of a machine without devices is gray and asks for nothing.
            Does::Usb(key) => match model.usb().and_then(|usb| usb.request(key)) {
                Some(request) => {
                    let (act, arg) = usb_command(uuid, &request);
                    line(&[("data-act", act), ("data-arg", &arg)]);
                }
                None => line(&[]),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_lib::network::NetworkInfo;
    use qvirt_lib::storage::CdInfo;
    use qvirt_lib::usb::HostDevice;
    use qvirt_ui::lights::Device;
    use qvirt_ui::usb::Devices;
    use qvirt_web_text::Text;

    use crate::form::tests::facts;
    use crate::model::Model;
    use crate::model::tests::{machine, model};
    use crate::screen::Trouble;
    use crate::store::{Item, Store, Stored};
    use crate::view::regions;

    fn shown(at: &str, state: State) -> Model {
        let mut model = model(at);
        model.set_machines(vec![machine("a", state, "")]);
        let mut facts = facts();
        facts.networks = vec![NetworkInfo { link: true, ..NetworkInfo::default() }];
        facts.storage.cds = vec![CdInfo { iso: "/srv/<alpine>.iso".into(), ..CdInfo::default() }, CdInfo { drivers: true, ..CdInfo::default() }];
        model.facts = Some(("uuid-a".to_owned(), facts));
        model
    }

    fn region(model: &Model, id: &str) -> String {
        regions(model, &Text::new("en")).into_iter().find(|(known, _)| *known == id).expect("a region").1
    }

    #[test]
    fn a_machine_that_runs_has_its_screen_and_one_that_does_not_the_words_why() {
        let page = region(&shown("/m/uuid-a/screen", State::Running), "page");
        assert!(page.contains("data-screen=\"uuid-a\"") && page.contains("data-value=\"ControlLeft AltLeft Delete\">Ctrl+Alt+Del<"), "{page}");
        assert!(page.contains("data-view=\"detach\""), "{page}");
        let page = region(&shown("/m/uuid-a/screen", State::Saved), "page");
        assert!(!page.contains("data-screen") && page.contains("state is saved") && page.contains("data-act=\"start\" data-arg=\"uuid-a\">"), "{page}");
    }

    #[test]
    fn a_window_of_its_own_has_the_screen_and_its_menus_alone() {
        let mut model = shown("/m/uuid-a/window", State::Running);
        for id in ["strip", "account", "list", "tabs"] {
            assert_eq!(region(&model, id), "", "{id}");
        }
        let page = region(&model, "page");
        assert!(page.contains("data-screen=\"uuid-a\"") && page.contains("data-view=\"attach\"") && !page.contains("data-view=\"detach\""), "{page}");
        // Another machine does not take its place, and neither does its address change.
        model.set_machines(vec![machine("b", State::Running, "")]);
        assert_eq!((model.path().as_str(), region(&model, "page").contains("no longer")), ("/m/uuid-a/window", true));
    }

    #[test]
    fn the_menus_do_what_the_page_knows() {
        let mut model = shown("/m/uuid-a/window", State::Running);
        let image = Item { name: "arch.iso".into(), path: "/iso/arch.iso".into(), size: 1 };
        model.set_stored(Store::Images, Stored { items: vec![image], free: 0 });
        let page = region(&model, "page");
        assert!(page.contains("data-act=\"insert\" data-arg=\"uuid-a/0\" data-value=\"/iso/arch.iso\">arch.iso<"), "{page}");
        assert!(page.contains("aria-checked=\"true\" data-act=\"insert\" data-arg=\"uuid-a/0\" data-value=\"/srv/&lt;alpine&gt;.iso\">&lt;alpine&gt;.iso<"), "{page}");
        assert!(page.contains("data-act=\"cable\" data-arg=\"uuid-a/0\"") && page.contains("data-act=\"reset-machine\"") && page.contains("ControlLeft KeyW"), "{page}");
        // Without the devices of the host there is no menu of them.
        assert!(!page.contains("usb-attach"), "{page}");
        let stick = HostDevice { port: "1-6".into(), id: "0951:1666".into(), name: "Stick".into(), ..HostDevice::default() };
        let details = model.facts().expect("the machine").details.clone();
        model.usb = Some(("uuid-a".to_owned(), Devices::new(vec![stick], Vec::new(), &details)));
        let page = region(&model, "page");
        assert!(page.contains("aria-checked=\"false\" data-act=\"usb-attach\" data-arg=\"uuid-a/1-6\">Stick<"), "{page}");
        // A drive of the drivers is not among them.
        assert!(!page.contains("uuid-a/1\""), "{page}");
    }

    #[test]
    fn who_lost_the_keyboard_is_told_and_the_lights_show_what_is_busy() {
        let mut model = shown("/m/uuid-a/screen", State::Running);
        assert!(!region(&model, "page").contains("another window"));
        model.troubles.insert(("uuid-b".to_owned(), Trouble::Lost));
        assert!(!region(&model, "page").contains("another window"));
        model.troubles.insert(("uuid-a".to_owned(), Trouble::Lost));
        assert!(region(&model, "page").contains("another window"));
        model.troubles.insert(("uuid-a".to_owned(), Trouble::Large));
        assert!(region(&model, "page").contains("too large for the page"));
        assert_eq!(region(&model, "lights"), "");
        let device = |name: &str, busy| Device { name: name.into(), reads: 1, writes: 1, busy };
        model.devices = Some(("uuid-a".to_owned(), vec![device("disk", true), device("network", false)]));
        let lights = region(&model, "lights");
        assert!(lights.contains("light busy") && lights.contains("i-drive-harddisk") && lights.contains("popovertarget=\"cables\""), "{lights}");
    }
}
