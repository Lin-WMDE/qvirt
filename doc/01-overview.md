# Overview

## Identifiers

| What | Value |
|---|---|
| Application id: all windows but the screen window, desktop entry, icon | `fun.wmde.QVirt` (`APP_ID` in `frontends/wmde/src/main.rs`); a screen window has its machine's own (`qvirt_ui::desktop::machine_app_id`) |
| Application id of the GTK window, its desktop entry | `fun.wmde.QVirt.Gtk` ([07-gtk.md](07-gtk.md)); its icon is `fun.wmde.QVirt` |
| Daemon name on the session bus | `fun.wmde.QVirtd` (`qvirt_lib::BUS_NAME`) |
| Object | `/fun/wmde/QVirtd` (`qvirt_lib::OBJECT_PATH`) |
| Interface | `fun.wmde.QVirt.Manager1` (`qvirt_lib::INTERFACE`) |
| Daemon unit | `qvirtd.service`, a systemd user unit |
| USB helper | `fun.wmde.QVirtUsb` on the system bus, object `/fun/wmde/QVirtUsb`, the methods `Open(s) -> h` and `Cancel()`; the system unit `qvirt-usb.service`; the polkit action `fun.wmde.QVirt.usb` |
| Machine unit | `qvirt-<uuid>.service`, transient (`unit::name` in `qvirtd/src/unit.rs`) |
| Machine TPM unit | `qvirt-<uuid>-tpm.service`, transient, only for a machine with a TPM (`unit::tpm_name`) |

The daemon name on the bus and the application id do not match and cannot be reduced to one: the
libcosmic application id is taken on the bus by an application with the `single-instance` feature
(`src/dbus_activation.rs` of libcosmic WMDE).

## Crates and packages

Four Cargo workspaces. The core is the root `Cargo.toml`: `qvirt-lib`, `qvirtd`, `qvirt-usb`,
`qvirt-cli`, `qvirt-mcp` and `qvirt-ui`, what the graphical frontends share without a toolkit; it builds
anywhere and has neither libcosmic nor GTK in its graph. The window for WMDE is its own workspace in
`frontends/wmde/Cargo.toml` (listed in `exclude` of the root one) with its own `Cargo.lock`; it
takes `qvirt-lib` and `qvirt-ui` by the paths `../../qvirt-lib` and `../../qvirt-ui` and libcosmic from git `Lin-WMDE/libcosmic`, branch
`wmde`, and builds only with the override to the local libcosmic WMDE (`QVIRT_LIBCOSMIC_PATH`,
[04-build-and-verify.md](04-build-and-verify.md)). The GTK window is its own workspace in
`frontends/gtk/Cargo.toml` (also in `exclude`) with its own `Cargo.lock`: `qvirt-lib` and `qvirt-ui` by path and
gtk4-rs from crates.io ([07-gtk.md](07-gtk.md)). QVirt in a browser is the fourth, `frontends/web/Cargo.toml`,
in the same way ([08-web.md](08-web.md)).

| Directory | Crate | Binary | Package |
|---|---|---|---|
| `qvirt-lib/` | `qvirt-lib` | - | compiled into the binaries |
| `qvirtd/` | `qvirtd` | `qvirtd` | `qvirt` |
| `qvirt-usb/` | `qvirt-usb` | `qvirt-usb`, in `/usr/lib/qvirt` | `qvirt` |
| `qvirt-cli/` | `qvirt` | `qvirt` | `qvirt` |
| `frontends/wmde/` | `wmde-qvirt` | `wmde-qvirt` | `wmde-qvirt` |
| `frontends/gtk/` | `qvirt-gtk` | `qvirt-gtk` | `qvirt-gtk` |
| `frontends/web/` | `qvirt-web` and four more | `qvirt-web`; `qvirt-web-login` and `qvirt-web-session`, in `/usr/lib/qvirt` | `qvirt-web` |

The interface lives in `frontends/<environment>`; the crate and binary of the WMDE interface are
`wmde-qvirt`, of the GTK one `qvirt-gtk`. The modules of `frontends/gtk/` are in
[07-gtk.md](07-gtk.md), those of `frontends/web/` in [08-web.md](08-web.md).

