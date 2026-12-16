// SPDX-License-Identifier: GPL-3.0-only

//! Templates of guest systems: what a new machine gets for a system when nobody says otherwise.
//! The numbers start from VirtualBox's table of guest OS types (`Global::sOSTypes` in
//! `src/VBox/Main/src-all/Global.cpp`) and are raised for today's installers; the hardware is
//! what the system has drivers for out of the box.

use crate::hardware::{Arch, Board, Clock, DiskBus, Firmware, Hardware, Nic, Usb, Video};

/// How a front end groups the templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Linux,
    Windows,
    Other,
    /// Single-board computers: their system comes as an image of their SD card.
    Board,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    /// What `machine.toml` and the bus carry.
    pub id: &'static str,
    /// The system's own name; `None` for the generic templates, which a front end names in its
    /// own language by id.
    pub name: Option<&'static str>,
    /// A 32-bit edition: a front end says so after the name.
    pub bits32: bool,
    pub family: Family,
    /// An icon of the icon theme.
    pub icon: &'static str,
    pub memory_mib: u32,
    pub cpus: u32,
    pub disk_gib: u32,
    pub hardware: Hardware,
}

/// The template of a machine whose system nobody named.
pub const FALLBACK: &str = "linux";
/// The template of an ARM machine whose system nobody named, as an ARM image without a known
/// label gets it.
pub const FALLBACK_ARM: &str = "linux-arm64";

const LINUX: Hardware = Hardware {
    arch: Arch::X86_64,
    board: Board::Generic,
    firmware: Firmware::Uefi,
    disk_bus: DiskBus::Virtio,
    nic: Nic::Virtio,
    video: Video::Virtio,
    usb: Usb::Xhci,
    tpm: false,
    drivers: false,
    clock: Clock::Utc,
    hyperv: false,
};

/// 64-bit ARM on QEMU's `virt` machine: the Linux devices, which are the only ones such a
/// machine takes (`Hardware::conflict`). It runs under TCG on an x86 host.
const ARM_LINUX: Hardware = Hardware { arch: Arch::Aarch64, ..LINUX };

/// Windows 8 and later: AHCI and the 82574L have drivers in the installer, virtio does not.
const WINDOWS: Hardware = Hardware {
    arch: Arch::X86_64,
    board: Board::Generic,
    firmware: Firmware::Uefi,
    disk_bus: DiskBus::Sata,
    nic: Nic::E1000e,
    video: Video::Vga,
    usb: Usb::Xhci,
    tpm: false,
    drivers: false,
    clock: Clock::Localtime,
    hyperv: true,
};

/// Windows 10 and the servers from 2016: the virtio-win image has drivers for them signed by
/// Microsoft, so they get it in a second drive.
const WINDOWS_10: Hardware = Hardware {
    drivers: true,
    ..WINDOWS
};

/// Windows 11 checks for TPM 2.0 and a firmware that can do Secure Boot.
const WINDOWS_11: Hardware = Hardware {
    firmware: Firmware::UefiSecureBoot,
    tpm: true,
    ..WINDOWS_10
};

/// 32-bit Windows boots no 64-bit UEFI.
const WINDOWS_32: Hardware = Hardware {
    firmware: Firmware::Bios,
    ..WINDOWS
};

/// Vista and 7: no xHCI driver, and 7 hangs on OVMF without a legacy video BIOS.
const WINDOWS_7: Hardware = Hardware {
    arch: Arch::X86_64,
    board: Board::Generic,
    firmware: Firmware::Bios,
    disk_bus: DiskBus::Sata,
    nic: Nic::E1000,
    video: Video::Vga,
    usb: Usb::Uhci,
    tpm: false,
    drivers: false,
    clock: Clock::Localtime,
    hyperv: true,
};

