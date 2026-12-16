// SPDX-License-Identifier: GPL-3.0-only

//! What a person reads for a template and for hardware. Hardware goes by its product names,
//! which no language translates.

use qvirt_lib::MachineDetails;
use qvirt_lib::hardware::{Arch, Board, Clock, Conflict, DiskBus, Firmware, Hardware, Nic, Usb, Video};
use qvirt_lib::network::Mode;
use qvirt_lib::storage::Format;
use cosmic::widget::icon;
use qvirt_lib::template::{Family, TEMPLATES, Template};

use crate::fl;

/// A template's name: the system's own, or what the generic ones stand for, and the edition's
/// bits when it is a 32-bit one, or the processor when it is an ARM one.
pub fn template(template: &Template) -> String {
    let name = match (template.name, template.family) {
        (Some(name), _) => name.to_owned(),
        (None, Family::Linux) => fl!("os-other-linux"),
        (None, Family::Windows | Family::Other | Family::Board) => fl!("os-other"),
    };
    if template.bits32 {
        fl!("os-32-bit", name = name)
    } else if template.hardware.arch == Arch::Aarch64 && template.hardware.board == Board::Generic {
        fl!("os-arm64", name = name)
    } else {
        name
    }
}

/// Why hardware cannot be, in words.
pub fn conflict(conflict: Conflict) -> String {
    match conflict {
        Conflict::UefiWithIde => fl!("conflict-uefi-ide"),
        Conflict::NotOnArm => fl!("conflict-arm"),
        Conflict::Board => fl!("conflict-board"),
    }
}

/// The name of a machine icon for its tooltip: the system's own, or what a generic one shows.
pub fn icon_name(name: &str) -> String {
    if let Some(title) = qvirt_lib::icons::ICONS.iter().find(|icon| icon.name == name).and_then(|icon| icon.title) {
        return title.to_owned();
    }
    match name {
        "network-server" => fl!("icon-server"),
        "applications-internet" => fl!("icon-web"),
        "mail-client" => fl!("icon-mail"),
        "folder-remote" => fl!("icon-files"),
        "drive-harddisk" => fl!("icon-storage"),
        "printer" => fl!("icon-printing"),
        "network-workgroup" => fl!("icon-network"),
        "security-medium" => fl!("icon-security"),
        "applications-games" => fl!("icon-games"),
        "applications-development" => fl!("icon-development"),
        "utilities-terminal" => fl!("icon-terminal"),
        "applications-multimedia" => fl!("icon-multimedia"),
        "applications-office" => fl!("icon-office"),
        "applications-graphics" => fl!("icon-graphics"),
        "applications-science" => fl!("icon-science"),
        "utilities-system-monitor" => fl!("icon-monitoring"),
        "applications-utilities" => fl!("icon-utilities"),
        _ => fl!("icon-computer"),
    }
}

/// The heading of a group of machine icons.
pub fn icon_group(group: qvirt_lib::icons::Group) -> String {
    use qvirt_lib::icons::Group;
    match group {
        Group::System => fl!("icons-systems"),
        Group::Service => fl!("icons-services"),
        Group::Software => fl!("icons-software"),
        Group::Other => fl!("icons-other"),
    }
}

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

/// Every template's name, in the order of `TEMPLATES`, for a dropdown.
pub fn template_labels() -> Vec<String> {
    TEMPLATES.iter().map(template).collect()
}

/// Every template's icon, in the order of `TEMPLATES`, for the same dropdown.
pub fn template_icons() -> Vec<icon::Handle> {
    TEMPLATES
        .iter()
        .map(|template| icon::from_name(template.icon).prefer_svg(true).size(16).handle())
        .collect()
}

pub fn firmware(firmware: Firmware) -> &'static str {
    match firmware {
        Firmware::Uefi => "UEFI",
        Firmware::UefiSecureBoot => "UEFI + Secure Boot",
        Firmware::Bios => "BIOS",
    }
}

pub fn disk_bus(bus: DiskBus) -> &'static str {
    match bus {
        DiskBus::Virtio => "VirtIO",
        DiskBus::Sata => "SATA",
        DiskBus::Ide => "IDE",
        DiskBus::Sd => "SD",
    }
}

