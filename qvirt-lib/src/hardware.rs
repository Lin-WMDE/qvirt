// SPDX-License-Identifier: GPL-3.0-only

//! What a machine is built of: the firmware and the devices the guest sees. The daemon turns it
//! into QEMU's command line; it is written to `machine.toml` and fixed when the machine is
//! created, so a saved state always finds the hardware it was saved on.

use serde::{Deserialize, Serialize};

/// An enum of choices, each with the string it has in `machine.toml` and on the bus.
macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vmeta])* #[serde(rename = $text)] $variant),+
        }

        impl $name {
            /// Every choice, in the order a front end lists them.
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

choice! {
    /// The guest's processor: the emulator, `qemu-system-<arch>`, and the machine type follow
    /// from it.
    Arch {
        #[default]
        X86_64 = "x86_64",
        /// 64-bit ARM, on QEMU's `virt` machine.
        Aarch64 = "aarch64",
    }
}

choice! {
    /// The board QEMU emulates: a PC on x86 and `virt` on ARM, which take the devices
    /// `[hardware]` chooses, or a single-board computer, which has its own. `machine.toml` keeps
    /// it as the machine type, a board's being its name.
    Board {
        #[default]
        Generic = "generic",
        /// Raspberry Pi 3 Model B: BCM2837, four Cortex-A53, 1 GiB.
        Raspi3b = "raspi3b",
        /// Raspberry Pi 4 Model B: BCM2711, four Cortex-A72, 2 GiB.
        Raspi4b = "raspi4b",
    }
}

impl Board {
    /// The board of QEMU's machine type `machine`: generic for every type but a board's.
    #[must_use]
    pub fn of_machine_type(machine: &str) -> Self {
        Self::parse(machine).unwrap_or_default()
    }

    /// The memory and the processors the board has, which QEMU takes and no other; none for
    /// the generic machines.
    #[must_use]
    pub const fn size(self) -> Option<(u32, u32)> {
        match self {
            Self::Generic => None,
            Self::Raspi3b => Some((1024, 4)),
            Self::Raspi4b => Some((2048, 4)),
        }
    }

    /// The hardware a board has: an SD card, a screen, USB and USB Ethernet of its own. Its
    /// `[hardware]` keeps every other choice at the default, as nothing reads them; the clock
    /// alone can change.
    #[must_use]
    pub const fn hardware(self) -> Hardware {
        Hardware {
            arch: Arch::Aarch64,
            board: self,
            firmware: Firmware::Uefi,
            disk_bus: DiskBus::Sd,
            nic: Nic::Virtio,
            video: Video::Virtio,
            usb: Usb::Xhci,
            tpm: false,
            drivers: false,
            clock: Clock::Utc,
            hyperv: false,
        }
    }
}

choice! {
    /// What the machine boots.
    Firmware {
        /// OVMF.
        #[default]
        Uefi = "uefi",
        /// OVMF built with Secure Boot; it takes SMM and therefore a q35 machine.
        UefiSecureBoot = "uefi-secure-boot",
        /// SeaBIOS, QEMU's own.
        Bios = "bios",
    }
}

choice! {
    /// How the disk is attached. The chipset follows from it, see [`Hardware::chipset`].
    DiskBus {
        #[default]
        Virtio = "virtio",
        /// AHCI, the q35 chipset's own controller.
        Sata = "sata",
        /// PIIX IDE: an i440FX machine, for systems older than AHCI.
        Ide = "ide",
        /// A board's SD card, its one disk.
        Sd = "sd",
    }
}

choice! {
    /// The network card.
    Nic {
        #[default]
        Virtio = "virtio",
        /// Intel 82574L: Windows 8 and later have its driver.
        E1000e = "e1000e",
        /// Intel 82540EM: Vista and 7 have its driver.
        E1000 = "e1000",
        /// Realtek 8139: XP and 2000 have its driver.
        Rtl8139 = "rtl8139",
        /// AMD PCnet-PCI II: the card of VirtualBox's older machines; NT 4, 98 and DOS
        /// packet drivers know it.
        Pcnet = "pcnet",
    }
}

choice! {
    /// The graphics card.
    Video {
        #[default]
        Virtio = "virtio",
        /// The standard VGA with Bochs VBE extensions.
        Vga = "vga",
        /// Cirrus Logic GD5446: XP and 2000 have its driver.
        Cirrus = "cirrus",
    }
}

choice! {
    /// The USB controller the tablet sits on: the guest needs its driver for the pointer.
    Usb {
        /// USB 3, Windows 8 and later.
        #[default]
        Xhci = "xhci",
        /// USB 1.1, every system with USB.
        Uhci = "uhci",
    }
}

choice! {
    /// What the guest's hardware clock keeps.
    Clock {
        #[default]
        Utc = "utc",
        /// Windows keeps local time.
        Localtime = "localtime",
    }
}

/// The machine types: q35 and i440FX for x86, `virt` for ARM, and the boards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chipset {
    Q35,
    I440fx,
    Virt,
    Board(Board),
}