/// XP, 2000 and Server 2003: no AHCI driver in the installer, so an IDE disk and an i440FX
/// machine.
const WINDOWS_XP: Hardware = Hardware {
    arch: Arch::X86_64,
    board: Board::Generic,
    firmware: Firmware::Bios,
    disk_bus: DiskBus::Ide,
    nic: Nic::Rtl8139,
    video: Video::Cirrus,
    usb: Usb::Uhci,
    tpm: false,
    drivers: false,
    clock: Clock::Localtime,
    hyperv: false,
};

/// Devices most systems have drivers for.
const OTHER: Hardware = Hardware {
    arch: Arch::X86_64,
    board: Board::Generic,
    firmware: Firmware::Uefi,
    disk_bus: DiskBus::Sata,
    nic: Nic::E1000e,
    video: Video::Vga,
    usb: Usb::Xhci,
    tpm: false,
    drivers: false,
    clock: Clock::Utc,
    hyperv: false,
};

const fn linux(id: &'static str, name: Option<&'static str>, icon: &'static str, memory_mib: u32, cpus: u32, disk_gib: u32) -> Template {
    Template { id, name, bits32: false, family: Family::Linux, icon, memory_mib, cpus, disk_gib, hardware: LINUX }
}

const fn arm(id: &'static str, name: Option<&'static str>, icon: &'static str, memory_mib: u32, cpus: u32, disk_gib: u32) -> Template {
    Template { id, name, bits32: false, family: Family::Linux, icon, memory_mib, cpus, disk_gib, hardware: ARM_LINUX }
}

/// A board's: its memory and processors are the board's, its disk the SD card an image is
/// written to.
const fn board(id: &'static str, name: &'static str, board: Board, disk_gib: u32) -> Template {
    let (memory_mib, cpus) = match board.size() {
        Some(size) => size,
        None => (0, 0),
    };
    Template {
        id,
        name: Some(name),
        bits32: false,
        family: Family::Board,
        icon: "distributor-logo-raspbian",
        memory_mib,
        cpus,
        disk_gib,
        hardware: board.hardware(),
    }
}

const fn windows(id: &'static str, name: &'static str, bits32: bool, memory_mib: u32, cpus: u32, disk_gib: u32, hardware: Hardware) -> Template {
    Template { id, name: Some(name), bits32, family: Family::Windows, icon: "windows", memory_mib, cpus, disk_gib, hardware }
}

