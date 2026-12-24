// SPDX-License-Identifier: GPL-3.0-only

//! The QEMU command line of a machine. A pure function of the machine and the host, so what a
//! machine runs as is decided here and nowhere else.

use std::path::Path;

use qvirt_lib::hardware::{Arch, Board, Chipset, Clock, DiskBus, Firmware, Nic, Usb, Video};
use qvirt_lib::network::{Mode, Network, parse_remote};
use qvirt_lib::boot::{self, BootDevice};
use qvirt_lib::storage::{self, Cd, Format, Place};

use crate::machine::{EFIVARS, Machine};
use crate::raspi::Boot;
use crate::usb;

/// The emulator of a guest architecture.
pub fn binary(arch: &str) -> String {
    format!("qemu-system-{arch}")
}

/// What the command line depends on besides the machine.
pub struct Host<'a> {
    /// The machine's directory, with the disks QVirt made and the UEFI variables.
    pub dir: &'a Path,
    /// The QMP socket QEMU listens on.
    pub qmp: &'a Path,
    /// Where QEMU writes its process id, for its load.
    pub pidfile: &'a Path,
    /// `/dev/kvm` is usable.
    pub kvm: bool,
    /// QEMU waits for a saved state to be loaded (`migrate-incoming`) instead of booting.
    pub incoming: bool,
    /// The control socket of the machine's swtpm, for a machine with a TPM.
    pub swtpm: &'a Path,
    /// The socket of the guest agent's channel.
    pub qga: &'a Path,
    /// The virtio-win image, for a machine with the drivers drive, once it is downloaded.
    pub drivers: Option<&'a Path>,
    /// The CD drives, by their index, whose image the daemon puts in by its descriptor (see
    /// `guard.rs`): they start empty, and a guest that boots waits for them.
    pub handed: &'a [usize],
    /// The machine's runtime directory, with its cards' internal network sockets and its shared
    /// folders' sockets.
    pub runtime: &'a Path,
    /// The directory of the internal networks' switch sockets.
    pub hubs: &'a Path,
    /// What a board starts, from its SD card's boot partition.
    pub boot: Option<&'a Boot>,
    /// QEMU's bridge helper, for a machine with a bridged card.
    pub bridge_helper: Option<&'a Path>,
    /// The guest's USB ports that had a device of the host when the state to be loaded was saved.
    pub usb_ports: &'a [u8],
}