impl Chipset {
    /// QEMU's alias of the machine type, resolved to a versioned type when a machine is created.
    #[must_use]
    pub fn alias(self) -> &'static str {
        match self {
            Self::Q35 => "q35",
            Self::I440fx => "pc",
            Self::Virt => "virt",
            // A board's machine type has no versions: QEMU's board is the board.
            Self::Board(board) => board.as_str(),
        }
    }
}

/// A combination QEMU cannot build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// UEFI on an IDE disk: the IDE disk makes an i440FX machine, and machines that old boot
    /// SeaBIOS here.
    UefiWithIde,
    /// What an ARM machine has not: it boots UEFI without Secure Boot and takes virtio disks and
    /// video, USB 3, no TPM and no Hyper-V. The edk2 build for it stops at its start with a TPM.
    NotOnArm,
    /// A board's devices are its own, an SD card is a board's alone: see [`Board::hardware`].
    Board,
}

/// The machine's hardware: the `[hardware]` table of `machine.toml`. A missing key is the
/// hardware every machine had before there was a choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hardware {
    /// The guest's processor. `machine.toml` keeps it as the machine's `arch`, not in
    /// `[hardware]`, and it does not change after the machine is made.
    #[serde(skip)]
    pub arch: Arch,
    /// The board; `machine.toml` keeps it as the machine type.
    #[serde(skip)]
    pub board: Board,
    pub firmware: Firmware,
    pub disk_bus: DiskBus,
    pub nic: Nic,
    pub video: Video,
    pub usb: Usb,
    /// A TPM 2.0, emulated by swtpm.
    pub tpm: bool,
    /// A second CD drive with the virtio-win image: drivers and the guest agent for Windows.
    pub drivers: bool,
    pub clock: Clock,
    /// Hyper-V enlightenments for a Windows guest; QEMU offers them under KVM only.
    pub hyperv: bool,
}

impl Hardware {
    #[must_use]
    pub fn chipset(&self) -> Chipset {
        if self.board != Board::Generic {
            return Chipset::Board(self.board);
        }
        match (self.arch, self.disk_bus) {
            (Arch::Aarch64, _) => Chipset::Virt,
            (Arch::X86_64, DiskBus::Ide) => Chipset::I440fx,
            (Arch::X86_64, _) => Chipset::Q35,
        }
    }

    /// What makes this hardware impossible, if anything.
    #[must_use]
    pub fn conflict(&self) -> Option<Conflict> {
        if self.board != Board::Generic {
            let own = Hardware { clock: self.clock, ..self.board.hardware() };
            return (*self != own).then_some(Conflict::Board);
        }
        if self.disk_bus == DiskBus::Sd {
            return Some(Conflict::Board);
        }
        if self.arch == Arch::Aarch64 {
            let arm = self.firmware == Firmware::Uefi
                && self.disk_bus == DiskBus::Virtio
                && self.video == Video::Virtio
                && self.usb == Usb::Xhci
                && !self.tpm
                && !self.hyperv;
            return (!arm).then_some(Conflict::NotOnArm);
        }
        (self.firmware != Firmware::Bios && self.disk_bus == DiskBus::Ide).then_some(Conflict::UefiWithIde)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arch, Board, Chipset, Clock, Conflict, DiskBus, Firmware, Hardware, Nic, Usb, Video};