/// A board by its maker's name.
pub fn board(board: Board) -> &'static str {
    match board {
        Board::Generic => "",
        Board::Raspi3b => "Raspberry Pi 3 Model B",
        Board::Raspi4b => "Raspberry Pi 4 Model B",
    }
}

/// A board's network card: QEMU gives a board a USB Ethernet adapter.
pub const BOARD_NIC: &str = "USB Ethernet";

/// The bus CD drives are on, by the controller the machine has: an ARM machine's is virtio-scsi.
pub fn cd_bus(controller: DiskBus) -> &'static str {
    match controller {
        DiskBus::Virtio => "VirtIO SCSI",
        other => disk_bus(other),
    }
}

/// A disk image's format as people know it.
pub fn disk_format(format: Format) -> &'static str {
    match format {
        Format::Qcow2 => "qcow2",
        Format::Raw => "raw",
        Format::Vdi => "VDI",
        Format::Vmdk => "VMDK",
        Format::Vhdx => "VHDX",
        Format::Vpc => "VHD",
    }
}

pub fn nic(nic: Nic) -> &'static str {
    match nic {
        Nic::Virtio => "VirtIO",
        Nic::E1000e => "Intel e1000e",
        Nic::E1000 => "Intel e1000",
        Nic::Rtl8139 => "Realtek 8139",
        Nic::Pcnet => "AMD PCnet",
    }
}

/// What the guest's clock keeps, in words.
pub fn clock(clock: Clock) -> String {
    match clock {
        Clock::Utc => fl!("clock-utc"),
        Clock::Localtime => fl!("clock-localtime"),
    }
}

/// What a network mode is called.
pub fn network_mode(mode: Mode) -> String {
    match mode {
        Mode::Nat => fl!("network-nat"),
        Mode::Internal => fl!("network-internal"),
        Mode::Tunnel => fl!("network-tunnel"),
        Mode::None => fl!("network-none"),
    }
}

pub fn video(video: Video) -> &'static str {
    match video {
        Video::Virtio => "VirtIO",
        Video::Vga => "VGA",
        Video::Cirrus => "Cirrus",
    }
}

pub fn usb(usb: Usb) -> &'static str {
    match usb {
        Usb::Xhci => "USB 3",
        Usb::Uhci => "USB 1.1",
    }
}

/// The names of every choice, in the order of its `ALL`, for a dropdown.
pub fn list<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
    all.iter().map(|choice| name(*choice)).collect()
}

/// The hardware in one line: "UEFI + Secure Boot, SATA, Intel e1000e, VGA, USB 3, TPM 2.0", a
/// board's by the board.
pub fn hardware(hardware: Hardware) -> String {
    if hardware.board != Board::Generic {
        return format!("{}, SD, USB, {BOARD_NIC}", board(hardware.board));
    }
    let mut parts = vec![
        firmware(hardware.firmware),
        disk_bus(hardware.disk_bus),
        nic(hardware.nic),
        video(hardware.video),
        usb(hardware.usb),
    ];
    if hardware.tpm {
        parts.push("TPM 2.0");
    }
    parts.join(", ")
}

/// The hardware `MachineDetails` describes; a value this window does not know reads as the
/// default.
pub fn details_hardware(details: &MachineDetails) -> Hardware {
    Hardware {
        arch: Arch::parse(&details.arch).unwrap_or_default(),
        board: Board::of_machine_type(&details.machine_type),
        firmware: Firmware::parse(&details.boot).unwrap_or_default(),
        disk_bus: DiskBus::parse(&details.disk_bus).unwrap_or_default(),
        nic: Nic::parse(&details.nic).unwrap_or_default(),
        video: Video::parse(&details.video).unwrap_or_default(),
        usb: Usb::parse(&details.usb).unwrap_or_default(),
        tpm: details.tpm,
        drivers: details.drivers,
        clock: Clock::parse(&details.clock).unwrap_or_default(),
        hyperv: details.hyperv,
    }
}
