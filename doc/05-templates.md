# Guest system templates and machine hardware

A machine is created from a guest system template: the template sets memory, processors, the size of
the first disk and the hardware that the system has out of the box. What is set explicitly in the
call overrides the template. Templates and hardware live in `qvirt-lib`, so that the daemon and the
frontends take them from one place: `qvirt-lib/src/template.rs` (`TEMPLATES`, `find`, `detect`,
`FALLBACK`, `FALLBACK_ARM`, `detect_image`), `qvirt-lib/src/hardware.rs` (`Hardware` and its enums),
`qvirt-lib/src/iso.rs` (`volume_label`). A template's hardware carries its architecture
(`Hardware::arch`) and its board (`Hardware::board`): an ARM template makes an ARM machine, a
board's template a machine of that board.

## Where the numbers come from

The template numbers are taken from the VirtualBox guest OS type table (`Global::sOSTypes` in
`src/VBox/Main/src-all/Global.cpp`) and raised for current installers. The hardware is what the
system has drivers for without installing additional ones.

## Templates

`TEMPLATES` is the order of the list in the window. `id` is what `machine.toml` (`os`), the bus and
`qvirt create --os` carry. The "Profile" column is a set of hardware from the next section.

| id | Name | Memory, MiB | Processors | Disk, GiB | Profile |
|---|---|---|---|---|---|
| `arch` | Arch Linux | 2048 | 2 | 20 | Linux |
| `debian` | Debian | 2048 | 2 | 20 | Linux |
| `ubuntu` | Ubuntu | 4096 | 2 | 25 | Linux |
| `mint` | Linux Mint | 4096 | 2 | 25 | Linux |
| `fedora` | Fedora | 4096 | 2 | 20 | Linux |
| `opensuse` | openSUSE | 2048 | 2 | 20 | Linux |
| `alpine` | Alpine Linux | 1024 | 1 | 8 | Linux |
| `linux` | no name, "Інший Linux" | 2048 | 2 | 20 | Linux |
| `debian-arm64` | Debian (ARM 64) | 2048 | 2 | 20 | ARM Linux |
| `ubuntu-arm64` | Ubuntu (ARM 64) | 4096 | 2 | 25 | ARM Linux |
| `fedora-arm64` | Fedora (ARM 64) | 4096 | 2 | 20 | ARM Linux |
| `opensuse-arm64` | openSUSE (ARM 64) | 2048 | 2 | 20 | ARM Linux |
| `alpine-arm64` | Alpine Linux (ARM 64) | 1024 | 1 | 8 | ARM Linux |
| `armbian-arm64` | Armbian (ARM 64) | 2048 | 2 | 8 | ARM Linux |
| `linux-arm64` | no name, "Інший Linux (ARM 64)" | 2048 | 2 | 20 | ARM Linux |
| `rpi3` | Raspberry Pi 3 | 1024 | 4 | 8 | board `raspi3b` |
| `rpi4` | Raspberry Pi 4 | 2048 | 4 | 8 | board `raspi4b` |
| `rpi5` | Raspberry Pi 5 | 2048 | 4 | 8 | board `raspi4b` |
| `windows11` | Windows 11 | 4096 | 2 | 80 | Windows 11 |
| `windows10` | Windows 10 | 4096 | 2 | 64 | Windows 10 |
| `windows10-32` | Windows 10, 32-bit | 2048 | 2 | 32 | Windows 32-bit |
| `windows81` | Windows 8.1 | 2048 | 2 | 40 | Windows |
| `windows81-32` | Windows 8.1, 32-bit | 2048 | 2 | 32 | Windows 32-bit |
| `windows7` | Windows 7 | 2048 | 2 | 32 | Windows 7 |
| `windows7-32` | Windows 7, 32-bit | 2048 | 2 | 32 | Windows 7 |
| `windowsvista` | Windows Vista | 2048 | 2 | 32 | Windows 7 |
| `windowsvista-32` | Windows Vista, 32-bit | 2048 | 2 | 32 | Windows 7 |
| `windowsxp` | Windows XP, 32-bit | 1024 | 1 | 16 | Windows XP |
| `windows2000` | Windows 2000, 32-bit | 512 | 1 | 8 | Windows XP |
| `server2025` | Windows Server 2025 | 4096 | 2 | 60 | Windows 10 |
| `server2022` | Windows Server 2022 | 4096 | 2 | 60 | Windows 10 |
| `server2019` | Windows Server 2019 | 4096 | 2 | 60 | Windows 10 |
| `server2016` | Windows Server 2016 | 4096 | 2 | 60 | Windows 10 |
| `server2012r2` | Windows Server 2012 R2 | 2048 | 2 | 40 | Windows |
| `server2008r2` | Windows Server 2008 R2 | 2048 | 2 | 32 | Windows 7 |
| `server2008` | Windows Server 2008 | 2048 | 2 | 32 | Windows 7 |
| `server2003` | Windows Server 2003, 32-bit | 1024 | 1 | 16 | Windows XP |
| `other` | no name, "Інша ОС" | 2048 | 2 | 20 | Other |

