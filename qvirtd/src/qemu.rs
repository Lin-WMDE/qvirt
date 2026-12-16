// SPDX-License-Identifier: GPL-3.0-only

//! The QEMU command line of a machine. A pure function of the machine and the host, so what a
//! machine runs as is decided here and nowhere else.

use std::path::Path;

use qvirt_lib::hardware::{Clock, DiskBus, Firmware, Nic, Usb, Video};

use crate::machine::{DISK, EFIVARS, Machine};

/// The emulator of a guest architecture.
pub fn binary(arch: &str) -> String {
    format!("qemu-system-{arch}")
}

/// What the command line depends on besides the machine.
pub struct Host<'a> {
    /// The machine's directory, with the disk and the UEFI variables.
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
}

/// The arguments after the binary.
///
/// No defaults (`-nodefaults`): every device the guest sees is named here, as the machine's
/// `[hardware]` says. The firmware, the disk and the ISO are `-blockdev` nodes; the disk boots
/// first, the ISO second, so an installed system starts from its disk while the ISO is still
/// attached. The CD drive `cdrom` is there with no ISO too, empty, so that an image can go in
/// while the machine runs; so is the drivers drive of a machine that has one, until the image is
/// downloaded. Every machine has the guest agent's channel: a guest with an agent finds it, a
/// guest without one never opens it.
#[allow(clippy::too_many_lines)] // one device after another, in the order QEMU gets them
pub fn args(machine: &Machine, host: &Host) -> Vec<String> {
    let hardware = machine.hardware;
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
    push(&["-machine", &machine_option]);
    if secure_boot {
        push(&["-global", "driver=cfi.pflash01,property=secure,value=on"]);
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
        push(&["-blockdev", &format!("driver=file,node-name=fw-vars-file,filename={vars}")]);
        push(&["-blockdev", "driver=qcow2,node-name=fw-vars,file=fw-vars-file"]);
    }
    let disk = escape(&host.dir.join(DISK).to_string_lossy());
    push(&["-blockdev", &format!("driver=file,node-name=disk-file,filename={disk}")]);
    push(&["-blockdev", &format!("driver=qcow2,node-name={DISK_NODE},file=disk-file")]);
    // On q35 the ide buses are the AHCI ports, on i440FX the PIIX channels: the disk takes the
    // first, the CD drive the second. A virtio disk leaves the drive to the first free port.
    // The drivers drive takes the place after the CD drive.
    let (disk_device, cd_place, drivers_place) = match hardware.disk_bus {
        DiskBus::Virtio => ("virtio-blk-pci,drive=disk,bootindex=1", "", ""),
        DiskBus::Sata => ("ide-hd,drive=disk,bus=ide.0,bootindex=1", ",bus=ide.1", ",bus=ide.2"),
        DiskBus::Ide => (
            "ide-hd,drive=disk,bus=ide.0,unit=0,bootindex=1",
            ",bus=ide.1,unit=0",
            ",bus=ide.1,unit=1",
        ),
    };
    push(&["-device", disk_device]);
    let mut cd_medium = "";
    if let Some(iso) = &machine.iso {
        let iso = escape(&iso.to_string_lossy());
        push(&[
            "-blockdev",
            &format!("driver=file,node-name=cd-file,filename={iso},read-only=on"),
        ]);
        push(&["-blockdev", "driver=raw,node-name=cd,file=cd-file,read-only=on"]);
        cd_medium = ",drive=cd";
    }
    push(&["-device", &format!("ide-cd,id={CDROM}{cd_medium}{cd_place},bootindex=2")]);
    if hardware.drivers {
        // Never booted from: it is for the installed system to take its drivers from.
        let mut drivers_medium = "";
        if let Some(image) = host.drivers {
            let image = escape(&image.to_string_lossy());
            push(&[
                "-blockdev",
                &format!("driver=file,node-name=drivers-file,filename={image},read-only=on"),
            ]);
            push(&["-blockdev", "driver=raw,node-name=drivers-medium,file=drivers-file,read-only=on"]);
            drivers_medium = ",drive=drivers-medium";
        }
        push(&["-device", &format!("ide-cd,id={DRIVERS}{drivers_medium}{drivers_place}")]);
    }

    // NAT through QEMU itself; no boot ROM, so the firmware does not try the network.
    push(&["-netdev", "user,id=net0"]);
    let nic = match hardware.nic {
        Nic::Virtio => "virtio-net-pci",
        Nic::E1000e => "e1000e",
        Nic::E1000 => "e1000",
        Nic::Rtl8139 => "rtl8139",
    };
    push(&["-device", &format!("{nic},netdev=net0,romfile=")]);
    push(&[
        "-device",
        match hardware.video {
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
    if hardware.tpm {
        let socket = escape(&host.swtpm.to_string_lossy());
        push(&["-chardev", &format!("socket,id=tpm-chr,path={socket}")]);
        push(&["-tpmdev", "emulator,id=tpm,chardev=tpm-chr"]);
        push(&["-device", "tpm-crb,tpmdev=tpm"]);
    }
    let qga = escape(&host.qga.to_string_lossy());
    push(&["-device", "virtio-serial-pci,id=serial"]);
    push(&["-chardev", &format!("socket,id=qga,path={qga},server=on,wait=off")]);
    push(&["-device", &format!("virtserialport,bus=serial.0,chardev=qga,name={AGENT_CHANNEL}")]);
    push(&["-display", "dbus,p2p=yes"]);
    push(&[
        "-qmp",
        &format!("unix:{},server=on,wait=off", escape(&host.qmp.to_string_lossy())),
    ]);
    push(&["-pidfile", &host.pidfile.to_string_lossy()]);
    if host.incoming {
        push(&["-incoming", "defer"]);
    }
    args
}

/// The disk's node name, which `query-blockstats` gives for it.
pub const DISK_NODE: &str = "disk";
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

/// Whether this user can open `/dev/kvm` for reading and writing.
pub fn kvm_usable() -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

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
            iso: iso.map(Into::into),
            os: String::new(),
            icon: String::new(),
            hardware: qvirt_lib::hardware::Hardware::default(),
            firmware: Some(Firmware {
                code: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                code_format: "raw".into(),
            }),
        }
    }

    /// A machine of a template, with an ISO; `firmware` is the UEFI code it would get.
    fn from_template(id: &str, machine_type: &str, firmware: Option<&str>) -> Machine {
        let template = template::find(id).unwrap();
        Machine {
            os: id.into(),
            machine_type: machine_type.into(),
            hardware: template.hardware,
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
                "driver=file,node-name=fw-vars-file,filename=/home/u/.qvirt/machines/0f4c/efivars.qcow2",
                "driver=qcow2,node-name=fw-vars,file=fw-vars-file",
                "driver=file,node-name=disk-file,filename=/home/u/.qvirt/machines/0f4c/disk.qcow2",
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
                "virtio-net-pci,netdev=net0,romfile=",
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
    }

    #[test]
    fn windows_11_gets_secure_boot_a_tpm_and_sata() {
        let args = args(
            &from_template("windows11", "pc-q35-11.1", Some("/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd")),
            &host(true),
        );
        assert_eq!(values(&args, "-machine"), ["pc-q35-11.1,smm=on,pflash0=fw-code,pflash1=fw-vars"]);
        assert_eq!(values(&args, "-global"), ["driver=cfi.pflash01,property=secure,value=on"]);
        assert!(values(&args, "-cpu")[0].starts_with("host,hv-relaxed,"));
        assert_eq!(values(&args, "-rtc"), ["base=localtime"]);
        assert_eq!(
            values(&args, "-device"),
            [
                "ide-hd,drive=disk,bus=ide.0,bootindex=1",
                "ide-cd,id=cdrom,drive=cd,bus=ide.1,bootindex=2",
                "ide-cd,id=drivers,bus=ide.2",
                "e1000e,netdev=net0,romfile=",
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
        ide.hardware.drivers = true;
        assert!(values(&super::args(&ide, &host(true)), "-device").contains(&"ide-cd,id=drivers,bus=ide.1,unit=1"));

        let mut virtio = machine(None);
        virtio.hardware.drivers = true;
        assert!(values(&super::args(&virtio, &host(true)), "-device").contains(&"ide-cd,id=drivers"));

        // Without the drive the image is not attached even when it is there.
        let args = super::args(&machine(None), &with_image);
        assert!(!args.iter().any(|arg| arg.contains("drivers")));
    }

    #[test]
    fn windows_7_boots_bios_with_usb_1() {
        let args = args(&from_template("windows7", "pc-q35-11.1", None), &host(true));
        assert_eq!(values(&args, "-machine"), ["pc-q35-11.1"]);
        assert!(!args.iter().any(|arg| arg.contains("pflash") || arg.contains("fw-")));
        assert!(values(&args, "-device").contains(&"e1000,netdev=net0,romfile="));
        assert!(values(&args, "-device").contains(&"piix3-usb-uhci,id=usb"));
        assert_eq!(values(&args, "-tpmdev"), [] as [&str; 0]);
    }

    #[test]
    fn windows_xp_gets_an_i440fx_machine_with_ide() {
        let args = args(&from_template("windowsxp", "pc-i440fx-11.1", None), &host(true));
        assert_eq!(values(&args, "-machine"), ["pc-i440fx-11.1"]);
        assert_eq!(values(&args, "-cpu"), ["host"]);
        assert_eq!(
            values(&args, "-device"),
            [
                "ide-hd,drive=disk,bus=ide.0,unit=0,bootindex=1",
                "ide-cd,id=cdrom,drive=cd,bus=ide.1,unit=0,bootindex=2",
                "rtl8139,netdev=net0,romfile=",
                "cirrus-vga",
                "piix3-usb-uhci,id=usb",
                "usb-tablet,bus=usb.0",
                "virtio-serial-pci,id=serial",
                "virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0",
            ]
        );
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