/// The arguments after the binary.
///
/// No defaults (`-nodefaults`): every device the guest sees is named here, as the machine's
/// `[hardware]`, disks and CD drives say. The firmware, the disks and the images are `-blockdev`
/// nodes in their formats; the first disk boots first, the first CD drive second, so an
/// installed system starts from its disk while the ISO is still attached. A CD drive is there
/// with no image too, empty, so that an image can go in while the machine runs; so is the
/// drivers drive until the image is downloaded. Every machine has the guest agent's channel: a guest with an agent finds it, a
/// guest without one never opens it.
///
/// An ARM machine (`virt`) has neither AHCI nor IDE nor PS/2: its CD drives are `scsi-cd` on a
/// virtio-scsi controller, its screen `virtio-gpu-pci`, and a USB keyboard joins the tablet; its
/// TPM is `tpm-tis-device`. An x86 machine's command line is the same as before there was ARM.
#[allow(clippy::too_many_lines)] // one device after another, in the order QEMU gets them
pub fn args(machine: &Machine, host: &Host) -> Vec<String> {
    let hardware = machine.hardware;
    if hardware.board != Board::Generic {
        return board_args(machine, host);
    }
    let arm = hardware.arch == Arch::Aarch64;
    let secure_boot = hardware.firmware == Firmware::UefiSecureBoot;
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));

    push(&["-nodefaults", "-no-user-config"]);
    push(&["-name", &format!("guest={}", escape(&machine.name))]);
    push(&["-uuid", &machine.uuid]);
    let mut machine_option = machine.machine_type.clone();
    if secure_boot {
        // The Secure Boot build keeps its variables safe in SMM.
        machine_option.push_str(",smm=on");
    }
    if machine.firmware.is_some() {
        machine_option.push_str(",pflash0=fw-code,pflash1=fw-vars");
    }
    // virtiofsd reads and writes the guest's memory itself, so that memory is shared. A machine
    // without a folder keeps the memory it always had, and its saved state finds it.
    let shared_memory = !machine.folders.is_empty();
    if shared_memory {
        machine_option.push_str(",memory-backend=mem");
    }
    push(&["-machine", &machine_option]);
    if secure_boot {
        push(&["-global", "driver=cfi.pflash01,property=secure,value=on"]);
    }
    // The firmware does not offer the guest S3: a sleeping guest has no snapshots.
    match hardware.chipset() {
        Chipset::Q35 => push(&["-global", "ICH9-LPC.disable_s3=1"]),
        Chipset::I440fx => push(&["-global", "PIIX4_PM.disable_s3=1"]),
        Chipset::Virt | Chipset::Board(_) => {}
    }
    if host.kvm {
        let cpu = if hardware.hyperv {
            format!("host,{HYPERV}")
        } else {
            "host".to_owned()
        };
        push(&["-accel", "kvm", "-cpu", &cpu]);
    } else {
        push(&["-accel", "tcg", "-cpu", "max"]);
    }
    push(&["-smp", &machine.cpus.to_string()]);
    push(&["-m", &format!("{}M", machine.memory_mib)]);
    if shared_memory {
        push(&["-object", &format!("memory-backend-memfd,id=mem,size={}M,share=on", machine.memory_mib)]);
    }
    if hardware.clock == Clock::Localtime {
        push(&["-rtc", "base=localtime"]);
    }

    if let Some(firmware) = &machine.firmware {
        let code = escape(&firmware.code.to_string_lossy());
        let vars = escape(&host.dir.join(EFIVARS).to_string_lossy());
        push(&[
            "-blockdev",
            &format!("driver=file,node-name=fw-code-file,filename={code},read-only=on"),
        ]);
        push(&[
            "-blockdev",
            &format!(
                "driver={},node-name=fw-code,file=fw-code-file,read-only=on",
                firmware.code_format
            ),
        ]);
        push(&["-blockdev", &format!("driver=file,node-name={VARS_NODE}-file,filename={vars}{FREES}")]);
        push(&["-blockdev", &format!("driver=qcow2,node-name={VARS_NODE},file={VARS_NODE}-file")]);
    }
    // The first disk, the CD drives, the other disks: the order of their places on the
    // controller (`storage::places`). Each place is named, but the first port of a q35 machine
    // whose first disk is on virtio: QEMU puts a device without one there, as such a machine
    // always had its CD drive, and its saved state finds it. QEMU puts a second such device on
    // that port's second unit, which AHCI has not.
    let (disk_places, cd_places) = storage::places(&hardware, &machine.disks, &machine.cds)
        .unwrap_or_else(|_| (vec![None; machine.disks.len()], Vec::new()));
    let virtio = hardware.disk_bus == DiskBus::Virtio;
    // Each device in the boot order gets its place from 1. An order of the machine's own boots
    // only what is in it; the default one leaves the command line as it always was.
    let boot_places = boot::Places::of(&machine.disks, &machine.cds, &machine.networks);
    let boot_order = boot_places.order();
    let boot_index = |device: BootDevice| {
        boot_order.iter().position(|each| *each == device).map_or_else(String::new, |rank| format!(",bootindex={}", rank + 1))
    };
    if !boot_places.none() {
        args.extend(["-boot".to_owned(), "strict=on".to_owned()]);
    }
    let place = |place: Option<Place>| {
        place.filter(|place| !(virtio && *place == Place::Sata(0))).map(Place::properties).unwrap_or_default()
    };
    let disk = |args: &mut Vec<String>, index: usize| {
        let disk = &machine.disks[index];
        let node = disk_node(index);
        let read_only = if disk.read_only { ",read-only=on" } else { "" };
        let frees = if disk.format == Format::Qcow2 && !disk.read_only { FREES } else { "" };
        let file = escape(&disk.path(host.dir).to_string_lossy());
        args.extend([
            "-blockdev".to_owned(),
            format!("driver=file,node-name={node}-file,filename={file}{read_only}{frees}"),
            "-blockdev".to_owned(),
            format!("driver={},node-name={node},file={node}-file{read_only}", disk.format.as_str()),
        ]);
        let boot = boot_index(BootDevice::Disk(index));
        let device = if storage::bus_of(&hardware, index, disk) == DiskBus::Virtio {
            format!("virtio-blk-pci,drive={node}{boot}")
        } else {
            format!("ide-hd,drive={node}{}{boot}", place(disk_places.get(index).copied().flatten()))
        };
        args.extend(["-device".to_owned(), device]);
    };
    if !machine.disks.is_empty() {
        disk(&mut args, 0);
    }
    if arm && !machine.cds.is_empty() {
        args.extend(["-device".to_owned(), "virtio-scsi-pci,id=scsi".to_owned()]);
    }
    let cd_device = if arm { "scsi-cd" } else { "ide-cd" };
    for (index, cd) in machine.cds.iter().enumerate() {
        let id = cd_id(&machine.cds, index);
        let (file_node, medium) = cd_nodes(&machine.cds, index);
        // The drivers drive holds the image once it is downloaded, a drive its ISO; an empty
        // drive is there too, so that an image can go in while the machine runs.
        let image = cd_image(cd, host.drivers).filter(|_| !host.handed.contains(&index));
        let mut drive = String::new();
        if let Some(image) = image {
            let image = escape(&image.to_string_lossy());
            args.extend([
                "-blockdev".to_owned(),
                format!("driver=file,node-name={file_node},filename={image},read-only=on"),
                "-blockdev".to_owned(),
                format!("driver=raw,node-name={medium},file={file_node},read-only=on"),
            ]);
            drive = format!(",drive={medium}");
        }
        let boot = boot_index(BootDevice::Cd(index));
        let at = place(cd_places.get(index).copied());
        args.extend(["-device".to_owned(), format!("{cd_device},id={id}{drive}{at}{boot}")]);
    }
    for index in 1..machine.disks.len() {
        disk(&mut args, index);
    }
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));

    for (index, card) in machine.networks.iter().enumerate() {
        let Some(netdev) = netdev(card, index, host) else {
            continue;
        };
        push(&["-netdev", &netdev]);
        let nic = match card.nic.unwrap_or(hardware.nic) {
            Nic::Virtio => "virtio-net-pci",
            Nic::E1000e => "e1000e",
            Nic::E1000 => "e1000",
            Nic::Rtl8139 => "rtl8139",
            Nic::Pcnet => "pcnet",
        };
        // A card the machine boots from has QEMU's boot ROM, which the firmware boots the network
        // with; another has none, so the firmware does not try it.
        let mac = card.mac_for(&machine.uuid, index);
        let boot = boot_index(BootDevice::Network(index));
        let rom = if boot.is_empty() { ",romfile=" } else { "" };
        push(&["-device", &format!("{nic},netdev={}{rom},mac={mac}{boot}", netdev_id(index))]);
        if card.capture {
            push(&["-object", &capture_object(index, &host.dir.join(crate::machine::capture_name(index)))]);
        }
    }
    push(&[
        "-device",
        match hardware.video {
            // ARM has no VGA: the plain virtio GPU.
            Video::Virtio if arm => "virtio-gpu-pci",
            Video::Virtio => "virtio-vga",
            Video::Vga => "VGA",
            Video::Cirrus => "cirrus-vga",
        },
    ]);
    // An absolute pointer: the window sends positions, nothing has to grab the mouse.
    push(&[
        "-device",
        match hardware.usb {
            Usb::Xhci => "qemu-xhci,id=usb",
            Usb::Uhci => "piix3-usb-uhci,id=usb",
        },
    ]);
    push(&["-device", "usb-tablet,bus=usb.0"]);
    if arm {
        // `virt` has no PS/2 keyboard.
        push(&["-device", "usb-kbd,bus=usb.0"]);
    }
    for port in host.usb_ports {
        push(&["-device", &usb::stand_in(*port)]);
    }
    if hardware.tpm {
        let socket = escape(&host.swtpm.to_string_lossy());
        push(&["-chardev", &format!("socket,id=tpm-chr,path={socket}")]);
        push(&["-tpmdev", "emulator,id=tpm,chardev=tpm-chr"]);
        push(&["-device", if arm { "tpm-tis-device,tpmdev=tpm" } else { "tpm-crb,tpmdev=tpm" }]);
    }
    let qga = escape(&host.qga.to_string_lossy());
    push(&["-device", "virtio-serial-pci,id=serial"]);
    push(&["-chardev", &format!("socket,id=qga,path={qga},server=on,wait=off")]);
    push(&["-device", &format!("virtserialport,bus=serial.0,chardev=qga,name={AGENT_CHANNEL}")]);
    // After every other device: QEMU gives PCI slots in this order, and a folder more or less
    // moves none of them.
    for (index, folder) in machine.folders.iter().enumerate() {
        let socket = escape(&host.runtime.join(crate::machine::folder_socket_name(index)).to_string_lossy());
        push(&["-chardev", &format!("socket,id=fs{index}-chr,path={socket}")]);
        push(&["-device", &format!("vhost-user-fs-pci,id=fs{index},chardev=fs{index}-chr,tag={},queue-size=1024", escape(&folder.tag))]);
    }
    push(&["-display", "dbus,p2p=yes"]);
    push(&[
        "-qmp",
        &format!("unix:{},server=on,wait=off", escape(&host.qmp.to_string_lossy())),
    ]);
    push(&["-pidfile", &host.pidfile.to_string_lossy()]);
    if host.incoming {
        push(&["-incoming", "defer"]);
    } else if !host.handed.is_empty() {
        push(&["-S"]);
    }
    args
}

