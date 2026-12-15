# wmde-qvirt

QVirt: virtual machines on QEMU, without libvirt, managed the way VirtualBox does it.

Written here rather than forked, so it has no upstream and is never merged from anywhere.

One daemon owns every machine of the user; front ends are its clients over the session bus.
QMP accepts one connection per machine, so the daemon is the only thing that talks to QEMU.

    directory    what it is                                        package
    qvirt-lib/   what the daemon and the Rust front ends share:    (built in)
                 bus name, object path, interface and its proxy
    qvirtd/      the daemon, started on demand by the session bus  qvirt
    qvirt-cli/   the command line, binary qvirt                    qvirt
    qvirt-ice/   the window for WMDE on libcosmic, wmde-qvirt      wmde-qvirt

Front ends on GTK, Qt and the web will come as qvirt-gtk, qvirt-qt and qvirt-web.

So far every part is a shell that builds and runs: `qvirt ping` reaches the daemon, the
window opens empty.

Handbook: `doc/` (in Russian).
