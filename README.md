# QVirt

QVirt: virtual machines on QEMU, without libvirt.

Written from scratch, so it has no upstream and is never merged from anywhere.

One daemon owns every machine of the user; front ends are its clients over the session bus.
QMP accepts one connection per machine, so the daemon is the only thing that talks to QEMU's
monitor. A front end that shows a machine's screen gets a socket for QEMU's D-Bus display
from the daemon and talks to the display directly.

    directory        what it is                                        package
    qvirt-lib/       what the daemon and the Rust front ends share:    (built in)
                     bus name, interface and proxy, groups, the
                     display client, the frame buffer, the key table
    qvirtd/          the daemon, started on demand by the session bus  qvirt
    qvirt-usb/       the daemon's helper, a system service: gives a    qvirt
                     USB device of the host once polkit allows it
    qvirt-cli/       the command line, binary qvirt                    qvirt
    qvirt-mcp/       the MCP server for AI assistants,                 qvirt
                     binary qvirt-mcp
    qvirt-ui/        what the graphical front ends share, without a    (built in)
                     toolkit: the interface text, names, sizes, the
                     forms of a new machine and of its settings
    frontends/wmde/  the window for WMDE on libcosmic, wmde-qvirt      wmde-qvirt
    frontends/gtk/   the same window on GTK 4 for other desktops       qvirt-gtk
    frontends/web/   the web interface: a server for the accounts      qvirt-web
                     of the computer

Installation on Arch Linux: from the package repository `[wmde]`, added as
https://wmde.fun/install.html#repo says; WMDE itself is not needed. `qvirt-gtk` is the window for any
desktop, `wmde-qvirt` the one for WMDE, `qvirt-web` the web interface, for a computer without a desktop
too. Each brings `qvirt`, which alone is the daemon, the command line and the MCP server:

    sudo pacman -Syu qvirt-gtk

Installation on Fedora 45, Ubuntu 26.04 LTS and Ubuntu 26.10, x86_64: there is no repository, the
packages are files of the release, https://github.com/Lin-WMDE/qvirt/releases: `qvirt`, and with it
`qvirt-gtk`, `qvirt-web` or both. The text of the release has the commands with the names of its files.
A newer release is installed over it the same way.

The root is QVirt's core, a Cargo workspace that builds anywhere: `just build-core`, `just test`.
The window for WMDE is a workspace of its own and builds only in the WMDE stack, against WMDE's
local libcosmic: `QVIRT_LIBCOSMIC_PATH=<libcosmic> just build-window` (see the justfile).
The GTK window is a workspace of its own too and needs GTK 4.10 or newer: `just build-gtk`.
So is the web interface, which needs libpam: `just build-web`.

A machine is `~/.qvirt/machines/<uuid>/`: `machine.toml`, the disk and the UEFI variables.
It may belong to a group, one level, a name.
Its QEMU runs in a transient unit of the user's systemd manager, `qvirt-<uuid>.service`.

    qvirt list
    qvirt create NAME [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB] [--cpus N]
    qvirt move NAME GROUP
    qvirt start NAME | stop NAME | kill NAME | delete NAME
    qvirt set NAME --add-folder PATH | folders NAME [--connect]
    qvirt snapshots NAME [--create SNAPSHOT | --restore SNAPSHOT | --delete SNAPSHOT]
    qvirt usb | usb NAME [--attach PORT | --detach PORT]

A machine runs under KVM if its user may open `/dev/kvm`; without it QEMU emulates the processor,
tens of times slower. Arch and Fedora open it to everybody. Debian and Ubuntu open it to the user
logged in at the computer itself and to the group `kvm`, which one who comes by ssh or by a browser has
to join:

    sudo usermod -aG kvm $USER

It counts once the computer is restarted.

In a Windows guest `folders --connect` makes the shared folders drives. For that it installs WinFsp
there: WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
https://github.com/winfsp/winfsp, licensed under the GPLv3.

A USB device of the host given to a machine is remembered and connected whenever it is plugged in.
The system asks for an administrator's password, once per device and session.
Members of the group `qvirt-usb`, which is empty after the installation, are not asked while they
work at the computer itself:

    sudo usermod -aG qvirt-usb $USER

It counts once the computer is restarted. Any program of such a user can then take any USB device
that is not in use, the keyboard included, without a question.

Web interface: with `qvirt-web` installed the machines are in a browser at `http://COMPUTER:8420`, from
this computer and from others. The server starts with the installation. Every account of the computer
but root signs in with its name and password and sees its own machines, the same as in the windows and
in `qvirt`. A user of this computer needs no password:

    qvirt-web open

The settings are in `/etc/qvirt/web.toml`: the port, the address (`127.0.0.1` for this computer
and its guests with NAT alone) and the group whose members sign in. They count after
`sudo systemctl restart qvirt-web`. The server speaks HTTP; HTTPS is for a proxy before it. On Fedora
Server the firewall has to let the port through:

    sudo firewall-cmd --permanent --add-port=8420/tcp
    sudo firewall-cmd --reload

How a password is checked stands in `/etc/pam.d/qvirt-web`. On Arch a second factor added to
`system-auth` does not protect the page: there the password is enough. On Fedora and Ubuntu the rules are
those of SSH, and where `pam_faillock` is turned on, wrong passwords from the network lock the account
for the whole computer.

The USB devices in the page are those plugged into the computer QVirt runs on. To give one to a running
machine the page asks for the password of one of its administrators, of members of `qvirt-usb` as well.

The folders the page shares are read by the guest, not written in. For that there are the windows and
`qvirt`.

Details: `doc/08-web.md`.

MCP server: `qvirt-mcp`, for an AI assistant's MCP client to start. It speaks MCP on stdin and
stdout and is one more client of the daemon. Without options the assistant sees the machines,
their screens and logs, and starts, stops, resets, pauses and saves them; `--guest` adds keys, text,
the mouse, and commands and files by the guest agent; `--manage` adds creating, importing,
changing and deleting machines, with files of the host - ISO and system images, VirtualBox
machines and appliances to import, folders shared for reading - only from the directories given
by `--allow-dir`, forwards only on 127.0.0.1 and no bridged cards; `--group GROUP` holds the assistant to one group.

An MCP client starts it from its configuration, on this machine or on another one by ssh:

    {"mcpServers": {"qvirt": {"command": "qvirt-mcp", "args": ["--guest"]}}}
    {"mcpServers": {"qvirt": {"command": "ssh", "args": ["HOST", "qvirt-mcp", "--guest"]}}}

Details: `doc/06-mcp.md`. `qvirt-web` answers agents over HTTP with the same tools, for a key that is made
in the page, "Agents (MCP)" in the menu under the user's name:

    {"mcpServers": {"qvirt": {"type": "http", "url": "http://COMPUTER:8420/mcp",
                              "headers": {"Authorization": "Bearer KEY"}}}}

`qvirt-lib/src/keymap_table.rs` is generated: see `qvirt-lib/keymap.py`.

Handbook: `doc/`.