    #[test]
    fn a_board_has_its_own_hardware_and_the_clock_alone_changes() {
        for board in [Board::Raspi3b, Board::Raspi4b] {
            let own = board.hardware();
            assert_eq!(own.chipset(), Chipset::Board(board));
            assert_eq!(Chipset::Board(board).alias(), board.as_str());
            assert_eq!(Board::of_machine_type(board.as_str()), board);
            assert_eq!(own.conflict(), None);
            assert_eq!(Hardware { clock: Clock::Localtime, ..own }.conflict(), None);
            for other in [
                Hardware { disk_bus: DiskBus::Virtio, ..own },
                Hardware { firmware: Firmware::Bios, ..own },
                Hardware { nic: Nic::E1000, ..own },
                Hardware { tpm: true, ..own },
                Hardware { arch: Arch::X86_64, ..own },
            ] {
                assert_eq!(other.conflict(), Some(Conflict::Board), "{other:?}");
            }
        }
        assert_eq!(Board::Raspi4b.size(), Some((2048, 4)));
        assert_eq!(Board::Generic.size(), None);
        assert_eq!(Board::of_machine_type("virt-11.1"), Board::Generic);
        assert_eq!(Board::of_machine_type("pc-q35-11.1"), Board::Generic);
        // An SD card is a board's alone.
        let arm = Hardware { arch: Arch::Aarch64, ..Hardware::default() };
        assert_eq!(Hardware { disk_bus: DiskBus::Sd, ..arm }.conflict(), Some(Conflict::Board));
        assert_eq!(Hardware { disk_bus: DiskBus::Sd, ..Hardware::default() }.conflict(), Some(Conflict::Board));
    }

    #[test]
    fn an_arm_machine_is_virt_with_uefi_and_virtio() {
        let arm = Hardware { arch: Arch::Aarch64, ..Hardware::default() };
        assert_eq!(arm.chipset(), Chipset::Virt);
        assert_eq!(Chipset::Virt.alias(), "virt");
        assert_eq!(arm.conflict(), None);
        for other in [
            Hardware { firmware: Firmware::Bios, ..arm },
            Hardware { firmware: Firmware::UefiSecureBoot, ..arm },
            Hardware { disk_bus: DiskBus::Sata, ..arm },
            Hardware { video: Video::Vga, ..arm },
            Hardware { usb: Usb::Uhci, ..arm },
            Hardware { tpm: true, ..arm },
            Hardware { hyperv: true, ..arm },
        ] {
            assert_eq!(other.conflict(), Some(Conflict::NotOnArm), "{other:?}");
        }
        assert_eq!(Arch::parse("aarch64"), Some(Arch::Aarch64));
        assert_eq!(Arch::parse("riscv64"), None);
    }

    #[test]
    fn choices_go_by_their_strings() {
        for firmware in Firmware::ALL {
            assert_eq!(Firmware::parse(firmware.as_str()), Some(*firmware));
        }
        for nic in Nic::ALL {
            assert_eq!(Nic::parse(nic.as_str()), Some(*nic));
        }
        assert_eq!(Firmware::parse("efi"), None);
    }

    #[test]
    fn the_disk_bus_decides_the_chipset() {
        let ide = Hardware { firmware: Firmware::Bios, disk_bus: DiskBus::Ide, ..Hardware::default() };
        assert_eq!(ide.chipset(), Chipset::I440fx);
        assert_eq!(Hardware::default().chipset(), Chipset::Q35);
        assert_eq!(ide.conflict(), None);
        let uefi_ide = Hardware { disk_bus: DiskBus::Ide, ..Hardware::default() };
        assert_eq!(uefi_ide.conflict(), Some(Conflict::UefiWithIde));
    }
}