/// A board's command line. The board has its devices, `-nodefaults` or not, and its own
/// processor, which no `-cpu` names and KVM does not run; it starts the kernel, the initramfs
/// and the device tree its SD card's boot partition names (`raspi.rs`). Its card is the SD
/// card, a USB keyboard and tablet go on its USB, and each network card is a USB Ethernet
/// adapter: QEMU's boards have no network chip of their own. No guest agent channel: the boards
/// have no PCI for virtio.
fn board_args(machine: &Machine, host: &Host) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));
    push(&["-nodefaults", "-no-user-config"]);
    push(&["-name", &format!("guest={}", escape(&machine.name))]);
    push(&["-uuid", &machine.uuid]);
    push(&["-machine", &machine.machine_type]);
    push(&["-accel", "tcg"]);
    push(&["-smp", &machine.cpus.to_string()]);
    push(&["-m", &format!("{}M", machine.memory_mib)]);
    if let Some(boot) = host.boot {
        push(&["-kernel", &boot.kernel.to_string_lossy()]);
        if let Some(initrd) = &boot.initrd {
            push(&["-initrd", &initrd.to_string_lossy()]);
        }
        push(&["-dtb", &boot.dtb.to_string_lossy()]);
        push(&["-append", &boot.cmdline]);
    }
    if let Some(card) = machine.disks.first() {
        let file = escape(&card.path(host.dir).to_string_lossy());
        push(&["-drive", &format!("if=sd,index=0,format={},file={file},node-name={DISK_NODE}", card.format.as_str())]);
    }
    push(&["-device", "usb-kbd"]);
    push(&["-device", "usb-tablet"]);
    for (index, card) in machine.networks.iter().enumerate() {
        let Some(netdev) = netdev(card, index, host) else {
            continue;
        };
        push(&["-netdev", &netdev]);
        let mac = card.mac_for(&machine.uuid, index);
        push(&["-device", &format!("usb-net,netdev={},mac={mac}", netdev_id(index))]);
        if card.capture {
            push(&["-object", &capture_object(index, &host.dir.join(crate::machine::capture_name(index)))]);
        }
    }
    push(&["-display", "dbus,p2p=yes"]);
    push(&["-qmp", &format!("unix:{},server=on,wait=off", escape(&host.qmp.to_string_lossy()))]);
    push(&["-pidfile", &host.pidfile.to_string_lossy()]);
    if host.incoming {
        push(&["-incoming", "defer"]);
    }
    args
}

/// Of the file under a qcow2 image: what qcow2 lets go of in it, a deleted snapshot's data above
/// all, goes back to the host. The guest's TRIM stops at the qcow2 node, as without it.
const FREES: &str = ",discard=unmap";

/// The node name of the UEFI variables.
pub const VARS_NODE: &str = "fw-vars";

/// The first disk's node name, which `query-blockstats` gives for it.
pub const DISK_NODE: &str = "disk";

/// Disk `index`'s node name: `disk` for the first, as before there were several, then `disk1`
/// and on; its file's node has `-file` after it.
pub fn disk_node(index: usize) -> String {
    if index == 0 { DISK_NODE.to_owned() } else { format!("{DISK_NODE}{index}") }
}

