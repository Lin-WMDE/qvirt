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

/// The machine types: q35 and i440FX for x86, `virt` for ARM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chipset {
    Q35,
    I440fx,
    Virt,
}

impl Chipset {
    /// QEMU's alias of the machine type, resolved to a versioned type when a machine is created.
    #[must_use]
    pub fn alias(self) -> &'static str {
        match self {
            Self::Q35 => "q35",
            Self::I440fx => "pc",
            Self::Virt => "virt",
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
        match (self.arch, self.disk_bus) {
            (Arch::Aarch64, _) => Chipset::Virt,
            (Arch::X86_64, DiskBus::Ide) => Chipset::I440fx,
            (Arch::X86_64, _) => Chipset::Q35,
        }
    }

    /// What makes this hardware impossible, if anything.
    #[must_use]
    pub fn conflict(&self) -> Option<Conflict> {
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
    use super::{Arch, Chipset, Conflict, DiskBus, Firmware, Hardware, Nic, Usb, Video};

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
