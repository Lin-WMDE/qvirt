// SPDX-License-Identifier: GPL-3.0-only

//! The window's own icons: every icon it draws, from the Qogir icon theme and QVirt's own logos
//! (res/icons, see res/icons/README.md), in a `GResource` under `qvirt-<name>`. No theme has those names, so the
//! window looks the same on every theme; symbolic ones still take the theme's text colour, as
//! GTK recolours them. A name the window carries no icon for, such as a machine's icon from
//! another set, goes to the theme as it is.

use std::borrow::Cow;

use gtk::{gdk, gio};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Registers the resource; before the first window.
pub fn register() {
    if let Err(error) = gio::resources_register_include!("icons.gresource") {
        tracing::error!("the window's own icons are not there: {error}");
    }
}

/// Gives the icons to the icon theme of `display`.
pub fn add_to_theme(display: &gdk::Display) {
    gtk::IconTheme::for_display(display).add_resource_path(RESOURCE);
}

/// The name the window draws `name` by: its own icon's where it carries one.
pub fn name(name: &str) -> Cow<'_, str> {
    if BUNDLED.contains(&name) { Cow::Owned(format!("qvirt-{name}")) } else { Cow::Borrowed(name) }
}

#[cfg(test)]
mod tests {
    use qvirt_ui::settings::Device;

    use super::{BUNDLED, name};

    #[test]
    fn every_icon_the_window_draws_is_its_own() {
        let devices = [Device::Memory, Device::Cpus, Device::Disk(0), Device::Cd(0), Device::Network(0), Device::Folder(0), Device::Video, Device::Usb, Device::Tpm];
        let machines = qvirt_lib::icons::ICONS.iter().map(|icon| icon.name);
        // The names the window's code gives by hand: the strip, the line tools, the lights
        // under a screen.
        let by_hand = [
            "list-add-symbolic",
            "document-import-symbolic",
            "media-playback-start-symbolic",
            "media-playback-pause-symbolic",
            "document-save-symbolic",
            "system-shutdown-symbolic",
            "process-stop-symbolic",
            "edit-clear-symbolic",
            "edit-copy-symbolic",
            "edit-delete-symbolic",
            "media-optical-symbolic",
            "media-eject-symbolic",
            "go-up-symbolic",
            "go-down-symbolic",
            "drive-harddisk-symbolic",
            "network-wired-symbolic",
            "network-wired-disconnected-symbolic",
        ];
        let missing: Vec<&str> = devices
            .into_iter()
            .map(qvirt_ui::text::device_icon)
            .chain(machines)
            .chain([qvirt_lib::icons::FALLBACK])
            .chain(by_hand)
            .filter(|icon| !BUNDLED.contains(icon))
            .collect();
        assert!(missing.is_empty(), "no icon of the window's own for {missing:?}");
    }

    #[test]
    fn names() {
        assert_eq!(name("media-memory-symbolic"), "qvirt-media-memory-symbolic");
        assert_eq!(name("some-other-icon"), "some-other-icon");
    }
}