`FALLBACK` = `linux`: the template of a machine whose system nobody named; `FALLBACK_ARM` =
`linux-arm64` the same for an ARM image. The `name` field of a template carries the system's own
name; `linux`, `linux-arm64` and `other` have none, and the frontend names them in its own language
by id. The `bits32` flag is shown by the frontend after the name: in the window `os-32-bit`,
"{ $name } (32-біт)"; an ARM template the same way, `os-arm64`, "{ $name } (ARM 64)". The id of
every ARM template ends with `-arm64`, and only theirs; the boards' templates are ARM too, but of
the family `Family::Board`, and carry no suffix: their names are the boards'.

`armbian-arm64` is Armbian's image for UEFI machines, the system of the Orange Pi, Rock, Pine and
other boards QEMU does not emulate, on `virt`. `rpi5` runs on the Pi 4 board: QEMU has no Pi 5,
and a system for it carries the Pi 4's kernel too. A board's memory and processors are the
board's (`Board::size`), its disk is the SD card a system image is written to.

The template icon (`Template::icon`) is a name from the icon theme; a new machine gets it as its icon
(`icon` in `machine.toml`), later the icon is changed from the list `qvirt_lib::icons::ICONS`
(`UpdateMachine`, "Налаштування"). The logos of Alpine and Armbian and the neutral Tux are
QVirt's own (`icons::OWN`, `res/icons`, installed into hicolor with the package `qvirt`; sources
and licenses in `res/icons/README.md`): no theme has them, and a theme's `distributor-logo` is the
logo of the host's system. A machine that still wears `distributor-logo`, made before, or any
other icon no longer on the list, shows its template's (`icon_of`).

| Templates | Icon |
|---|---|
| `arch`, `debian`, `ubuntu`, `fedora`, `opensuse` | `distributor-logo-archlinux`, `-debian`, `-ubuntu`, `-fedora`, `-opensuse` |
| `mint` | `distributor-logo-linux-mint` |
| `alpine`, `alpine-arm64` | `distributor-logo-alpine` |
| `armbian-arm64` | `distributor-logo-armbian` |
| `linux`, `linux-arm64` | `tux` |
| `rpi3`, `rpi4`, `rpi5` | `distributor-logo-raspbian` |
| `debian-arm64`, `ubuntu-arm64`, `fedora-arm64`, `opensuse-arm64` | as their x86 templates |
| all Windows and Server | `windows` |
| `other` | `computer` |

## Hardware profiles

A profile is a `Hardware` constant in `template.rs`. Templates only choose a profile; a template has
no hardware of its own.

