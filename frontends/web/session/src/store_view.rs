// SPDX-License-Identifier: GPL-3.0-only

//! The files of `store.rs`: where they are and what is on its way there, and of the images the
//! list and the choice of one with the button that sends another. A button that sends a file has `data-upload`, the field
//! the file goes into once it is there.

use qvirt_ui::{fl, units};
use qvirt_web_text::Text;

use crate::form_view::{row, select};
use crate::html::Html;
use crate::model::Model;
use crate::store::Store;
use crate::view::symbol;

/// Where the files are and how much room is left there.
pub fn place(model: &Model, page: &Text, store: Store) -> String {
    let (directory, host) = (store.directory().to_string_lossy().into_owned(), &model.account.host);
    let from = match store {
        Store::Images => page.images_from(&directory, host),
        Store::Imports => page.imports_from(&directory, host),
        Store::Disks => page.disks_from(&directory, host),
        // Nothing is sent there.
        Store::Folders => return page.folders_from(&directory, host),
    };
    let free = model.stored(store).free;
    if free == 0 { from } else { format!("{from} {}.", page.images_free(&units::size(free))) }
}

/// The choice of an image for `field`, and the button that sends one `into` it.
#[allow(clippy::too_many_arguments)] // reason: one row, whose words two pages have
pub fn choice(html: &mut Html, model: &Model, page: &Text, field: &str, name: &str, options: &[(String, String)], chosen: Option<usize>, into: &str) {
    row(html, "div", field, name, Some(&place(model, page, Store::Images)), |html| {
        select(html, field, name, options, chosen);
        html.words("button", &[("data-upload", into)], &page.image_upload());
    });
}

/// What is on its way, and what did not get there.
pub fn uploads(html: &mut Html, model: &Model, page: &Text, store: Store) {
    let mut uploads = model.uploads.iter().filter(|upload| upload.store == store).peekable();
    if uploads.peek().is_none() {
        return;
    }
    html.tag("div", &[("class", "rows")], |html| {
        for upload in uploads {
            let id = upload.id.to_string();
            html.tag("div", &[("class", "row"), ("id", &format!("upload-{id}"))], |html| {
                html.tag("span", &[("class", "about")], |html| {
                    html.words("span", &[], &upload.name);
                    if let Some(failed) = &upload.failed {
                        html.words("span", &[("class", "wrong")], failed);
                    } else {
                        let (done, total) = (upload.received.to_string(), upload.total.max(1).to_string());
                        html.tag("progress", &[("value", &done), ("max", &total), ("aria-label", &upload.name)], |_| {});
                        html.words("span", &[("class", "quiet")], &page.image_progress(&units::size(upload.received), &units::size(upload.total)));
                    }
                });
                let name = if upload.failed.is_some() { fl!("close") } else { fl!("cancel") };
                html.words("button", &[("data-act", "upload-stop"), ("data-arg", &id)], &name);
            });
        }
    });
}

/// The list of the images while it is open.
pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    if !model.store {
        return;
    }
    html.tag("dialog", &[("class", "form"), ("aria-labelledby", "images-title"), ("data-close", "images-close")], |html| {
        html.words("h1", &[("id", "images-title")], &page.images());
        html.words("p", &[("class", "quiet")], &place(model, page, Store::Images));
        html.tag("div", &[("class", "fields")], |html| {
            uploads(html, model, page, Store::Images);
            if model.stored(Store::Images).items.is_empty() {
                html.words("p", &[], &page.images_none());
                return;
            }
            html.tag("div", &[("class", "rows")], |html| {
                for image in &model.stored(Store::Images).items {
                    html.tag("div", &[("class", "row"), ("id", &format!("image-{}", image.name))], |html| {
                        html.tag("span", &[("class", "about")], |html| {
                            html.words("span", &[], &image.name);
                            html.words("span", &[("class", "quiet")], &units::size(image.size));
                        });
                        let name = fl!("delete");
                        html.tag("button", &[("class", "flat"), ("data-act", "image-delete"), ("data-arg", &image.name), ("title", &name), ("aria-label", &format!("{name}: {}", image.name))], |html| symbol(html, "edit-delete"));
                    });
                }
            });
        });
        html.tag("div", &[("class", "buttons")], |html| {
            html.words("button", &[("data-upload", "")], &page.image_upload());
            html.tag("span", &[("class", "spring")], |_| {});
            html.words("button", &[("class", "suggested"), ("data-act", "images-close")], &fl!("close"));
        });
    });
}

#[cfg(test)]
mod tests {
    use qvirt_web_text::Text;

    use crate::form::tests::stored;
    use crate::html::Html;
    use crate::model::tests::model;
    use crate::store::Store;

    #[test]
    fn the_list_has_every_image_and_its_name_stays_words() {
        let mut model = model("/");
        let drawn = |model: &crate::model::Model| {
            let mut html = Html::default();
            super::dialog(&mut html, model, &Text::new("en"));
            html.finish()
        };
        assert_eq!(drawn(&model), "");
        model.store = true;
        assert!(drawn(&model).contains("no images yet"));
        model.set_stored(Store::Images, stored(&["alpine.iso", "\"><b>.iso"]));
        let html = drawn(&model);
        assert_eq!(html.matches("data-act=\"image-delete\"").count(), 2);
        assert!(html.contains("data-arg=\"alpine.iso\"") && html.contains("GB free.<") && !html.contains("<b>"), "{html}");
    }
}