/// A node name of a disk, as [`disk_node`] gives it.
pub fn is_disk_node(name: &str) -> bool {
    name.strip_prefix(DISK_NODE).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

/// CD drive `index`'s id, which QMP's medium commands name: `drivers` for the drivers drive,
/// `cdrom` for the first drive, as before there were several, then `cdrom1` and on.
pub fn cd_id(cds: &[Cd], index: usize) -> String {
    if cds.get(index).is_some_and(|cd| cd.drivers) {
        DRIVERS.to_owned()
    } else if index == 0 {
        CDROM.to_owned()
    } else {
        format!("{CDROM}{index}")
    }
}

/// The image drive `cd` holds: its ISO, or `drivers`, the virtio-win image once it is downloaded.
pub fn cd_image<'a>(cd: &'a Cd, drivers: Option<&'a Path>) -> Option<&'a Path> {
    if cd.drivers { drivers } else { cd.iso.as_deref() }
}

/// An id of a CD drive that is not the drivers drive, as [`cd_id`] gives it.
pub fn is_cd_id(id: &str) -> bool {
    id.strip_prefix(CDROM).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

/// The node names of CD drive `index`'s file and medium: those of before for the first drive
/// and the drivers drive, `cd1-file` and `cd1` and on for the others.
fn cd_nodes(cds: &[Cd], index: usize) -> (String, String) {
    if cds.get(index).is_some_and(|cd| cd.drivers) {
        ("drivers-file".to_owned(), "drivers-medium".to_owned())
    } else if index == 0 {
        ("cd-file".to_owned(), "cd".to_owned())
    } else {
        (format!("cd{index}-file"), format!("cd{index}"))
    }
}
/// Card `index`'s backend id, which `set_link`, `hostfwd_add` and the capture name: `net0` for the
/// first card, as before there were several, then `net1` and on.
pub fn netdev_id(index: usize) -> String {
    format!("net{index}")
}

/// Card `index`'s capture filter's object id: `capture` for the first card, then `capture1` and on.
pub fn capture_id(index: usize) -> String {
    if index == 0 { "capture".to_owned() } else { format!("capture{index}") }
}

/// Card `index`'s backend by its mode; `None` for a card without one.
/// NAT is slirp in QEMU, its network given only when it is not slirp's own, so a machine that
/// never changed it keeps the command line it always had. An internal network sends its frames
/// from the machine's own socket to the network's switch in the daemon (`hub.rs`); a tunnel to
/// its remote end over UDP.
fn netdev(network: &Network, index: usize, host: &Host) -> Option<String> {
    let id = netdev_id(index);
    match network.mode {
        Mode::Nat => {
            let mut options = vec![format!("user,id={id}")];
            if !network.nat_net.is_empty() {
                options.push(format!("net={}", network.nat_net));
            }
            options.extend(network.forwards.iter().map(|forward| format!("hostfwd={}", forward.hostfwd())));
            Some(options.join(","))
        }
        Mode::Internal => Some(format!(
            "dgram,id={id},local.type=unix,local.path={},remote.type=unix,remote.path={}",
            escape(&host.runtime.join(crate::machine::net_socket_name(index)).to_string_lossy()),
            escape(&host.hubs.join(format!("{}.sock", network.internal)).to_string_lossy())
        )),
        Mode::Tunnel => {
            let (remote, remote_port) = parse_remote(&network.tunnel_remote)?;
            Some(format!(
                "dgram,id={id},local.type=inet,local.host=0.0.0.0,local.port={},remote.type=inet,remote.host={remote},remote.port={remote_port}",
                network.tunnel_port
            ))
        }
        // The helper, set user id root, makes the tap device and puts it on the bridge.
        Mode::Bridge => {
            let helper = host.bridge_helper.map(|helper| format!(",helper={}", escape(&helper.to_string_lossy())));
            Some(format!("bridge,id={id},br={}{}", escape(&network.bridge), helper.unwrap_or_default()))
        }
        Mode::None => None,
    }
}

/// The filter that writes card `index`'s traffic to `file`, as `-object` takes it.
pub fn capture_object(index: usize, file: &Path) -> String {
    format!(
        "filter-dump,id={},netdev={},file={}",
        capture_id(index),
        netdev_id(index),
        escape(&file.to_string_lossy())
    )
}

/// The CD drive's id, which QMP's medium commands name.
pub const CDROM: &str = "cdrom";
/// The drivers drive's id.
pub const DRIVERS: &str = "drivers";
/// The name the guest agent looks for its channel by.
const AGENT_CHANNEL: &str = "org.qemu.guest_agent.0";

/// The Hyper-V enlightenments a Windows guest gets under KVM: what QEMU's documentation
/// recommends for Windows, without the ones that need a host feature to be present.
const HYPERV: &str = "hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-time,hv-synic,hv-stimer,hv-frequencies,hv-reset";

/// A value inside a QEMU option list: a comma is written twice.
pub fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

/// The versioned type an alias stands for, from `qemu-system-* -machine help`:
/// `q35   Standard PC (Q35 + ICH9, 2009) (alias of pc-q35-11.1)`.
pub fn resolve_alias(help: &str, alias: &str) -> Option<String> {
    help.lines().find_map(|line| {
        let rest = line.strip_prefix(alias)?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let start = rest.find("(alias of ")? + "(alias of ".len();
        let end = rest[start..].find(')')? + start;
        Some(rest[start..end].to_owned())
    })
}

/// Whether this user can open `/dev/kvm` for reading and writing, and the daemon may use it:
/// `QVIRT_NO_KVM` in its environment keeps every machine under TCG, for a host where KVM is not
/// to be trusted, such as a virtual machine with nested virtualization.
pub fn kvm_usable() -> bool {
    if !kvm_allowed(std::env::var_os("QVIRT_NO_KVM").as_deref()) {
        return false;
    }
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

/// Whether the daemon may use KVM with `QVIRT_NO_KVM` set to `value`: not when it is set to
/// anything but empty or `0`.
fn kvm_allowed(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|value| value.is_empty() || value == "0")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn qvirt_no_kvm_keeps_the_machines_under_tcg() {
        use std::ffi::OsStr;
        assert!(super::kvm_allowed(None));
        assert!(super::kvm_allowed(Some(OsStr::new(""))));
        assert!(super::kvm_allowed(Some(OsStr::new("0"))));
        assert!(!super::kvm_allowed(Some(OsStr::new("1"))));
        assert!(!super::kvm_allowed(Some(OsStr::new("yes"))));
    }

    use qvirt_lib::hardware::DiskBus;
    use qvirt_lib::storage::{Cd, Disk, Format};
    use qvirt_lib::template;

    use super::{Host, args, escape, resolve_alias};
    use crate::machine::{Firmware, Machine};

    fn machine(iso: Option<&str>) -> Machine {
        Machine {
            name: "alpine, test".into(),
            group: String::new(),
            uuid: "0f4c6c3e-5b0e-4d64-9d1e-3f6a1d2b7c90".into(),
            arch: "x86_64".into(),
            machine_type: "pc-q35-11.1".into(),
            cpus: 2,
            memory_mib: 512,
            os: String::new(),
            icon: String::new(),
            disks: vec![Disk::first()],
            cds: vec![Cd { iso: iso.map(Into::into), drivers: false, boot: 0 }],
            hardware: qvirt_lib::hardware::Hardware::default(),
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: crate::machine::ScreenUse::default(),
            networks: vec![qvirt_lib::network::Network::default()],
            folders: Vec::new(),
            usb: Vec::new(),
            firmware: Some(Firmware {
                code: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                code_format: "raw".into(),
            }),
        }
    }

    /// A machine of a template, with an ISO; `firmware` is the UEFI code it would get.
    fn from_template(id: &str, machine_type: &str, firmware: Option<&str>) -> Machine {
        let template = template::find(id).unwrap();
        let mut cds = vec![Cd { iso: Some("/home/u/setup.iso".into()), drivers: false, boot: 0 }];
        if template.hardware.drivers {
            cds.push(Cd { iso: None, drivers: true, boot: 0 });
        }
        Machine {
            os: id.into(),
            machine_type: machine_type.into(),
            cds,
            hardware: template.hardware,
            agent: qvirt_lib::agent::AgentUse::default(),
            screen: crate::machine::ScreenUse::default(),
            networks: vec![qvirt_lib::network::Network::default()],
            folders: Vec::new(),
            usb: Vec::new(),
            firmware: firmware.map(|code| Firmware { code: code.into(), code_format: "raw".into() }),
            ..machine(Some("/home/u/setup.iso"))
        }
    }

    fn host(kvm: bool) -> Host<'static> {
        Host {
            dir: Path::new("/home/u/.qvirt/machines/0f4c"),
            qmp: Path::new("/run/user/1000/qvirt/0f4c/qmp.sock"),
            pidfile: Path::new("/run/user/1000/qvirt/0f4c/qemu.pid"),
            kvm,
            incoming: false,
            swtpm: Path::new("/run/user/1000/qvirt/0f4c/swtpm.sock"),
            qga: Path::new("/run/user/1000/qvirt/0f4c/qga.sock"),
            drivers: None,
            handed: &[],
            runtime: Path::new("/run/user/1000/qvirt/0f4c"),
            hubs: Path::new("/run/user/1000/qvirt/net"),
            boot: None,
            bridge_helper: None,
            usb_ports: &[],
        }
    }

    /// The value after each occurrence of `option`.
    fn values<'a>(args: &'a [String], option: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|pair| pair[0] == option)
            .map(|pair| pair[1].as_str())
            .collect()
    }

    #[test]
    fn an_arm_machine_is_virt_with_its_own_devices() {
        let mut arm = from_template("alpine-arm64", "virt-11.1", Some("/usr/share/edk2/aarch64/QEMU_EFI.fd"));
        arm.arch = "aarch64".into();
        arm.hardware.tpm = true;
        // A foreign architecture runs under TCG whatever the host's KVM.
        let line = args(&arm, &host(false));
        assert_eq!(values(&line, "-machine"), ["virt-11.1,pflash0=fw-code,pflash1=fw-vars"]);
        assert_eq!(values(&line, "-global"), [""; 0]);
        assert_eq!((values(&line, "-accel"), values(&line, "-cpu")), (vec!["tcg"], vec!["max"]));
        assert_eq!(
            values(&line, "-device"),
            [
                "virtio-blk-pci,drive=disk,bootindex=1",
                "virtio-scsi-pci,id=scsi",
                "scsi-cd,id=cdrom,drive=cd,bus=scsi.0,scsi-id=0,bootindex=2",
                "virtio-net-pci,netdev=net0,romfile=,mac=52:54:00:45:3a:84",
                "virtio-gpu-pci",
                "qemu-xhci,id=usb",
                "usb-tablet,bus=usb.0",
                "usb-kbd,bus=usb.0",
                "tpm-tis-device,tpmdev=tpm",
                "virtio-serial-pci,id=serial",
                "virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0",
            ]
        );
        // No CD drive, no controller for one.
        arm.cds.clear();
        assert!(!args(&arm, &host(false)).iter().any(|arg| arg.starts_with("virtio-scsi-pci")));
    }

    #[test]
    fn a_shared_folder_adds_itself_and_shared_memory_alone() {
        use qvirt_lib::folder::Folder;
        let folder = |path: &str, tag: &str| Folder { path: path.into(), tag: tag.into(), read_only: false };
        for (id, machine_type) in [("linux", "pc-q35-11.1"), ("windows11", "pc-q35-11.1"), ("alpine-arm64", "virt-11.1")] {
            let mut machine = from_template(id, machine_type, Some("/usr/share/edk2/x64/OVMF_CODE.4m.fd"));
            let before = args(&machine, &host(false));
            // The machine as it always was: its saved state finds the memory and the devices.
            assert!(!before.iter().any(|arg| arg.contains("memory-backend") || arg.contains("vhost")), "{before:?}");
            machine.folders = vec![folder("/home/u/Docs, old", "docs"), folder("/srv/iso", "iso")];
            let mut line = args(&machine, &host(false));
            let memory = format!("memory-backend-memfd,id=mem,size={}M,share=on", machine.memory_mib);
            for added in [
                ["-object", &memory],
                ["-chardev", "socket,id=fs0-chr,path=/run/user/1000/qvirt/0f4c/fs0.sock"],
                ["-device", "vhost-user-fs-pci,id=fs0,chardev=fs0-chr,tag=docs,queue-size=1024"],
                ["-chardev", "socket,id=fs1-chr,path=/run/user/1000/qvirt/0f4c/fs1.sock"],
                ["-device", "vhost-user-fs-pci,id=fs1,chardev=fs1-chr,tag=iso,queue-size=1024"],
            ] {
                let at = line.windows(2).position(|pair| pair == added).unwrap_or_else(|| panic!("no {added:?} in {line:?}"));
                line.drain(at..at + 2);
            }
            let at = line.iter().position(|arg| arg == "-machine").unwrap() + 1;
            line[at] = line[at].strip_suffix(",memory-backend=mem").unwrap().to_owned();
            assert_eq!(line, before);
            // The folders come after every other device.
            let line = args(&machine, &host(false));
            let devices = values(&line, "-device");
            assert!(devices[devices.len() - 2..].iter().all(|device| device.starts_with("vhost-user-fs-pci")), "{devices:?}");
        }
    }

    #[test]
    fn a_board_starts_its_card_s_kernel_with_its_own_devices() {
        let mut pi = from_template("rpi4", "raspi4b", None);
        pi.arch = "aarch64".into();
        (pi.memory_mib, pi.cpus) = (2048, 4);
        pi.cds.clear();
        pi.disks = vec![Disk { file: "disk.img".into(), format: qvirt_lib::storage::Format::Raw, ..Disk::first() }];
        let boot = crate::raspi::Boot {
            kernel: "/run/user/1000/qvirt/0f4c/boot/kernel".into(),
            initrd: Some("/run/user/1000/qvirt/0f4c/boot/initrd".into()),
            dtb: "/run/user/1000/qvirt/0f4c/boot/board.dtb".into(),
            cmdline: "console=tty1 root=PARTUUID=1234-02 rootwait".into(),
        };
        // The board's own processor, which KVM does not run, whatever the host has.
        let line = args(&pi, &Host { boot: Some(&boot), ..host(true) });
        assert_eq!(values(&line, "-machine"), ["raspi4b"]);
        assert_eq!((values(&line, "-accel"), values(&line, "-cpu")), (vec!["tcg"], Vec::new()));
        assert_eq!((values(&line, "-smp"), values(&line, "-m")), (vec!["4"], vec!["2048M"]));
        assert_eq!(values(&line, "-kernel"), ["/run/user/1000/qvirt/0f4c/boot/kernel"]);
        assert_eq!(values(&line, "-initrd"), ["/run/user/1000/qvirt/0f4c/boot/initrd"]);
        assert_eq!(values(&line, "-dtb"), ["/run/user/1000/qvirt/0f4c/boot/board.dtb"]);
        assert_eq!(values(&line, "-append"), ["console=tty1 root=PARTUUID=1234-02 rootwait"]);
        assert_eq!(values(&line, "-drive"), ["if=sd,index=0,format=raw,file=/home/u/.qvirt/machines/0f4c/disk.img,node-name=disk"]);
        assert_eq!(values(&line, "-device"), ["usb-kbd", "usb-tablet", "usb-net,netdev=net0,mac=52:54:00:45:3a:84"]);
        assert!(values(&line, "-blockdev").is_empty() && values(&line, "-chardev").is_empty());
    }

    #[test]
    fn a_machine_with_an_iso_under_kvm() {
        let args = args(&machine(Some("/home/u/alpine.iso")), &host(true));
        assert_eq!(args[..2], ["-nodefaults", "-no-user-config"]);
        assert_eq!(values(&args, "-name"), ["guest=alpine,, test"]);
        assert_eq!(values(&args, "-machine"), ["pc-q35-11.1,pflash0=fw-code,pflash1=fw-vars"]);
        assert_eq!(values(&args, "-accel"), ["kvm"]);
        assert_eq!(values(&args, "-cpu"), ["host"]);
        assert_eq!(values(&args, "-smp"), ["2"]);
        assert_eq!(values(&args, "-m"), ["512M"]);
        assert_eq!(
            values(&args, "-blockdev"),
            [
                "driver=file,node-name=fw-code-file,filename=/usr/share/edk2/x64/OVMF_CODE.4m.fd,read-only=on",
                "driver=raw,node-name=fw-code,file=fw-code-file,read-only=on",
                "driver=file,node-name=fw-vars-file,filename=/home/u/.qvirt/machines/0f4c/efivars.qcow2,discard=unmap",
                "driver=qcow2,node-name=fw-vars,file=fw-vars-file",
                "driver=file,node-name=disk-file,filename=/home/u/.qvirt/machines/0f4c/disk.qcow2,discard=unmap",
                "driver=qcow2,node-name=disk,file=disk-file",
                "driver=file,node-name=cd-file,filename=/home/u/alpine.iso,read-only=on",
                "driver=raw,node-name=cd,file=cd-file,read-only=on",
            ]
        );
        assert_eq!(
            values(&args, "-device"),
            [
                "virtio-blk-pci,drive=disk,bootindex=1",
                "ide-cd,id=cdrom,drive=cd,bootindex=2",
                "virtio-net-pci,netdev=net0,romfile=,mac=52:54:00:45:3a:84",
                "virtio-vga",
                "qemu-xhci,id=usb",
                "usb-tablet,bus=usb.0",
                "virtio-serial-pci,id=serial",
                "virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0",
            ]
        );
        assert_eq!(
            values(&args, "-chardev"),
            ["socket,id=qga,path=/run/user/1000/qvirt/0f4c/qga.sock,server=on,wait=off"]
        );
        assert_eq!(values(&args, "-display"), ["dbus,p2p=yes"]);
        assert_eq!(
            values(&args, "-qmp"),
            ["unix:/run/user/1000/qvirt/0f4c/qmp.sock,server=on,wait=off"]
        );
        assert_eq!(values(&args, "-pidfile"), ["/run/user/1000/qvirt/0f4c/qemu.pid"]);
        assert_eq!(values(&args, "-incoming"), [] as [&str; 0]);
    }

    #[test]
    fn a_saved_machine_waits_for_its_state() {
        let args = args(&machine(None), &Host { incoming: true, ..host(true) });
        assert_eq!(values(&args, "-incoming"), ["defer"]);
        assert!(!args.iter().any(|arg| arg.starts_with("usb-host")));
        // The state does not load without what was in the guest's ports.
        let args = super::args(&machine(None), &Host { incoming: true, usb_ports: &[2, 4], ..host(true) });
        let usb: Vec<&str> = values(&args, "-device").into_iter().filter(|device| device.contains("bus=usb.0")).collect();
        assert_eq!(
            usb,
            [
                "usb-tablet,bus=usb.0",
                "usb-host,id=absent-2,bus=usb.0,port=2,hostbus=255,vendorid=0xffff,productid=0xffff",
                "usb-host,id=absent-4,bus=usb.0,port=4,hostbus=255,vendorid=0xffff,productid=0xffff",
            ]
        );
    }

    #[test]
    fn windows_11_gets_secure_boot_a_tpm_and_sata() {
        let args = args(
            &from_template("windows11", "pc-q35-11.1", Some("/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd")),
            &host(true),
        );
        assert_eq!(values(&args, "-machine"), ["pc-q35-11.1,smm=on,pflash0=fw-code,pflash1=fw-vars"]);
        assert_eq!(values(&args, "-global"), ["driver=cfi.pflash01,property=secure,value=on", "ICH9-LPC.disable_s3=1"]);
        assert!(values(&args, "-cpu")[0].starts_with("host,hv-relaxed,"));
        assert_eq!(values(&args, "-rtc"), ["base=localtime"]);
        assert_eq!(
            values(&args, "-device"),
            [
                "ide-hd,drive=disk,bus=ide.0,bootindex=1",
                "ide-cd,id=cdrom,drive=cd,bus=ide.1,bootindex=2",
                "ide-cd,id=drivers,bus=ide.2",
                "e1000e,netdev=net0,romfile=,mac=52:54:00:45:3a:84",
                "VGA",
                "qemu-xhci,id=usb",
                "usb-tablet,bus=usb.0",
                "tpm-crb,tpmdev=tpm",
                "virtio-serial-pci,id=serial",
                "virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0",
            ]
        );
        assert_eq!(
            values(&args, "-chardev"),
            [
                "socket,id=tpm-chr,path=/run/user/1000/qvirt/0f4c/swtpm.sock",
                "socket,id=qga,path=/run/user/1000/qvirt/0f4c/qga.sock,server=on,wait=off",
            ]
        );
        assert_eq!(values(&args, "-tpmdev"), ["emulator,id=tpm,chardev=tpm-chr"]);
    }

    #[test]
    fn the_drivers_drive_takes_the_place_after_the_cd_drive() {
        let image = Path::new("/home/u/.qvirt/drivers/virtio-win.iso");
        let with_image = Host { drivers: Some(image), ..host(true) };
        let args = args(&from_template("windows10", "pc-q35-11.1", Some("/usr/share/edk2/x64/OVMF_CODE.4m.fd")), &with_image);
        assert!(values(&args, "-device").contains(&"ide-cd,id=drivers,drive=drivers-medium,bus=ide.2"));
        assert!(values(&args, "-blockdev").contains(
            &"driver=file,node-name=drivers-file,filename=/home/u/.qvirt/drivers/virtio-win.iso,read-only=on"
        ));

        let mut ide = from_template("windowsxp", "pc-i440fx-11.1", None);
        ide.cds.push(Cd { iso: None, drivers: true, boot: 0 });
        assert!(values(&super::args(&ide, &host(true)), "-device").contains(&"ide-cd,id=drivers,bus=ide.1,unit=1"));

        let mut virtio = machine(None);
        virtio.cds.push(Cd { iso: None, drivers: true, boot: 0 });
        // The second port named: QEMU on its own would take the first port's second unit.
        assert!(values(&super::args(&virtio, &host(true)), "-device").contains(&"ide-cd,id=drivers,bus=ide.1"));

        // Without the drive the image is not attached even when it is there.
        let args = super::args(&machine(None), &with_image);
        assert!(!args.iter().any(|arg| arg.contains("drivers")));
    }

    #[test]
    fn a_drive_whose_image_is_handed_over_starts_empty_and_the_guest_waits() {
        let mut machine = machine(Some("/home/u/share/a.iso"));
        machine.cds.push(Cd { iso: Some("/home/u/b.iso".into()), ..Cd::default() });
        let plain = args(&machine, &host(true));
        assert!(!plain.contains(&"-S".to_owned()));
        let handed = args(&machine, &Host { handed: &[0], ..host(true) });
        assert!(handed.contains(&"-S".to_owned()) && !handed.iter().any(|arg| arg.contains("a.iso")));
        // The drive is the one it is with the image: only the medium is missing.
        let with = values(&plain, "-device").into_iter().find(|device| device.contains("id=cdrom,")).unwrap();
        let without = values(&handed, "-device").into_iter().find(|device| device.contains("id=cdrom,")).unwrap();
        assert_eq!(without, with.replace(",drive=cd", ""));
        assert_eq!(values(&handed, "-blockdev").iter().filter(|node| node.contains("b.iso")).count(), 1);
        // A state is loaded into a guest that waits as it is.
        let restored = args(&machine, &Host { handed: &[0], incoming: true, ..host(true) });
        assert!(!restored.contains(&"-S".to_owned()) && restored.contains(&"defer".to_owned()));
    }

    #[test]
    fn more_disks_and_cd_drives_come_after_the_first() {
        let mut machine = machine(Some("/home/u/alpine.iso"));
        machine.disks.push(Disk { file: "disk-2.qcow2".into(), bus: Some(DiskBus::Sata), ..Disk::first() });
        machine.disks.push(Disk { file: "/srv/old.vdi".into(), format: Format::Vdi, bus: None, read_only: true, boot: 0 });
        machine.cds.push(Cd { iso: Some("/home/u/tools.iso".into()), drivers: false, boot: 0 });
        let args = args(&machine, &host(true));
        let blockdevs = values(&args, "-blockdev");
        assert!(blockdevs.ends_with(&[
            "driver=file,node-name=cd1-file,filename=/home/u/tools.iso,read-only=on",
            "driver=raw,node-name=cd1,file=cd1-file,read-only=on",
            "driver=file,node-name=disk1-file,filename=/home/u/.qvirt/machines/0f4c/disk-2.qcow2,discard=unmap",
            "driver=qcow2,node-name=disk1,file=disk1-file",
            "driver=file,node-name=disk2-file,filename=/srv/old.vdi,read-only=on",
            "driver=vdi,node-name=disk2,file=disk2-file,read-only=on",
        ]));
        // A virtio first disk leaves the first port to QEMU, as it always did.
        assert_eq!(values(&args, "-device")[..5], [
            "virtio-blk-pci,drive=disk,bootindex=1",
            "ide-cd,id=cdrom,drive=cd,bootindex=2",
            "ide-cd,id=cdrom1,drive=cd1,bus=ide.1",
            "ide-hd,drive=disk1,bus=ide.2",
            "virtio-blk-pci,drive=disk2",
        ]);
        // On SATA every place is named.
        machine.hardware.disk_bus = DiskBus::Sata;
        machine.disks[2].read_only = false;
        machine.disks[2].bus = Some(DiskBus::Virtio);
        machine.disks[1].bus = None;
        let args = super::args(&machine, &host(true));
        assert_eq!(values(&args, "-device")[..5], [
            "ide-hd,drive=disk,bus=ide.0,bootindex=1",
            "ide-cd,id=cdrom,drive=cd,bus=ide.1,bootindex=2",
            "ide-cd,id=cdrom1,drive=cd1,bus=ide.2",
            "ide-hd,drive=disk1,bus=ide.3",
            "virtio-blk-pci,drive=disk2",
        ]);
        // No disk and no drive: nothing of either.
        machine.disks.clear();
        machine.cds.clear();
        let args = super::args(&machine, &host(true));
        assert!(!args.iter().any(|arg| arg.contains("drive=") || arg.contains("ide-cd")));
    }

    #[test]
    fn a_machine_boots_in_its_own_order() {
        let mut machine = machine(Some("/home/u/alpine.iso"));
        machine.disks.push(Disk { file: "disk-2.qcow2".into(), ..Disk::first() });
        // The network first, then the second disk; the first disk and the drive do not boot.
        machine.networks[0].boot = 1;
        machine.disks[1].boot = 2;
        let args = args(&machine, &host(true));
        assert_eq!(values(&args, "-boot"), ["strict=on"]);
        let devices = values(&args, "-device");
        assert!(devices.contains(&"virtio-blk-pci,drive=disk"));
        assert!(devices.contains(&"ide-cd,id=cdrom,drive=cd"));
        assert!(devices.contains(&"virtio-blk-pci,drive=disk1,bootindex=2"));
        assert!(devices.contains(&"virtio-net-pci,netdev=net0,mac=52:54:00:45:3a:84,bootindex=1"));
        // The default order: the command line of before, no -boot.
        let args = super::args(&machine_default(), &host(true));
        assert_eq!(values(&args, "-boot"), [] as [&str; 0]);
    }

    fn machine_default() -> Machine {
        machine(Some("/home/u/alpine.iso"))
    }

    #[test]
    fn windows_7_boots_bios_with_usb_1() {
        let args = args(&from_template("windows7", "pc-q35-11.1", None), &host(true));
        assert_eq!(values(&args, "-machine"), ["pc-q35-11.1"]);
        assert!(!args.iter().any(|arg| arg.contains("pflash") || arg.contains("fw-")));
        assert!(values(&args, "-device").contains(&"e1000,netdev=net0,romfile=,mac=52:54:00:45:3a:84"));
        assert!(values(&args, "-device").contains(&"piix3-usb-uhci,id=usb"));
        assert_eq!(values(&args, "-tpmdev"), [] as [&str; 0]);
    }

    #[test]
    fn windows_xp_gets_an_i440fx_machine_with_ide() {
        let args = args(&from_template("windowsxp", "pc-i440fx-11.1", None), &host(true));
        assert_eq!(values(&args, "-machine"), ["pc-i440fx-11.1"]);
        assert_eq!(values(&args, "-global"), ["PIIX4_PM.disable_s3=1"]);
        assert_eq!(values(&args, "-cpu"), ["host"]);
        assert_eq!(
            values(&args, "-device"),
            [
                "ide-hd,drive=disk,bus=ide.0,unit=0,bootindex=1",
                "ide-cd,id=cdrom,drive=cd,bus=ide.1,unit=0,bootindex=2",
                "rtl8139,netdev=net0,romfile=,mac=52:54:00:45:3a:84",
                "cirrus-vga",
                "piix3-usb-uhci,id=usb",
                "usb-tablet,bus=usb.0",
                "virtio-serial-pci,id=serial",
                "virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0",
            ]
        );
    }

    #[test]
    fn the_network_card_follows_the_mode() {
        use qvirt_lib::network::{Forward, Mode, Network};
        let with = |network: Network| {
            let mut machine = machine(None);
            machine.networks = vec![network];
            super::args(&machine, &host(true))
        };
        // A machine that never changed its network keeps slirp's own, with its own MAC.
        let plain = with(Network::default());
        assert_eq!(values(&plain, "-netdev"), ["user,id=net0"]);
        assert!(values(&plain, "-device").contains(&"virtio-net-pci,netdev=net0,romfile=,mac=52:54:00:45:3a:84"));

        let nat = with(Network {
            nat_net: "10.0.3.0/24".into(),
            forwards: vec![Forward::parse("2222:22").unwrap(), Forward::parse("udp:0.0.0.0:5353:53").unwrap()],
            mac: "52:54:00:aa:bb:cc".into(),
            capture: true,
            ..Network::default()
        });
        assert_eq!(
            values(&nat, "-netdev"),
            ["user,id=net0,net=10.0.3.0/24,hostfwd=tcp:127.0.0.1:2222-:22,hostfwd=udp:0.0.0.0:5353-:53"]
        );
        assert!(values(&nat, "-device").contains(&"virtio-net-pci,netdev=net0,romfile=,mac=52:54:00:aa:bb:cc"));
        assert_eq!(
            values(&nat, "-object"),
            ["filter-dump,id=capture,netdev=net0,file=/home/u/.qvirt/machines/0f4c/network.pcap"]
        );

        let internal = with(Network { mode: Mode::Internal, internal: "lab".into(), ..Network::default() });
        assert_eq!(
            values(&internal, "-netdev"),
            ["dgram,id=net0,local.type=unix,local.path=/run/user/1000/qvirt/0f4c/net.sock,remote.type=unix,remote.path=/run/user/1000/qvirt/net/lab.sock"]
        );

        let tunnel = with(Network {
            mode: Mode::Tunnel,
            tunnel_port: 5000,
            tunnel_remote: "10.1.1.7:5001".into(),
            ..Network::default()
        });
        assert_eq!(
            values(&tunnel, "-netdev"),
            ["dgram,id=net0,local.type=inet,local.host=0.0.0.0,local.port=5000,remote.type=inet,remote.host=10.1.1.7,remote.port=5001"]
        );

        // A bridged card: the helper puts its tap device on the host's bridge.
        let mut bridged = machine(None);
        bridged.networks = vec![Network { mode: Mode::Bridge, bridge: "br0".into(), ..Network::default() }];
        let helper = Path::new("/usr/lib/qemu/qemu-bridge-helper");
        let bridge = super::args(&bridged, &Host { bridge_helper: Some(helper), ..host(true) });
        assert_eq!(values(&bridge, "-netdev"), ["bridge,id=net0,br=br0,helper=/usr/lib/qemu/qemu-bridge-helper"]);
        // Linux allows a comma in a bridge's name; QEMU's option list takes it doubled.
        bridged.networks[0].bridge = "br,lan".into();
        let bridge = super::args(&bridged, &Host { bridge_helper: Some(helper), ..host(true) });
        assert_eq!(values(&bridge, "-netdev"), ["bridge,id=net0,br=br,,lan,helper=/usr/lib/qemu/qemu-bridge-helper"]);

        // No network: neither a backend nor a card, and nothing to record.
        let mut bare = machine(None);
        bare.networks.clear();
        let none = super::args(&bare, &host(true));
        assert_eq!(values(&none, "-netdev"), [] as [&str; 0]);
        assert!(!values(&none, "-device").iter().any(|device| device.contains("netdev")));
        assert_eq!(values(&none, "-object"), [] as [&str; 0]);

        // A second card is net1 with its own model, MAC, socket and record; the first keeps net0.
        let mut two = machine(None);
        two.networks.push(Network {
            mode: Mode::Internal,
            nic: Some(qvirt_lib::hardware::Nic::E1000e),
            internal: "lab".into(),
            capture: true,
            ..Network::default()
        });
        let args = super::args(&two, &host(true));
        let second_mac = qvirt_lib::network::default_mac_for(&two.uuid, 1);
        assert_eq!(
            values(&args, "-netdev"),
            [
                "user,id=net0",
                "dgram,id=net1,local.type=unix,local.path=/run/user/1000/qvirt/0f4c/net1.sock,remote.type=unix,remote.path=/run/user/1000/qvirt/net/lab.sock",
            ]
        );
        assert!(values(&args, "-device").contains(&"virtio-net-pci,netdev=net0,romfile=,mac=52:54:00:45:3a:84"));
        assert!(values(&args, "-device").contains(&format!("e1000e,netdev=net1,romfile=,mac={second_mac}").as_str()));
        assert_eq!(
            values(&args, "-object"),
            ["filter-dump,id=capture1,netdev=net1,file=/home/u/.qvirt/machines/0f4c/network-2.pcap"]
        );

        let mut pcnet = machine(None);
        pcnet.hardware.nic = qvirt_lib::hardware::Nic::Pcnet;
        assert!(values(&super::args(&pcnet, &host(true)), "-device").contains(&"pcnet,netdev=net0,romfile=,mac=52:54:00:45:3a:84"));
    }

    #[test]
    fn hyper_v_needs_kvm() {
        let args = args(&from_template("windows10", "pc-q35-11.1", Some("/usr/share/edk2/x64/OVMF_CODE.4m.fd")), &host(false));
        assert_eq!(values(&args, "-cpu"), ["max"]);
    }

    #[test]
    fn without_kvm_and_without_an_iso() {
        let args = args(&machine(None), &host(false));
        assert_eq!(values(&args, "-accel"), ["tcg"]);
        assert_eq!(values(&args, "-cpu"), ["max"]);
        // The drive is there, empty.
        assert!(values(&args, "-device").contains(&"ide-cd,id=cdrom,bootindex=2"));
        assert!(!args.iter().any(|arg| arg.contains("cd-file") || arg.contains("drive=cd")));
    }

    #[test]
    fn commas_in_values_are_doubled() {
        assert_eq!(escape("/a,b/c.iso"), "/a,,b/c.iso");
    }

    #[test]
    fn aliases_resolve_to_versioned_types() {
        let help = "Supported machines are:\n\
            pc                   Standard PC (i440FX + PIIX, 1996) (alias of pc-i440fx-11.1)\n\
            q35                  Standard PC (Q35 + ICH9, 2009) (alias of pc-q35-11.1)\n\
            pc-q35-11.1          Standard PC (Q35 + ICH9, 2009)\n";
        assert_eq!(resolve_alias(help, "q35").as_deref(), Some("pc-q35-11.1"));
        assert_eq!(resolve_alias(help, "pc").as_deref(), Some("pc-i440fx-11.1"));
        assert_eq!(resolve_alias(help, "virt"), None);
    }
}