| Profile | Firmware | Disk bus | Network card | Video | USB | TPM | Drivers | Clock | Hyper-V |
|---|---|---|---|---|---|---|---|---|---|
| Linux (`LINUX`) | `uefi` | `virtio` | `virtio` | `virtio` | `xhci` | no | no | `utc` | no |
| Windows (`WINDOWS`) | `uefi` | `sata` | `e1000e` | `vga` | `xhci` | no | no | `localtime` | yes |
| Windows 10 (`WINDOWS_10`) | `uefi` | `sata` | `e1000e` | `vga` | `xhci` | no | yes | `localtime` | yes |
| Windows 11 (`WINDOWS_11`) | `uefi-secure-boot` | `sata` | `e1000e` | `vga` | `xhci` | yes | yes | `localtime` | yes |
| Windows 32-bit (`WINDOWS_32`) | `bios` | `sata` | `e1000e` | `vga` | `xhci` | no | no | `localtime` | yes |
| Windows 7 (`WINDOWS_7`) | `bios` | `sata` | `e1000` | `vga` | `uhci` | no | no | `localtime` | yes |
| Windows XP (`WINDOWS_XP`) | `bios` | `ide` | `rtl8139` | `cirrus` | `uhci` | no | no | `localtime` | no |
| Other (`OTHER`) | `uefi` | `sata` | `e1000e` | `vga` | `xhci` | no | no | `utc` | no |
| ARM Linux (`ARM_LINUX`) | `uefi` | `virtio` | `virtio` | `virtio` | `xhci` | no | no | `utc` | no |

Every profile is `x86_64` but `ARM_LINUX`, which is `aarch64`: the Linux devices on QEMU's `virt`
machine, the only ones an ARM machine takes (`Conflict::NotOnArm` below).
"Drivers" is the `drivers` field: a new machine gets a drivers drive with the virtio-win image right
after the ISO drive (`Manager::create_machine`). Windows 10, 11 and the servers from 2016 get it: the
drivers of these systems in the image are signed by Microsoft (attestation signature). The driver
directories for XP, 7, 8, 8.1 and the servers 2003-2012 R2 are in the image too, but the Microsoft
signature, according to the virtio-win project README, exists only on the drivers of Windows 10 and
newer, on 8.x the signature is a test one. For such machines the drivers drive is added by hand: in
"Обладнання" - a CD drive with the switch "Диск драйверів virtio-win", or `qvirt set --drivers`.
After creation `drivers` follows the drives: it is true while one of the drives is a drivers drive.

`Hardware::default()` is `x86_64`, `uefi`, `virtio`, `virtio`, `virtio`, `xhci`, no TPM, no drivers,
`utc`, no Hyper-V: the hardware of a machine whose `machine.toml` has no `[hardware]` table. The
architecture is not a key of `[hardware]`: it is the machine's `arch`, read into `Hardware::arch`
(`Machine` from `MachineFile`; an unknown one makes the file no machine) and fixed at creation.

## Hardware and QEMU

`Hardware` is written to `[hardware]` of the `machine.toml` file at creation. After that the hardware
is changed only by `UpdateMachine` on a stopped machine (the keys `firmware`, `disk_bus`, `nic`,
`video`, `usb`, `tpm`, `clock`, `hyperv`; the machine bus together with the first disk in `disks`, the
drivers drive in `cds`; what a change does is in [02-architecture.md](02-architecture.md)). The QEMU
command line is a pure function of the machine (`qemu::args`), so a state saved on this hardware
finds the same hardware: on `saved` the hardware does not change.

