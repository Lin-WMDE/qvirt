# QVirt

A virtual machine manager on QEMU, without libvirt. A separate project, repository `Lin-WMDE/qvirt`
(branch `master`); there is no upstream, the program is not merged with anything. Packages:
`qvirt` (the daemon `qvirtd` and the `qvirt` command), `wmde-qvirt` (the window for WMDE on
libcosmic) and `qvirt-gtk` (the window on GTK 4 for other desktops). `qvirt-web`, QVirt in a browser,
is being written and has no package yet.

It creates, changes, starts, stops and deletes x86_64 and ARM 64 machines and Raspberry Pi boards,
arranges them in groups, shows their screen with keyboard and mouse and the log of their QEMU. A
machine is created from a guest system template (Linux, Windows from XP to 11, ARM systems, boards,
other): the template sets memory, processors, disk and
hardware. A machine is a directory with `machine.toml` and the disks made for it, for a UEFI machine
with the UEFI variables, for a machine with a TPM with the TPM state; disk images given to the
machine stay where they were; its QEMU runs in a transient systemd user unit, swtpm in its own.

## Chapters

| Chapter | Contents |
|---|---|
| [01-overview.md](01-overview.md) | Identifiers, crates and packages, files on disk and at runtime, groups, the daemon API, starting the daemon, the `qvirt` command, the window, the "Налаштування" and "Обладнання" pages |
| [02-architecture.md](02-architecture.md) | Creating and changing a machine, firmware, start, swtpm and the QEMU command line, QMP and state, group, details and log, display handover, frame, built-in and detached screen, keyboard capture, key layout |
| [03-rules.md](03-rules.md) | Rules: what to do and what not to do |
| [04-build-and-verify.md](04-build-and-verify.md) | Build, `just` recipes, package contents, the packages for Fedora and Ubuntu, tests, verification on a VM |
| [05-templates.md](05-templates.md) | Guest system templates, hardware profiles, what QEMU gets for each choice, the firmware and disk conflict, detecting a template from the ISO label |
| [06-mcp.md](06-mcp.md) | The MCP server `qvirt-mcp`: options and levels, tools and the daemon calls behind them, the checks of host files, shared folders, forwards, tunnels, bridges and the group, connecting a client, tests, verification on a VM |
| [07-gtk.md](07-gtk.md) | The GTK window `qvirt-gtk`: identifiers, modules, how GTK draws the WMDE window's layout, the bus runtime, the screen and the keyboard grab under X11 and Wayland, the load graph, verification on a VM |
| [08-web.md](08-web.md) | QVirt in a browser, `qvirt-web`: the three programs and their rights, settings, the sign-in with a password and without, the count of attempts, what the helper takes from the server, the keys of agents and MCP over HTTP, what the server lets through, how the page is drawn and updated, verification in a container |

The window for WMDE looks like the rest of the WMDE desktop: its colours, fonts, sizes and
spacing come from WMDE's libcosmic (`Lin-WMDE/libcosmic`, branch `wmde`) and are not set here.
The new machine form and the detached screen are secondary windows opened with libcosmic's
window types (`WindowType::fixed`, `WindowType::normal`).

## Core rules

- **The machine hardware is set by the template at creation; after that only `UpdateMachine` on a
  stopped machine changes it.** The QEMU command line is a pure function of `machine.toml`; details
  in [05-templates.md](05-templates.md).
- **Only the daemon owns the machines.** Only `qvirtd` starts QEMU, holds QMP and hands out the
  screen socket. The window and the command are clients of its API on the session bus; the window
  talks to QEMU only over the socket from `OpenDisplay` and only with the display protocol.
- **A machine runs while the daemon holds its QMP.** A dropped connection means the machine is
  stopped.
- **What the daemon and the Rust frontends share lives in `qvirt-lib`.** The bus name, the object
  path, the interface name, the proxy, the API types, the shape of the group name and the list order,
  the display client and the key table are taken from there and are not written again in a frontend.
- **Only the WMDE frontend carries the prefix `wmde-`.** The daemon and the command are the package
  `qvirt`, a frontend for another environment is the package `qvirt-<toolkit>`.
- **The bus starts the daemon.** The first call to `fun.wmde.QVirtd` brings up the unit
  `qvirtd.service`; the unit has no `[Install]` of its own.
