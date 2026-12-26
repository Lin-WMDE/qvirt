// SPDX-License-Identifier: GPL-3.0-only

//! The New dialog, as the windows have it: a name, an image, a system and a group, and in the
//! expert mode the numbers and the hardware of the system's template.

use qvirt_lib::hardware::{Board, Firmware, Nic, Usb, Video};
use qvirt_ui::create::Form;
use qvirt_ui::fields::MACHINE_BUSES;
use qvirt_ui::{fl, names, units};
use qvirt_web_text::Text;

use crate::form_view::{NUMBER, WIDE, input, places, row, select, words};
use crate::html::Html;
use crate::model::Model;
use crate::store::Store;
use crate::store_view::{choice, uploads};
use crate::view::machine_icon;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// The dialog while it is open.
pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    let Some(form) = &model.new else { return };
    html.tag("dialog", &[("class", "form"), ("aria-labelledby", "new-title"), ("data-close", "new-close")], |html| {
        html.words("h1", &[("id", "new-title")], &fl!("create-title"));
        html.tag("div", &[("class", "fields")], |html| {
            html.tag("div", &[("class", "rows")], |html| system(html, model, form, page));
            uploads(html, model, page, Store::Images);
            if form.expert {
                html.tag("div", &[("class", "rows")], |html| numbers(html, form));
                html.tag("div", &[("class", "rows")], |html| hardware(html, form));
            } else {
                summary(html, form);
            }
        });
        // Why the button is off, where the fields do not show it, and what the daemon said.
        for (class, said) in [("", form.obstacle()), ("problem", form.error.clone())] {
            if let Some(said) = said {
                html.words("p", &[("class", class)], &said);
            }
        }
        html.tag("div", &[("class", "buttons")], |html| {
            let mode = if form.expert { fl!("basic-mode") } else { fl!("expert-mode") };
            let off = |off: bool| if off { ("disabled", "") } else { ("type", "button") };
            html.words("button", &[("class", "flat"), ("data-act", "new-mode"), off(form.busy)], &mode);
            html.tag("span", &[("class", "spring")], |_| {});
            html.words("button", &[("data-act", "new-close")], &fl!("cancel"));
            html.words("button", &[("class", "suggested"), ("data-act", "new-create"), off(form.busy || form.request().is_none())], &fl!("create"));
        });
    });
}

fn system(html: &mut Html, model: &Model, form: &Form, page: &Text) {
    let line = |html: &mut Html, field: &str, name: &str, value: &str, hint: &str| {
        row(html, "label", field, name, None, |html| input(html, field, name, value, hint, WIDE));
    };
    line(html, "new/name", &fl!("field-name"), &form.name, "");
    let chosen = form.iso.as_ref().or(form.image.as_ref());
    let options: Vec<(String, String)> = std::iter::once((String::new(), fl!("no-iso"))).chain(model.stored(Store::Images).items.iter().map(|image| (image.name.clone(), image.name.clone()))).collect();
    let place = chosen.map_or(Some(0), |chosen| model.stored(Store::Images).items.iter().position(|image| image.path == *chosen).map(|place| place + 1));
    choice(html, model, page, "new/image", &fl!("field-image"), &options, place, "new/image");
    // The architecture first, then a system of it: one list of every template is too long.
    among(html, "new/arch", &fl!("field-arch"), None, form.platform_labels.iter().cloned(), form.platform_index());
    let name = fl!("field-os");
    row(html, "label", "new/os", &name, None, |html| {
        machine_icon(html, form.template.icon, "24");
        select(html, "new/os", &name, &places(form.os_labels.iter().cloned()), form.template_index());
    });
    line(html, "new/group", &fl!("field-group"), &form.group, &fl!("no-group"));
}

fn among(html: &mut Html, field: &str, name: &str, more: Option<&str>, labels: impl Iterator<Item = String>, chosen: Option<usize>) {
    row(html, "label", field, name, more, |html| select(html, field, name, &places(labels), chosen));
}

/// A choice among everything of a kind.
fn all<T: Copy + PartialEq>(html: &mut Html, field: &str, name: &str, more: Option<&str>, all: &[T], chosen: T, words: impl Fn(T) -> &'static str) {
    among(html, field, name, more, all.iter().map(|each| words(*each).to_owned()), all.iter().position(|each| *each == chosen));
}

fn numbers(html: &mut Html, form: &Form) {
    for (field, name, value) in [("new/memory", fl!("field-memory"), &form.memory_mib), ("new/cpus", fl!("field-cpus"), &form.cpus), ("new/disk", fl!("field-disk"), &form.disk_gib)] {
        // A board's memory and processors are the board's.
        if form.board() && field != "new/disk" {
            words(html, field, &name, value);
        } else {
            row(html, "label", field, &name, None, |html| input(html, field, &name, value, "", NUMBER));
        }
    }
}

