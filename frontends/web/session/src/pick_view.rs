// SPDX-License-Identifier: GPL-3.0-only

//! The choice of `pick.rs`: the list of what there is, each a button, and for the disks the one
//! that sends another.

use qvirt_ui::{fl, units};
use qvirt_web_text::Text;

use crate::html::Html;
use crate::model::Model;
use crate::store::{Item, Store};
use crate::store_view::{place, uploads};
use crate::view::symbol;

/// The dialog while something is being chosen.
pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    let Some(store) = model.pick.map(crate::pick::Pick::store) else { return };
    let disks = store == Store::Disks;
    html.tag("dialog", &[("class", "form"), ("aria-labelledby", "pick-title"), ("data-close", "pick-close")], |html| {
        html.words("h1", &[("id", "pick-title")], &if disks { fl!("choose-image-title") } else { fl!("choose-folder-title") });
        html.words("p", &[("class", "quiet")], &place(model, page, store));
        html.tag("div", &[("class", "fields")], |html| {
            uploads(html, model, page, store);
            let stored = model.stored(store);
            if stored.items.is_empty() {
                // Until it is read, there is no room in it either.
                if stored.free > 0 {
                    html.words("p", &[], &if disks { page.disks_none() } else { page.folders_none() });
                }
                return;
            }
            html.tag("div", &[("class", "rows")], |html| {
                for item in &stored.items {
                    line(html, item, disks, model.can_pick(item));
                }
            });
        });
        html.tag("div", &[("class", "buttons")], |html| {
            if disks {
                html.words("button", &[("data-upload", "disk/")], &page.image_upload());
            }
            html.tag("span", &[("class", "spring")], |_| {});
            html.words("button", &[("data-act", "pick-close")], &fl!("cancel"));
        });
    });
}

fn line(html: &mut Html, item: &Item, disk: bool, free: bool) {
    html.tag("div", &[("class", "row pick"), ("id", &format!("pick-{}", item.name))], |html| {
        let mut attributes = vec![("class", "flat device"), ("data-act", "pick"), ("data-arg", item.name.as_str())];
        attributes.extend((!free).then_some(("disabled", "")));
        html.tag("button", &attributes, |html| {
            symbol(html, if disk { "drive-harddisk" } else { "folder-publicshare" });
            html.tag("span", &[("class", "about")], |html| {
                html.words("span", &[], &item.name);
                if disk {
                    html.words("span", &[("class", "quiet")], &units::size(item.size));
                }
            });
        });
        if disk {
            let name = fl!("delete");
            html.tag("button", &[("class", "flat"), ("data-act", "disk-delete"), ("data-arg", &item.name), ("title", &name), ("aria-label", &format!("{name}: {}", item.name))], |html| symbol(html, "edit-delete"));
        }
    });
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_web_text::Text;

    use crate::form::tests::{formed, stored_in};
    use crate::html::Html;
    use crate::model::Model;
    use crate::store::Store;

    fn drawn(model: &Model) -> String {
        let mut html = Html::default();
        super::dialog(&mut html, model, &Text::new("en"));
        html.finish()
    }

    #[test]
    fn the_choice_shows_what_there_is_and_deletes_only_disks() {
        let mut model = formed(State::Stopped);
        assert_eq!(drawn(&model), "");
        model.open_pick("image");
        assert!(!drawn(&model).contains("no disks yet"));
        model.set_stored(Store::Disks, stored_in(Store::Disks, &[]));
        assert!(drawn(&model).contains("no disks yet"));
        model.set_stored(Store::Disks, stored_in(Store::Disks, &["old.vmdk", "\"><b>.raw"]));
        model.set_stored(Store::Folders, stored_in(Store::Folders, &["docs"]));
        let disks = drawn(&model);
        assert_eq!((disks.matches("data-act=\"pick\"").count(), disks.matches("data-act=\"disk-delete\"").count(), disks.matches("data-upload").count()), (2, 2, 1));
        assert!(!disks.contains("<b>") && !disks.contains(" disabled"), "{disks}");
        model.take_pick("old.vmdk");
        model.open_pick("image");
        assert_eq!(drawn(&model).matches(" disabled").count(), 1);
        model.open_pick("folder");
        let folders = drawn(&model);
        assert!(folders.contains("data-arg=\"docs\"") && !folders.contains("delete") && !folders.contains("data-upload"), "{folders}");
    }
}
