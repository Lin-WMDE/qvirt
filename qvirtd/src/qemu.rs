// SPDX-License-Identifier: GPL-3.0-only

//! The QEMU command line of a machine. A pure function of the machine and the host, so what a
//! machine runs as is decided here and nowhere else.

use std::path::Path;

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
}

/// The arguments after the binary.
///
/// No defaults (`-nodefaults`): every device the guest sees is named here. The firmware, the
/// disk and the ISO are `-blockdev` nodes; the disk boots first, the ISO second, so an
/// installed system starts from its disk while the ISO is still attached.
pub fn args(machine: &Machine, host: &Host) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));

    push(&["-nodefaults", "-no-user-config"]);
    push(&["-name", &format!("guest={}", escape(&machine.name))]);
    push(&["-uuid", &machine.uuid]);
    push(&["-machine", &format!("{},pflash0=fw-code,pflash1=fw-vars", machine.machine_type)]);
    if host.kvm {
        push(&["-accel", "kvm", "-cpu", "host"]);
    } else {
        push(&["-accel", "tcg", "-cpu", "max"]);
    }
    push(&["-smp", &machine.cpus.to_string()]);
    push(&["-m", &format!("{}M", machine.memory_mib)]);

    let code = escape(&machine.firmware.code.to_string_lossy());
    let vars = escape(&host.dir.join(EFIVARS).to_string_lossy());
    let disk = escape(&host.dir.join(DISK).to_string_lossy());
    push(&[
        "-blockdev",
        &format!("driver=file,node-name=fw-code-file,filename={code},read-only=on"),
    ]);
    push(&[
        "-blockdev",
        &format!(
            "driver={},node-name=fw-code,file=fw-code-file,read-only=on",
            machine.firmware.code_format
        ),
    ]);
    push(&["-blockdev", &format!("driver=file,node-name=fw-vars-file,filename={vars}")]);
    push(&["-blockdev", "driver=qcow2,node-name=fw-vars,file=fw-vars-file"]);
    push(&["-blockdev", &format!("driver=file,node-name=disk-file,filename={disk}")]);
    push(&["-blockdev", "driver=qcow2,node-name=disk,file=disk-file"]);
    push(&["-device", "virtio-blk-pci,drive=disk,bootindex=1"]);
    if let Some(iso) = &machine.iso {
        let iso = escape(&iso.to_string_lossy());
        push(&[
            "-blockdev",
            &format!("driver=file,node-name=cd-file,filename={iso},read-only=on"),
        ]);
        push(&["-blockdev", "driver=raw,node-name=cd,file=cd-file,read-only=on"]);
        push(&["-device", "ide-cd,drive=cd,bootindex=2"]);
    }

    // NAT through QEMU itself; no boot ROM, so the firmware does not try the network.
    push(&["-netdev", "user,id=net0"]);
    push(&["-device", "virtio-net-pci,netdev=net0,romfile="]);
    push(&["-device", "virtio-vga"]);
    // An absolute pointer: the window sends positions, nothing has to grab the mouse.
    push(&["-device", "qemu-xhci,id=usb"]);
    push(&["-device", "usb-tablet,bus=usb.0"]);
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
            firmware: Firmware {
                code: "/usr/share/edk2/x64/OVMF_CODE.4m.fd".into(),
                code_format: "raw".into(),
            },
        }
    }

    fn host(kvm: bool) -> Host<'static> {
        Host {
            dir: Path::new("/home/u/.qvirt/machines/0f4c"),
            qmp: Path::new("/run/user/1000/qvirt/0f4c/qmp.sock"),
            pidfile: Path::new("/run/user/1000/qvirt/0f4c/qemu.pid"),
            kvm,
            incoming: false,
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
                "ide-cd,drive=cd,bootindex=2",
                "virtio-net-pci,netdev=net0,romfile=",
                "virtio-vga",
                "qemu-xhci,id=usb",
                "usb-tablet,bus=usb.0",
            ]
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
    fn without_kvm_and_without_an_iso() {
        let args = args(&machine(None), &host(false));
        assert_eq!(values(&args, "-accel"), ["tcg"]);
        assert_eq!(values(&args, "-cpu"), ["max"]);
        assert!(!args.iter().any(|arg| arg.contains("ide-cd") || arg.contains("cd-file")));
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