| Module | Contents |
|---|---|
| `qvirt-lib/src/lib.rs` | bus constants, the `BUILD` build, `State`, `MachineInfo`, `MachineDetails`, `CreateOptions`, `MachineChanges`, `GuestInfo`, `GuestExecStatus`, `DriversState`, `DriversStatus`, the `ManagerProxy` proxy, `describe` and its `OUTDATED` |
| `qvirt-lib/src/hardware.rs` | machine hardware: `Hardware`, the enums `Firmware`, `DiskBus`, `Nic`, `Video`, `Usb`, `Clock`, `Chipset`, `Conflict` |
| `qvirt-lib/src/bridge.rs` | bridged cards: `Bridges` and `BridgeInfo` (`HostBridges`), `helper` states, `HELPERS`, `ACL_FILE`, the ACL file read as `qemu-bridge-helper` reads it (`parse_acl`, `allowed`: a deny wins), `valid_name` |
| `qvirtd/src/bridge.rs` | the host's side: `find_helper` (set user id root or `security.capability`), `host_bridges` (`/sys/class/net/*/bridge`, their ports in `brif`, a Wi-Fi port by `wireless` or `phy80211`), `check` before a start, `bridge_for` a VirtualBox card's device |
| `qvirt-ui/src/bridges.rs` | a bridged card's editor: `choice` (the bridges QEMU may join and the card's own, the problem, whether to point to the help), `settle` (a card made bridged takes the first), `help_url` |
| `qvirt-lib/src/network.rs` | machine network cards: `Network` (one card, the `[network]` table), `Mode`, `Forward`, `NetworkInfo` (a card on the bus, `of` and `to_card`); the checks `Network::check`, `check_cards`, `parse_net`, `parse_mac`, `valid_name`, `parse_remote`; `default_mac`, `default_mac_for`, `free_mac`, `guest_address`, `MAX_CARDS` (8) |
| `qvirt-lib/src/boot.rs` | boot order: `BootDevice` (`Disk`, `Cd`, `Network` with a number from zero; `name` and `parse` - `disk1`, `cd2`, `net1`), device boot places `Places` (`of`, `write`, `settle`, `none`, `default_order`, `order`, `set`, `index_of`); `set_order`: the places of an order on the devices as the bus carries them, for `UpdateMachine` |
| `qvirt-lib/src/storage.rs` | machine disks and CD drives: `Disk`, `Cd`, `Format`, the controller `controller`, the disk bus `bus_of`, places on a controller `Place` and `places`, `settle_buses`, the check `check`; on the bus `DiskInfo`, `CdInfo`, `Storage`; `MAX_DISKS` (8), `MAX_CDS` (4), `FIRST_DISK`, `GIB` |
| `qvirt-lib/src/folder.rs` | shared folders: `Folder` (a `[[folder]]` table), `FolderInfo` (a folder on the bus, `of` and `to_folder`), `FolderState`; `check`, `possible` (a board has none), `valid_tag`, `free_tag` (a tag of a directory's name), `mount_command` and `fstab_line` for a Linux guest; `MAX_FOLDERS` (8), `MAX_TAG` (36 bytes) |
| `qvirt-lib/src/windows.rs` | shared folders in a Windows guest: `GuestFolders` (`GuestFoldersState`, a `FolderDrive` per folder), `is_windows` (by the guest's answer, else by the template); `WINFSP_NOTICE`, `WINFSP_LINK` and `WINFSP_LICENSE`, which every graphical frontend shows |
| `qvirt-lib/src/swap.rs` | what a guest can put another file in the place of: `through` - whether a path is looked up in a shared folder a guest writes in (`Written`), and where (`Through`); `same` - two paths of one file |
| `qvirt-lib/src/snapshot.rs` | snapshots: `Snapshots` and `SnapshotInfo` (the list on the bus, `named`, `with_id`), `SnapshotSettings` (a snapshot's cards, folders, disks and drives), `obstacle` - what keeps a machine from having one (`Obstacle`), for the daemon and the windows |
| `qvirt-lib/src/usb.rs` | USB devices of the host: `Remembered` (a `[[usb]]` table), `HostDevice` with its `Kind`, `MachineDevice` with its `LinkState`, `guest_ports` - the places a machine has for them |
| `qvirt-lib/src/vbox.rs` | VirtualBox import: `plan` of a `.vbox`, `machine_plan` of a VirtualBox `Machine` element (a `.vbox`'s or an appliance's), `assemble` (what a QVirt machine has of the parts), `Plan`, `SourceDisk` (a file, or a member of an archive), `ImportPlan`, `ImportDisk`, `ImportNote` and its `NOTE_` codes, `note_text`, `template_of` |
| `qvirt-lib/src/ova.rs` | an appliance's archive read in place: `index` (the regular files of a tar archive, `Member`: name, offset, size; ustar, pax, GNU long names and base-256 sizes), `manifest` (`Sum`, `Digest`: SHA1, SHA256, SHA512), `is_appliance`, `IMPORT_PATTERNS` |
| `qvirt-lib/src/ovf.rs` | an appliance's descriptor: `plan` - VirtualBox's `vbox:Machine` through `vbox::machine_plan`, another program's standard sections otherwise |
| `qvirtd/src/appliance.rs` | the daemon's side of an appliance: `read` (`.ova` or `.ovf` with its manifest's sums, `Import`, `Check`), `Archive` (an `.ova` open for the whole import), `Import::qemu_name` (a disk in an archive as QEMU's `raw` driver at its offset), `verify` (a sum by coreutils' `sha*sum`) |
| `qvirt-lib/src/template.rs` | system templates: `TEMPLATES`, `Template`, `Family`, `FALLBACK`, `find`, `detect` |
| `qvirt-lib/src/input.rs` | `HeldInput`: what is held down in a machine, `AltLeft, left button` as text; `HELD_FOR`: how long it stays down in silence; `BUTTONS`: the mouse buttons; `DRAG_MS`: how long a drag takes as a rule |
| `qvirt-lib/src/iso.rs` | `volume_label`: the ISO 9660 volume label |
| `qvirt-lib/src/group.rs` | group: `normalize`, `arrange`, `MAX_LENGTH`, `Error` |
| `qvirt-lib/src/stats.rs` | load reading `MachineStats`, load between two readings `load` -> `Load`; what a device did `DeviceActivity` and the devices' names `device` |
| `qvirt-lib/src/framebuffer.rs` | `Framebuffer`: the guest screen in RGBA from five pixman formats |
| `qvirt-lib/src/keymap.rs` | `qnum`: physical key -> QEMU key number; `qnum_of_evdev`: a Linux input key code (`KEY_*`) -> QEMU key number, for toolkits that give hardware codes; `code`: the W3C code of a QEMU key number; `key`: the number of a key by its W3C code in any case or a short name (`Ctrl`, `Shift`, `Alt`, `AltGr`, `Meta`/`Super`/`Win`, `Esc`, `Del`, `Ins`, `Return`, `Space`, `Up`, `Down`, `Left`, `Right`, `PgUp`, `PgDn`, a letter, a digit; modifiers are their left keys); `chord`: the keys of `Ctrl+Alt+Delete`; `text_chords`: the chords that type a text on a US layout, `ShiftLeft` with capitals and shifted signs, `Enter` for a line feed, `Tab` for a tab |
| `qvirt-lib/src/keymap_table.rs` | the tables `TABLE` for `qnum` and `EVDEV_TABLE` for `qnum_of_evdev`; generates `qvirt-lib/keymap.py` |
| `qvirt-lib/src/display.rs` | the QEMU display client `Display`; only with the `display` feature, which the windows enable |
| `qvirtd/src/main.rs` | log, bus connection, taking over machines, object and name |
| `qvirtd/src/manager.rs` | the `Manager1` interface, the table of running machines, machine creation and change (`hardware_of`, `allowed`, disks `plan_disks`, `make_disk`, drives `only_media_changes`, `change_medium`), machine swtpm (`Shared::start_tpm`, `Shared::stop_units`), guest agent requests (`Shared::agent`, `Shared::set_guest_time`), virtio-win image download (`Shared::fetch_drivers`, `Shared::insert_drivers`) |
| `qvirtd/src/machine.rs` | directories, `machine.toml` (`Machine`, reading `MachineFile`), new disk name `new_disk_file`, `valid_name` |
| `qvirtd/src/firmware.rs` | UEFI choice, plain or with Secure Boot, by QEMU descriptors |
| `qvirtd/src/qemu.rs` | the QEMU command line from the machine hardware, disks and drives, node and device names (`disk_node`, `cd_id`, `netdev_id`), the machine type alias, the KVM check |
| `qvirtd/src/unit.rs` | transient units of QEMU, swtpm and virtiofsd: `start`, `stop`, `active`, `gone` (waits for the end of one) |
| `qvirtd/src/qmp.rs` | QMP client |
| `qvirtd/src/qga.rs` | guest agent client `Agent`, guest address parsing `addresses` |
| `qvirtd/src/drivers.rs` | virtio-win image download through curl: `URL`, `Download`, `content_length` |
| `qvirtd/src/folders.rs` | virtiofsd: where it is (`virtiofsd`), its command line (`command`), whether the directories are there (`present`), the file it leaves (`pidfile`) |
| `qvirtd/src/windows.rs` | shared folders in a Windows guest by programs its agent runs: `look`, `connect`; the guest is the trait `Guest`, which `AgentGuest` of `manager.rs` is and the tests' own Windows |
| `qvirtd/src/winfsp.rs` | the installer of WinFsp: its address, sum and download, `installer` |
| `qvirtd/src/guard.rs` | the refusals over `swap.rs` for disks, imported files and shared folders (`file`, `folder`, `machine`), and an image of a folder a guest writes in opened for QEMU (`image`) |
| `qvirtd/src/snapshots.rs` | snapshots on disk: `snapshots.toml` (`Index`), `create`, `restore`, `delete`, `leave` (a deleted machine's snapshots out of the images it was given), `settings` (what a machine had in each) |
| `qvirtd/src/usb.rs` | USB devices of the host for a QEMU: which device a machine means (`find`), how one is taken from the host (`Way::take`) and goes back (`give_back`), into QEMU and out of it (`plug`, `unplug`, `in_qemu`), the stand-ins for a saved state, `Watch` of what is plugged in |
| `qvirtd/src/manager/usb.rs` | which machine has which device and when: the calls of the interface, the connecting one by one, the machine's start and end |
| `qvirtd/src/raspi.rs` | the start of a Raspberry Pi board: its SD card's boot partition read as its firmware reads it, `config.txt`, the kernel, the initramfs, the device tree and `cmdline.txt` (`prepare`, `Boot`) |
| `qvirtd/src/hub.rs` | internal network switch: `start` |
| `qvirtd/src/input.rs` | the keyboard and the mouse of a machine with QEMU: `Input`, with what is held down in it; `Turn`, one request at them |
| `qvirtd/src/proc.rs` | parsing of `/proc/<pid>/stat`, `/proc/<pid>/status` and the `query-blockstats` reply (sums for `MachineStats`, by drive kind for `DeviceActivity`), monotonic clock |
| `qvirtd/src/traffic.rs` | whether packets pass the network cards of a machine with QEMU, for `DeviceActivity`: `Traffic::look`, `clear` (what a daemon before left) |
| `qvirt-cli/src/main.rs` | argument parsing and daemon calls |
| `qvirt-cli/src/out.rs` | what the command prints: `print!`, `println!`, `eprint!` and `eprintln!` in place of the standard ones, which panic where they cannot write; `end` |
| `frontends/wmde/src/main.rs` | application, machine choice, pages, screen state, keyboard grab, subscriptions |
| `frontends/wmde/src/view.rs` | what the windows draw: machine list, page tabs, action strip, pages (`view_overview` with `header`, `view_screen_small` and `view_load` - "Огляд", `view_settings` - "Налаштування", `view_hardware` with `device_details`, `disk_sections`, `cd_sections` and `network_sections` - "Обладнання", `view_snapshots` with `view_snapshot_question` - "Знімки", the common changes strip `with_changes_bar`), dialogs, form, screen window, frame |
| `frontends/wmde/src/create.rs` | the window's New dialog: `qvirt_ui::create::Form` with the window's id and the system list's icons |
| `frontends/wmde/src/fit.rs` | `Fit`: the action strip with the names while they fit, as icons when not |
| `frontends/wmde/src/menu_keys.rs` | `MenuKeys`: a menu of a screen that tells which keys are pressed while it is open |
| `frontends/wmde/src/shortcuts.rs` | `Shortcuts`: when the window asks the compositor for its shortcuts and gives them back |
| `frontends/wmde/src/fields.rs` | the hardware rows of the expert form and "Налаштування" drawn: `item` - one row, `rows` - all in one card, `board_rows` - a board's |
| `frontends/wmde/src/names.rs` | the icons: `icon_handle`, `has_icon`, `machine_icon_handle`, `machine_icon_name`; the names are `qvirt_ui::names`' |
| `frontends/wmde/src/console.rs` | machine screen `Console`: frame, input |
| `qvirt-ui/src/localize.rs` | the interface text of every frontend, `qvirt-ui/i18n/{en,uk}/qvirt_ui.ftl`, `fl!` and `localize` |
| `qvirt-ui/src/log.rs` | the log of a window: `init` |
| `qvirt-ui/src/units.rs` | sizes and rates as the WMDE stack prints them: `size`, `rate` |
| `qvirt-ui/src/names.rs` | what a person reads: template name, hardware and image format names, hardware line, `board`, `BOARD_NIC` |
| `qvirt-ui/src/text.rs` | the lines of the Overview and the Hardware list: `state_name`, `summary`, `os_name`, `disk_line`, `network_lines`, `folder_lines`, `drivers_text`, what a shared folder's page says (`folder_state`, `folder_access`, `folder_commands` - none for a Windows guest, `windows_folder` for that one) and the dialog on `FoldersChanged` (`folders_lost`), `device_name`, `device_detail`, the Add menu's `new_device_name` and `new_device_hint`, device icon names `device_icon`, `new_device_icon`, `file_name` |
| `qvirt-ui/src/import.rs` | the "Імпорт машини" dialog `ImportForm`: `options`, `lines`, `notes`, `copy_size`, `can_link` (false for an appliance); `note`; the copy's progress: `start`, `stop`, `take_progress`, `fraction`, `progress_text`; `PATTERNS` for the file chooser |
| `qvirt-ui/src/screen_menu.rs` | the menu bar of a screen window: `ScreenMenu::menus` (Машина, Вигляд, Введення, Пристрої) by the machine's state, the call under way, full screen, `Fit` and the CD drives; `cables` - the items of the cables, there and in the menu of the network's light; `Action`, `Keys` with their W3C codes; `fit_supported`, `guest_size` |
| `qvirt-ui/src/screen_size.rs` | the guest's screen following its window: `Follow` - when to ask the guest for a size and when to take it back; `GuestSize` |
| `qvirt-ui/src/keys.rs` | `Keys`: the keys pressed at a screen and not yet released, the guest's and an open menu's |
| `qvirt-ui/src/desktop.rs` | a screen window as a program of its own on the panel: `machine_app_id` (`fun.wmde.QVirt.Machine.m` and the uuid without hyphens), the hidden desktop entry by that id with the machine's name and icon (`entry`, `write` into `applications_dir`), `prune` of the entries of machines gone, `remove` |
| `qvirt-usb/src/lib.rs` | the host's USB devices from sysfs: `Port`, `Device`, `Interface`, `Disk`, `Host` (`devices`, `device`, `open`), the helper's name on the bus |
| `qvirt-usb/src/usbfs.rs` | the calls to the kernel on a device's descriptor: `detach_driver`, `attach_driver`, `release_interface` |
| `qvirt-usb/src/main.rs`, `take.rs`, `polkit.rs` | the helper itself, see [02-architecture.md](02-architecture.md): the service and what a caller was allowed, what is given and how a disk leaves the host, the password |
| `qvirt-ui/src/create.rs` | new machine form `Form` without a toolkit, its request `Request` |
| `qvirt-ui/src/settings.rs` | form of the "Налаштування" and "Обладнання" pages `SettingsForm`: fields, `changes`, `dirty`, `reset`, `Invalid`; devices `Device`, `devices`, `remove`, add menu `NewDevice`, `addable`, `add`, `add_image`, `add_folder`; disk fields `DiskFields`, edits `DiskEdit` and `CdEdit` (`edit_disk`, `edit_cd`), `bus_choices`, `effective_hardware`; network fields `NetworkFields`, `ForwardRow` and their edit `NetworkEdit`; shared folder fields `FolderFields`, their edit `FolderEdit` (`edit_folder`), how a folder stands `folder_state` and `follow_folders` |
| `qvirt-ui/src/fields.rs` | hardware rows shared by the expert form and "Налаштування": `HardwareField` and its `apply`, `Part`, `MACHINE_BUSES` |
| `qvirt-ui/src/guest_folders.rs` | when a window asks the guest about its folders: `Watch` - the page on the screen (`show`), a signal (`changed`), an answer (`answered`, which says `Next`: ask now, wait `INTERVAL`, nothing) and the end of a wait (`again`); one question at a time |
| `qvirt-ui/src/snapshots.rs` | the page of a machine's snapshots: `Page` - its lines, what stands in the way of a new one, a going back that did not finish; `Question` - what a window asks before it takes, goes back or deletes, with its words and `request`; `Request` - what the answer has the daemon do (`run`: no going back when the present state could not be taken first) and what the page says meanwhile (`progress`) |
| `qvirt-ui/src/usb.rs` | the USB devices of the host for a machine, `Devices`: the menu's folder "USB", the lines `Line` of the page "USB" (`given`, `offered`, `full`), what a click asks for (`request`, `Request`) |
| `qvirt-ui/src/sections.rs` | the sections of a machine `Section` and their names, `Outdated` |
| `qvirt-ui/src/lights.rs` | the lights under a screen: `Device` and `devices_after` (which device was busy between two readings), `Light` and `lights` (its icon, its name, whether it has the menu of the cables) |
| `frontends/wmde/src/monitor.rs` | load of the selected machine `Monitor`: last reading, last load, rings and graph caches |

| File | Installed to | Role |
|---|---|---|
| `res/fun.wmde.QVirtd.service` | `/usr/share/dbus-1/services/` | D-Bus activation: `SystemdService=qvirtd.service` |
| `res/qvirtd.service` | `/usr/lib/systemd/user/` | `Type=dbus`, `BusName=fun.wmde.QVirtd`, no `[Install]` |
| `res/qvirt-usb.service` | `/usr/lib/systemd/system/` | the helper for USB devices: `Type=dbus`, `BusName=fun.wmde.QVirtUsb`, root without capabilities, no `[Install]` |
| `res/fun.wmde.QVirtUsb.service` | `/usr/share/dbus-1/system-services/` | its activation: `SystemdService=qvirt-usb.service` |
| `res/fun.wmde.QVirtUsb.conf` | `/usr/share/dbus-1/system.d/` | only root owns the name, anyone may call it |
| `res/fun.wmde.QVirt.policy` | `/usr/share/polkit-1/actions/` | the action `fun.wmde.QVirt.usb` and the text of the password window |
| `res/fun.wmde.QVirt.rules` | `/usr/share/polkit-1/rules.d/` | the action without a password for the group `qvirt-usb` |
| `res/qvirt-usb.sysusers` | `/usr/lib/sysusers.d/qvirt-usb.conf` | the group `qvirt-usb`, with nobody in it |
| `res/fun.wmde.QVirt.desktop` | `/usr/share/applications/` | window desktop entry |
| `frontends/gtk/res/fun.wmde.QVirt.Gtk.desktop` | `/usr/share/applications/` | GTK window desktop entry |
| `res/icons/hicolor/scalable/apps/fun.wmde.QVirt.svg` | `/usr/share/icons/hicolor/scalable/apps/` | the application icon, of the package `qvirt`: every window wears it |
| `res/icons/hicolor/scalable/apps/distributor-logo-alpine.svg`, `distributor-logo-armbian.svg`, `tux.svg` | `/usr/share/icons/hicolor/scalable/apps/` | the machine icons no theme has (`icons::OWN`), of the package `qvirt`; sources and licenses in `res/icons/README.md` |

## Machine files

The roots are set by `Dirs::from_env` in `qvirtd/src/machine.rs`; without `HOME` or
`XDG_RUNTIME_DIR` the daemon does not start. At daemon start `Dirs::prepare` creates `~/.qvirt`
with mode 0700 and narrows to 0700 a directory created earlier with another mode; a failure is a
`warn` line, the daemon keeps running.

A machine directory in `~/.qvirt/machines/` is named by its uuid. `Dirs::load` rejects a
`machine.toml` with a different `uuid` (a directory copied by hand): requests to such a machine
would go to the one it was copied from. `Dirs::load_all` skips directories whose name is not a
UUID, and machines that failed to load, with a `warn` line `machine left out`.

| Path | What |
|---|---|
| `~/.qvirt/machines/<uuid>/machine.toml` | machine description (`machine::CONFIG`) |
| `~/.qvirt/machines/<uuid>/disk.qcow2`, `disk-2.qcow2`... | the machine's own disks made by QVirt: `disk.qcow2` at creation (`storage::FIRST_DISK`), a new one - the first `disk-<N>.qcow2` from 2 that is neither in the directory nor among the machine's disks (`machine::new_disk_file`). `UpdateMachine` only grows them; an own disk removed from the machine stays in the directory until `DeleteMachine` |
| `~/.qvirt/machines/<uuid>/efivars.qcow2` | machine UEFI variables (`machine::EFIVARS`); a BIOS machine has none, but one that has snapshots of its UEFI days |
| `~/.qvirt/machines/<uuid>/tpm/` | TPM state (`machine::TPM_STATE`, `Dirs::tpm_state`), mode 0700; created with the TPM and stays when the TPM is turned off |
| `~/.qvirt/machines/<uuid>/screen.png` | screen of a saved machine as the guest left it (`machine::SCREENSHOT`, `Dirs::screenshot`); written at `SaveState`, removed together with `state.sav` |
| `~/.qvirt/machines/<uuid>/state.sav` | guest memory of a saved machine (`machine::SAVED_STATE`, `Dirs::saved_state`); exists only while the machine is `saved`. During saving `state.sav.part` is written and renamed as a whole |
| `~/.qvirt/machines/<uuid>/state.usb` | the guest's USB ports that had a device of the host when the state was saved, numbers in one line (`machine::SAVED_USB`); beside `state.sav` and only if there was one |
| `~/.qvirt/machines/<uuid>/snapshots.toml` | the machine's snapshots (`snapshots::Index`), replaced whole like `machine.toml`: below; no file - no snapshot was ever taken |
| `~/.qvirt/machines/<uuid>/snapshots/<id>/` | one snapshot, mode 0700: `machine.toml` as it was, `tpm/` if there was one, of a machine that was not turned off `state.sav`, `state.usb` and `screen.png`. Its disks and UEFI variables are internal snapshots of the qcow2 images, tagged with the id |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/qmp.sock` | QMP socket while QEMU runs (`Dirs::qmp`) |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/qemu.pid` | QEMU PID, written by QEMU itself through `-pidfile` (`Dirs::pidfile`) |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/starting` | an empty file there while `Start` is not over (`Dirs::starting`): by it a daemon started meanwhile tells a QEMU nobody finishes starting from a paused machine |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/swtpm.sock` | swtpm control socket, QEMU connects to it; while swtpm runs (`Dirs::swtpm_socket`) |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/fs0.sock`, `fs1.sock`... | socket of the virtiofsd of each shared folder, by its number from zero, QEMU connects to it (`machine::folder_socket_name`, `Dirs::folder_socket`); beside it `fs0.sock.pid`, virtiofsd's process id. virtiofsd leaves both, the daemon removes them when the machine ends |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/qga.sock` | guest agent channel socket, listened on by QEMU while it runs (`Dirs::qga`) |
| `$XDG_RUNTIME_DIR/qvirt/<uuid>/net.sock`, `net1.sock`... | socket from which a machine card on the internal network sends frames and on which it receives them (`machine::net_socket_name`, `Dirs::network_socket`): `net.sock` for the first card, `net<N>.sock` for the card with number N from zero; all are removed before start |
| `$XDG_RUNTIME_DIR/qvirt/net/<name>.sock` | switch of the internal network `<name>` in the daemon (`Dirs::hub`) |
| `~/.qvirt/machines/<uuid>/network.pcap`, `network-2.pcap`... | recorded card traffic (`machine::capture_name`, `Dirs::capture`): `network.pcap` for the first, `network-<N>.pcap` for the N-th; written while recording is on, and overwritten when it is turned on again |
| `~/.qvirt/drivers/virtio-win.iso` | virtio-win image, one for all machines (`Dirs::drivers_image`); downloaded into `virtio-win.iso.part` and renamed as a whole when the size equals the one the server declared. An interrupted download leaves `.part` and `virtio-win.iso.part.from` with the file address, and the next one continues from it only if the server leads to the same file |

Keys of `machine.toml` (`machine::Machine`):

| Key | Value |
|---|---|
| `name` | name trimmed at the edges: not empty, not longer than 64 characters, without control characters (`valid_name`), unique among machines |
| `group` | group name in the `group::normalize` form; a machine without a group has no key |
| `uuid` | uuid v4, also the directory name |
| `arch` | guest architecture, `x86_64` or `aarch64` (`hardware::Arch`): the template's at creation, fixed after it; another value makes the file no machine |
| `machine` | machine type with version: `pc-q35-<version>`, with the machine bus `ide` - `pc-i440fx-<version>`, an ARM machine `virt-<version>`; a board's type has no version, `raspi3b` or `raspi4b` |
| `cpus` | processors |
| `memory_mib` | memory, MiB |
| `os` | template id (`qvirt_lib::template`); a machine created before templates has no key; does not change after creation |
| `icon` | machine icon from `qvirt_lib::icons::ICONS`; at creation - the template icon; a machine created before icons has no key |
| `disk = []`, `[[disk]]` | disks in order (`Machine::disks`, `storage::Disk`). Disk keys: `file` - the file name in the machine directory for an own disk, an absolute path for an image given to the machine; `format` - `qcow2`, `raw`, `vdi`, `vmdk`, `vhdx`, `vpc` (`storage::Format`), no key - `qcow2`; `bus` - the disk's own bus, no key - the machine bus `[hardware] disk_bus`; for the first disk `bus` has no effect, it is always on the machine bus (`storage::bus_of`); `read_only` - the guest only reads the disk, only for virtio; `boot` - boot place (below). Absent while the machine has a single `disk.qcow2`; for a machine without disks - `disk = []` |
| `cd = []`, `[[cd]]` | CD drives in order (`Machine::cds`, `storage::Cd`). Drive keys: `iso` - absolute path of the image, no key - the drive is empty; `drivers = true` - the drivers drive: it holds the virtio-win image and has no `iso` of its own; `boot` - boot place. Absent while the machine has a single empty drive; for a machine without drives - `cd = []` |
| `[hardware]` | hardware: `firmware`, `disk_bus` (the machine bus and the bus of its first disk), `nic`, `video`, `usb`, `tpm`, `drivers`, `clock`, `hyperv`; strings and values - in [05-templates.md](05-templates.md). No table or key - the default value (`Hardware::default`). `drivers` follows the drives: true when one of the drives is a drivers drive, and is derived from them on reading |
| `[screen]` | what the windows do with the machine's screen (`Machine::screen`, `machine::ScreenUse`): `fit = false` - the guest's screen keeps its size instead of following its window. Written only when `false`; no table - on |
| `[agent]` | what the guest agent does for the machine (`Machine::agent`, `qvirt_lib::agent::AgentUse`): `sync_time = false` - no clock sync after a restore and a pause, `shutdown = false` - `Shutdown` is the ACPI power button alone. A key is written only when it is `false`, the table only when one of them is; no table - both on |
| `[network]`, `[[network]]` | network cards in order (`Machine::networks`, `qvirt_lib::network::Network`): one - the `[network]` table, several - `[[network]]` tables, none - `[network]` with `mode = "none"`; both are read (`read_cards`). Card keys: `mode`, `nic` (model; no key - `nic` from `[hardware]`), `nat_net`, `internal`, `tunnel_port`, `tunnel_remote`, `mac`, `link`, `capture`, `boot` (boot place) and last `[[network.forwards]]` (`protocol`, `host_addr`, `host_port`, `guest_port`). Absent while the machine has one card and everything is default: NAT in the slirp network, the `[hardware]` model, no forwards, MAC from the uuid, cable connected, no recording. A key with its default value is not written |
| `[[folder]]` | shared folders in order (`Machine::folders`, `folder::Folder`): `path` - the directory of the host, absolute; `tag` - the name the guest mounts it by; `read_only = true` - the guest only reads it, no key - it writes too. A machine without folders has no such table |
| `[[usb]]` | the USB devices of the host the machine is given whenever they are plugged in (`Machine::usb`, `usb::Remembered`): `vendor` and `product` - four hexadecimal digits each; `name` - what the device said of itself, no key - nothing; `port` - the port of the host it was in last, by which one of several alike is chosen. A machine without them has no such table |
| `[firmware]` `code`, `code_format` | UEFI code file and its format; only for a UEFI machine, a BIOS machine has no table |

Disk sizes are not in the file: they are in the images themselves. The machine list
(`Dirs::load_all`) is every directory whose `machine.toml` is readable, by name, by uuid when names
are equal; an unreadable one is skipped with a warning in the log.

The file is read through `MachineFile`, so a file without `disk` and `cd` is also readable:
without `cd` the first drive gets the image from the root `iso` key (no key - the drive is empty),
and with `[hardware] drivers = true` a drivers drive follows it; without `disk` the machine has a
single `disk.qcow2`. `Machine::to_toml` does not write the root `iso` key.

The `boot` key of a disk, a drive and a card is the boot place (`qvirt_lib::boot`): 0 or no key -
does not boot, 1, 2... - the order. When no device has a place - the default order, as for a
machine before the choice: the first disk, then the first drive if it is not a drivers drive
(`Places::default_order`). Places are written closed up from 1, and an order equal to the default
order is written without places (`Places::settle`).

`Machine::to_toml` writes through `toml::Value` with the `preserve_order` feature
(`qvirtd/Cargo.toml`): first plain values, including the empty `disk = []` and `cd = []`, then
the arrays of tables `[[disk]]`, `[[cd]]`, `[[network]]`, `[[folder]]`, `[[usb]]`, then the tables `[hardware]`,
`[network]`, `[firmware]`; inside each group - in the order of the `Machine` fields.

`Dirs::save` writes `machine.toml` whole: a new file `.machine.toml.new` in the machine directory
is renamed over the old one, a write failure leaves the previous file. The new file is synced to
the disk before the rename, the machine directory and `machines/` after it: a power cut of a
virtual machine on btrfs left an empty `machine.toml`, or none, when the rename was on the disk
before the data.

## Groups

A group is a single name, there is no nesting: `/` in a name is an ordinary character,
`Тест/Linux` is one group. An empty name means a machine without a group. There is no separate
list of groups: a group exists while at least one machine lies in it.

`group::normalize` in `qvirt-lib/src/group.rs` brings a name to one form: trims it at the edges.
Refusal - a control character inside the name (`Error::Control`) or a name longer than
`MAX_LENGTH` = 64 characters (`Error::TooLong`). A name that is empty after trimming means no
group.

`group::arrange` gives the list order: pairs of a group name and its machines. Machines without a
group go first (the pair with an empty name), then the groups by name; inside a group the machines
are in `ListMachines` order. There is no empty pair if every machine has a group. Names are
compared after trimming: `"Сервери"` and `" Сервери "` are one group.

## Daemon API

Interface `fun.wmde.QVirt.Manager1`: `#[zbus::interface]` on `Manager` in
`qvirtd/src/manager.rs`, proxy `ManagerProxy` in `qvirt-lib/src/lib.rs`. A refusal is the error
`org.freedesktop.DBus.Error.Failed` with an English text; `qvirt_lib::describe` extracts this text
for a person.

| Method | Arguments | Returns | What it does |
|---|---|---|---|
| `Version` | - | `s` | daemon build `qvirt_lib::BUILD`: the `pkgver` of the package, which `PKGBUILD` passes to the build in `QVIRT_BUILD`; without it - the workspace version |
| `ListMachines` | - | `a(ssssss)` | all machines as `MachineInfo` (`uuid`, `name`, `state`, `group`, `os`, `icon`), by name; `icon` - the machine's own icon if it is in `icons::ICONS`, else the template icon, without a template `icons::FALLBACK` (`computer`) (`icon_of`) |
| `MachineDetails` | `uuid s` | `(suuttssssssssssbbsbbbb)` | machine details, the `MachineDetails` structure |
| `MachineStats` | `uuid s` | `(ttttt)` | load reading of a machine with QEMU, the `stats::MachineStats` structure |
| `DeviceActivity` | `uuid s` | `a(stt)` | what the devices of a machine with QEMU did: disks together, CD drives together, the drivers drive, network cards together; the `stats::DeviceActivity` structure |
| `MachineNetworks` | `uuid s` | `a(sssa(ssqq)sqssbbsys)` | machine network cards in any state in order, one `network::NetworkInfo` per card (`NetworkInfo::of`): mode, model, NAT network in effect, forwards, internal network name, port and other end of the tunnel, MAC address in effect, cable, recording and the path of its file, boot place, and the bridge of a bridged card; empty for a machine without a network |
| `MachineStorage` | `uuid s` | `(a(sssbttby)a(sby))` | machine disks and CD drives in any state in order, the `storage::Storage` structure: one `DiskInfo` per disk (`DiskInfo::of`) and one `CdInfo` per drive, see below; sizes - `disk_sizes` of each image |
| `MachineFolders` | `uuid s` | `a(ssbs)` | machine shared folders in any state in order, one `folder::FolderInfo` per folder, see below |
| `HostUsb` | - | `a(ssssassb)` | the USB devices plugged into the host but its hubs, in the order of their ports, one `usb::HostDevice` each, see below |
| `MachineUsb` | `uuid s` | `a(sssss)` | the USB devices the machine is given, in any state of it, one `usb::MachineDevice` each, see below; one being given for the first time is the last |
| `AttachUsb` | `uuid s`, `port s` | - | gives the machine the device in the host's `port`, now if it has QEMU, and from now on whenever it is plugged in. The user may be asked for a password, so the answer comes when the guest has the device; without that the device is not remembered. A machine that is turned off meanwhile takes the question along. A file system of it the user has mounted is unmounted |
| `DetachUsb` | `uuid s`, `port s`, `id s` | - | takes a device away from the machine for good; `port` and `id` are those of its `MachineUsb` entry. One that is being connected stays out: its password window goes away and its `AttachUsb` is refused |
| `GuestFolders` | `uuid s` | `(sa(ssb))` | how the machine's shared folders stand in its guest if that is Windows, the `windows::GuestFolders` structure, see below. It runs a few programs in the guest: a second, or several in a slow one |
| `ConnectFolders` | `uuid s` | `(sa(ssb))` | makes the shared folders of a running machine drives of its Windows guest ([02-architecture.md](02-architecture.md), "Shared folders in Windows"), returns what `GuestFolders` says then, `connected`. It answers when it is done, in a minute or a few when WinFsp is to be installed. Called again it goes on after a break and follows a change of the folders |
| `MachineSnapshots` | `uuid s` | `(ssa(sssxt))` | the machine's snapshots in any state, the `snapshot::Snapshots` structure: the id of the one the present state goes on from, the id of the one a going back to which did not finish (both empty for none), and the list in the order they were taken - `id`, `name`, `parent` (the id of the one it was taken after, empty for none), `created` (seconds since the Unix epoch), `memory_bytes` (what the guest's memory in it takes on the host, 0 for a machine that was turned off) |
| `SnapshotSettings` | `uuid s`, `id s` | `(a(sssa(ssqq)sqssbbsys)a(ssbs)(a(sssbttby)a(sby)))` | the network cards, the shared folders, the disks and the CD drives the machine has again once it goes back to the snapshot, the `snapshot::SnapshotSettings` structure: the cards as `MachineNetworks` gives the present ones; the folders as `MachineFolders` does for a machine without QEMU, `ready` or `missing`; `storage` as `MachineStorage`, but with `size` and `used` 0: `qemu-img` is not run, so an image in use or gone is no hindrance. In any state of the machine, and while another request to it is in progress. Going back opens to the guest and to the network what the snapshot had open: this tells it beforehand |
| `CreateMachine` | `name s`, `os s`, `options a{sv}` | `s` | creates a machine from the template `os`, returns its uuid; `options` is the `CreateOptions` structure, see below |
| `InspectImport` | `path s` | `ImportPlan` | what importing the VirtualBox machine of the settings file `path` (`.vbox`, absolute), or the appliance `path` (`.ova`, `.ovf`; its descriptor's sum checked when its manifest has one), makes: name, group, template, numbers, hardware, disks with their sizes, CD drives, cards, shared folders, `sources` (every file of the host the import reads and every directory it shares) and `notes` (`code`, `detail`) on what does not come along ([02-architecture.md](02-architecture.md)) |
| `ImportMachine` | `path s`, `options a{sv}` | `s` | imports that machine and returns the new uuid; `options` is `ImportOptions`: `name s`, `group s`, `link b` (VirtualBox's disks used where they are, no copy; refused for an appliance), `sources as` (the files and the shared directories the caller allows), `forward_addr s` (the address every forward listens on), `bridges b` (false: VirtualBox's bridged cards come on NAT, noted `bridge-off`), `folders b` (false: its shared folders stay behind, noted `shared-folders`) |
| `UpdateMachine` | `uuid s`, `changes a{sv}` | - | changes a machine; what the machine accepts depends on its state; the `MachineChanges` structure, see below |
| `SetGroup` | `uuid s`, `group s` | - | moves a machine to a group, an empty name - out of the group; a running one too. The same group - nothing is written, no signal |
| `Log` | `uuid s`, `lines u` | `as` | the last `lines` lines of the machine unit log, one line per element, an empty log - an empty list; `lines` is clamped to 1-10000 |
| `DeleteMachine` | `uuid s` | - | deletes a stopped or saved machine together with its directory and its runtime directory |
| `Start` | `uuid s` | - | starts QEMU; for `saved` - restores the guest from `state.sav`, lets it run on (the machine is `running` even if it was saved paused) and removes the file. Returns when the daemon has connected to QMP, and for `saved` - when the state is loaded |
| `Pause` | `uuid s` | - | QMP `stop`: the guest freezes, QEMU and memory remain |
| `Reset` | `uuid s` | - | QMP `system_reset` of a running or paused machine, as its reset button: the guest boots afresh, what it had not written is lost; held against `SaveState` |
| `Resume` | `uuid s` | - | QMP `cont`: a paused guest runs on |
| `SaveState` | `uuid s` | - | writes the guest memory to `state.sav` and terminates QEMU; the machine becomes `saved` |
| `DiscardState` | `uuid s` | - | removes `state.sav`; the machine becomes `stopped`, the next `Start` boots the guest anew |
| `CreateSnapshot` | `uuid s`, `name s` | `s` | takes a snapshot of a machine in any state and returns its id; the machine stays as it is. A guest that runs stands while its disks and its memory are written, and goes on |
| `RestoreSnapshot` | `uuid s`, `id s` | - | takes a machine back to a snapshot: its disks, UEFI variables, TPM, settings and memory are what they were, what they are now is lost. The machine keeps its name, group, icon and the USB devices it is given now. One that runs is turned off for it, as by `PowerOff`, and goes on running from a snapshot with memory; after one without it, it is `stopped`. A machine that does not run is then `saved` or `stopped`, as the snapshot was taken |
| `DeleteSnapshot` | `uuid s`, `id s` | - | deletes a snapshot of a machine in any state; those taken after it go on from its parent. A guest that runs stands while its disks let go of it |
| `Shutdown` | `uuid s` | - | if the guest agent answered and did not refuse within a second - its `guest-shutdown` with `powerdown`, otherwise QMP `system_powerdown`: a press of the power button. A board has neither and refuses |
| `PowerOff` | `uuid s` | - | QMP `quit`: QEMU exits at once; one that does not answer is killed after 20 s |
| `OpenDisplay` | `uuid s` | `h` | D-Bus display socket of a machine with QEMU |
| `MachineScreenshot` | `uuid s` | `ay` | `screen.png` of a saved machine as PNG; an empty array if there is no picture |
| `GuestInfo` | `uuid s` | `(bsas)` | what the guest agent of a machine with QEMU said, the `GuestInfo` structure |
| `CaptureScreen` | `uuid s` | `ay` | the screen of a machine with QEMU as it is now, PNG |
| `SendKeys` | `uuid s`, `chords aas` | - | presses chords on a running machine one after another: the keys of a chord in order, released in reverse; key names as `keymap::key` takes them. A key that is held (`Hold`) stays down through a chord it is in |
| `Click` | `uuid s`, `x u`, `y u`, `button s`, `count u` | - | clicks `button` (`left`, `middle`, `right`) `count` times (1-3) at a point of a running machine's screen, in the pixels `CaptureScreen` shows |
| `MovePointer` | `uuid s`, `x u`, `y u` | - | leads the pointer to a point of the screen and leaves it there; with a mouse button held, in steps, as `Drag` with 500 ms |
| `Drag` | `uuid s`, `from (uu)`, `to (uu)`, `button s`, `duration u` | - | presses `button` at one point of the screen, leads the pointer to another for `duration` ms (100-10000) and lets go there |
| `Scroll` | `uuid s`, `x u`, `y u`, `direction s`, `count u` | - | turns the wheel `up` or `down` by `count` clicks (1-100) at a point of the screen |
| `Hold` | `uuid s`, `keys as`, `buttons as`, `tied b` | - | presses keys, then mouse buttons where the pointer is, and leaves them down for the input that follows, of any client; one that is held stays as it is. Let go of by `Release` and `ReleaseAll`, after `HELD_FOR` (60 s) without a sign of a client, before `Pause`, `Reset`, `SaveState`, `CreateSnapshot` and `Shutdown` do their work and, with `tied`, once the caller has left the bus. A sign of a client is a call of input, `HeldInput`, `GuestExec`, `GuestExecStatus`, `GuestReadFile` and `GuestWriteFile` |
| `Release` | `uuid s`, `keys as`, `buttons as` | - | lets go of held keys and buttons, the last one down first |
| `ReleaseAll` | `uuid s` | - | lets go of everything that is held, if anything |
| `HeldInput` | `uuid s` | `(asasas)` | what is held down in a machine with QEMU: the keys by their W3C code in the order they went down, and the mouse buttons; then what the silence let go of since the last such call, `AltLeft` or `left button` - the `HeldInput` structure. The call keeps what is held down, so a client that only watches the machine does not make it |
| `GuestExec` | `uuid s`, `path s`, `args as`, `input ay` | `x` | starts a program in the guest by its agent with `input` on its standard input (1 MiB at most) and its output kept; the process id in the guest |
| `GuestExecStatus` | `uuid s`, `pid x` | `(bxxayaybb)` | how the program `pid` stands, the `GuestExecStatus` structure; once the answer says it exited, the agent forgets it |
| `GuestReadFile` | `uuid s`, `path s`, `offset t`, `length u` | `(ayb)` | at most `length` bytes (16 MiB) of a guest file from `offset` on, and whether they reach its end |
| `GuestWriteFile` | `uuid s`, `path s`, `data ay`, `append b` | - | writes `data` (16 MiB at most) to a guest file, made anew or, with `append`, added to its end |
| `DriversStatus` | - | `(sttss)` | where the virtio-win image is, the `DriversStatus` structure |
| `DownloadDrivers` | - | - | starts the virtio-win image download if the image is absent and no download is in progress (`Shared::fetch_drivers`) |
| `HostBridges` | - | `(ssba(sbbb))` | `bridge::Bridges`: the helper's state (`ok`, `missing`, `not-root`) and path, whether the ACL file and its includes could be read, and each bridge of the host - its name, whether the ACL file allows it, whether a port is Wi-Fi, whether it has a port at all |

`CreateOptions` (`qvirt-lib/src/lib.rs`) is an `a{sv}` dictionary, all keys are optional. What is
missing is taken from the template `os` (`template::find`); a key the daemon does not know is
rejected (`deny_unknown_fields`), a typo does not give a silent default. Hardware values are
strings from `qvirt_lib::hardware`, `Hardware::parse` / `as_str` ([05-templates.md](05-templates.md)).

| Key | Type | What |
|---|---|---|
| `group` | `s` | group name in any form, empty or no key - no group |
| `iso` | `s` | absolute path to the ISO for the first CD drive; an empty string or no key - the drive is empty |
| `image` | `s` | absolute path to a system ready to boot, a disk image as `.img` or `.img.xz` (unpacked by `xz`): the first disk is made of it, as large as `disk_gib` at least, instead of empty; a board's template takes one and no `iso` |
| `disk_gib` | `u` | first disk `disk.qcow2`, GiB |
| `memory_mib` | `u` | memory, MiB |
| `cpus` | `u` | processors |
| `firmware` | `s` | `uefi`, `uefi-secure-boot`, `bios` |
| `disk_bus` | `s` | `virtio`, `sata`, `ide` |
| `nic` | `s` | `virtio`, `e1000e`, `e1000`, `rtl8139`, `pcnet` |
| `video` | `s` | `virtio`, `vga`, `cirrus` |
| `usb` | `s` | `xhci`, `uhci` |
| `tpm` | `b` | TPM 2.0 |
| `drivers` | `b` | a drivers drive with the virtio-win image |

A new machine gets one disk `disk.qcow2`, a CD drive with the image `iso` or empty, with `drivers`
a drivers drive after it, and the default network; `CreateOptions` has no keys for disks, drives
and network. With `image` the disk is the image converted to qcow2 (`qemu-img convert`) and grown
to `disk_gib` when it is smaller; an image that reads another file is refused as an attached one
is. A board's machine ([05-templates.md](05-templates.md)) gets its SD card `disk.img` instead:
the image raw, grown to the next power of two of the larger of its size and `disk_gib`, and no CD
drive.

`ImportOptions` (`qvirt-lib/src/lib.rs`) is an `a{sv}` dictionary, all keys optional, an unknown
one refused: `name` (VirtualBox's when missing, numbered while taken), `group` (VirtualBox's first
group when missing), `link` (no copy: QVirt and VirtualBox share the disks; an appliance's disks
are always copied), `sources` (the import is refused when it would read another file or share
another directory with the guest; an `.ova`'s source is the archive itself), `forward_addr` (the host address every port forward
listens on, in place of VirtualBox's; a bad one refused as `UpdateMachine` refuses it).

`MachineChanges` (`qvirt-lib/src/lib.rs`) is an `a{sv}` dictionary, all keys are optional: a key
that is absent leaves the value as it is; an unknown key is rejected (`deny_unknown_fields`).
Hardware values are the same strings as in `CreateOptions`.

| Key | Type | What | Accepted in |
|---|---|---|---|
| `name` | `s` | name, trimmed at the edges | any |
| `group` | `s` | group name, through `group::normalize`; empty - out of the group | any |
| `icon` | `s` | icon from `icons::ICONS` | any |
| `memory_mib` | `u` | memory, MiB | `stopped` |
| `cpus` | `u` | processors | `stopped` |
| `firmware`, `disk_bus`, `nic`, `video`, `usb` | `s` | hardware | `stopped` |
| `tpm` | `b` | TPM 2.0 | `stopped` |
| `clock` | `s` | guest clock: `utc`, `localtime` | `stopped` |
| `hyperv` | `b` | Hyper-V hints | `stopped` |
| `sync_time` | `b` | the guest agent sets the guest clock after a restore and a pause (`AgentUse::sync_time`) | any |
| `agent_shutdown` | `b` | `Shutdown` asks the guest agent before the ACPI power button (`AgentUse::shutdown`) | any |
| `fit_screen` | `b` | the guest's screen follows the size of its own window (`ScreenUse::fit`) | any |
| `disks` | `a(sssbttby)` | all disks in order in place of the previous ones, one `DiskInfo` per disk: a machine disk - by `file`, the absolute path of its image, with `size`: larger than the current one grows it, equal or 0 leaves it as is, smaller - refusal; a new qcow2 disk - with an empty `file` and the size `size` in bytes, rounded up to GiB; an image given to the machine - by absolute path. `bus` and `read_only` - for each; `format`, `used` and `own` are not read, the format of a given image is found by the daemon. A disk absent from the list leaves the machine, its image stays on the host | `stopped` |
| `cds` | `a(sby)` | all CD drives in order in place of the previous ones, one `CdInfo` per drive: `iso` - absolute path of the image, empty - the drive is empty; `drivers` - the drivers drive, without `iso` | see below |
| `networks` | `a(sssa(ssqq)sqssbbsys)` | all network cards in order in place of the previous ones, one `NetworkInfo` per card; an empty list - a machine without a network. Mode `nat`, `bridge`, `internal` or `tunnel`; a bridge's name for `bridge`, 1-15 characters without `/`, kept only in that mode; model - an empty string for `nic` from `[hardware]`; NAT network `A.B.C.D/N`, N from 8 to 27, host bits zero, empty or `10.0.2.0/24` - the slirp network; forwards - protocol `tcp` or `udp`, host address IPv4, host port, guest port, two rules on one port and protocol are rejected both in one card and in different cards; internal network name - 1-32 characters from letters, digits, `-`, `_`, `.`, not starting with a dot; own tunnel UDP port and other end `HOST:PORT`, two tunnels on one port are rejected; MAC address unicast, empty or the default card address - that one, two equal ones are rejected; `capture_file` is not read | see below |
| `folders` | `a(ssbs)` | all shared folders in order in place of the previous ones, one `FolderInfo` per folder: `path` - a directory of the host the user can read, though one the machine already shares may be away; `tag`; `read_only`; `state` is not read. A folder absent from the list leaves the machine, its directory stays as it is | `stopped` |

`MachineChanges::needs_stopped` is true if any key from `memory_mib` to `hyperv`, `disks` or
`folders` is set. Whether a state permits a change is decided by `allowed` in `qvirtd/src/manager.rs`: `stopped`
accepts everything, `running`, `paused` and `saved` accept `name`, `group`, `icon`, `sync_time`,
`agent_shutdown`, `fit_screen`, `cds` and `networks`.
In `cds` of a machine with QEMU only the images in the drives change, while the number of drives, the
drivers drive and the boot places change only on a stopped machine (`only_media_changes`); for `saved`, `cds`
must match the current one: the state was saved with the images in the drives. The machine bus is
given by `disk_bus`, and when `disks` is set - by its first disk, and `disk_bus` then has no
effect. A disk other than the first stays on its own bus: when the chipset changes, a disk on a
controller (SATA on q35, IDE on i440FX, `storage::controller`) moves to the controller of the new
chipset, a virtio disk stays on virtio (`storage::settle_buses`). The daemon checks disks and
drives together with the hardware (`storage::check`). In `networks` of a machine with QEMU or with
a saved state only the forwards, the cable and the recording of each card change, while the number
of cards, the mode, the addresses, the MAC address and the model change only on a stopped machine
(`only_live_changes`); for `saved` the network takes effect on restore. Before writing, the daemon
checks the cards one by one and together (`cards_of`, `NetworkInfo::to_card`, `check_cards`) and
does not write into a card a model equal to `nic` from `[hardware]` before the change or after it
(`follow_machine_model`): a card that followed the machine model follows it also when `nic`
changes in the same call. The system (`os`) does not change after creation.

Fields of `MachineDetails`, in order:

| Field | Type | What |
|---|---|---|
| `group` | `s` | group name, as in `machine.toml` |
| `cpus` | `u` | processors |
| `memory_mib` | `u` | memory, MiB |
| `disk_bytes` | `t` | size of the first disk for the guest, bytes; 0 if it could not be read or there are no disks. All disks - `MachineStorage` |
| `disk_used_bytes` | `t` | what the first disk occupies on the host, bytes; 0 if it could not be read |
| `iso` | `s` | image in the first CD drive or an empty string |
| `machine_type` | `s` | machine type with version |
| `firmware` | `s` | path of the UEFI code file; an empty string for a BIOS machine |
| `arch` | `s` | guest architecture |
| `os` | `s` | template id; an empty string for a machine created before templates |
| `boot` | `s` | firmware: `uefi`, `uefi-secure-boot`, `bios` |
| `disk_bus` | `s` | machine bus, also the bus of the first disk |
| `nic` | `s` | network card |
| `video` | `s` | video card |
| `usb` | `s` | USB controller |
| `tpm` | `b` | the machine has a TPM |
| `drivers` | `b` | one of the machine CD drives is a drivers drive |
| `clock` | `s` | guest clock: `utc`, `localtime` |
| `hyperv` | `b` | Hyper-V hints for a Windows guest under KVM |
| `sync_time` | `b` | the guest agent sets the guest clock after a restore and a pause |
| `agent_shutdown` | `b` | `Shutdown` asks the guest agent before the ACPI power button |
| `fit_screen` | `b` | the guest's screen follows the size of its own window; on unless switched off |

Fields of `DiskInfo` (`storage::DiskInfo`), in order. `MachineStorage` gives the values in effect;
in `disks` of `UpdateMachine` they are read as stated in the `MachineChanges` table.

| Field | Type | What |
|---|---|---|
| `file` | `s` | absolute path of the image; empty in `disks` - a new disk |
| `format` | `s` | `storage::Format`: `qcow2`, `raw`, `vdi`, `vmdk`, `vhdx`, `vpc` (VHD) |
| `bus` | `s` | disk bus in effect: for the first one - the machine bus (`storage::bus_of`) |
| `read_only` | `b` | the guest only reads the disk |
| `size` | `t` | size for the guest, bytes; 0 if it could not be read |
| `used` | `t` | what the image occupies on the host, bytes; 0 if it could not be read |
| `own` | `b` | the disk was made by QVirt: it is in the machine directory and goes away with it |
| `boot` | `y` | the disk's place in the boot order, from 1; 0 - it does not boot (`qvirt_lib::boot`) |

Fields of `CdInfo` (`storage::CdInfo`), in order:

| Field | Type | What |
|---|---|---|
| `iso` | `s` | absolute path of the image or an empty string |
| `drivers` | `b` | the drivers drive: the daemon puts the virtio-win image into it |
| `boot` | `y` | the drive's place in the boot order, from 1; 0 - it does not boot (`qvirt_lib::boot`) |

Fields of `FolderInfo` (`folder::FolderInfo`), in order. `folders` of `UpdateMachine` takes the
same structure and does not read `state`.

| Field | Type | What |
|---|---|---|
| `path` | `s` | absolute path of the directory |
| `tag` | `s` | the name the guest mounts the folder by (`folder::valid_tag`): letters and digits of any script, `-`, `_`, `.`, a letter or a digit first, 36 bytes at most, unique within the machine |
| `read_only` | `b` | the guest only reads the folder |
| `state` | `s` | `FolderState::as_str`, below |

| Folder state | What |
|---|---|
| `ready` | the machine has no QEMU, the directory is there and the user can read it |
| `missing` | the machine has no QEMU, the directory is not there or closed to the user: `Start` refuses, by the same check (`folders::there`) |
| `shared` | the machine has QEMU, and its guest can mount the folder; whether it has is not known |
| `lost` | the machine has QEMU, and the folder's virtiofsd ended: programs of the guest that touch the folder hang. The folder comes back when the machine is turned off and started again |

Fields of `HostDevice` (`usb::HostDevice`), in order.

| Field | Type | What |
|---|---|---|
| `port` | `s` | the port of the host, `1-6.3`: the bus, then the ports of the hubs on the way |
| `id` | `s` | vendor and product, `8564:4000` |
| `name` | `s` | what the device says of itself, cleaned by `plain`; may be empty |
| `kind` | `s` | `Kind::as_str`: `storage` - it has disks, `input` - an input device the host is worked with, `other` (section "USB devices of the host" of [02-architecture.md](02-architecture.md)) |
| `mounted` | `as` | where the host has file systems of it mounted |
| `machine` | `s` | the uuid of the machine that has it, empty for none |
| `held` | `b` | another program holds it |

Fields of `MachineDevice` (`usb::MachineDevice`), in order: `port` - where the device is, or was
last, `id`, `name`, `state` - `LinkState::as_str`, below, and `reason` - why a `failed` one is not
connected.

| Device state | What |
|---|---|
| `connected` | the guest has it |
| `connecting` | it is being connected, the user may be asked for a password |
| `ready` | it is plugged in and the machine has no QEMU: it is connected at the start |
| `absent` | it is not plugged in: it is connected as soon as it is |
| `failed` | the machine runs without it. It is tried again when it is plugged in anew, when the machine starts and by `AttachUsb` |

Fields of `GuestFolders` (`windows::GuestFolders`), in order.

| Field | Type | What |
|---|---|---|
| `state` | `s` | `GuestFoldersState::as_str`, below |
| `drives` | `a(ssb)` | the machine's folders in their order, `FolderDrive`: `tag s`, `drive s` - `Z:`, empty for a folder that has no service - and `connected b` - the drive is there. Empty unless the state is `unconnected` or `connected` |

| State in the guest | What | `ConnectFolders` |
|---|---|---|
| `off` | the machine does not run or is paused | refuses |
| `silent` | the agent does not answer: Windows is starting, or has no guest tools | refuses |
| `other` | the guest is not Windows; an agent that may not say what it is in counts here | refuses |
| `no-tools` | Windows with an agent and without `VirtioFsSvc` of the guest tools | refuses |
| `connecting` | `ConnectFolders` of the machine is at work, whoever called it | refuses |
| `unconnected` | a folder is no drive, or a service is there of a folder the machine no longer has | works |
| `connected` | every folder is a drive | works, changes nothing |

Fields of `GuestInfo`, in order. For a machine without an agent or with an agent that did not
answer within `qga::SYNC_TIMEOUT` (1 s), `agent` is false and the rest is empty; the agent of a
paused machine does not answer.

| Field | Type | What | Source |
|---|---|---|---|
| `agent` | `b` | the agent answered | `guest-sync-delimited` |
| `hostname` | `s` | guest host name; empty if the agent did not answer the command | `guest-get-host-name` |
| `addresses` | `as` | guest addresses: IPv4 first, then IPv6, each time, without loopback and link-local (`qga::addresses`) | `guest-network-get-interfaces` |

Fields of `GuestExecStatus`, in order. Until the program exits, `exited` is false and the rest is
empty or 0.

| Field | Type | What | Source in `guest-exec-status` |
|---|---|---|---|
| `exited` | `b` | the program exited | `exited` |
| `exit_code` | `x` | its exit code when it exited by itself; 0 otherwise | `exitcode` |
| `signal` | `x` | the signal that ended it; 0 when none did | `signal` |
| `stdout` | `ay` | its standard output as the agent kept it | `out-data`, base64 |
| `stderr` | `ay` | its standard error as the agent kept it | `err-data`, base64 |
| `stdout_truncated` | `b` | the agent kept only the beginning of the standard output | `out-truncated` |
| `stderr_truncated` | `b` | the same for the standard error | `err-truncated` |

Fields of `DriversStatus`, in order. The state is the string `DriversState::as_str`: `downloading` -
a download is in progress, `ready` - the image file exists, `failed` - the last download failed,
`absent` - none of these.

| Field | Type | What |
|---|---|---|
| `state` | `s` | `absent`, `downloading`, `ready`, `failed` |
| `done` | `t` | bytes downloaded, by the size of `.part` |
| `total` | `t` | image size by `Content-Length`; 0 until the server answered or said it |
| `label` | `s` | image volume label (`iso::volume_label`) for `ready`: `virtio-win-0.1.285` |
| `error` | `s` | last curl error line for `failed` |

Fields of `MachineStats`, in order. Counters grow from the QEMU start; a value smaller than in the
previous reading means QEMU was started anew.

| Field | Type | What | Source |
|---|---|---|---|
| `time_usec` | `t` | moment of the reading, us | `CLOCK_MONOTONIC` |
| `cpu_usec` | `t` | QEMU processor time, us | `utime + stime` from `/proc/<pid>/stat`, ticks are converted through `CLK_TCK` |
| `memory_bytes` | `t` | QEMU resident memory, bytes | `VmRSS` from `/proc/<pid>/status`; no line - 0 |
| `disk_read_bytes` | `t` | read by the guest disks, bytes | sum of `rd_bytes` over all devices of QMP `query-blockstats` |
| `disk_written_bytes` | `t` | written by the guest disks, bytes | sum of `wr_bytes` likewise |

Process fields in `stat` are counted after the last `)`: the process name in parentheses may carry
spaces and parentheses.

`DeviceActivity` has one element per kind of device, in the order `disk`, `cd`, `drivers`,
`network`; a kind the machine does not have is absent from the reply. The drives are of the QMP
`query-blockstats` reply (`proc::drive_activity`): `disk` - all disks together, `cd` - all CD
drives except the drivers drive, together; `reads` and `writes` are the requests served since
QEMU started. `network` is all cards together: `reads` is a mark that moves when a packet went
either way through any of them, and counts nothing; `writes` is 0. Where the mark comes from is
in [02-architecture.md](02-architecture.md). Firmware and other devices do not go into the reply.

| Field | Type | What | Source |
|---|---|---|---|
| `drive` | `s` | `disk` (`stats::drive::DISK`), `cd` or `drivers` | a disk - by the node name `node-name` (`qemu::is_disk_node`: `disk`, `disk1`...), which does not change; CD drives - by `qdev` = the device id (`qemu::is_cd_id`: `cdrom`, `cdrom1`...; the drivers drive - `qemu::DRIVERS`): a medium inserted on the fly gets its node name from QEMU |
| `reads` | `t` | read requests since the QEMU start, sum over the drives of the kind | `rd_operations` |
| `writes` | `t` | write requests, likewise | `wr_operations` |

| Signal | Arguments | When |
|---|---|---|
| `StateChanged` | `uuid s`, `state s` | the machine state changed, including a machine taken over after a daemon restart |
| `MachinesChanged` | - | a machine was created or deleted, `SetGroup` changed its group, `UpdateMachine` wrote changes |
| `FoldersChanged` | `uuid s` | a shared folder of the machine became `lost`; `MachineFolders` tells which. The other states follow from the machine's own, so `StateChanged` stands for them |
| `GuestFoldersChanged` | `uuid s` | `ConnectFolders` of the machine began or ended, whoever called it: time to ask `GuestFolders`. That Windows started, or a drive came by itself, has no signal |
| `SnapshotsChanged` | `uuid s` | a snapshot of the machine was taken or deleted, or the machine went back to one, or half-way: time to ask `MachineSnapshots` |
| `UsbChanged` | - | a USB device was plugged into the host or unplugged, a disk of one was mounted or unmounted there, or a device stands differently with a machine: time to ask `HostUsb` and `MachineUsb` |
| `DriversChanged` | - | the virtio-win image download started or ended; during the download - when the downloaded amount grew, no more often than once per `drivers::PROGRESS_INTERVAL` (1 s) |
| `ImportProgress` | `path s`, `done t`, `total t` | `ImportMachine` of the settings file or appliance `path` (the string as the caller sent it) copies the disks: `done` bytes of `total`, over all the disks, `total` being what the images take, and for an appliance also the bytes its sums are checked over, before the copy; 0 first, `total` last, between them no more often than `PROGRESS_STEP` (400 ms). None with `link` |

The state on the bus is the string `State::as_str`. `State::alive` - the machine has QEMU
(`running` or `paused`): it has a screen, load and a monitor.

| State | What | How the daemon knows it |
|---|---|---|
| `stopped` | no QEMU, no saved state: `Start` boots the guest | neither QMP nor `state.sav` |
| `running` | the guest runs | QMP exists, the last event is `RESUME` or `query-status` on connect: `running` |
| `paused` | the guest stands, QEMU holds its memory | QMP exists, the last event is `STOP` or `query-status`: not `running` |
| `saved` | no QEMU, the guest memory is in `state.sav`: `Start` continues from the same place | no QMP, `state.sav` exists |

| Method | Refuses when |
|---|---|
| `CreateMachine` | the name does not pass `valid_name` or is taken; there is no template `os`; a group name with a control character or longer than 64 characters; a disk outside 1-65536 GiB, memory outside 64-1048576 MiB, processors outside 1-256; a key in `options` the daemon does not know; a hardware value not from the list (`unknown firmware 'x'`, `unknown disk bus`, `unknown network card`, `unknown video`, `unknown USB controller`); firmware other than `bios` with the disk `ide` (`Conflict::UefiWithIde`); for an ARM template anything but `uefi`, `virtio` disk and video, `xhci`, no TPM and no Hyper-V (`Conflict::NotOnArm`); a board's template with other memory or processors than the board's, without `image` or with `iso`, other hardware than the board's (`Conflict::Board`), less free on the host than the SD card's size (`the SD card of N GiB takes M GiB more on the host as its guest writes it, ...`); `iso` or `image` is not an absolute path to a file; `image` is looked up in a shared folder a guest writes in, or `iso` goes through a link inside one (below); `xz` does not unpack the image or is not in `PATH`, or making the disk of the image would leave less than 1 GiB free (`the disk made of ... does not fit: ...`); the image is an ISO, of a format a machine does not take, or reads another file; for a machine with a TPM there is no `swtpm` in `PATH`; there is no `qemu-system-<arch>` (`qemu-system-x86_64`, for an ARM template `qemu-system-aarch64`) or `qemu-img` in `PATH`; QEMU has no `q35` type (`pc` with the disk `ide`); there is no suitable UEFI firmware for the architecture, with `uefi-secure-boot` - one with Secure Boot (the refusal names `edk2-ovmf`, for ARM `edk2-aarch64`); `qemu-img` ended with an error |
| `InspectImport`, `ImportMachine` | the path is not absolute or not a file, or larger than 16 MiB; the file or a disk of it is looked up in a shared folder a guest writes in (below); the file is no VirtualBox machine or one refused ([02-architecture.md](02-architecture.md): ARM, no disk, a disk outside the machine's registry or of another format, snapshots); an appliance refused (no tar archive, no descriptor, several machines, a disk compressed, in chunks, not VMDK or not there, one in an archive with its parts in other files, a sum that differs); for `ImportMachine` also: a source not among `sources`, a disk not there, open in another process or of another format than the file says, a taken name given, a name `valid_name` refuses, too little space for the copies or no answer of `qemu-img` on what an appliance's take, an image in a drive that goes through a link inside a folder a guest writes in, and what `CreateMachine` refuses for the firmware, the machine type and swtpm. A shared folder `UpdateMachine` would refuse is no refusal here: it comes read-only or stays behind, noted ([02-architecture.md](02-architecture.md), "What a guest can replace") |
| `UpdateMachine` | the uuid does not parse as a UUID or there is no machine; a key in `changes` the daemon does not know; for a machine with QEMU memory, processors, disks, hardware or shared folders are set (`the machine is running: stop it to change its memory, processors, disks, hardware or shared folders`); for `saved` the same are set or `cds` differs from the current one (`the machine has a saved state: start it or discard the state first`); for a machine with QEMU `cds` has another number of drives, another drivers drive or another boot place (`stop the machine to add or remove a CD drive, to make one the drivers drive or to change the boot order`); the name does not pass `valid_name` or is taken by another machine; the icon is not in `icons::ICONS` (`there is no machine icon ...`); memory outside 64-1048576 MiB, processors outside 1-256; an image in a drive is not an absolute path or, when new for its drive, not a file, or goes through a link inside a shared folder a guest writes in; the disk bus is not from the list (`unknown disk bus`); a new disk outside 1-65536 GiB; a machine disk smaller than the current one (`disk N only grows: it has M GiB`), larger than 65536 GiB or growing in a format that does not grow (`a vdi image does not grow`); a given image is not an absolute path to a file, is looked up in a shared folder a guest writes in, is a disk of a machine already, by whatever path (`... is a disk of <name>`) or lies in its directory (`... lies in the directory of <name>, which goes with that machine`), `qemu-img info` refused on it (without `-U`: an image that another program holds open for writing), its format is not from `storage::Format`, it reads another file - a backing file (`it reads another file`) or a data file (`its data is in another file`), or a part of a VMware image does not lie beside it (`its part ... is not beside it`); `storage::check` rejects disks and drives: more than 8 disks or more than 4 drives, a disk neither on virtio nor on a chipset controller, `read_only` not on virtio, two disks on one file, more than one drivers drive, a drivers drive with `iso`, not enough places on the controller for drives and non-virtio disks (6 SATA ports on q35, 4 IDE places on i440FX); `folder::check` rejects the shared folders: more than 8, a path not absolute, a tag that does not pass `valid_tag` or is there twice, a folder of a board; a directory the machine did not share before is not there or cannot be read (`... cannot be shared`); a folder new to the machine, or opened for writing now, that a guest can replace or that holds what a guest must not (below); virtiofsd is not installed; a hardware value not from the list; firmware other than `bios` with the bus `ide`; a TPM is turned on and there is no `swtpm` in `PATH`; QEMU has no needed machine type; there is no suitable UEFI firmware; there is no `qemu-img` or it ended with an error; QMP refused a medium change or a card change; for a machine without QEMU in the daemon table the QEMU unit is active and did not go away within 3 s (`the machine's QEMU runs, though the daemon has lost hold of it: ...`) |
| `MachineDetails`, `MachineStorage`, `MachineFolders`, `MachineUsb`, `AttachUsb`, `DetachUsb`, `GuestFolders`, `ConnectFolders`, `MachineScreenshot`, `MachineSnapshots`, `SnapshotSettings`, `CreateSnapshot`, `RestoreSnapshot`, `DeleteSnapshot`, `SetGroup`, `Log`, `DeleteMachine`, `Start` | the uuid does not parse as a UUID or there is no machine |
| `MachineScreenshot` | `screen.png` exists but is not readable |
| `SetGroup` | a group name with a control character or longer than 64 characters; `machine.toml` was not written |
| `Log` | there is no `journalctl` in `PATH`; `journalctl` ended with an error |
| `DeleteMachine`, `Start`, `DiscardState` | the machine has QEMU |
| `Start`, `SaveState`, `Resume`, `Reset`, `UpdateMachine`, `DiscardState`, `DeleteMachine`, `CreateSnapshot`, `RestoreSnapshot`, `DeleteSnapshot` | another of these calls to the same machine is still in progress: `the machine is busy with another request` |
| `DeleteMachine`, `DiscardState`, `CreateSnapshot`, `RestoreSnapshot`, `DeleteSnapshot` | the machine QEMU unit is active though the daemon does not hold it, and did not go away within 3 s |
| `Start` | `storage::check` rejects the disks and drives from `machine.toml` (including a disk `file` that is neither an absolute path nor a file name); a board's SD card may take more on the host than is free (`sd_room`); the QEMU unit is active, its QMP did not answer within 2 s and the unit did not go away within 3 s: a refusal with the advice `systemctl --user stop qvirt-<uuid>.service` (an answering QMP is not a refusal: the machine is taken over); systemd did not accept the unit, the swtpm unit is stopped meanwhile; QEMU did not open QMP within `START_TIMEOUT` (10 s), the QEMU unit and the swtpm unit are stopped meanwhile |
| `Start` of a machine with a TPM | there is no `swtpm` in `PATH`; the path of the `tpm/` directory or of the `swtpm.sock` socket has a comma (swtpm does not accept a comma in a value); systemd did not accept the swtpm unit even after a retry; swtpm did not open the socket within `START_TIMEOUT`, the swtpm unit is stopped meanwhile |
| `Start` of a machine with shared folders | `folder::check` rejects the folders from `machine.toml`; a directory is missing or cannot be read: the refusal names it and says to put it back or take it off the machine, for a `saved` machine - to put it back or discard the state first; virtiofsd is not installed; systemd did not accept a folder's unit even after a retry, or its virtiofsd ended or did not open the socket within `START_TIMEOUT`: the refusal names the folder and the unit's journal, and the units already started are stopped |
| `Start` | a disk or a shared folder of the machine is one `UpdateMachine` would refuse now (below); an image the machine was given is not there, is of another format than `machine.toml` says or reads another file (`it reads another file`); an image in a drive goes through a link inside a folder a guest writes in or cannot be opened there; QEMU did not take such an image or did not let the guest run: the units are stopped, a saved state stays |
| `SaveState` | a shared folder is `lost`: the state would lack its part |
| `Start` of `saved` | the state did not load: the unit is stopped, `state.sav` stays, the refusal text carries the QEMU reason, the unit whose journal has more and the advice to discard the state, and for a machine with shared folders that another version of virtiofsd may not take the state; `state.sav` was not removed after loading: the units are stopped before the guest ran, the state stays |
| `Pause`, `Resume`, `Reset`, `SaveState`, `Shutdown`, `PowerOff`, `OpenDisplay`, `MachineStats`, `DeviceActivity`, `GuestInfo`, `ConnectFolders`, `CaptureScreen`, `SendKeys`, `Click`, `MovePointer`, `Drag`, `Scroll`, `Hold`, `Release`, `ReleaseAll`, `HeldInput`, `GuestExec`, `GuestExecStatus`, `GuestReadFile`, `GuestWriteFile` | the machine has no QEMU |
| `Pause`, `Shutdown`, `SendKeys`, `Click`, `MovePointer`, `Drag`, `Scroll`, `Hold`, `Release`, `ReleaseAll`, `ConnectFolders` | the machine is paused |
| `ConnectFolders` | another one of the machine is at work; the agent does not answer; the guest is not Windows; it has no guest tools with virtiofs; WinFsp did not download, is not the release the daemon knows or did not install (with `msiexec`'s code; another installation under way is told apart); Windows did not make or start a service; no letter is free; a drive did not appear in 40 s, or not before the restart of Windows that WinFsp's installer asked for |
| `SendKeys` | more than 4096 chords; a chord of no key or of more than 16; a key `keymap::key` does not know (`no key named '<name>'`); a chord with nothing to press, as all its keys are held - checked before any key goes to the guest |
| `Click`, `Drag` | a button other than `left`, `middle`, `right`; one that is held (`the left button is held down: let go of it first`) |
| `Click` | a count outside 1-3 |
| `Drag` | `duration` outside 100-10000; the machine was paused, reset, saved, shut down or had a snapshot taken meanwhile (`the drag was cut short`) |
| `Scroll` | a direction other than `up`, `down`; a count outside 1-100 |
| `Hold`, `Release` | no key and no button; a key `keymap::key` does not know, a button other than the three; `Hold` with more than 16 held then, `Release` of one that is not held (`AltLeft is not held down`) - checked before any goes to the guest |
| `Click`, `MovePointer`, `Drag`, `Scroll` | the point is off the screen (`(<x>, <y>) is off the screen of <width>x<height>`); the screen dump is no PNG |
| `GuestExec`, `GuestExecStatus`, `GuestReadFile`, `GuestWriteFile` | the agent does not answer (`the guest agent does not answer`); the agent refused the command, with its reason (an unknown `pid` among them); `GuestExec` with input over 1 MiB; `GuestReadFile` with `length` over 16 MiB, `GuestWriteFile` with data over 16 MiB; the guest took fewer bytes than were written |
| `Resume` | the machine is not paused; `state.sav` lies beside it and is not removed |
| `SaveState` | QEMU refused the migration or it did not finish: `.part` is removed, a guest that was running runs on |
| `DiscardState` | the machine has no `state.sav` |
| `Start`, `UpdateMachine`, `CreateSnapshot` | going back to a snapshot did not finish: `going back to the snapshot <name> did not finish: go back to it again, or to another one` |
| `CreateSnapshot` | the name does not pass `valid_name` or is another snapshot's of the machine; the machine is a board; a disk the guest writes is not qcow2 (`disk N, <path>, is a raw image, and only qcow2 has snapshots: ...`); an image is open for writing in another program, or is looked up in a shared folder a guest writes in (below); `qemu-img` or QEMU ended with an error - nothing is left of the snapshot then, and the guest goes on. Of a machine with QEMU also what `SaveState` refuses for: a lost shared folder, a device whose state QEMU does not write; and a guest that sleeps (S3), one paused in its sleep too: `the guest is asleep, ...: wake it up first` - before anything is done, and it sleeps on |
| `SnapshotSettings` | there is no such snapshot; the list of the snapshots or the snapshot's `machine.toml` cannot be read, or is of another machine |
| `RestoreSnapshot` | there is no such snapshot; `Start` would refuse its settings (`storage::check`, `check_cards`, `folder::check`, what a guest can replace); a disk of it is not there, is a disk of another machine now (`its disk N, <path>, is a disk of <name> now`), does not hold the snapshot any more or is open in another program; of a machine that runs, and a snapshot with memory, a shared folder of the snapshot is not there: all of this before anything is done. A step that failed after that leaves the machine half-way: it does not start and does not change until going back is done again, to this snapshot or to another. A machine that ran is turned off only after the checks; one that went back and did not start says so and stays `saved` |
| `CreateSnapshot`, `DeleteSnapshot` | the machine has QEMU and its state is saved, as the QEMU did not end after `SaveState`; QEMU still writes the memory for a request a daemon before did not finish |
| `AttachUsb` | there is no device in the port; the machine has no place for another one, or is a board; another machine has the device, by its name, or another program holds it; the host uses a disk of it and it could not be unmounted; the password was not given or `DetachUsb` came meanwhile (`org.freedesktop.DBus.Error.AccessDenied`, the user's own doing: `is_by_user` of `qvirt-lib`, and a window shows no error); QEMU did not take it; the machine was turned off meanwhile |
| `DetachUsb` | the machine is not given such a device |
| `DeleteSnapshot` | there is no such snapshot; an image of it is a read-only disk of the running machine; the machine is half-way back to it; an image of it is open in another program or is looked up in a shared folder a guest writes in: before anything is done. An image that did not let go of it after that is an error too, but the snapshot is not listed any more, and the rest goes when the snapshots change next |
| `DeleteMachine` | an image the machine was given holds a snapshot of it and is open in another program, is looked up in a shared folder a guest writes in, or did not let go of it: the machine stays. An image that is not there is a line in the journal |
| `MachineStats` | there is no number in `qemu.pid`; `/proc/<pid>/stat` or `/proc/<pid>/status` is not readable; there are no processor times in `stat`; QMP refused `query-blockstats` |
| `DeviceActivity` | QMP refused `query-blockstats`; a refusal about the network is none, its mark stands still |
| `Start` with a network | `check_cards` rejects the cards; a forward host port or an own tunnel port cannot be opened (taken, below 1024): `cannot listen on <protocol> port <port> of <address>`; the internal network switch did not start |
| `UpdateMachine` with a network | a network value is wrong or two rules are on one port; for a running machine the port of a new forward cannot be opened, `hostfwd_add` returned a text, QMP refused `set_link`, `object-add` or `object-del` |

What a guest can replace, a machine is not given ([02-architecture.md](02-architecture.md), section
"What a guest can replace"). The refusals of `CreateMachine`, `ImportMachine`, `UpdateMachine`,
`Start` and the snapshots' methods, `<machine>` being the one whose guest writes in the folder:

| What | Refusal |
|---|---|
| a disk, `image`, a file to import or a disk of it, looked up in the folder | `<path> lies in <folder>, a shared folder the guest of <machine> writes in, and a guest can put another file of yours in its place: move it out of that folder or make the folder read-only` |
| a shared folder looked up in the folder, a read-only one too | `<path> cannot be shared: it lies in <folder>, a shared folder the guest of <machine> writes in, and a guest can put a link to another directory in its place: ...` |
| a folder for writing with a disk or a shared folder of any machine in it | `<folder> cannot be shared for writing: <path>, which <machine> uses, lies in it, and the guest could put another file of yours in its place: move it or share the folder read-only` |
| a folder for writing with a disk or a shared folder a machine had in a snapshot | `<folder> cannot be shared for writing: <path>, which a snapshot of <machine> uses, lies in it, and the guest could put another file of yours in its place: delete the snapshot or share the folder read-only` |
| a folder for writing that holds `~/.qvirt` or `$XDG_RUNTIME_DIR/qvirt`, or lies in one of them | `<folder> cannot be shared for writing: QVirt keeps its machines in <directory>: share it read-only or choose another directory` |
| an image for a CD drive that goes through a link, or a `..`, inside the folder | `<path> goes through a link inside <folder>, a shared folder the guest of <machine> writes in: give the image itself` |

An image in the folder itself goes into a CD drive.

Default values for a new machine are set by the template (`Template::memory_mib`, `cpus`,
`disk_gib`, `hardware`); template numbers and hardware are in [05-templates.md](05-templates.md).
An interface that needs template numbers takes them from `qvirt_lib::template` and does not write
them anew.

## Daemon start

The bus starts the daemon on the first call to `fun.wmde.QVirtd` through the activation file and
the unit. `serve` in `qvirtd/src/main.rs` connects to the session bus, takes over the machines
that already run (`Manager::reattach`), exposes the object and only after it claims the name: the
caller for whom the bus started the daemon finds the object at once. A name another daemon has is an
error ([02-architecture.md](02-architecture.md), "QMP and state"). After that the daemon works
until the end of the session, systemd stops it with SIGTERM: it lets go of the keys and buttons held
in the machines (`Manager::let_go`) and ends at once. An error before this is a line in
the log and exit code 1.

The daemon log is the log of the unit `qvirtd.service`: level `info` by default, `RUST_LOG`
overrides it; without colors and without its own timestamps. At `info` the log gets the daemon
start, creation, change (`machine <name> changed`), deletion and start of a machine (with the KVM
flag), a move to a group and the takeover of a running machine. QEMU output is in the log of the
machine unit.

The WMDE window writes its log to its standard error: level `warn` by default, so that what goes
"to the journal alone" (a screen nobody awaits that did not open, desktop entries not removed)
is there, and `error` for `usvg`, whose warnings about theme icons come by the dozen a minute; a
valid `RUST_LOG` decides alone (`RUST_LOG=wmde_qvirt=debug`). Started from the menu, the window
runs as a unit of the session and its standard error is the session journal
(`journalctl --user`), which gives every line of a unit the priority 6 unless the line names its
own. So in the journal each line starts with `<3>` for an error, `<4>` for a warning, `<6>` or
`<7>` (sd-daemon(3)), which the journal takes off, and `journalctl --user -p warning` finds the
warnings. On a terminal the lines have no prefix and have colours. The log is
`qvirt_ui::log::init`, for every window of QVirt; whether the standard error is the journal it
tells by the device and inode in `JOURNAL_STREAM`, not by the variable alone: a terminal started
from the menu hands the variable down to what runs in it.

## The `qvirt` command

| Call | What it does |
|---|---|
| `qvirt list` | `ListMachines`: columns `NAME`, `GROUP`, `STATE`, `UUID` |
| `qvirt create NAME [--os ID] [--group GROUP] [--iso PATH] [--image PATH] [--disk GIB] [--memory MIB] [--cpus N] [--firmware F] [--disk-bus B] [--nic N] [--video V] [--usb U] [--tpm\|--no-tpm] [--drivers\|--no-drivers]` | `CreateMachine`; options in any order, omitted ones are taken from the template, there is no default group; the ISO and image paths are made absolute before the call, links in them stay. Template: `--os`; without it, the template by the ISO label (`template::detect`), then by the image's name (`template::detect_image`); if neither says, `linux` (`FALLBACK`). Prints `created NAME (UUID) from template ID` |
| `qvirt import FILE [--name NAME] [--group GROUP] [--link] [--dry-run]` | FILE a `.vbox`, `.ova` or `.ovf`; `--link` with an appliance refused before any call. `InspectImport`, printed: the name, group, system, numbers, hardware, each disk with what its copy takes (or `used where it is` with `--link`), each drive, each card with its forwards, and the notes in English (`vbox::note_text`); then `ImportMachine` with the options, unless `--dry-run`, and while it runs, on a terminal, the copy's `ImportProgress` in one stderr line `copying the disks: N% (DONE of TOTAL)` (`checking and copying the disks` for an appliance). The path is made absolute before the calls, links in it stay. Prints `imported NAME (UUID)` |
| `qvirt set NAME [--name NEW] [--group GROUP] [--icon ICON] [--memory MIB] [--cpus N] [--firmware F] [--nic N] [--video V] [--usb U] [--tpm\|--no-tpm] [--clock utc\|localtime] [--hyperv\|--no-hyperv] [--sync-time\|--no-sync-time] [--agent-shutdown\|--no-agent-shutdown] [--fit-screen\|--no-fit-screen] [--add-disk GIB].. [--attach-disk PATH].. [--remove-disk N] [--disk-number N] [--disk GIB] [--disk-bus B] [--read-only\|--writable] [--add-cd] [--remove-cd N] [--cd N] [--iso PATH \| --eject] [--drivers\|--no-drivers] [--boot DEVICE,..\|default] [--add-card] [--card N] [--network M] [--bridge BRIDGE] [--nat-net NET\|default] [--forward SPEC].. [--no-forward [tcp\|udp:]PORT].. [--no-forwards] [--internal NAME] [--tunnel PORT:HOST:PORT] [--mac MAC\|auto] [--link\|--no-link] [--capture\|--no-capture] [--remove-card N] [--add-folder PATH].. [--folder N] [--folder-name NAME] [--folder-read-only\|--folder-writable] [--remove-folder N]` | `UpdateMachine`; options in any order, only the named ones are sent; ISO paths, disk image paths and folder paths are made absolute before the call, links in them stay. The disk options (`DriveEdits`) edit the list that `MachineStorage` returns at the moment of the call and are sent as a whole `disks`: first `--add-disk` (a new disk, GiB) and then `--attach-disk` (an image handed to the machine) append disks to the end, on the machine bus (`disk_bus` from `MachineDetails`); then `--disk` (the new size, GiB), `--disk-bus` and `--read-only` or `--writable` change the disk `--disk-number` (a number from 1, default 1); then `--remove-disk` removes the disk by number, its image stays. `--disk-bus` without other disk options and `--boot` is the machine bus (`disk_bus`), with them it is the bus of the disk `--disk-number` (the daemon takes the first disk's for the machine's). `--boot` (`BootOrder`) is the boot order after all other edits: the names `diskN`, `cdN`, `netN` separated by commas, or `default`; a device that does not exist is a refusal; with it all three lists are sent - `disks`, `cds` and `networks` - with the `boot` places. The drive options edit the drives the same way and are sent as a whole `cds`: first `--add-cd` appends an empty drive to the end, then `--iso` or `--eject` change the image of the drive `--cd` (a number from 1, default 1; the drivers drive is a refusal), then `--drivers` appends the drivers drive to the end if there is none, and `--no-drivers` removes it, then `--remove-cd` removes the drive by number. A disk or drive number that the machine does not have is a refusal. The network options (`CardEdits`) edit the list of cards that `MachineNetworks` returns at the moment of the call and are sent as a whole `networks`: first `--add-card` appends a NAT card to the end with the MAC address `network::free_mac`, then the network options change the card `--card` (a number from 1, default 1; `--network none` removes it), then `--remove-card` removes the card by number; a number that does not exist is a refusal. The forward edits (`ForwardEdits`) are applied to the forwards of the card: `--no-forwards` clears them, `--no-forward` removes a rule by protocol and host port, a new rule on a busy port replaces the old one. `--forward` is `[tcp\|udp:][ADDR:]HOST:GUEST`, by default TCP on `127.0.0.1` (`Forward::parse`). `default` and `auto` are an empty `nat_net` and `mac`. The folder options (`FolderEdits`) edit the list that `MachineFolders` returns and are sent as a whole `folders`: first `--add-folder` appends directories to the end, their paths made absolute, each named after its directory (`folder::free_tag`), then `--folder-name` and `--folder-read-only` or `--folder-writable` change the folder `--folder` (a number from 1, by default the last one, which is the one just added), then `--remove-folder` removes the folder by number. Parsing refuses (exit code 2) when nothing is named, when `--iso` is given together with `--eject`, on a number not from 1 in `--disk-number`, `--remove-disk`, `--cd`, `--remove-cd`, `--folder`, `--remove-folder`, on an unknown mode, and on an unparsable forward or tunnel (`parse_set`). Prints nothing |
| `qvirt templates` | columns `ID`, `NAME`, `ARCH`, `HARDWARE` from `TEMPLATES`: the name (with `(32-bit)` for 32-bit templates; `Other Linux` and `Other system` for templates without a name), the architecture (`x86_64`, `aarch64`) and the firmware, disk bus, card, video, USB, the word `tpm` with TPM, the word `drivers` with a drivers drive |
| `qvirt icons` | the icons `icons::ICONS`: the theme name, the group (`system`, `service`, `software`, `other`) and, for logos, the system name |
| `qvirt move NAME GROUP` | `SetGroup`; `""` takes the machine out of its group |
| `qvirt delete NAME` | `DeleteMachine` |
| `qvirt start NAME` | `Start` |
| `qvirt stop NAME` | `Shutdown` |
| `qvirt kill NAME` | `PowerOff` |
| `qvirt pause NAME` | `Pause` |
| `qvirt reset NAME` | `Reset` |
| `qvirt resume NAME` | `Resume` |
| `qvirt save NAME` | `SaveState` |
| `qvirt discard NAME` | `DiscardState` |
| `qvirt stats NAME` | `MachineStats`: one field per line, the name and the number separated by spaces |
| `qvirt guest NAME` | `MachineDetails` and, for a machine with QEMU, `GuestInfo`: `agent answers`, `hostname`, `addresses` separated by a space; for an agent that did not answer, the single line `agent no answer`; for a machine without QEMU `agent the machine does not run`. Then `sync-time on` or `off` and `shutdown agent, then ACPI` or `ACPI` |
| `qvirt storage NAME` | `MachineStorage`: one block per disk, then one block per CD drive, an empty line between blocks. A disk is `disk` with a number from 1, `file`, `format`, `bus`, `size` - the size and, after a comma, `<used> on the host` (`size`: binary units, one digit after the point below 10, `20 GiB`, `1.5 GiB`), `read-only on\|off`, `boot` - the boot place from 1 or `off` (`boot_line`). A drive is `cd` with a number from 1, `image`: a path, `none` or `virtio-win, the drivers drive`, and `boot`. For a machine without disks the first line is `no disk` |
| `qvirt network NAME` | `MachineNetworks`: one block per card, an empty line between blocks: `card` with a number from 1, `mode`, `nic`; for NAT - `nat-net`, `guest` (the guest address `network::guest_address`) and one `forward` per rule, for an internal network - `internal`, for a tunnel - `tunnel <port> -> <other end>`; then `mac`, `boot` - the boot place from 1 or `off`, `link on\|off`, `capture` with a path or `off`. Without cards - `no network` |
| `qvirt folders NAME [--connect]` | with `--connect`, `ConnectFolders` first; `MachineFolders` and the template from `MachineDetails`: one block per folder, an empty line between blocks: `folder` with a number from 1, `path`, `name` (the tag), `read-only on\|off`, `state` with what to do about `missing` and `lost`; then for a Windows guest (`GuestFolders` of a running machine, else the template) `drive` - its letter or why it has none - and for another `mount` - the command that mounts it in a Linux guest - and `fstab` - the line that mounts it at every start. Without folders - `no shared folder` |
| `qvirt snapshots NAME [--create SNAPSHOT \| --restore SNAPSHOT \| --delete SNAPSHOT]` | snapshots by their names. Without an option `MachineSnapshots`: one block per snapshot in the order they were taken, an empty line between blocks: `snapshot` with the name, `taken` - the date and time in the user's zone, `memory` - what it takes on the host or `none: the machine was turned off`, `after` - the parent's name, no line for none, `now` for the one the machine goes on from. A going back that did not finish is a line before them. Without snapshots - `no snapshot`. `--create` is `CreateSnapshot` and prints the id, `--restore` is `RestoreSnapshot`, `--delete` is `DeleteSnapshot` |
| `qvirt usb` | `HostUsb`: one block per device, an empty line between blocks: `port`, `device` - the id and the name, `kind` of a disk and of an input device, `mounted` per file system, `machine` - the name of the one that has it, or `used by`. Without devices - `no USB device` |
| `qvirt usb NAME [--attach PORT [--input] \| --detach PORT\|ID]` | without an option `MachineUsb`: one block per device: `port`, `device`, `state` with the reason. `--attach` is `AttachUsb`; an input device it gives only with `--input`, as the host does without it then. `--detach` is `DetachUsb` of the device with that port or id; with several such it asks for the other one |
| `qvirt bridges` | `HostBridges`: the helper's path or what is wrong with it, the ACL file when it cannot be read, each bridge with what keeps a card from it - not allowed (with the line to add), no port, a Wi-Fi port; `none` when the host has no bridge |
| `qvirt drivers [--download]` | `DriversStatus`: `ready` with the image label, `downloading` with the downloaded and total size in bytes, `failed` with the error, or `absent`; with `--download`, `DownloadDrivers` first |
| `qvirt screenshot NAME FILE` | `CaptureScreen` of a running or paused machine, `MachineScreenshot` of a saved one; writes the PNG to `FILE`; a saved machine without a picture - refusal |
| `qvirt keys NAME CHORD..` | `SendKeys`; each `CHORD` through `keymap::chord` at parsing, so an unknown key is a usage error (code 2) |
| `qvirt type NAME TEXT` | `SendKeys` with the chords of `keymap::text_chords`; a character a US layout has no key for is a usage error |
| `qvirt click NAME X Y [--button left\|middle\|right] [--double]` | `Click`, the left button once by default, twice with `--double` |
| `qvirt pointer NAME X Y` | `MovePointer` |
| `qvirt drag NAME X Y TO_X TO_Y [--button left\|middle\|right] [--time MS]` | `Drag`, by default the left button and `DRAG_MS` (500) |
| `qvirt scroll NAME X Y up\|down [CLICKS]` | `Scroll`, one click by default |
| `qvirt hold NAME [KEY..] [--button left\|middle\|right]` | `Hold` without `tied`: each command is a client of its own; a `KEY` may be a chord, its keys then |
| `qvirt release NAME [KEY..] [--button left\|middle\|right]`, `qvirt release NAME --all` | `Release`, `ReleaseAll`. After every command of input, `keys`, `type` and `click` too, `HeldInput`: `let go of after 60 s of silence: ..` and `held: ..`, each when there is something to say |
| `qvirt exec NAME [--timeout SECONDS] PROGRAM [ARGUMENT..]` | `GuestExec` without input, then `GuestExecStatus` every 50 ms, doubling up to 500 ms, until the program exits or `--timeout` (30 s) passes - then refusal with its process id. Prints its standard output and error, a line on standard error if the agent kept only their beginning, and ends with its exit code, or 128 and the signal that ended it; a code that does not fit a byte (Windows gives 32-bit codes, and its crashes as a negative signal) ends with 1 (`exit_code`). Everything after `PROGRAM` is its own, `--help` included |
| `qvirt cat NAME PATH` | `GuestReadFile` in pieces of 16 MiB to the end of the file; the bytes go to standard output |
| `qvirt put NAME PATH` | reads standard input to its end and writes it with `GuestWriteFile`: the first 16 MiB make the file anew, the rest are appended; empty input leaves an empty file |
| `qvirt ping` | `Version`, prints `qvirtd <build>` |
| `qvirt --version`, `-V` | prints `qvirt <version>`, does not touch the daemon |
| `qvirt --help`, `-h` | help; `--help` or `-h` after any command is also help, not a name and not an option value. After `keys`, `type` and `exec` only in the place of the machine's name: further on it is a key, a text or a guest program's argument |

A machine in a command is named by its name: the command finds the uuid in `ListMachines` by an
exact match. The command passes the group name as is; the daemon brings it to one form. Any
command except `--help` and `--version` starts the daemon if it is not running.

Exit codes: 0 - success; 1 - the bus or the daemon is unavailable, the daemon refused, there is no
machine with that name, there is no ISO file or disk image file; 2 - an error in the arguments,
together with the help. Errors are plain text in stderr with the prefix `qvirt: `; a refusal of the
daemon is its own text.

A command whose output nobody reads any more (`qvirt list | head -1`) goes on without it and ends as
it would have: what it asked of the daemon is done to the end. Only `cat` stops reading the guest's
file. Output that cannot be written for another reason, such as a full disk, is told at the end,
`qvirt: cannot write the output: ...`, with code 1.

## Window

**Window and daemon of different builds.** The window and the daemon are built together, and each
build has its own `qvirt_lib::BUILD`. A package update replaces both files, but the running window
and daemon stay the old ones, and the window can meet a daemon of another build whose interface it
no longer understands. After connecting, the window asks `Version` (`Message::DaemonBuild`) and
compares the answer with its own `BUILD`; besides, `describe` turns an answer of another shape
(`zbus::Error::SignatureMismatch`) and an unknown method (`fdo::Error::UnknownMethod`) into the
string `qvirt_lib::OUTDATED`, and the window (`App::show_error`, the refusal of the new machine
form) recognizes the same case in it. Then, instead of the error dialog, a modal dialog
`outdated-title` "QVirt оновлено" is shown with two buttons: `restart` "Перезапустити" (suggested,
`Message::Restart`) and to the left of it `close` "Закрити" (`Message::Quit`), which ends the
program with all its windows, as Escape and the close button of the dialog do; the machines keep
running. The dialog leads nowhere else: without a restart the window has nowhere to go.

Which side is outdated is decided by `Outdated::side`: the window, if its own file is replaced on
disk (`/proc/self/exe` ends in ` (deleted)`), otherwise the daemon. Window: text `outdated-window`,
only the window is restarted. Daemon: text `outdated-daemon`, first `systemctl --user restart
qvirtd.service` (`DAEMON_UNIT`; the machines keep running, the new daemon takes them over), then
the window. The window is restarted through `exec` of its own program with the same arguments
(`restart_window`; the program is `argv[0]`, without it `wmde-qvirt`): its windows and screens are
closed, the machines are not touched. If it fails, the error dialog `restart-failed` with the OS
reason.

The main window is `MAIN_WINDOW` = `WindowType::normal`, 1280x800, minimum 900x480, title bar
included: a desktop of 1920x1080 at 200 % is 960x540, 40 of them the panel's. The window title text
(`App::sync_title`) is the selected machine and its state, `window-title`: `test [Працює] - QVirt`;
without a selected machine, `app-title`. The state is `state_name`: `state-running` "Працює",
`state-paused` "На паузі", `state-saved` "Стан збережено", `state-stopped` "Вимкнена"; a state the
window does not know is `unknown`. The title is checked when a machine is selected and on every
re-read of the list, and is set only when the text has changed. On the left, the list of machines by
groups; on the right, the page tabs of the selected machine and under them the open page. Between
the list and the page is `wmde_sidebar::rule`: a 1 px line of the `divider` color of the
background, with `snap`.

| Place | What |
|---|---|
| strip under the title bar (`header_strip` -> `App::view_strip`) | actions, see the table below |
| machine list (`App::view_list`) | its own column modelled on the Files sidebar, in a scroll, of width `wmde_sidebar::WIDTH` = 208 and with the padding `wmde_sidebar::column_padding()`, both shared with Files |
| page tabs | `tab_bar::horizontal` of the stack above the page, one tab per `Section::ALL` with the label `Section::name`, width by the labels (`Length::Shrink`), the first one right by the rule of the machine list, without a padding. The tab bar's own line under the tabs, 1 px of `accent_text_color`, goes on after them to the right edge of the content, where the pages end too: libcosmic keeps its `border_padding` (7 px, 8 maximized) between the content and the window's border. It is a container of that color 1 px high across the rest of the row, snapped to pixels as the tab bar's line is. The model is `App::tabs`, the active tab is always `App::section`: both a click on a tab (`Message::Tab`) and a jump from a button (`Message::Section`) change both. At startup "Огляд" is open |
| page | a `space_m` padding on all sides. In "Огляд", "Налаштування" and "Знімки" it is inside the scroll: the scroll bar runs along the padding, not along the panels, the changes bar is edge to edge |
| no machines | instead of the whole window, centered `no-machines` and the button `new-machine`, no list |
| no machine selected | the list, and to the right of it, centered, `choose-machine` |

The list goes in the order of `group::arrange`:

| Row | How |
|---|---|
| machines without a group | at the top, without a header |
| group header | `wmde_sidebar::header`: the group name in bold (`text::heading`), without an icon, with a padding on top; not clickable |
| machine | `wmde_sidebar::entry_with_detail`: the colored machine icon `MachineInfo::icon` 24 px (`names::machine_icon_handle`, `prefer_svg`; empty is `computer`; an icon the theme has not falls back to `computer`, then `computer-symbolic`, then none), to the right the name and under it the label `machine-summary` - the state (`state_name`) and the system (`names::template`) separated by a comma: "Працює, Alpine Linux"; for a machine without a template, the state only; both lines in one line each with an ellipsis at the end. A click is `Message::Select` with the uuid |

The selected row has the background `primary.component.hover` of the theme, the text and icon
`on_bg_color`, radius 2, the same on hover and on press; the other rows are `Button::ListItem` with
radius 2. The selection is kept by uuid. After a machine is created, the new machine is selected; if
there is no selected machine or it has disappeared, the first machine of the list is selected.

| Page | String | uk string |
|---|---|---|
| `Section::Overview` | `section-overview` | "Огляд" |
| `Section::Screen` | `section-screen` | "Екран" |
| `Section::Log` | `section-log` | "Журнал" |
| `Section::Settings` | `section-settings` | "Налаштування" |
| `Section::Hardware` | `section-hardware` | "Обладнання" |
| `Section::Snapshots` | `section-snapshots` | "Знімки" |

The strip under the title bar consists of `button::text` buttons with an icon on the left and the
action name in the color of the strip, not the accent (class `Button::Icon`, function `action` in
`view.rs`); `power-off` and `discard-state` are `button::icon` icons with a padding of 8, the name
is in a tooltip below (`tooltip`, `Position::Bottom`, function `tool`). An icon the icon theme
has not (`names::has_icon`: by its own name, without libcosmic's shorter fallbacks) gives the
button its name as text instead, as on a desktop without the WMDE theme. An unavailable button is
gray. Order from left to right: `new-machine`, `import` "Імпорт" (`document-import-symbolic`), a separator, `start` or `resume`, `pause`,
`save-state`, `shutdown`, a separator, the icons `power-off` and `discard-state`, a spacer across
the full width, `delete` at the right edge. The separator is `divider::vertical::default` of height
`space_s`. An action is available when a machine is selected, no call is in progress and its state
is from the "State" column; for a state the window does not know there are no actions.

A window too narrow for the names (at the minimum width of 900 the strip with them runs past the
right edge) has every action as a `tool` icon with its name in the tooltip. The strip is laid
out twice, with the names and without (`fit::Fit`, `fit.rs`): the named one is taken while its
natural width - every button at its own width, the spacer before `delete` at none, measured
shrunk and without an end - is no more than the strip's; otherwise the one of icons. A row
short of room does not let its buttons run past its end but squeezes the last ones, which is
why the width is measured apart. So the threshold follows the language, the font and the zoom rather
than a number of pixels.

| Icon | Name | uk string | State | Action |
|---|---|---|---|---|
| `list-add-symbolic` | `new-machine` | "Нова машина" | any, the window is connected to the daemon | new machine form |
| `media-playback-start-symbolic` | `start` / `resume` | "Запустити" / "Продовжити" | `stopped`, `saved` / `paused` | `Start` / `Resume` |
| `media-playback-pause-symbolic` | `pause` | "Пауза" | `running` | `Pause` |
| `document-save-symbolic` | `save-state` | "Зберегти стан" | `running`, `paused` | `SaveState` |
| `system-shutdown-symbolic` | `shutdown` | "Вимкнути" | `running` | `Shutdown` |
| `process-stop-symbolic` | `power-off` | "Вимкнути живлення" | `running`, `paused` | `PowerOff` |
| `edit-clear-symbolic` | `discard-state` | "Скинути збережений стан" | `saved` | `DiscardState` |
| `edit-delete-symbolic` | `delete` | "Видалити" | `stopped`, `saved` | dialog `delete-title` and `delete-body`, then `DeleteMachine` |

While a call on a machine is in progress (`App::busy`), the actions on the machine and `start` in
the "Екран" page are unavailable. An error of connecting to the daemon, of reading the list, the
details or the log, of an action or of opening the screen is shown by the alert `error-title`
(`widget::alert`) with the error text; its button "Гаразд" is libcosmic's. An error of the details or the log first reads the list again
(`App::error_after_list`) and is shown only if the machine is still in it, without reading its
section once more: a machine deleted meanwhile, by `qvirt delete` or another window, gives no
error, the list selects another. Closing the dialog checks the screen again (`App::sync_screen`):
a screen that did not open tries to open once more.

On `FoldersChanged` the window reads `MachineFolders` of that machine (`App::read_folders`,
`Message::Folders`), the selected one or not. While one of its folders is `lost`, the alert
`folder-lost-title` "Спільну папку втрачено" names the machine and the folders
(`qvirt_ui::text::folders_lost`, `folder-lost-body`) and what to do: turn the machine off and start
it again, with "Вимкнути живлення" for a guest that does not go. It takes the keyboard from the
embedded screen, stands under an error alert and goes by itself once the machine has no QEMU
(`App::folders_lost`).

Escape and the closing of a dialog's own window answer the dialog as its Cancel does
(`App::on_escape`): the error alert and the lost folder's are closed as by their button, the
`delete-title` dialog and the questions about snapshots as by `cancel`, the `outdated-title` dialog
as by `close`, with the program. In a screen window Escape closes
an open menu and otherwise is the guest's key.

The list is re-read on every `StateChanged` and `MachinesChanged`: the subscription `daemon_signals`
holds its own connection to the session bus; it also turns `DriversChanged` into
`Message::DriversChanged`, `FoldersChanged` into `Message::FoldersChanged`, `SnapshotsChanged` into
`Message::SnapshotsChanged`, `UsbChanged` into `Message::UsbChanged` and `ImportProgress` into
`Message::ImportProgress`. After the re-read, the open page reloads its data, the screen is checked
against the machine (`App::sync_screen`), and the screen windows of machines that are no longer
running are closed.

### "Огляд"

Until `MachineDetails` answers - `loading` with a `space_m` padding. Then two columns from the very
top with a `space_m` gap and a `space_m` padding on top and on the sides: on the left the header
(`header`) and under it, after `space_m`, the details in a scroll; on the right a column of at
most `SCREEN_WIDTH` = 480 - the screen (`App::view_screen_small`) and under it, after `space_s`, the
load (`App::view_load`). The details keep their natural width (`Length::Shrink`): no value is cut
or broken across lines, but for those with a file's name or a path in them - the firmware, a disk,
an image, a shared folder - which take `VALUE_WIDTH` = 340 at most and then break, inside a word too
(`breaking`): a name may be of any length and would push the screen out.
The right column takes what is left, up to 480, at the right end, so in a
narrow window it narrows first, the screen with it. In a low window the load keeps its height and
the screen takes what is left above it, smaller and in the middle of the column; `space_m` stays
free under the load. The only buttons on "Огляд" are the two in the row of each CD drive but the
drivers one: the actions on the machine are in the strip under the title bar, the actions on its screen
are on the "Екран" page. The right column is not scrolled: `responsive` gives the load and its graphs their
width, and `responsive` inside `scrollable` mutes clicks in the whole window. The details in the scroll keep
`space_s` on the right and `space_m` at the bottom: the scroll bar runs in the gap before the right
column, not along the text.

| Part | What |
|---|---|
| header | the machine icon 48 px and, after `space_s`, the name `text::title3`, under it `machine-summary` |
| screen | a button as wide as the right column or as high as the load leaves it, at most `SCREEN_WIDTH` x `SCREEN_HEIGHT` = 480x270, always 16:9 (`aspect_ratio_container`), `Button::Image`. For a machine with QEMU and a frame - the screen frame (`App::selected_console`: embedded or detached) on black, fitted with the aspect ratio kept; a click opens "Екран". For `saved` with a snapshot - the snapshot `MachineScreenshot`, likewise on black; the window requests it when "Огляд" of a saved machine is opened (`App::load_screenshot`) and decodes the PNG with the `image` crate outside the window thread. Without a frame and a snapshot - a `Container::List` tile with the label `waiting-screen`, for `saved` `machine-saved`, without QEMU `machine-stopped`. A click opens "Екран" while the machine has QEMU, the `waiting-screen` tile too; the snapshot and the other labels are not clickable |
| details | three `facts` lists separated by `space_m`: a header `text::heading` with a `space_xxxs` padding at the bottom, under it the rows - the name in a column of `KEY_WIDTH` = 150 and the value after `space_s`, vertically centered. A row is no lower than the `line_tool` button: `LINE_ICON` (16) plus `space_xxxs` on top and bottom, 24 px - so a row with buttons stands level with the others. The value is `text::body` (`texts`) or a row with buttons. There are no panels and no frames |

A hardware value that the window does not know is read as the default value
(`names::details_hardware`). A board's machine (`Board::of_machine_type` of its machine type) has
"Плата" (`field-board`, `names::board`) and "Прошивка" `boot-from-card` "Ядро з SD-карти" in place
of the firmware, the machine type and TPM, its cards are `names::BOARD_NIC` "USB Ethernet", and it
has no video and USB rows.

The storage rows are built from `MachineStorage`, which the window keeps in `App::storage` together
with the details. The image buttons change the image immediately, without "Застосувати", like in a
real drive: `UpdateMachine` with the key `cds` - all drives from `App::storage`, with the image of
one changed (`App::change_iso` with the drive number), for a running machine too - the daemon
changes the medium on the fly. `line_tool` is a `button::icon` with a `space_xxxs` padding and the
name in a tooltip below; without its icon in the theme, a text button of its name. "Вибрати образ" (`Message::ChooseIso` with the drive number) opens the same
dialog `choose_iso` as "Обладнання" and remembers the machine and the drive it is opened for
(`Message::IsoChosen` with the uuid and the number): the image is sent only if that machine is still
selected when the dialog closes, otherwise nothing changes. "Вийняти диск" (`Message::EjectIso`)
sends the drive with an empty `iso`. Both buttons are available for `stopped`, `running` and
`paused` without an action in progress (`App::busy`); `iso-eject` also only with an image in the
drive. For `saved` both are gray: the daemon leaves it the images it was saved with. A refusal of
the daemon is an error dialog, like for the strip actions. "Огляд" shows the new image after
`MachinesChanged`, the "Обладнання" form takes it over if it has no unsaved edits.

| List | String | uk string | What |
|---|---|---|---|
| `group-system` "Система" | `field-os` | "Операційна система" | the template name (`names::template`, with `os-32-bit` for a 32-bit one); no template - `unknown` |
| | `field-addresses` | "IP-адреси" | `GuestInfo::addresses` separated by commas; there is no row until the agent of this machine has answered with addresses |
| | `field-cpus` | "Процесори" | `cpus` |
| | `field-memory-size` | "Памʼять" | `memory_mib` through `qvirt_ui::units::size` |
| | `field-firmware` | "Прошивка" | `names::firmware` and, after a comma, the name of the UEFI code file; for a machine with BIOS - `SeaBIOS` |
| | `field-machine-type` | "Тип машини" | the architecture and the machine type separated by a space |
| | `TPM 2.0` | | `on` "Увімкнено" or `off` "Вимкнено" |
| `group-storage` "Сховище" | `field-disk-size` | "Диск" | a row per disk (`disk_line`), with several disks the label `device-disk-n` "Диск 2": `disk-usage` (the size and the used amount through `qvirt_ui::units::size`; with `size` = 0 - `unknown`), after a comma `names::disk_bus`, for an image handed to the machine the file name, for a read-only disk `read-only-mark` "лише читання". For a machine without disks, a single row `no-disk` "Немає" |
| | `field-iso` | "Образ ISO" | a row per CD drive, with several drives the label `device-cd-n` "CD/DVD 2": the ISO file name or `no-iso`, followed after `space_xxs` by two `line_tool` buttons: `iso-choose` "Вибрати образ" (`media-optical-symbolic`) and `iso-eject` "Вийняти диск" (`media-eject-symbolic`). The drivers drive has no buttons, the value is `drivers_text`: the image label; `drivers-downloading` "Завантажується: 312 МБ з 700 МБ" (without the size - `drivers-downloading-unknown`); `drivers-failed` "Не вдалося завантажити"; `drivers-absent` "Не завантажено" |
| | `device-folder` | "Спільна папка" | a row per shared folder of `MachineFolders` (`folder_lines`), with several the label `device-folder-n` "Спільна папка 2": the name in the guest, the directory, for a read-only one `read-only-mark`; after `space_xs`, in the theme's `warning_text_color`, `folder-missing` "недоступна" or `folder-lost` "втрачена" |
| `group-devices` "Пристрої" | `field-nic` | "Мережева карта" | `names::nic` |
| | `field-network` | "Мережа" | `network_lines` from `MachineNetworks`, one per card; with several cards the label `field-network-n` "Мережа 2". The value is the card model and, after a comma, the mode: for NAT `network-summary-nat` "NAT, 10.0.2.0/24", for an internal network `network-summary-internal` "Внутрішня мережа lab", for a tunnel `network-summary-tunnel` "UDP-тунель, порт 5000 -> host:5001"; with the cable unplugged, after a comma `network-unplugged` "кабель відʼєднано". For a machine without cards a single row `network-none` "Не підключено" |
| | `field-forwards` | "Переспрямування портів" | only for NAT with forwards: the rules separated by commas, `TCP 127.0.0.1:2222 -> 22` |
| | `field-mac` | "MAC-адреса" | the MAC address in effect |
| | `field-capture-file` | "Запис трафіку" | only when capture is on for the card: the path of its file |
| | `field-video` | "Відеокарта" | `names::video` |
| | `field-usb` | "USB" | `names::usb` |

The load is the processor, the memory and the disk separated by `space_xs`, one graph of
`monitor::GRAPHS` each, laid out by the width of the right column (`responsive`):

- `LOAD_LINE_WIDTH` = 370 and wider - on one line: the name of width `LOAD_NAME_WIDTH` = 72, the
  graph, the value of the latest load of width `LOAD_VALUE_WIDTH` = 210 at the right edge, all
  separated by `space_s`. At 370 the graph has 56 px left. The longest rates of the disk, "читання
  99,9 МБ/с, запис 99,9 МБ/с", are 205 px wide: the value stays on one line whatever the load.
- narrower - the name on the left and the value at the right edge, and after `space_xxxs` the graph
  under them as wide as the column. The disk's value is two lines, `disk-read` over `disk-write`.
  No value is broken across lines (`Wrapping::None`).

A machine without a load has empty values in the same number of lines, so nothing moves when it
starts.

The graph is a `wmde_graph::Strip` of one `Kind` from `cosmic::wmde_graph` (`src/wmde_graph.rs` of
libcosmic WMDE) over the width it is given (`responsive`), of height `GRAPH_HEIGHT` = 32, in one
cell - without a grid, with a frame in the color of the graph; theme colors (`Colors::default`).
Time runs from left to right, the graph holds `monitor::HISTORY` loads.

| Name | uk string | `Kind`, style | Value |
|---|---|---|---|
| `load-cpu` | "Процесор" | `Cpu`, `Style::Curve` against 1.0 | `percent`: the share `Load::cpu` in whole percent |
| `load-memory` | "Памʼять" | `Memory`, `Style::Curve` against 1.0 | `memory-of`: `Load::memory_bytes` out of `memory_mib` of the machine, both through `qvirt_ui::units::size`; QEMU's own memory above the guest's is cut, so no more is used than given (`MachineStats` and `qvirt stats` give all of it) |
| `load-disk` | "Диск" | `Disk`, `Style::Lines`: read solid, write dashed, the scale by the larger of the speeds in the window, no less than 1 MiB/s | `disk-rates` "читання X, запис Y" on one line; in a narrow column `disk-read` "читання X" and `disk-write` "запис Y"; the speeds through `qvirt_ui::units::rate` |

The load is `stats::load` between two adjacent reads of `MachineStats`: the processor share is
relative to `cpus` of the machine, the memory share is relative to `memory_mib`, both clamped to
0..1; the disk speeds are bytes per second. Without elapsed time, or with a counter that went
backwards, there is no load, and the read only starts the next interval. While there is no load, and
for a stopped machine, the values are empty and the graphs are empty. Each load goes into the rings
`wmde_graph::Ring` (`Monitor::rings`): processor and memory as a share, disk as a pair of speeds;
the caches of the three graphs (`Monitor::caches`) are reset at that.

The load is read by `Monitor` for the machine `App::load_wanted`: the selected one, while "Огляд" is
open and it has QEMU (`running` or `paused`; the processor of a paused machine is near zero). If
this machine changed or disappeared (`App::sync_load` on selection, on a page change and on a list
re-read), the history is reset and the first read happens at once. After that, a read once per
`monitor::INTERVAL` (1 s); while the previous one has not returned, there is no new one. The history
is the last `monitor::HISTORY` (60) loads. A refusal of `MachineStats` shows no dialog: it is
written to the window log, a repeat of the same text only once.

The window asks the guest agent of the same machine (`GuestInfo`, `App::read_guest`) together with
the first read of the load and then once per `GUEST_TICKS` (5) load ticks, one question at a time
(`Guest::pending`). A change of machine resets the answer. A refusal is written to the window log at
the `debug` level, and the addresses row is then absent.

The window takes the state of the virtio-win image (`DriversStatus`, `App::read_drivers`) when it
connects to the daemon and on every `DriversChanged`.

### "Екран"

| Machine and screen | What the page shows |
|---|---|
| the machine has no QEMU | `machine-stopped` ("Машину вимкнено"), for `saved` `machine-saved` ("Стан машини збережено"), and the button `start`, suggested |
| the screen is opening or has no frame yet | `waiting-screen` |
| embedded screen | the frame; under it the hint `screen-hint-click` or, while the machine has the keyboard, `screen-hint-captured`, the drive indicators, the buttons `ctrl-alt-del` ("Ctrl+Alt+Del") and `detach` ("Відкріпити") |
| screen in its own window | `screen-detached` and the buttons `attach` ("Повернути") and `ctrl-alt-del` |

The screen is opened when "Екран" or "Огляд" is shown for a machine with QEMU: "Огляд" draws it
small, and a jump from "Огляд" to "Екран" takes the screen that is already open. It is closed on a
change of machine or when the machine no longer has QEMU (stop, save); for a paused machine the
screen is open and the frame stands still; switching to another page does not close it. A separate
screen window is opened only by "Відкріпити". How the embedded and the detached screen and the
keyboard capture work is described in [02-architecture.md](02-architecture.md).

The indicators (`App::lights`, by `qvirt_ui::lights::lights`) are one `LINE_ICON` (16) icon per
`DeviceActivity` element, separated by `space_xxs`, in the order of the answer, each with its name
in a tooltip on top:

| Element | Icon | Name |
|---|---|---|
| `disk` | `drive-harddisk-symbolic` | `drive-disk` "Диск" |
| `cd` | `media-optical-symbolic` | `drive-cd` "Привід CD/DVD" |
| `drivers` | `media-optical-symbolic` | `drive-drivers` "Диск драйверів" |
| `network` | `network-wired-symbolic`; `network-wired-disconnected-symbolic` with the cable of every card out | `light-network` "Мережа"; `light-network-unplugged` "Мережа: відʼєднано" |

All disks of the machine are one icon, all CD drives except the drivers drive are another, all
network cards one more. The icon whose device was busy between the two latest reads - a drive
served a request, a packet passed a card - lights in the color of accent text of the theme
(`accent_text_color`; `accent_color` is darker than an idle icon on the dark theme), the others
are in the default icon color. While there is no answer, there are no
indicators; a machine without a card has none for the network.

The right button on the network's icon opens a menu of the cables, the same items as in "Пристрої"
of the screen window (`qvirt_ui::screen_menu::cables`): a check `menu-cable` "Кабель мережі", or
`menu-cable-n` "Кабель мережі N" per card with several, gray while a call is under way. The icon is
outside the frame, so the guest gets nothing of the click. The menu needs the cards read
(`MachineNetworks`); until then the icon has none.

### "Журнал"

`Log` with `LOG_LINES` = 200, the lines separated by newlines in monospaced text in a scroll; until
the answer, `loading`, an empty answer is `log-empty`. The button `refresh` ("Оновити") requests the
log again. The lines are in the format of `journalctl -o short-iso`.

### "Налаштування" and "Обладнання"

Both pages show the fields of one form of the selected machine and change it through
`UpdateMachine`. The data are `MachineDetails`, `MachineNetworks`, `MachineStorage` and
`MachineFolders`: the window requests them in one task (`App::load_details`, `Message::Details` with `Loaded`), "Огляд" takes the same ones;
until the answer, `loading`. The form is `SettingsForm` (`qvirt-ui/src/settings.rs`), one per
selected machine; a change of machine resets it. An edit on one page is visible on the other, they
share the changes bar (`with_changes_bar`).

**"Налаштування"** - that the machine exists, not what it has. In a scroll with a `space_m` padding
on all sides: a row with the reason, if there is one (`state_hint`), and five panels `settings::section`
with a header in two columns `flex_row` with `min_item_width` = `SETTINGS_COLUMN` (380); between the
columns and the panels `space_m`. On the left "Загальне", "Годинник" and "Гостьовий агент", on the
right "Завантаження", "Порядок завантаження" and under them the label `settings-devices-hint` "Пристрої машини - на вкладці
"Обладнання"."; when narrower than two columns, one under the other. A board's "Завантаження" is
`fields::board_rows`, the board and `boot-from-card` as text, and it has no boot order; in
"Обладнання" its memory and processors are text, it has no video and USB devices, its card has
"USB Ethernet" for a model, its disk the bus `sd` alone, and the Add menu offers a network card
only (`SettingsForm::addable`).

| Panel | Fields |
|---|---|
| `group-general` "Загальне" | `field-name` "Назва": before the field a button with the current machine icon 24 px (tooltip `field-icon` "Значок"); a click opens a `popover` window of width `ICON_POPUP_WIDTH` (300): the icons `icons::ICONS` by the groups `icons::Group` - `icons-systems` "Системи", `icons-services` "Сервіси", `icons-software` "Програми", `icons-other` "Інше", each with the tooltip `names::icon_name` (the system name or `icon-*`), the selected one in the style of the selected sidebar row; a click on an icon selects it and closes the window, a click outside closes it. `field-group` "Група": text with the hint `no-group` "Без групи"; goes into `UpdateMachine` in the form `group::normalize`. `field-os` "Операційна система": the template name as text, does not change |
| `group-boot` "Завантаження" | `field-firmware`; `field-hyperv` "Hyper-V для Windows" - a switch (`fields::Part::Hyperv`) |
| `group-boot-order` "Порядок завантаження" | a row per device (`App::boot_order`, `SettingsForm::boot_rows`): first the devices the machine boots from, in their order, then the rest - disks, drives, cards. In a row: the "boots" checkbox, a 16 px icon, the name and the device line as in "Обладнання", and at the right edge `go-up-symbolic` `boot-up` "Вище" and `go-down-symbolic` `boot-down` "Нижче" - only for the booting ones, not for those at the ends. Everything only for a stopped machine without a call in progress |
| `group-clock` "Годинник" | `field-clock` "Годинник гостя": `clock-utc` "UTC" or `clock-localtime` "Місцевий час" (`fields::Part::Clock`, the names are translated, `names::clock`); `field-sync-time` "Звіряти час після відновлення" - a switch (`SettingsForm::agent`, `sync_time`) |
| `group-agent` "Гостьовий агент" | `field-agent-state` "Стан" by the last `GuestInfo` answer of this machine: `agent-answers` "відповідає, <host name>", `agent-silent` "не відповідає", `agent-unknown` "ще не опитано"; for a machine without QEMU `agent-off` "машина не працює". Opening the page asks the agent of a running machine once (`App::ask_guest`). `field-agent-shutdown` "Вимикати через агента" - a switch (`SettingsForm::agent`, `agent_shutdown`) |

The two agent switches are not hardware: they change in every state of the machine, only not while
a call is in progress (then they show `on` or `off`).

`fields::Part::Clock` and `Hyperv` exist only in "Налаштування": they are not in `Part::ALL` of the
expert form, a new machine takes them from the template.

**"Обладнання"** - the devices of the machine: on the left a list of width `DEVICE_LIST_WIDTH`
(280), on the right the fields of the selected device, between them `sidebar::rule`. The list is
rows `sidebar::entry_with_detail` (icon 24 px, name, under it the summary `App::device_detail`)
with a `space_xs` padding in a scroll; under it a line and a row of buttons `device-add` "Додати
пристрій" and `device-remove` "Видалити" with a `space_xs` padding. The devices are taken from the
form fields (`SettingsForm::devices`), not from the machine: an added or removed one is visible
before "Застосувати".

| Device (`settings::Device`) | Name | Icon | Summary | Panels on the right |
|---|---|---|---|---|
| `Memory` | `device-memory` "Памʼять" | `media-memory-symbolic` | memory through `qvirt_ui::units::size` | the same: `field-memory` |
| `Cpus` | `device-cpus` "Процесори" | `computer-chip-symbolic` | the number | the same: `field-cpus` |
| `Disk(N)` | `device-disk` "Диск", with several `device-disk-n` "Диск 2" | `drive-harddisk-symbolic` | the size, the bus, for an image handed to the machine the file name, for a read-only disk `read-only-mark` | `disk_sections`, below |
| `Cd(N)` | `device-cd` "Привід CD/DVD", with several `device-cd-n` "CD/DVD 2" | `media-optical-symbolic` | the ISO file name or `no-iso`; for the drivers drive `drivers_text` | `cd_sections`, below |
| `Network(N)` | `device-network` "Мережева карта", with several `device-network-n` "Мережева карта 2" | `network-wired-symbolic` | the card model and the mode (for an internal network `network-summary-internal`) | `network_sections`, below |
| `Folder(N)` | `device-folder` "Спільна папка", with several `device-folder-n` "Спільна папка 2" | `folder-publicshare-symbolic` | the name in the guest, for a read-only one `read-only-mark`, `folder-missing` or `folder-lost` | `folder_sections`, below |
| `Video` | `device-video` "Відеокарта" | `video-display-symbolic` | `names::video` | the same: `field-video` |
| `Usb` | `device-usb` "USB" | `drive-removable-media-usb-symbolic` | `names::usb` | the same: `field-usb`; then the devices of the host, below |
| `Tpm` | `TPM 2.0` | `security-high-symbolic` | `swtpm` | the same: `field-tpm-kind` "Емуляція" - `device-tpm-detail` |

On the right, in a scroll with a `space_m` padding: a row with the reason, the header - a 32 px icon
and, after `space_s`, the name `text::title4` and the summary - and the panels of the device
separated by `space_m`. The selected device is `App::device` (`Message::Device`), at startup the
first disk; a device that the machine does not have shows the memory.

A disk (`disk_sections`, by disk number) is two panels. `group-medium` "Носій": `field-disk-file`
"Файл" - the image path, for a new disk `disk-file-new` "Новий файл у теці машини";
`field-disk-format` "Формат" - `names::disk_format` (`qcow2`, `raw`, `VDI`, `VMDK`, `VHDX`, `VHD`),
for an image the daemon has not seen yet `format-unknown` "Визначиться під час застосування";
`field-disk` "Диск, ГБ" - an input field when the size changes the disk (`DiskFields::sized`: a new
disk, or a machine disk with a size read in a format that grows, `Format::grows` - `qcow2` and
`raw`), otherwise the size as text or `unknown`; `field-disk-used` "Зайнято на хості" (0 -
`unknown`), for a disk not yet applied there is no row. `group-connection` "Підключення":
`field-disk-bus` "Шина диска" - a dropdown `SettingsForm::bus_choices` (for the first disk `VirtIO`,
`SATA`, `IDE`: its bus is the machine bus; for the others `VirtIO` and the machine controller);
`field-read-only` "Лише читання" - a switch for a virtio disk, for the others the text `on` or
`off`. An edit is a `DiskEdit` with the disk number (`Message::SettingsDisk`,
`SettingsForm::edit_disk`): a bus other than virtio clears "read only"; a change of the bus of the
first disk that changes the controller (`storage::controller`) moves the disks on the former
controller to the new one, like the daemon.

A CD drive (`cd_sections`, by drive number) is two panels. `group-medium`: for the drivers drive
`field-drivers-image` "Диск драйверів" - `drivers_text`, for the others `field-iso`, the file name
and under it the buttons `choose-iso` ("Вибрати...", dialog `choose_iso`,
`Message::SettingsChooseIso`) and `eject` ("Вийняти", while an image is set); after them the switch
`field-drivers` "Диск драйверів virtio-win". `group-connection`: `field-disk-bus` - the machine
controller as text. An edit is a `CdEdit` with the drive number (`Message::SettingsCd`,
`SettingsForm::edit_cd`): the machine has one drivers drive, turning it on for a drive clears the
flag on the others and ejects the ISO from the drive.

The disks and drives are `SettingsForm::disks` (`DiskFields`) and `SettingsForm::cds`. The machine
bus in the form is the bus of the first disk, without disks the former one, and `drivers` is whether
there is a drivers drive (`SettingsForm::effective_hardware`). `changes` sends all disks (`disks`)
when at least one differs, and all drives (`cds`) when at least one differs, having checked them
with `storage::settle_buses` and `storage::check`, like the daemon; the form does not send
`disk_bus` itself. The size from the field goes in bytes, GiB at `GIB`; a field holding the current
size rounded up to a whole GiB leaves the size exact.

A network card (`network_sections`, by card number) is three panels. `group-adapter` "Адаптер":
`field-nic` - the card model (`Nic::ALL`, `NetworkEdit::Nic`), `field-mac` "MAC-адреса" (the hint is
the default address `default_mac_for`; an empty field is the same), the switches `field-link`
"Кабель підключено" and `field-capture` "Записувати трафік", with capture on, `field-capture-file`
with the path. `group-connection` "Підключення": `field-network-mode` "Режим" - a dropdown of
`network-nat` "NAT", `network-bridge` "Мережевий міст", `network-internal` "Внутрішня мережа",
`network-tunnel` "UDP-тунель" (an edit names the mode by its place in `Mode::ALL`, where the bridge
came last); further by mode: NAT - `field-nat-net` "Мережа NAT" (hint `10.0.2.0/24`); bridge -
`field-bridge` "Міст", a dropdown of `qvirt_ui::bridges::choice` (the bridges `Bridges::usable`
gives: those the ACL file allows, or every one when this user cannot read the file, which is left
to the helper as `Start` leaves it) with `bridge-wifi-hint` "Лише
дротова мережа: через Wi-Fi міст не працює" under its title, then the problem as a caption -
`bridge-helper-missing`, `bridge-helper-not-root`, `bridge-none`, `bridge-gone`,
`bridge-not-allowed`, `bridge-wireless` - and, when there is nothing to join, the link
`bridge-help` "Як створити міст" to `help_url` (`https://wmde.fun/uk/help/qvirt/bridge/` with the
Ukrainian interface, `https://wmde.fun/help/qvirt/bridge/` with any other), opened by `gio open`,
else `xdg-open`. The window reads `HostBridges` each time "Обладнання" opens; a card made bridged
takes the first bridge QEMU may join (`bridges::settle`). Internal network -
`field-internal` "Назва мережі"; tunnel - `field-tunnel-port` "Локальний порт" and
`field-tunnel-remote` "Віддалений кінець" (hint `HOST:PORT`). For NAT there is a third panel
`field-forwards` "Переспрямування портів": a row `forward-list` "Правила" with the button
`forward-add` "Додати" (a new rule is TCP on `127.0.0.1` without ports) and under it one rule per
row `settings::item_row`: the protocol TCP/UDP in a column `FORWARD_PROTOCOL_WIDTH` (72) so that the
rule fields stand in columns, the host address, the host port (hint `forward-host-port` "хост"),
`->`, the guest port (`forward-guest-port` "гість"), at the right edge the button
`edit-delete-symbolic` with the tooltip `forward-remove`. The fields are `NetworkFields`, one set per
card in `SettingsForm::networks`, an edit is a `NetworkEdit` with the card number
(`Message::SettingsNetwork`). The form sends all cards (`networks`) when at least one differs,
having checked them as the daemon does.

A shared folder (`folder_sections`, by folder number) is one or two panels. `group-folder` "Папка":
`field-folder-path` "Шлях" - the directory and under it the button `choose-iso` (dialog
`choose_folder`, `Message::SettingsChooseFolder`); `field-folder-name` "Назва в гості" - the tag;
the switch `field-read-only`; `field-folder-state` "Стан" - `text::folder_state` as a caption, in
`warning_text_color` for `missing` and `lost`, `folder-new` for a folder or a directory not applied
yet. `group-folder-guest` "Підключення в гості Linux": `folder-command` and `folder-fstab`, each the
text in monospace and the `line_tool` `edit-copy-symbolic` that copies it (`Message::Copy`), and the
caption `text::folder_access`: root and the user with uid 1000 write to the folder, for a read-only
one read it, the others only read what is open to everyone. A name that is not a tag has no second
panel (`text::folder_commands`).
For a Windows guest - by what it says itself, else by the template (`Watch::is_windows`) - the second
panel is `group-folder-windows` "Диск у гості Windows" (`windows_section`): `field-folder-state`
"Стан" with `text::windows_folder`, in `warning_text_color` where something is to be done, and beside
it the button `folders-connect` "Підключити у Windows" (`Message::ConnectFolders`), which is off
where `ConnectFolders` would refuse, the line saying why; `folders-connect-hint`: it connects all the
folders and is to be pressed again after they change; then what the first press installs,
`winfsp-installs` with `WINFSP_LICENSE`, and the author and the page of WinFsp (`WINFSP_NOTICE`,
`WINFSP_LINK`), which its licence asks for wherever a program that uses it is shown.
The window asks `GuestFolders` while a folder's page of a running machine is open
(`sync_guest_folders` after every message, `App.guest_folders`): at once, on `GuestFoldersChanged`,
and five seconds after any answer but `connected` and `other`; after `connecting` too, whose signal
does not come when the daemon dies at it. Closing the page or the window leaves the daemon
connecting.
The fields are `FolderFields`, one set per folder in `SettingsForm::folders`, an edit is a
`FolderEdit` with the folder number (`Message::SettingsFolder`, `SettingsForm::edit_folder`):
another directory renames a folder that is not the machine's yet and still has the name of its
directory, a folder of the machine keeps the name its guest mounts. The form sends all folders
(`folders`) when at least one differs, checked by `folder::check` as in the daemon. How the folders
stand is not a field: a re-read that leaves edited fields alone still renews it
(`SettingsForm::follow_folders`).

**The page "USB"** has two more cards (`usb_sections`), of `qvirt_ui::usb::Devices`:
`group-usb-given` "Пристрої хоста в машині" - the devices of `MachineUsb` with how each stands and
`device-remove`, and `group-usb-offered` "Вставлені в хост" - the ones of `HostUsb` the machine does
not have, with `usb-connect`, gray where it cannot. A line names the device, its port and id, and
says what giving it does: that an input device is off the host then (in the warning color), what is
mounted and will be unmounted if it was mounted for the user, who has it already. The buttons are no
edit of the form: `AttachUsb` and `DetachUsb` go at once (`Message::ChangeUsb`), of a machine in any
state, and nothing in the window waits for them, as a password window may stand meanwhile. The
window reads the devices for the selected machine and for those of the screen windows
(`App::read_usb`) with the list, on the page "Обладнання" and on `UsbChanged`.

Optional devices (`Device::optional`) are disks, CD drives, network cards, shared folders and TPM. `device-add`
opens above itself, from its left edge to the right so that the list of machines stays clear
(`popover`, `Position::Point` of the button's corner), a menu of width `ADD_MENU_WIDTH` (300) in a
`Container::Dropdown` from `SettingsForm::addable` (`NewDevice`), one `Button::MenuItem` per row
with a 16 px icon and the name with a caption:

| Item | Name | Caption | Present while |
|---|---|---|---|
| `NewDevice::Disk` | `device-new-disk` "Жорсткий диск" | `device-new-disk-hint` "новий порожній, qcow2" | fewer than `MAX_DISKS` disks |
| `NewDevice::Image` | `device-image` "Наявний образ диска" | `device-image-hint` "qcow2, raw, VDI, VMDK або VHDX" | fewer than `MAX_DISKS` disks |
| `NewDevice::Cd` | `device-cd` "Привід CD/DVD" | `device-cd-hint` "порожній або з образом ISO" | fewer than `MAX_CDS` drives |
| `NewDevice::Network` | `device-network` "Мережева карта" | `device-network-hint` "NAT, міст, внутрішня мережа, тунель" | fewer than `MAX_CARDS` cards |
| `NewDevice::Folder` | `device-folder` "Спільна папка" | `device-folder-hint` "папка цього компʼютера в гості" | fewer than `MAX_FOLDERS` folders; not for a board |
| `NewDevice::Tpm` | `TPM 2.0` | `device-tpm-hint` "потрібен Windows 11" | there is no TPM; not for an ARM machine |

An item (`Message::AddDevice`, `SettingsForm::add`) places the device after the others of its kind
and selects it: a new qcow2 disk on the machine bus with the field "Диск, ГБ" = `NEW_DISK_GIB` (16);
an empty drive; a card - NAT, the `[hardware]` model, its own MAC address `free_mac` - the first of
`default_mac_for` from its number that no other card has, so that the address does not change when
the cards before it are removed; TPM. "Наявний образ диска" opens the modal file chooser dialog
`choose_image` with the title `choose-image-title` "Виберіть образ диска"; the chosen file
(`Message::ImageChosen`, `SettingsForm::add_image`) becomes a disk on the machine bus, the format is
found by the daemon on "Застосувати". "Спільна папка" opens the same dialog for a directory
(`choose_folder`, `choose-folder-title`); the chosen one (`Message::FolderChosen`,
`SettingsForm::add_folder`) is shared for writing under its own name, with `-` for what a tag cannot
have and a number when the name is taken (`folder::free_tag`). `device-remove` (`Message::RemoveDevice`,
`SettingsForm::remove`) is available for an optional device: a disk, drive, card or folder is removed from
the list, the ones after it move up, the disk image and the directory stay on the host, TPM is turned off; the memory
becomes the selected device. Both buttons are only for a stopped machine without a call in progress;
whether the menu is open is `SettingsForm::device_menu`.

What can be changed is decided by the machine state, as in `allowed`; an unavailable field is shown
as text (hardware as text, `TPM 2.0` as `on` "Увімкнено" or `off` "Вимкнено"), above the fields
there is a row with the reason:

| State | What changes | Row |
|---|---|---|
| `stopped` | everything | none |
| `running`, `paused` | `field-name`, `field-icon`, the images in the drives, the forwards, the cable, the capture, the agent switches, the USB devices of the host | `settings-hint-running`: "Машина працює: змінюються лише назва, значок, образ ISO, переспрямування портів, кабель, запис трафіку, гостьовий агент і USB-пристрої хоста. Щоб змінити решту, вимкніть машину." |
| `saved` | `field-name`, `field-icon`, the forwards, the cable, the capture, the agent switches, the USB devices of the host | `settings-hint-saved`: "Стан машини збережено: змінюються лише назва, значок, переспрямування портів, кабель, запис трафіку, гостьовий агент і USB-пристрої хоста. Щоб змінити решту, запустіть машину або скиньте збережений стан." |

While the `UpdateMachine` call is in progress (`SettingsForm::busy`), the fields of the name,
resources, hardware, the icons, the buttons for choosing and ejecting an image, and both buttons are
unavailable.

The changes bar stands under the scroll across the full width from the first edit
(`SettingsForm::dirty`) and while `UpdateMachine` is in progress; without edits there is no bar. On
top is the line `divider::horizontal::default`, under it a `Container::Primary` with a `space_s`
padding on top and bottom and `space_m` on the sides: on the left the text, on the right `cancel`
("Скасувати") and `apply` ("Застосувати", suggested). `cancel` returns the fields to the machine
(`SettingsForm::reset`); `apply` is available when the fields pass `SettingsForm::changes` and
something differs. The answer of `UpdateMachine` carries the machine (`Message::SettingsApplied`)
and goes to its form alone: a form of another machine selected meanwhile keeps its fields. A file
chosen for a drive, a disk or a folder of the form (`Message::SettingsIso`, `Message::ImageChosen`, `Message::FolderChosen`) likewise
goes to the form of the machine it was chosen for, while that form is open. The text is the refusal of `changes` from the table below, otherwise
`settings-unsaved` "Є незбережені зміни.". `changes` sends only what differs from the machine and
refuses (`Invalid`):

| `Invalid` | When | Bar text |
|---|---|---|
| `Number` | memory, processors or the field "Диск, ГБ" is not an integer greater than zero | `settings-unsaved`, `apply` unavailable |
| `Shrink` | the machine disk is smaller than the current one | `settings-disk-shrink`: "Диск можна лише збільшити." |
| `Storage` | `storage::check` rejects the disks and drives | `settings-storage-bad`: "Перевірте диски й приводи: шину, лише читання або кількість пристроїв на контролері." |
| `Boot` | the machine boots from nothing | `settings-boot-bad`: "Виберіть хоча б один пристрій, з якого машина завантажується." |
| `Group` | the group name does not pass `group::normalize` | `settings-group-bad`: "Назва групи містить керівний символ або довша за 64 символи." |
| `Conflict` | `Hardware::conflict`: UEFI with an IDE disk | `conflict-uefi-ide` |
| `Network` | a network field gives no value (the port is not a number, the MAC is not an address) or `Network::check` rejects the network | `settings-network-bad`: "Перевірте мережу: адресу NAT, порти, назву мережі, тунель або MAC-адресу." |
| `Folder` | `folder::check` rejects the shared folders | `settings-folder-bad`: "Назва спільної папки: літери, цифри, "-", "_" і ".", перша - літера або цифра, до 36 байтів (18 літер кирилицею), у кожної папки своя." |

The success of `UpdateMachine` resets the form and re-reads the details: the fields are taken from
the machine again. A refusal of the daemon leaves the fields as they were and shows the dialog
`error-title`. A re-read of the details (a change of list, a change of page) does not overwrite the
form while it is `busy` or `dirty`.

### "Знімки"

`MachineSnapshots` with the machine's details, which tell whether it can have a snapshot taken;
until both answers, `loading`. `SnapshotsChanged` of the selected machine reads the snapshots again.
What the page says is `qvirt_ui::snapshots::Page`, in a scroll with a `space_m` padding on all sides:

- a row with a line of text and at its right end the button `snapshot-take` "Створити знімок". The
  line says why no snapshot can be taken (`snapshot-no-board`, `snapshot-no-disk` with the disk's
  number, file and format), and while a request of this window about the snapshots is in progress,
  what is being done (`Request::progress`);
- `snapshot-unfinished` in the warning color, when going back did not finish;
- a panel with a row per snapshot, the newest on top, or `snapshots-empty` "Знімків ще немає". Under
  the name (`settings::item::builder` with a description) stand the time in the user's zone, the
  memory - `snapshot-memory` "24.12.2026 14:31, з памʼяттю 1,2 ГБ" or `snapshot-off` "..., машина
  вимкнена" - and `snapshot-current` "Поточний стан іде від цього знімка" for the one the machine
  goes on from. At the end of the row are `snapshot-restore` "Повернутися" and the icon `delete`.

The buttons are gray while a call on a machine is in progress; `snapshot-take` also when the page
says why, the delete icon for the snapshot a going back to which did not finish. Each opens a
question (`qvirt_ui::snapshots::Question`, `App::view_snapshot_question`), a dialog with `cancel`:

| Question | Text | Control | Button |
|---|---|---|---|
| `snapshot-take-title` "Новий знімок" | of a running machine, that it stops while its memory is written (`snapshot-take-body`) | the name, filled in with `snapshot-name` "Знімок N" of a free N and selected; under it `snapshot-name-taken` or `snapshot-name-long` | `create`, gray for a name that will not do; Enter in the field does the same |
| `snapshot-restore-title` "Повернутися до знімка ...?" | that the disks, the settings and the memory become the snapshot's and the USB devices stay the present ones; that the present state will be lost (`snapshot-restore-lost`), unless the checkbox is on; of a machine with QEMU, that it restarts from the snapshot or stays off | the checkbox `snapshot-restore-first` "Спершу зробити знімок поточного стану", on; absent for a machine that cannot have a snapshot taken | `snapshot-restore` |
| `snapshot-delete-title` "Видалити знімок ...?" | that the present state and the other snapshots stay | none | `delete`, destructive |

With the checkbox on, `Request::run` calls `CreateSnapshot` with a free name first, and
`RestoreSnapshot` only if that succeeded. Once there is an answer, the form of "Налаштування" and
"Обладнання" is filled anew without the unsaved edits: they were edits of a machine that is no more.
A refusal clears them as well, as a machine that went back and did not start is a refusal too.

### The import dialog

"Імпорт" opens the file chooser (`choose-import-title`) for a VirtualBox machine's settings file
or an appliance, its filter `import-filter` of `qvirt_ui::import::PATTERNS` (`*.vbox`, `*.ova`,
`*.ovf`); the chosen file goes to `InspectImport`, and a refusal is the error dialog of the main
window. The plan opens the dialog "Імпорт машини" (`import-title`) in a window of its own,
`IMPORT_WINDOW` (`WindowType::fixed` 620x680 without the minimize button), one at a time: a second file takes the open
one's place. The fields are `qvirt_ui::import::ImportForm`; the window draws, in a scroll:

| Part | What |
|---|---|
| choices | a `settings::section` titled with the file's name: `field-name` "Назва" and `field-group` "Група" (VirtualBox's to begin with), `import-link` "Підключити диски як є" (a toggler, off; none for an appliance, `ImportForm::can_link`) |
| under it | `import-copy-total` "Копії дисків займуть близько { size }" (what the images take now; for an appliance what `qemu-img measure` reckons the copies take) and `import-link-hint`; with the toggler on the hint alone; for an appliance the size alone |
| summary | a `settings::section` of `ImportForm::lines`: the system, processors, memory, `import-hardware` "Обладнання" (`names::hardware`), each disk with its file, format, bus, size and what its copy takes (`import-disk-copy`) or `import-disk-link`, each CD drive, each card and each shared folder as the Overview words them |
| notes | when there are any: `import-notes` "Що не переноситься" and each note (`qvirt_ui::import::note`) a line |

Under the scroll: "Скасувати" closes the window, `import-confirm` "Імпортувати" sends
`ImportMachine` with `ImportForm::options` - the name, the group, `link` and the plan's sources,
so a settings file that changed since it was inspected is refused. Between the scroll and the
buttons, while the import goes (`ImportForm::start`), stands a bar: a busy one
(`indeterminate_linear`) until the first `ImportProgress` of this file and with `link`, then the
copy's share (`ImportForm::fraction`), and under it `ImportForm::progress_text`:
`import-preparing` "Підготовка імпорту..." or `import-copying` "Копіювання дисків: { percent }%
({ done } з { total })", for an appliance `import-checking` "Перевірка і копіювання дисків: ...". The fields and the button are gray meanwhile, the main window works and
the dialog closes. Otherwise the place holds the daemon's refusal. The answer of `ImportMachine`
carries the dialog's window (`Message::Imported`): a dialog closed or replaced since takes nothing
of it - a success reads the list again, a refusal is the error dialog. On success the window
closes and the list selects the new machine.

### The form and the screen window

The form "Нова віртуальна машина" (`create-title`) is a `WindowType::fixed` window without the
minimize button, one per application, in two modes: basic (`CREATE_WINDOW`, `CREATE_SIZE` 520x500)
and expert (`CREATE_EXPERT_WINDOW`, `CREATE_EXPERT_SIZE` 560x760). The content is in a scroll, at
the bottom a row of buttons. Between them, seen however far the content is scrolled, are the reason
for a gray `create` that the fields do not show themselves (`Form::obstacle`) and under it the
daemon's refusal; each takes the width of the window and wraps, the scroll gives way, and without
them there is no row.

Basic mode:

| Field | uk string | Initial value |
|---|---|---|
| `field-name` | "Назва" | empty |
| `field-image` | "Образ" | `no-iso`; the button `choose-iso` opens a modal file chooser dialog with the title `choose-system-image-title`, the field shows the file name. An ISO 9660 file goes as `iso`, any other as `image` (`Form::set_image`) |
| `field-arch` | "Архітектура" | a dropdown of the architectures that have templates (`qvirt_ui::create::platforms`): "x86-64", `platform-x86-32` "x86 (32-біт)" (the 32-bit editions, `Template::bits32`), "ARM 64" (the ARM templates and the boards); it follows the system, initially "x86-64" |
| `field-os` | "Операційна система" | a dropdown of the templates of the architecture chosen (`Form::os_templates`), in the order of `TEMPLATES`, by their short names (`names::template_short`, without "(32-біт)" and "(ARM 64)"), each row with a 16 px template icon; the initial choice is `FALLBACK` (`linux`, "Інший Linux"). Another architecture takes the system's namesake in it (Debian for Debian), else its generic Linux (`linux`, `linux-arm64`), else its first system (`Form::set_platform`) |
| `field-group` | "Група" | the group of the selected machine; hint `no-group` |

Under the fields are two `text::caption` rows: `template-summary` (the memory, processors and
disk of the template, "{ memory } памʼяті, { N } процесор/процесори/процесорів, диск { size }", the
sizes through `qvirt_ui::units::size`) and the template hardware in one line `names::hardware`. Basic
mode sends neither numbers nor hardware: `CreateOptions` carries `group`, `iso` and `image`, the
rest the daemon takes from the template. A board's template without a system image does not let the
machine be created, the reason is `board-needs-image`; its summary line is the board, "Raspberry Pi 4 Model B, SD, USB, USB Ethernet".

Expert mode adds to the same fields:

| Field | uk string | What |
|---|---|---|
| `field-memory` | "Памʼять, МБ" | text, the number from the template |
| `field-cpus` | "Процесори" | text, the number from the template |
| `field-disk` | "Диск, ГБ" | text, the number from the template |

The seven hardware rows (`Part::ALL` of `qvirt-ui/src/fields.rs`) are drawn by `fields::rows` in
`frontends/wmde/src/fields.rs`; the rows of the "Налаштування" and "Обладнання" pages are taken from
the same place (`fields::item`). In the expert form they are always dropdowns and switches:

| Field | uk string | What |
|---|---|---|
| `field-firmware` | "Прошивка" | a dropdown `Firmware::ALL`: `UEFI`, `UEFI + Secure Boot`, `BIOS` |
| `field-disk-bus` | "Шина диска" | `DiskBus::ALL`: `VirtIO`, `SATA`, `IDE` |
| `field-nic` | "Мережева карта" | `Nic::ALL`: `VirtIO`, `Intel e1000e`, `Intel e1000`, `Realtek 8139`, `AMD PCnet` |
| `field-video` | "Відеокарта" | `Video::ALL`: `VirtIO`, `VGA`, `Cirrus`; under the title `video-fit-hint` "Підгонка розміру екрана під вікно - лише з VirtIO" |
| `field-usb` | "USB" | `Usb::ALL`: `USB 3`, `USB 1.1` |
| `TPM 2.0` | `TPM 2.0` | a switch |
| `field-drivers` | "Диск драйверів virtio-win" | a switch: the drivers drive after the ISO drive |

The hardware names are product names and are not translated (`qvirt-ui/src/names.rs`). Expert
mode sends all numbers and all seven hardware values (`Form::request`).

Choosing a system in the list (`Form::set_template`) puts the numbers and the hardware of the
template into the form fields, including those already changed by hand. Choosing an ISO file with a
known label (`template::detect`) does the same for the system that the label named; an unknown label
leaves the choice as it was.

The mode button is at the left of the row: `expert-mode` ("Експертний режим") in basic mode,
`basic-mode` ("Базовий режим") in expert mode. It changes the window size between `CREATE_SIZE` and
`CREATE_EXPERT_SIZE` (the minimum and maximum of the window are lifted, the size is changed, both
are set equal to the new one). The mode is remembered while QVirt runs (`App::expert_mode`): the
next form opens in it. The form fields are kept between modes.

`create` is available when no call is in progress, the name is not empty after trimming, in expert
mode the three numbers are integers greater than zero, and the hardware does not conflict
(`Form::request`, `Form::conflict`). On a conflict `Conflict::UefiWithIde` the reason is
`conflict-uefi-ide`: "UEFI не працює з диском IDE: такий диск дає старий чипсет i440FX, який
тут завантажується лише з BIOS." The group name is sent as entered, the daemon brings it to one
form. `cancel` closes the window, also while `CreateMachine` goes on, which it does not stop. The
answer carries the form's window (`Message::Created`): a refusal is shown in that form over the buttons, a
success closes it and the list selects the new machine; a form closed since takes nothing of it -
a success reads the list again, a refusal is the error dialog.

The screen window is `CONSOLE_WINDOW` = `WindowType::normal` 1024x800, minimum 320x240, with all
three buttons; the title is the machine name, and a machine renamed while the window is open
gives it the new one and its desktop entry with it (`App::sync_window_names`, on every list read). Under the frame is a status line, in full screen too: at
the left who has the keyboard, `screen-hint-captured` or `screen-hint-click` as under the embedded
screen (`App::keyboard_hint`), at the right the indicators (`App::lights`), the network's with its
menu, with a `space_xxs` padding on top and bottom and `space_xs` on the sides.

Above the frame is the menu bar, `qvirt_ui::screen_menu::ScreenMenu::menus` drawn with
libcosmic's `menu::bar` as overlays in the window (no popups), each item a `MenuAct(Target,
Action)`. Every action goes to the window's machine, which need not be the one selected in the
list, under the main window's rules (gray while a call is under way or in a state that has no such
action):

| Menu | Items |
|---|---|
| `menu-machine` "Машина" | `pause` "Пауза" (running) or `resume` "Продовжити" (paused), `menu-reset` "Скинути" (`Reset`), `save-state`; `shutdown`, `power-off` |
| `menu-view` "Вигляд" | `menu-fullscreen` "На весь екран" (a check; `window::set_mode`), `menu-fit-guest` "Підгонка розміру екрана" (a check, gray where the machine cannot; why is said under "Відеокарта" in Settings, `video-fit-hint`); `menu-attach` "Повернути в головне вікно" (the window closes; its machine is selected first if it was not) |
| `menu-input` "Введення" | `Ctrl+Alt+Del`, `Ctrl+Alt+Backspace`, the folder `Ctrl+Alt+F1...F12`; `Print Screen`, `Alt+Print Screen`: chords sent through the display, pressed in order and let go in the reverse (`Console::chord`) |
| `menu-devices` "Пристрої" | each CD drive but the drivers one, a folder `drive-cd` "Привід CD/DVD" (`device-cd-n` "CD/DVD N" with several) of `iso-choose` "Вибрати образ" and `iso-eject` "Вийняти диск", as the Overview's tools; the image's name is the Overview's, not the menu's; with none the gray `menu-no-drives` "Немає приводів"; then each card's cable, a check `menu-cable` "Кабель мережі" (`menu-cable-n` "Кабель мережі N" with several), sent as every card the window read (`MachineNetworks`) with that one's `link` the other way, in any state; then the folder `device-usb` "USB" (`Devices::menu`), not for a board: a check per device of the host, on for one the machine is given, gray for one another machine or program has and while another one is being connected or no place is left; an input device is a folder with the gray `usb-input-menu` "Хост лишиться без нього" over `usb-give` "Підключити до машини"; without devices the gray `usb-none` |

Every line of the menus is a few words (the test holds them to 26 characters); what a gray line
cannot say goes elsewhere. The name of a USB device is cut to 40 characters, and two alike have
their ports beside their names. A menu is as wide as its longest line and no wider than 400, which
such a name with its port and `usb-name-busy` fits. Its line carries a number made
of the device's port and id (`Action::Usb`), not its place: the list may change under an open menu.

The window reads its machine's storage and details when it opens and on every list read
(`Message::WindowInfo`), for the drives and for `fit_supported`: a virtio video adapter on a
generic machine.

With "Підгонка розміру екрана" on - the machine's `fit_screen`, on unless switched off, which the
window reads with the details and the check writes back (`UpdateMachine`), so every window and
the next opening keep it - the guest's
screen follows the window, the guest taking a new resolution as the window is resized: the frame's
area, as `frame` lays it out (`Console::area`), goes through `guest_size` - the desktop's logical pixels,
not the output's physical ones (the WMDE window multiplies by the application's own zoom,
`core.scale_factor()`, 1 unless `COSMIC_SCALE` says otherwise; the GTK window takes its widget's
size as it is): a guest runs at 100 % and on a HiDPI output would otherwise get a screen too fine
to read; the width down to a multiple of 8, at least 640x480, millimetres of 96 logical pixels to
the inch - and once it has held for half a second on the window's ticks, `Console::fit` sends it
as `Input::ScreenSize`; the same size is not sent twice. Turning it on sends the area as it is. A
Linux guest with `virtio_gpu` takes the size, Windows with two parts of virtio-win, below; a guest
without its driver, the standard VGA and a board keep their mode.

Windows needs the driver `viogpudo` and the service `vgpusrv` ("VioGpu Resolution Service"). The
driver offers the size and the service sets it: with the driver alone Windows stays at the size it
has. The guest tools of the drivers disk install the driver and not the service, whose programs
lie on the same disk beside the driver, in `viogpudo\w10\amd64` for a 64-bit Windows 10. In the
guest, in a command prompt run as administrator, with the drivers disk in `E:`:

```
md C:\viogpu
copy E:\viogpudo\w10\amd64\*.exe C:\viogpu
C:\viogpu\vgpusrv.exe -i
```

The service runs from the directory it was installed in, so not from the disk itself.

Linux's text console takes the mode and not the size: its buffer is made once, when the video
driver loads, and a smaller mode shows the buffer's upper left corner, without the last lines and
the prompt among them; for a window larger than the buffer the guest takes a lower mode of its list
and loses the last lines too. What to ask and when is decided for every window by
`qvirt_ui::screen_size::Follow`, which looks at what the guest shows (`Display::screen`):

- a buffer wider than the screen, by the length of its rows, is a part shown. So is an answer to a
  request that is neither the size asked nor a new width, but has fewer lines than before;
- such a screen that stays for a second is asked back to the size it was whole at, or, never seen
  whole, to the buffer's width in the shape of QEMU's first mode, 1280x800; the window scales the
  picture. Asked back once: the next size of the window is a new request;
- a request of the same width and fewer lines goes out 8 pixels narrower, or a part shown would look
  like a new buffer. Not to a guest that answered two requests with buffers of different widths: it
  makes them anew, and would have black bars at the sides. A mode the guest takes by itself, as when
  it reboots, has it looked at afresh;
- a mode the guest takes by itself, more than five seconds after a request, is left alone, unless
  the rows show a part;
- a screen put back into the main window follows nothing any more, but is still asked back.

A guest that reboots in its open window comes up in the size last asked of it. For a text console
that was asked back this is its whole buffer again, 1280x800: whole, but small in a small window.

On the panel the screen window is a program of the machine's own, with the machine's icon: it
opens with the app id `qvirt_ui::desktop::machine_app_id`
(`fun.wmde.QVirt.Machine.m` and the uuid without hyphens), and right before it opens the window
writes a hidden desktop entry by that id (`qvirt_ui::desktop::write`: `Name` the machine's name,
`Icon` its icon as the theme has it, `names::machine_icon_name`, `Exec=wmde-qvirt`,
`NoDisplay=true`) into `~/.local/share/applications`. WMDE's panel finds a window's icon by its
app id and reads the entries again when it meets an unknown one, so it finds the entry written
just before; a name changed while the window is open writes the entry again, an icon changed
shows the next time it opens. Every
list read removes the entries of machines that are gone (`qvirt_ui::desktop::prune`).

The strings are qvirt-ui's, one set for every graphical frontend:
`qvirt-ui/i18n/{en,uk}/qvirt_ui.ftl`, domain `qvirt_ui` (`qvirt-ui/i18n.toml`). The window calls
`qvirt_ui::fl!`; the macro checks the message ids where it is expanded, so the window keeps an
`i18n.toml` that names the same files and domain. The Fluent isolation marks are turned off
(`set_use_isolating(false)` in `qvirt-ui/src/localize.rs`, after every load of a language, which
turns them on): the machine name is output in the strings without them. Sizes are `qvirt_ui::units`, the WMDE stack's format without ICU: the
numbers stay below 1000, and the decimal sign is the numeric locale's. The number and its unit are
held together by a no-break space (`{"\u00A0"}` in `size-*`), as are the words and the rates of
`disk-rates`, `disk-read` and `disk-write`: the only plain space of `disk-rates` is the one after
its comma.

Desktop entry: `Name=QVirt` in all languages, `GenericName[uk]=Віртуальні машини`,
`Categories=System;Emulator;`, `Keywords` starts with `WMDE;`.