fn hardware(html: &mut Html, form: &Form) {
    let hardware = form.hardware;
    if hardware.board != Board::Generic {
        words(html, "new/board", &fl!("field-board"), names::board(hardware.board));
        words(html, "new/firmware", &fl!("field-firmware"), &fl!("boot-from-card"));
        return;
    }
    all(html, "new/firmware", &fl!("field-firmware"), None, Firmware::ALL, hardware.firmware, names::firmware);
    all(html, "new/disk-bus", &fl!("field-disk-bus"), None, MACHINE_BUSES, hardware.disk_bus, names::disk_bus);
    all(html, "new/nic", &fl!("field-nic"), None, Nic::ALL, hardware.nic, names::nic);
    all(html, "new/video", &fl!("field-video"), Some(&fl!("video-fit-hint")), Video::ALL, hardware.video, names::video);
    all(html, "new/usb", &fl!("field-usb"), None, Usb::ALL, hardware.usb, names::usb);
    for (field, name, on) in [("new/tpm", "TPM 2.0".to_owned(), hardware.tpm), ("new/drivers", fl!("field-drivers"), hardware.drivers)] {
        row(html, "label", field, &name, None, |html| {
            let mut attributes = vec![("type", "checkbox"), ("role", "switch"), ("data-edit", field)];
            attributes.extend(on.then_some(("checked", "")));
            html.void("input", &attributes);
        });
    }
}

/// What the template gives, so that the basic mode hides nothing it decides.
fn summary(html: &mut Html, form: &Form) {
    let template = form.template;
    let given = fl!(
        "template-summary",
        memory = units::size(u64::from(template.memory_mib) * MIB),
        cpus = template.cpus,
        disk = units::size(u64::from(template.disk_gib) * GIB)
    );
    html.words("p", &[("class", "quiet")], &format!("{given}\n{}", names::hardware(template.hardware)));
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_web_text::Text;

    use crate::form::tests::stored;
    use crate::html::Html;
    use crate::store::Store;
    use crate::model::Model;
    use crate::model::tests::{machine, model};

    fn drawn(model: &Model) -> String {
        let mut html = Html::default();
        super::dialog(&mut html, model, &Text::new("en"));
        html.finish()
    }

    /// The names of the fields drawn.
    fn fields(html: &str) -> Vec<String> {
        html.split("data-edit=\"").skip(1).filter_map(|rest| rest.split('"').next()).map(str::to_owned).collect()
    }

    fn opened(expert: bool) -> Model {
        let mut model = model("/");
        model.set_machines(vec![machine("a", State::Stopped, "")]);
        model.set_stored(Store::Images, stored(&["alpine.iso", "raspios.img.xz", "<b>.iso"]));
        model.expert = expert;
        model.open_new();
        model
    }

    #[test]
    fn every_field_drawn_is_taken() {
        for (expert, image) in [(false, ""), (true, ""), (true, "raspios.img.xz")] {
            let mut model = opened(expert);
            assert!(model.edit_new("image", image));
            let fields = fields(&drawn(&model));
            assert!(fields.len() >= 5, "{fields:?}");
            for field in fields {
                let own = field.strip_prefix("new/").expect("a field of the dialog").to_owned();
                // A place of a list is taken by a list, a word by a field, and a switch takes anything.
                let value = if own == "image" { image } else { "0" };
                assert!(model.edit_new(&own, value), "{field}");
                assert!(drawn(&model).contains(&format!("data-edit=\"{field}\"")) || own == "arch" || own == "os", "{field}");
            }
        }
    }

    #[test]
    fn the_button_waits_for_a_name_and_the_error_is_in_the_dialog() {
        let mut model = opened(false);
        let create = |html: &str| html.split("<button").find(|button| button.contains("\"new-create\"")).expect("the button").to_owned();
        assert!(create(&drawn(&model)).contains("disabled"));
        assert!(model.edit_new("name", "<i>box</i>"));
        assert!(!create(&drawn(&model)).contains("disabled"));
        assert!(model.submit_new().is_some() && create(&drawn(&model)).contains("disabled"));
        let form = model.new.as_mut().expect("the dialog");
        (form.busy, form.error) = (false, Some("a machine named <i>box</i> exists".into()));
        let html = drawn(&model);
        assert!(html.contains("class=\"problem\">a machine named &lt;i&gt;box&lt;/i&gt; exists<") && !html.contains("<i>") && !html.contains("<b>"), "{html}");
    }
}