/// Every template, in the order a front end lists them.
pub const TEMPLATES: &[Template] = &[
    linux("arch", Some("Arch Linux"), "distributor-logo-archlinux", 2048, 2, 20),
    linux("debian", Some("Debian"), "distributor-logo-debian", 2048, 2, 20),
    linux("ubuntu", Some("Ubuntu"), "distributor-logo-ubuntu", 4096, 2, 25),
    linux("mint", Some("Linux Mint"), "distributor-logo-linux-mint", 4096, 2, 25),
    linux("fedora", Some("Fedora"), "distributor-logo-fedora", 4096, 2, 20),
    linux("opensuse", Some("openSUSE"), "distributor-logo-opensuse", 2048, 2, 20),
    linux("alpine", Some("Alpine Linux"), "distributor-logo", 1024, 1, 8),
    linux(FALLBACK, None, "distributor-logo", 2048, 2, 20),
    arm("debian-arm64", Some("Debian"), "distributor-logo-debian", 2048, 2, 20),
    arm("ubuntu-arm64", Some("Ubuntu"), "distributor-logo-ubuntu", 4096, 2, 25),
    arm("fedora-arm64", Some("Fedora"), "distributor-logo-fedora", 4096, 2, 20),
    arm("opensuse-arm64", Some("openSUSE"), "distributor-logo-opensuse", 2048, 2, 20),
    arm("alpine-arm64", Some("Alpine Linux"), "distributor-logo", 1024, 1, 8),
    // Armbian's image for UEFI machines: the system of Orange Pi, Rock, Pine and other boards
    // QEMU does not emulate, on `virt`.
    arm("armbian-arm64", Some("Armbian"), "distributor-logo", 2048, 2, 8),
    arm(FALLBACK_ARM, None, "distributor-logo", 2048, 2, 20),
    board("rpi3", "Raspberry Pi 3", Board::Raspi3b, 8),
    board("rpi4", "Raspberry Pi 4", Board::Raspi4b, 8),
    // QEMU has no Pi 5: a system for it boots on the Pi 4, whose kernel its image carries too.
    board("rpi5", "Raspberry Pi 5", Board::Raspi4b, 8),
    windows("windows11", "Windows 11", false, 4096, 2, 80, WINDOWS_11),
    windows("windows10", "Windows 10", false, 4096, 2, 64, WINDOWS_10),
    windows("windows10-32", "Windows 10", true, 2048, 2, 32, WINDOWS_32),
    windows("windows81", "Windows 8.1", false, 2048, 2, 40, WINDOWS),
    windows("windows81-32", "Windows 8.1", true, 2048, 2, 32, WINDOWS_32),
    windows("windows7", "Windows 7", false, 2048, 2, 32, WINDOWS_7),
    windows("windows7-32", "Windows 7", true, 2048, 2, 32, WINDOWS_7),
    windows("windowsvista", "Windows Vista", false, 2048, 2, 32, WINDOWS_7),
    windows("windowsvista-32", "Windows Vista", true, 2048, 2, 32, WINDOWS_7),
    windows("windowsxp", "Windows XP", true, 1024, 1, 16, WINDOWS_XP),
    windows("windows2000", "Windows 2000", true, 512, 1, 8, WINDOWS_XP),
    windows("server2025", "Windows Server 2025", false, 4096, 2, 60, WINDOWS_10),
    windows("server2022", "Windows Server 2022", false, 4096, 2, 60, WINDOWS_10),
    windows("server2019", "Windows Server 2019", false, 4096, 2, 60, WINDOWS_10),
    windows("server2016", "Windows Server 2016", false, 4096, 2, 60, WINDOWS_10),
    windows("server2012r2", "Windows Server 2012 R2", false, 2048, 2, 40, WINDOWS),
    windows("server2008r2", "Windows Server 2008 R2", false, 2048, 2, 32, WINDOWS_7),
    windows("server2008", "Windows Server 2008", false, 2048, 2, 32, WINDOWS_7),
    windows("server2003", "Windows Server 2003", true, 1024, 1, 16, WINDOWS_XP),
    Template {
        id: "other",
        name: None,
        bits32: false,
        family: Family::Other,
        icon: "computer",
        memory_mib: 2048,
        cpus: 2,
        disk_gib: 20,
        hardware: OTHER,
    },
];

#[must_use]
pub fn find(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|template| template.id == id)
}

/// The template a disk image (`CreateOptions::image`) is for, from its file name, as the
/// systems name their images: `2025-11-24-raspios-trixie-arm64-lite.img.xz` is Raspberry Pi
/// OS, which goes to the Pi 4, and `Armbian_25.11_Uefi-arm64_trixie_current_minimal.img.xz`
/// Armbian for UEFI. An Armbian image for a board QEMU does not emulate boots nowhere.
#[must_use]
pub fn detect_image(file_name: &str) -> Option<&'static Template> {
    let name = file_name.to_lowercase();
    let id = if name.contains("raspios") || name.contains("raspbian") || name.contains("+raspi") {
        "rpi4"
    } else if name.contains("armbian") && name.contains("uefi-arm64") {
        "armbian-arm64"
    } else {
        return None;
    };
    find(id)
}

/// The template an installation image is for, from its ISO 9660 volume label (see
/// [`crate::iso::volume_label`]); `None` when the label says nothing known.
///
/// Microsoft's labels name the build, not the version: Windows 10 and 11 media both read
/// `CCCOMA_X64FRE_...`, and that goes to Windows 11. A label that names 64-bit ARM (`aarch64`,
/// `arm64`) gives the system's ARM template, or the generic one.
#[must_use]
pub fn detect(label: &str) -> Option<&'static Template> {
    let label = label.trim().to_uppercase();
    if label.contains("AARCH64") || label.contains("ARM64") {
        let id = detect_x86(&label).map_or(FALLBACK_ARM, |template| template.id);
        return find(&format!("{id}-arm64")).or_else(|| find(FALLBACK_ARM));
    }
    detect_x86(&label)
}

