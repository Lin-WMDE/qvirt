# wmde-qvirt

QVirt: virtual machines on QEMU, without libvirt, managed the way VirtualBox does it.

Written here rather than forked, so it has no upstream and is never merged from anywhere.

One daemon owns every machine of the user; front ends are its clients over the session bus.
QMP accepts one connection per machine, so the daemon is the only thing that talks to QEMU's
monitor. A front end that shows a machine's screen gets a socket for QEMU's D-Bus display
from the daemon and talks to the display directly.

    directory    what it is                                        package
    qvirt-lib/   what the daemon and the Rust front ends share:    (built in)
                 bus name, interface and proxy, groups, the
                 display client, the frame buffer, the key table
    qvirtd/      the daemon, started on demand by the session bus  qvirt
    qvirt-cli/   the command line, binary qvirt                    qvirt
    qvirt-ice/   the window for WMDE on libcosmic, wmde-qvirt      wmde-qvirt

A machine is `~/.qvirt/machines/<uuid>/`: `machine.toml`, the disk and the UEFI variables.
It may belong to a group, one level, a name.
Its QEMU runs in a transient unit of the user's systemd manager, `qvirt-<uuid>.service`.

    qvirt list
    qvirt create NAME [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB] [--cpus N]
    qvirt move NAME GROUP
    qvirt start NAME | stop NAME | kill NAME | delete NAME

`qvirt-lib/src/keymap_table.rs` is generated: see `qvirt-lib/keymap.py`.

Handbook: `doc/` (in Russian).