| Field | Value | What QEMU gets |
|---|---|---|
| `firmware` | `uefi` | `pflash0=fw-code,pflash1=fw-vars` in `-machine`, OVMF code without Secure Boot, `efivars.qcow2` |
| | `uefi-secure-boot` | the same with OVMF code built with Secure Boot, plus `smm=on` in `-machine` and `-global driver=cfi.pflash01,property=secure,value=on` |
| | `bios` | neither `pflash` nor `fw-*`: the SeaBIOS of QEMU itself; the machine has no `[firmware]` key and no `efivars.qcow2` file |
| `disk_bus` | `virtio` | first disk `virtio-blk-pci,drive=disk,bootindex=1`, first drive `ide-cd,id=cdrom,drive=cd,bootindex=2` |
| | `sata` | first disk `ide-hd,drive=disk,bus=ide.0,bootindex=1`, first drive `ide-cd,id=cdrom,drive=cd,bus=ide.1,bootindex=2` (on q35 the `ide.N` buses are AHCI ports) |
| | `ide` | first disk `ide-hd,drive=disk,bus=ide.0,unit=0,bootindex=1`, first drive `ide-cd,id=cdrom,drive=cd,bus=ide.1,unit=0,bootindex=2` |
| `nic` | `virtio`, `e1000e`, `e1000`, `rtl8139`, `pcnet` | `-device virtio-net-pci`, `e1000e`, `e1000`, `rtl8139`, `pcnet` with `netdev=net0,romfile=,mac=<MAC>`; a machine without a network has no card |
| `video` | `virtio`, `vga`, `cirrus` | `-device virtio-vga`, `VGA`, `cirrus-vga` |
| `usb` | `xhci` | `-device qemu-xhci,id=usb` |
| | `uhci` | `-device piix3-usb-uhci,id=usb` |
| `tpm` | yes | `-chardev socket,id=tpm-chr,path=<swtpm.sock>`, `-tpmdev emulator,id=tpm,chardev=tpm-chr`, `-device tpm-crb,tpmdev=tpm`; swtpm is started by the daemon, see [02-architecture.md](02-architecture.md) |
| `drivers` | yes | a new machine gets the drive `ide-cd,id=drivers` right after the ISO drive (`bus=ide.2` for `sata`, `bus=ide.1,unit=1` for `ide`), with the virtio-win image when it is downloaded; see [02-architecture.md](02-architecture.md) |
| `clock` | `localtime` | `-rtc base=localtime`; `utc` - no option |
| `hyperv` | yes, under KVM | `-cpu host,<flags>`: `hv-relaxed`, `hv-vapic`, `hv-spinlocks=0x1fff`, `hv-vpindex`, `hv-runtime`, `hv-time`, `hv-synic`, `hv-stimer`, `hv-frequencies`, `hv-reset` (the constant `HYPERV`); without KVM the processor is `max` and there are no flags |

The ISO drive of a new machine is present even without an image, then without `drive=cd`:
`ide-cd,id=cdrom,bootindex=2` (with the place by `disk_bus`). The `disk_bus` rows are for the first
disk and the first drive; the other disks, their buses and the places of the other drives are in
[02-architecture.md](02-architecture.md). The tablet `usb-tablet,bus=usb.0` is always on the
controller: the `usb` choice is the controller on which the guest needs a driver for the pointer.
`clock` and `hyperv` are not chosen in `CreateMachine`: a new machine takes them from the template,
`UpdateMachine` changes them ("Налаштування").

The chipset follows from the machine bus, which is also the bus of the first disk
(`Hardware::chipset`): `ide` is i440FX, the QEMU alias `pc`, the type `pc-i440fx-<version>`; all
others are q35, the type `pc-q35-<version>`. The alias is expanded by `qemu::resolve_alias` at
creation and when the chipset changes.

### Conflict

`Hardware::conflict` gives `Conflict::UefiWithIde` when the firmware is not `bios` and the disk is
`ide`: an IDE disk makes the machine i440FX, and UEFI does not work on it. `CreateMachine` and
`UpdateMachine` refuse (`UEFI needs a SATA or VirtIO disk: an IDE disk makes an i440FX machine, which boots BIOS`);
the window shows the string `conflict-uefi-ide` and does not let a machine be created or changes be
applied. The hardware with which the disk bus changes is checked as a whole: changing the bus to
`ide` on a UEFI machine goes together with changing the firmware to `bios`. The user chooses either
`bios` or another disk bus.

An ARM machine (`aarch64`) gives `Conflict::NotOnArm` for anything but `uefi`, a `virtio` disk,
`virtio` video, `xhci`, no TPM and no Hyper-V: `virt` has no SeaBIOS, AHCI, IDE, VGA or UHCI,
`edk2-aarch64` has no Secure Boot build, and with a `tpm-tis-device` it stops at its start
(`Synchronous Exception`) before it shows anything. The refusal is `an ARM machine boots UEFI
without Secure Boot and takes VirtIO disks and video, USB 3, no TPM and no Hyper-V`, the window's
string `conflict-arm`; "Обладнання" does not offer an ARM machine a TPM.
Every template passes the check without a conflict (the test
`every_template_is_one_a_daemon_can_build`).

### Boards

