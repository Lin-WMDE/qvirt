// SPDX-License-Identifier: GPL-3.0-only

//! The icons a machine may wear: freedesktop names of the icon theme. A new machine wears its
//! template's; the user picks another from this list. A front end names the generic ones in its
//! own language, by icon name.

/// The fallback for a machine without an icon of its own and without a template.
pub const FALLBACK: &str = "computer";

/// An icon a machine may take: the theme's name, and the system's own name for a system logo;
/// `None` for the generic ones.
pub const ICONS: &[(&str, Option<&str>)] = &[
    ("distributor-logo-archlinux", Some("Arch Linux")),
    ("distributor-logo-debian", Some("Debian")),
    ("distributor-logo-ubuntu", Some("Ubuntu")),
    ("distributor-logo-linux-mint", Some("Linux Mint")),
    ("distributor-logo-fedora", Some("Fedora")),
    ("distributor-logo-opensuse", Some("openSUSE")),
    ("distributor-logo-manjaro", Some("Manjaro")),
    ("distributor-logo-pop-os", Some("Pop!_OS")),
    ("distributor-logo-elementary", Some("elementary OS")),
    ("distributor-logo-endeavouros", Some("EndeavourOS")),
    ("distributor-logo-kali", Some("Kali Linux")),
    ("distributor-logo-gentoo", Some("Gentoo")),
    ("distributor-logo-centos", Some("CentOS")),
    ("distributor-logo-rhel", Some("Red Hat Enterprise Linux")),
    ("distributor-logo-nixos", Some("NixOS")),
    ("distributor-logo-void", Some("Void Linux")),
    ("distributor-logo", Some("Linux")),
    ("windows", Some("Windows")),
    ("computer", None),
    ("network-server", None),
    ("applications-games", None),
    ("applications-development", None),
    ("utilities-terminal", None),
    ("applications-multimedia", None),
    ("applications-office", None),
    ("applications-graphics", None),
    ("applications-science", None),
    ("applications-internet", None),
    ("drive-harddisk", None),
];

#[must_use]
pub fn known(name: &str) -> bool {
    ICONS.iter().any(|(icon, _)| *icon == name)
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK, known};
    use crate::template::TEMPLATES;

    #[test]
    fn every_template_wears_an_icon_of_the_list() {
        for template in TEMPLATES {
            assert!(known(template.icon), "{}", template.icon);
        }
        assert!(known(FALLBACK));
        assert!(!known("firefox"));
    }
}