/// The template of an upper-case label as an x86 system's.
fn detect_x86(label: &str) -> Option<&'static Template> {
    let starts = |prefix: &str| label.starts_with(prefix);
    let id = if starts("ARCH_") {
        "arch"
    } else if label.contains("UBUNTU") {
        "ubuntu"
    } else if label.contains("LINUX MINT") || starts("LMDE") {
        "mint"
    } else if label.contains("DEBIAN") {
        "debian"
    } else if label.contains("FEDORA") {
        "fedora"
    } else if label.contains("OPENSUSE") {
        "opensuse"
    } else if starts("ALPINE") {
        "alpine"
    } else if starts("CCCOMA_X64") {
        "windows11"
    } else if starts("CCCOMA_X86") {
        "windows10-32"
    } else if starts("IR3_SSS") {
        "server2012r2"
    } else if label.contains("SSS_X64") {
        "server2022"
    } else if starts("IR5_") || starts("IR3_") {
        if label.contains("X86") { "windows81-32" } else { "windows81" }
    } else if let Some(rest) = label.strip_prefix("GSP1RMC").or_else(|| label.strip_prefix("GRMC")) {
        // The edition's two letters, then an X on 64-bit media: GRMCULXFRER is 7 Ultimate x64.
        if rest.chars().nth(2) == Some('X') { "windows7" } else { "windows7-32" }
    } else if let Some(rest) = label.strip_prefix("LRMC") {
        if rest.starts_with('X') { "windowsvista" } else { "windowsvista-32" }
    } else if starts("WXP") || starts("WXH") || starts("GRTMP") || starts("VRMP") {
        "windowsxp"
    } else {
        return None;
    };
    find(id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{FALLBACK, FALLBACK_ARM, Family, TEMPLATES, detect, detect_image, find};
    use crate::hardware::{Arch, Board};

    #[test]
    fn board_templates_are_the_boards_and_images_find_theirs() {
        let rpi5 = find("rpi5").unwrap();
        assert_eq!(rpi5.hardware.board, Board::Raspi4b);
        assert_eq!((rpi5.memory_mib, rpi5.cpus), (2048, 4));
        assert_eq!(find("rpi3").unwrap().memory_mib, 1024);
        for template in TEMPLATES {
            let board = template.hardware.board != Board::Generic;
            assert_eq!(board, template.family == Family::Board, "{}", template.id);
            if board {
                assert_eq!(template.hardware.board.size(), Some((template.memory_mib, template.cpus)), "{}", template.id);
            }
        }
        let id = |name| detect_image(name).map(|template| template.id);
        assert_eq!(id("2025-11-24-raspios-trixie-arm64-lite.img.xz"), Some("rpi4"));
        assert_eq!(id("ubuntu-24.04.3-preinstalled-server-arm64+raspi.img.xz"), Some("rpi4"));
        assert_eq!(id("Armbian_25.11.1_Uefi-arm64_trixie_current_6.12.58_minimal.img.xz"), Some("armbian-arm64"));
        assert_eq!(id("Armbian_25.11.1_Orangepi5_trixie_vendor_6.1.115_minimal.img.xz"), None);
        assert_eq!(id("backup.img"), None);
    }

    #[test]
    fn labels_of_arm_media_give_arm_templates() {
        let id = |label| detect(label).map(|template| template.id);
        assert_eq!(id("alpine-virt 3.25.0 aarch64"), Some("alpine-arm64"));
        assert_eq!(id("Debian 13.2.0 arm64 n"), Some("debian-arm64"));
        assert_eq!(id("Ubuntu-Server 24.04.1 LTS arm64"), Some("ubuntu-arm64"));
        assert_eq!(id("Fedora-S-dvd-aarch64-43"), Some("fedora-arm64"));
        assert_eq!(id("openSUSE-Tumbleweed-DVD-aarch64"), Some("opensuse-arm64"));
        // A system without an ARM template of its own, and an ARM image of no known system.
        assert_eq!(id("ARCH_202512_AARCH64"), Some(FALLBACK_ARM));
        assert_eq!(id("MY_ARM64_IMAGE"), Some(FALLBACK_ARM));
        for template in TEMPLATES.iter().filter(|template| template.family != Family::Board) {
            assert_eq!(template.hardware.arch == Arch::Aarch64, template.id.ends_with("-arm64"), "{}", template.id);
        }
    }

    #[test]
    fn every_template_is_one_a_daemon_can_build() {
        let mut ids = HashSet::new();
        for template in TEMPLATES {
            assert!(ids.insert(template.id), "{} twice", template.id);
            assert_eq!(template.hardware.conflict(), None, "{}", template.id);
            assert!((64..=1_048_576).contains(&template.memory_mib), "{}", template.id);
            assert!((1..=256).contains(&template.cpus), "{}", template.id);
            assert!((1..=65536).contains(&template.disk_gib), "{}", template.id);
        }
        assert!(find(FALLBACK).is_some());
        assert!(find(FALLBACK_ARM).is_some());
        assert!(find("other").is_some());
    }

    #[test]
    fn labels_of_linux_media() {
        let id = |label| detect(label).map(|template| template.id);
        assert_eq!(id("ARCH_202512"), Some("arch"));
        assert_eq!(id("Ubuntu 24.04.1 LTS amd64"), Some("ubuntu"));
        assert_eq!(id("Kubuntu 24.04 LTS amd64"), Some("ubuntu"));
        assert_eq!(id("Linux Mint 22 Cinnamon 64-bit"), Some("mint"));
        assert_eq!(id("Debian 13.2.0 amd64 n"), Some("debian"));
        assert_eq!(id("Fedora-WS-Live-43-1-1"), Some("fedora"));
        assert_eq!(id("openSUSE-Tumbleweed-DVD-x86_64"), Some("opensuse"));
        assert_eq!(id("alpine-virt 3.25.0 x86_64"), Some("alpine"));
        assert_eq!(id("MY_BACKUP"), None);
    }

    #[test]
    fn windows_10_and_later_get_the_drivers_disk() {
        let drivers = |id: &str| find(id).unwrap().hardware.drivers;
        for id in ["windows11", "windows10", "server2025", "server2022", "server2019", "server2016"] {
            assert!(drivers(id), "{id}");
        }
        for id in ["windows10-32", "windows81", "server2012r2", "windows7", "windowsxp", "alpine", "other"] {
            assert!(!drivers(id), "{id}");
        }
    }

    #[test]
    fn labels_of_windows_media() {
        let id = |label| detect(label).map(|template| template.id);
        assert_eq!(id("CCCOMA_X64FRE_EN-US_DV9"), Some("windows11"));
        assert_eq!(id("CCCOMA_X86FRE_EN-US_DV9"), Some("windows10-32"));
        assert_eq!(id("IR5_CCSA_X64FRE_EN-US_DV9"), Some("windows81"));
        assert_eq!(id("IR5_CPRA_X86FRE_EN-US_DV9"), Some("windows81-32"));
        assert_eq!(id("GRMCULXFRER_EN_DVD"), Some("windows7"));
        assert_eq!(id("GSP1RMCPRXFRER_EN_DVD"), Some("windows7"));
        assert_eq!(id("GRMCULFRER_EN_DVD"), Some("windows7-32"));
        assert_eq!(id("LRMCXFRE_EN_DVD"), Some("windowsvista"));
        assert_eq!(id("LRMCFRE_EN_DVD"), Some("windowsvista-32"));
        assert_eq!(id("WXPFPP_EN"), Some("windowsxp"));
        assert_eq!(id("GRTMPVOL_EN"), Some("windowsxp"));
        assert_eq!(id("SSS_X64FREE_EN-US_DV9"), Some("server2022"));
        assert_eq!(id("IR3_SSS_X64FREE_EN-US_DV9"), Some("server2012r2"));
    }
}
