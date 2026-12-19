// SPDX-License-Identifier: GPL-3.0-only

//! The icons a machine may wear: freedesktop names of the icon theme, in groups. A new machine
//! wears its template's; the user picks another from this list. A front end names the groups
//! and the generic icons in its own language.

/// The fallback for a machine without an icon of its own and without a template.
pub const FALLBACK: &str = "computer";

/// The icons of the list QVirt carries itself, as no icon theme has them: the files of
/// `res/icons/hicolor/scalable/apps`, installed into the hicolor theme with the daemon.
pub const OWN: [&str; 3] = ["distributor-logo-alpine", "distributor-logo-armbian", "tux"];

/// How a front end groups the icons, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Logos of systems.
    System,
    /// What a server does.
    Service,
    /// What a desktop is for.
    Software,
    Other,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::System, Group::Service, Group::Software, Group::Other];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineIcon {
    /// The theme's name, which `machine.toml` and the bus carry.
    pub name: &'static str,
    /// The system's own name for a system logo; `None` for a generic icon.
    pub title: Option<&'static str>,
    pub group: Group,
}

const fn system(name: &'static str, title: &'static str) -> MachineIcon {
    MachineIcon { name, title: Some(title), group: Group::System }
}

const fn generic(name: &'static str, group: Group) -> MachineIcon {
    MachineIcon { name, title: None, group }
}

/// Every icon a machine may take, by group.
pub const ICONS: &[MachineIcon] = &[
    system("distributor-logo-archlinux", "Arch Linux"),
    system("distributor-logo-debian", "Debian"),
    system("distributor-logo-ubuntu", "Ubuntu"),
    system("distributor-logo-linux-mint", "Linux Mint"),
    system("distributor-logo-fedora", "Fedora"),
    system("distributor-logo-opensuse", "openSUSE"),
    system("distributor-logo-manjaro", "Manjaro"),
    system("distributor-logo-pop-os", "Pop!_OS"),
    system("distributor-logo-elementary", "elementary OS"),
    system("distributor-logo-endeavouros", "EndeavourOS"),
    system("distributor-logo-kali", "Kali Linux"),
    system("distributor-logo-gentoo", "Gentoo"),
    system("distributor-logo-centos", "CentOS"),
    system("distributor-logo-raspbian", "Raspberry Pi OS"),
    system("distributor-logo-rhel", "Red Hat Enterprise Linux"),
    system("distributor-logo-nixos", "NixOS"),
    system("distributor-logo-void", "Void Linux"),
    system("distributor-logo-alpine", "Alpine Linux"),
    system("distributor-logo-armbian", "Armbian"),
    system("tux", "Linux"),
    system("windows", "Windows"),
    generic("network-server", Group::Service),
    generic("applications-internet", Group::Service),
    generic("mail-client", Group::Service),
    generic("folder-remote", Group::Service),
    generic("drive-harddisk", Group::Service),
    generic("printer", Group::Service),
    generic("network-workgroup", Group::Service),
    generic("security-medium", Group::Service),
    generic("applications-games", Group::Software),
    generic("applications-development", Group::Software),
    generic("utilities-terminal", Group::Software),
    generic("applications-multimedia", Group::Software),
    generic("applications-office", Group::Software),
    generic("applications-graphics", Group::Software),
    generic("applications-science", Group::Software),
    generic("utilities-system-monitor", Group::Software),
    generic("computer", Group::Other),
    generic("applications-utilities", Group::Other),
];

#[must_use]
pub fn known(name: &str) -> bool {
    ICONS.iter().any(|icon| icon.name == name)
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK, Group, ICONS, OWN, known};
    use crate::template::TEMPLATES;

    #[test]
    fn every_template_wears_an_icon_of_the_list() {
        for template in TEMPLATES {
            assert!(known(template.icon), "{}", template.icon);
        }
        assert!(known(FALLBACK));
        assert!(!known("firefox"));
    }

    #[test]
    fn the_icons_qvirt_carries_are_there_and_on_the_list() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../res/icons/hicolor/scalable/apps");
        for name in OWN {
            assert!(known(name), "{name}");
            assert!(dir.join(format!("{name}.svg")).is_file(), "{name}");
        }
        // The theme's own distributor logo is the host's system, not a guest's.
        assert!(!known("distributor-logo"));
    }

    #[test]
    fn every_group_has_icons_and_only_logos_have_titles() {
        for group in Group::ALL {
            assert!(ICONS.iter().any(|icon| icon.group == group), "{group:?}");
        }
        for icon in ICONS {
            assert_eq!(icon.title.is_some(), icon.group == Group::System, "{}", icon.name);
        }
    }
}
