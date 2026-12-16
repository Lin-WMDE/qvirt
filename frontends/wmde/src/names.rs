// SPDX-License-Identifier: GPL-3.0-only

//! The names of templates, hardware and states come from `qvirt_ui::names`; here the icons the
//! window draws them with, from the icon theme.

use cosmic::widget::icon;
use qvirt_lib::template::TEMPLATES;

pub use qvirt_ui::names::*;

/// A theme icon by name, as the stack's lists draw them: the full-colour art at 16 px.
pub fn icon_handle(name: &str) -> icon::Handle {
    icon::from_name(name.to_owned()).prefer_svg(true).size(16).handle()
}

/// The icon theme has `name`, by that name alone, without the shorter names libcosmic falls
/// back to: a button whose icon the theme has not shows its name instead of nothing.
pub fn has_icon(name: &str) -> bool {
    icon::from_name(name.to_owned()).fallback(None).path().is_some()
}

/// A machine's icon as the theme has it: `name`, else `computer`, else `computer-symbolic`; a
/// theme with none of them leaves the place empty, as libcosmic draws an icon it does not find.
pub fn machine_icon_handle(name: &str) -> icon::Handle {
    let found = [name, "computer", "computer-symbolic"].into_iter().find(|each| has_icon(each)).unwrap_or(name);
    icon_handle(found)
}

/// Every template's icon, in the order of `TEMPLATES`, for the same dropdown.
pub fn template_icons() -> Vec<icon::Handle> {
    TEMPLATES
        .iter()
        .map(|template| icon::from_name(template.icon).prefer_svg(true).size(16).handle())
        .collect()
}