`Hardware::board` (`Board`) is `generic` for a PC and `virt`, whose devices `[hardware]` chooses,
or a single-board computer QEMU emulates with devices of its own: `raspi3b` (Raspberry Pi 3 Model
B: BCM2837, four Cortex-A53, 1 GiB) and `raspi4b` (Raspberry Pi 4 Model B: BCM2711, four
Cortex-A72, 2 GiB). `machine.toml` keeps it as the machine type, a board's being its name
(`machine = "raspi4b"`), read into `Hardware::board` (`Board::of_machine_type`), as `arch` is. The
board's memory and processors are fixed (`Board::size`): QEMU takes no others, `CreateMachine`
and `UpdateMachine` refuse others with `a raspi4b has 2 GiB of memory and 4 processors, and no
other`.

A board's hardware is `Board::hardware`: `aarch64`, the disk bus `sd`, every other choice at its
default, which nothing reads; only the clock changes. Anything else, and the bus `sd` on a machine
that is no board, gives `Conflict::Board`, refused with `a board has its own hardware, an SD card,
its screen, USB and USB Ethernet: of it only the clock changes, and an SD card is a board's
alone`, the window's string `conflict-board`. A board has one disk, its SD card, a raw image
(`storage::SD_CARD`, `disk.img`), and no CD drive; QEMU takes SD cards of a power of two in size,
so the card grows to the next one (`storage::sd_size`). Its network cards are USB Ethernet
adapters with no model to choose. QEMU's `usb-net` shows the USB ids of Linux's Ethernet gadget
(`0525:a4a2`), and systemd and NetworkManager give such a link a default connection of link-local
addresses alone: Raspberry Pi OS gets 169.254.x.x, not NAT's 10.0.2.15. A connection of its own
gets DHCP, `sudo nmcli con add type ethernet ifname eth0 con-name lan` (`usb0` for an address
whose first byte has the local bit, as QVirt's `52:54:00` has). An SD card is made sparse, but it
grows to its whole size on the host as the guest writes it: QEMU writes `0xFF` into every block a
guest erases (`sd_erase`), so `fstrim` in the guest fills the file, and `detect-zeroes` or
`discard` would not help. So the card's room is checked (`sd_room`): `CreateMachine` of a board
refuses when the host has less free than the card's size (`the SD card of N GiB takes M GiB more
on the host as its guest writes it, and <dir> has K GiB free`), first by `disk_gib` and again once
the image is unpacked and the card's size is known; `Start` refuses when it has less free than the
card's size less what the card takes already. A board with a network card does not save its state: QEMU's
`usb-net` does not migrate, and `SaveState` gets QEMU's refusal (`State blocked by non-migratable
device`), the machine running on. It has no TPM, no guest agent channel and no power button:
`Shutdown` refuses with `a board has no power button: shut its system down from inside, or turn
the machine off`. How a board starts is in [02-architecture.md](02-architecture.md).

The machine type follows the architecture and the disk bus (`Hardware::chipset`): `virt` for ARM
(`Chipset::Virt`, its alias resolved by `qemu-system-aarch64 -machine help` to `virt-<version>`),
a board's own name for a board (`Chipset::Board`: QEMU's boards have no versions, and the help
has the name or not), i440FX for an x86 IDE disk, q35 otherwise. The UEFI firmware is looked up for the machine's
architecture: an ARM machine takes a descriptor of `edk2-aarch64`, and without one the refusal
names that package.

## Template by VirtualBox type

An imported VirtualBox machine ([02-architecture.md](02-architecture.md)) takes the template its
`OSType` names (`vbox::template_of`) for its id and icon; its hardware is the machine's own.
VirtualBox names a 64-bit type with `_64`.

| `OSType` | Template |
|---|---|
| `Windows11_64` | `windows11` |
| `Windows10_64`, `Windows10` | `windows10`, `windows10-32` |
| `Windows81_64` and `Windows8_64`, `Windows81` and `Windows8` | `windows81`, `windows81-32` |
| `Windows7_64`, `Windows7` | `windows7`, `windows7-32` |
| `WindowsVista_64`, `WindowsVista` | `windowsvista`, `windowsvista-32` |
| `WindowsXP`, `WindowsXP_64` | `windowsxp` |
| `Windows2000` | `windows2000` |
| `Windows2003` | `server2003` |
| `Windows2008_64`, `Windows2008` | `server2008r2`, `server2008` |
| `Windows2012_64`, `Windows2016_64`, `Windows2019_64`, `Windows2022_64`, `Windows2025_64` | `server2012r2`, `server2016`, `server2019`, `server2022`, `server2025` |
| `ArchLinux` | `arch` |
| `Debian...` | `debian` |
| containing `Mint` | `mint` |
| `Ubuntu...`, containing `ubuntu` | `ubuntu` |
| `Fedora...` | `fedora` |
| `OpenSUSE...` in any case | `opensuse` |
| `Linux...`, `RedHat...`, `Oracle...`, `Gentoo...` | `linux` |
| any other Windows, any other type | `other` |

## Template by image

`template::detect(label)` determines the template from the ISO 9660 volume label.
`iso::volume_label` reads the primary volume descriptor in sector 16 (offset 16 * 2048): type 1,
signature `CD001`, the label in bytes 40..72 without spaces at the edges. A file that cannot be read,
is not ISO 9660 or has an empty label has no label. Windows images are UDF with an ISO 9660 bridge,
the label is read from the bridge.

The label is trimmed and converted to upper case; the first rule in order wins:

| Label | Template |
|---|---|
| starts with `ARCH_` | `arch` |
| contains `UBUNTU` (including `KUBUNTU`) | `ubuntu` |
| contains `LINUX MINT` or starts with `LMDE` | `mint` |
| contains `DEBIAN` | `debian` |
| contains `FEDORA` | `fedora` |
| contains `OPENSUSE` | `opensuse` |
| starts with `ALPINE` | `alpine` |
| starts with `CCCOMA_X64` | `windows11` |
| starts with `CCCOMA_X86` | `windows10-32` |
| starts with `IR3_SSS` | `server2012r2` |
| contains `SSS_X64` | `server2022` |
| starts with `IR5_` or `IR3_`, contains `X86` | `windows81-32` |
| starts with `IR5_` or `IR3_`, without `X86` | `windows81` |
| starts with `GSP1RMC` or `GRMC`; after the prefix the third character is `X` | `windows7` |
| the same, the third character is not `X` | `windows7-32` |
| starts with `LRMC`, the next character is `X` | `windowsvista` |
| starts with `LRMC`, the next character is not `X` | `windowsvista-32` |
| starts with `WXP`, `WXH`, `GRTMP` or `VRMP` | `windowsxp` |

Microsoft labels name the build, not the version: a Windows 10 and Windows 11 medium reads as
`CCCOMA_X64FRE_...` and gives `windows11`. Windows 10 64-bit is chosen by hand. The other labels give
no template (`None`).

A label that contains `AARCH64` or `ARM64` goes before the table: its system by the table, then that
system's ARM template (`<id>-arm64`), or `linux-arm64` when it has none or the table knows no system:
`alpine-virt 3.25.0 aarch64` is `alpine-arm64`, `Debian 13.2.0 arm64 n` `debian-arm64`, an Arch
Linux ARM label `linux-arm64`.

`template::detect_image(file_name)` gives the template of a system image (`CreateOptions::image`)
by its file name, as the systems name their images, in lower case:

| File name | Template |
|---|---|
| contains `raspios`, `raspbian` or `+raspi` | `rpi4` |
| contains `armbian` and `uefi-arm64` | `armbian-arm64` |

`2025-11-24-raspios-trixie-arm64-lite.img.xz` is Raspberry Pi OS, Ubuntu's
`ubuntu-24.04.3-preinstalled-server-arm64+raspi.img.xz` too; both go to the Pi 4. An Armbian image
for a board QEMU does not emulate (`Armbian_..._Orangepi5_...`) boots nowhere and gives no
template.

Who applies `detect` and `detect_image`:

| Who | How |
|---|---|
| `qvirt create` without `--os` | the label of the given ISO, then the name of the `--image`; if neither says - `FALLBACK` |
| the "Нова віртуальна машина" window | the "Образ" field takes an ISO or a system image: an ISO by its label, any other file as a system image by its name; a known one switches the architecture and the system in the list and fills in the numbers and hardware of the template, an unknown one leaves the choice as it was |
| the daemon | does not apply it: `CreateMachine` takes `os` from the call as is |
