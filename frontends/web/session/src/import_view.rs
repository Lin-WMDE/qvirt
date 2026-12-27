// SPDX-License-Identifier: GPL-3.0-only

//! The Import dialog: the choice of a file of `~/.qvirt/import` with the button that sends one,
//! and under it, once the daemon has read the file, what the machine becomes here.

use qvirt_ui::import::ImportForm;
use qvirt_ui::{fl, units};
use qvirt_web_text::Text;

use crate::form_view::{WIDE, input, row, select, words};
use crate::html::Html;
use crate::import::Import;
use crate::model::Model;
use crate::store::Store;
use crate::store_view::{place, uploads};
use crate::view::symbol;

/// The dialog while it is open.
pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    let Some(import) = &model.import else { return };
    let busy = import.busy();
    html.tag("dialog", &[("class", "form"), ("aria-labelledby", "import-title"), ("data-close", "import-close")], |html| {
        html.words("h1", &[("id", "import-title")], &fl!("import-title"));
        html.tag("div", &[("class", "fields")], |html| {
            html.tag("div", &[("class", "rows")], |html| file(html, model, import, page));
            uploads(html, model, page, Store::Imports);
            if import.reading {
                html.words("p", &[("role", "status")], &fl!("loading"));
            }
            if let Some(form) = &import.form {
                machine(html, form);
            }
        });
        if let Some(form) = import.form.as_ref().filter(|form| form.busy) {
            progress(html, form);
        }
        if let Some(error) = import.refused.as_ref().or(import.form.as_ref().and_then(|form| form.error.as_ref())) {
            html.words("p", &[("class", "problem"), ("role", "alert")], error);
        }
        html.tag("div", &[("class", "buttons")], |html| {
            // The import goes on without the dialog.
            html.words("button", &[("data-act", "import-close")], &if busy { fl!("close") } else { fl!("cancel") });
            let mut attributes = vec![("class", "suggested"), ("data-act", "import-confirmed")];
            attributes.extend((busy || import.form.as_ref().and_then(ImportForm::options).is_none()).then_some(("disabled", "")));
            html.words("button", &attributes, &fl!("import-confirm"));
        });
    });
}

fn file(html: &mut Html, model: &Model, import: &Import, page: &Text) {
    let (field, name) = ("import/file", page.import_file());
    let chosen = import.file.as_deref();
    if import.busy() {
        words(html, field, &name, chosen.unwrap_or_default());
        return;
    }
    let items = &model.stored(Store::Imports).items;
    let options: Vec<(String, String)> =
        std::iter::once((String::new(), page.import_none())).chain(items.iter().map(|item| (item.name.clone(), format!("{} ({})", item.name, units::size(item.size))))).collect();
    let place_of = chosen.map_or(Some(0), |chosen| items.iter().position(|item| item.name == chosen).map(|place| place + 1));
    row(html, "div", field, &name, Some(&place(model, page, Store::Imports)), |html| {
        select(html, field, &name, &options, place_of);
        if let Some(chosen) = chosen.filter(|chosen| Store::Imports.takes(chosen)) {
            let delete = fl!("delete");
            let label = format!("{delete}: {chosen}");
            html.tag("button", &[("class", "flat"), ("data-act", "import-delete"), ("data-arg", chosen), ("title", &delete), ("aria-label", &label)], |html| symbol(html, "edit-delete"));
        }
        html.words("button", &[("data-upload", field)], &page.image_upload());
    });
}

/// What can be changed of the machine, what comes with it and what does not.
fn machine(html: &mut Html, form: &ImportForm) {
    html.tag("div", &[("class", "rows")], |html| {
        for (field, name, value, hint) in [("import/name", fl!("field-name"), &form.name, String::new()), ("import/group", fl!("field-group"), &form.group, fl!("no-group"))] {
            if form.busy {
                words(html, field, &name, if value.is_empty() { &hint } else { value });
            } else {
                row(html, "label", field, &name, None, |html| input(html, field, &name, value, &hint, WIDE));
            }
        }
        if form.can_link() {
            row(html, "label", "import/link", &fl!("import-link"), Some(&fl!("import-link-hint")), |html| {
                let mut attributes = vec![("type", "checkbox"), ("role", "switch"), ("data-edit", "import/link")];
                attributes.extend(form.link.then_some(("checked", "")));
                attributes.extend(form.busy.then_some(("disabled", "")));
                html.void("input", &attributes);
            });
        }
    });
    if !form.link && !form.plan.disks.is_empty() {
        html.words("p", &[("class", "quiet")], &fl!("import-copy-total", size = units::size(form.copy_size())));
    }
    html.tag("div", &[("class", "rows")], |html| {
        for (place, (name, value)) in form.lines().iter().enumerate() {
            words(html, &format!("import/line-{place}"), name, value);
        }
    });
    let notes = form.notes();
    if !notes.is_empty() {
        html.words("h2", &[], &fl!("import-notes"));
        html.tag("ul", &[], |html| {
            for note in &notes {
                html.words("li", &[], note);
            }
        });
    }
}

fn progress(html: &mut Html, form: &ImportForm) {
    let words = form.progress_text();
    html.tag("div", &[("role", "status")], |html| {
        let mut attributes = vec![("aria-label", words.as_str())];
        let fraction = form.fraction().map(|fraction| fraction.to_string());
        attributes.extend(fraction.as_ref().map(|fraction| ("value", fraction.as_str())));
        html.tag("progress", &attributes, |_| {});
        html.words("p", &[("class", "quiet")], &words);
    });
}

#[cfg(test)]
mod tests {
    use qvirt_web_text::Text;

    use crate::html::Html;
    use crate::import::tests::{opened, plan};
    use crate::model::Model;

    fn drawn(model: &Model) -> String {
        let mut html = Html::default();
        super::dialog(&mut html, model, &Text::new("en"));
        html.finish()
    }

    #[test]
    fn a_file_first_and_then_what_it_becomes() {
        let mut model = opened();
        let html = drawn(&model);
        assert!(html.contains("<option value=\"win/win.vbox\">") && html.contains("data-act=\"import-confirmed\" disabled") && !html.contains("import/name"), "{html}");
        model.choose_import("win/win.vbox");
        assert!(drawn(&model).contains("<option value=\"win/win.vbox\" selected>"));
        model.import_read(Ok(plan()));
        let html = drawn(&model);
        assert!(html.contains("value=\"Win &lt;10&gt;\"") && html.contains("data-edit=\"import/link\"") && html.contains("<li>") && !html.contains("disabled"), "{html}");
        // One of several files is not the page's to delete.
        assert!(!html.contains("import-delete"));
        model.submit_import();
        let html = drawn(&model);
        assert!(html.contains("<progress") && !html.contains("data-edit=\"import/name\"") && !html.contains("data-upload"), "{html}");
        assert!(html.contains("data-act=\"import-confirmed\" disabled"));
    }

    #[test]
    fn an_appliance_is_copied_and_can_be_deleted() {
        let mut model = opened();
        model.choose_import("web.ova");
        model.import_read(Ok(plan()));
        let html = drawn(&model);
        assert!(html.contains("data-act=\"import-delete\" data-arg=\"web.ova\"") && !html.contains("import/link"), "{html}");
        model.choose_import("web.ova");
        model.import_read(Err("<b>no".into()));
        let html = drawn(&model);
        assert!(html.contains("role=\"alert\">&lt;b&gt;no<") && html.contains("data-act=\"import-confirmed\" disabled"), "{html}");
    }
}
