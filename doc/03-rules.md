# Rules

## Daemon and QEMU

- **Only the daemon talks to QEMU.** Starting QEMU, QMP and the sockets in
  `$XDG_RUNTIME_DIR/qvirt/` are the business of `qvirtd`. A frontend gets everything about a machine
  through the daemon API, and the screen through the socket from `OpenDisplay`; only the QEMU display
  protocol runs over that socket. QMP accepts one connection per machine, and that connection is the
  daemon's.
- **Keys and the mouse go only to a running guest, one call at a time.** `SendKeys`, `Click`,
  `MovePointer`, `Drag`, `Scroll`, `Hold`, `Release` and `ReleaseAll` refuse a paused machine and
  hold its `Turn` for the whole call. Key names go through `keymap::key` alone, and every name of a
  call is checked before the first key is sent.
- **Nothing goes down in a guest past `Input`, and nothing stays down for good.** A press that its
  call does not end is in `Down::held`, and the silence lets go of it. What a client calls by a
  timer is no sign that it works the machine and does not call `Input::heard`. A call that stops the
  guest, or starts it afresh, takes `Shared::let_go` first and holds the guard until the guest
  stands.
- **What the guest gives back is the guest's.** A program's output, a file's contents and the host
  name come from the guest: the daemon bounds them (`MAX_LINE`, `STATUS_MAX_LINE`, 16 MiB a file
  call) and passes them on as data, never as anything it acts on.
- **An x86 machine's command line does not change for ARM.** What an ARM machine has of its own
  (`virt`, `virtio-scsi-pci` and `scsi-cd`, `virtio-gpu-pci`, `usb-kbd`, `tpm-tis-device`) is
  added only where `Hardware::arch` is `aarch64`; the test `a_machine_with_an_iso_under_kvm` and
  the tests of the x86 profiles hold the x86 lists, `an_arm_machine_is_virt_with_its_own_devices`
  the ARM one.
- **The architecture is fixed at creation and comes from the template.** It is the machine's
  `arch` in `machine.toml` and `Hardware::arch` in memory; no request changes it. KVM serves only a
  guest of the host's own architecture, any other runs under TCG.
- **What the guest agent does for a machine is not hardware.** `[agent]` (`sync_time`,
  `shutdown`) changes in every state, takes no `needs_stopped` and does not touch the QEMU
  command line; a machine with both on writes no table.
- **Screen, input and guest agent calls do not take the machine lock** (`Shared::hold`): they
  neither start, save, change nor delete a machine.
- **A machine runs while the daemon holds its QMP.** A dropped connection is a shutdown of the
  machine and `StateChanged` with `stopped`.
- **One request that changes a machine at a time.** `Start`, `SaveState`, `Resume`, `Reset`,
  `UpdateMachine`, `DiscardState`, `DeleteMachine`, `CreateSnapshot`, `RestoreSnapshot` and
  `DeleteSnapshot` hold the machine lock (`Shared::hold`); a second such call to the same machine
  gets a refusal and does not wait. A new method that starts, saves, changes or deletes a machine
  takes this lock.
- **An active QEMU unit is neither started a second time nor left without an owner.** `Start` takes
  over the QEMU whose unit is active; whatever is done to a stopped machine refuses when such a unit
  exists (`Shared::not_running_unheld`). The machine sockets are removed only when the unit is
  inactive, after all the checks; a QEMU unit that `Start` did not start is not stopped by it.
- **The machine directory is named by its uuid.** A `machine.toml` with a different `uuid` is not a
  machine (`Dirs::load`).
- **The saved state goes away before the guest runs.** `Start` deletes `state.sav` before `cont`,
  and a state that was not deleted does not let the guest run. `attach` deletes `state.sav` next to a
  running guest, and `Resume` deletes it before `cont` next to a paused guest.
- **A failure of `UpdateMachine` after the checks rolls back what was done** (`Undo`): `machine.toml`
  is not written, and neither a new image nor a change in the running QEMU stays without it. A new
  `Manager::apply` step records in `Undo` how to cancel it.
- **Every QMP command has a time limit** (`COMMAND_TIMEOUT`), and the greeting has its own
  (`GREETING_TIMEOUT`): a hung QEMU does not hold a call or the daemon locks.
- **The QEMU command line is built only in `qemu::args`.** A new device or option is added there;
  the tests `a_machine_with_an_iso_under_kvm` and one per hardware profile
  (`windows_11_gets_secure_boot_a_tpm_and_sata`, `windows_7_boots_bios_with_usb_1`,
  `windows_xp_gets_an_i440fx_machine_with_ide`) compare the `-blockdev` and `-device` lists in full
  and are updated together with it. Because of `-nodefaults`, a device that is not in `qemu::args`
  does not exist for the guest.
- **The machine hardware is written to `[hardware]` and changes only through `UpdateMachine` on a
  stopped machine.** Memory, processors, disks, the number of drives and the hardware do not change
  on a machine that has a QEMU and on `saved`: the saved state finds the same devices that existed
  when it was saved (`allowed`, `only_media_changes`). Images in drives change on a running machine
  too, but not on `saved`. The API and the frontends have no other path to `[hardware]`.
- **A disk only grows, and only in qcow2 and raw.** `UpdateMachine` cannot shrink a disk and refuses;
  an image of another format does not grow (`Format::grows`); the window does not let a value
  smaller than the current one be entered, and an image of that kind has no size field.
- **An image given to a machine as a disk stands on its own.** An image with a backing file, a data
  file or a part of a VMDK outside its own directory is rejected (`image_of`, `image_format`): the
  guest would read a host file that the image header names. The machine disk size is read with the
  format from `machine.toml` (`disk_sizes`), without guessing.
- **A removed disk leaves its image.** The machine's own image stays in the machine directory until
  `DeleteMachine`, an image given to the machine stays where it was; `DeleteMachine` deletes only the
  machine directory.
- **The first devices of each kind keep their old names and places** (`disk`, `cdrom`/`cd`,
  `drivers`/`drivers-medium`, `net0`, the ports `storage::places`): they are how the saved state of a
  machine made before several disks, drives and cards finds its devices, and how `blockdev-change-medium`
  and `eject` find the drive. On a machine with the virtio bus QEMU chooses the place of the first
  port itself, and the places of the other devices are written explicitly.
- **The default boot order is not written.** While a machine has no order of its own, no device has
  a `boot` key, and the command line is the same as before the order was introduced: `bootindex=1` on
  the first disk, `bootindex=2` on the first drive, no `-boot`. An order equal to the default order is
  reduced to it (`boot::Places::set`, `settle`) - in the window, in the command and in the daemon.
- **`UpdateMachine` checks everything before the first write to disk** (`allowed`, the name, the
  ranges, disks, hardware, firmware, `swtpm`, drives, network cards), not along the way. The steps
  shared with `CreateMachine` - `hardware_of`, `find_firmware`, `machine_type_of`, `create_efivars`,
  `create_tpm_state` - live in one place and are not duplicated.
- **A snapshot has its entry before it is in an image and until it is in none** (`unfinished` in
  `snapshots.toml`). What puts a tag into an image writes the entry first; what clears one removes
  the entry last.
- **An image a QEMU has open is asked about and changed through it** (`snapshots::Images`), never by
  `qemu-img`, which would have to be told to ignore the lock. After a state was written the guest
  goes on first (`go_on`), and only then the images are touched.
- **A machine half-way back to a snapshot does nothing but go back** (`Index::settled`). A new method
  that starts it, writes its disks or takes them as they are asks first.
- **A snapshot's saved state is the machine's own file under a second name.** `state.sav` is never
  written in place: a new one is written under another name and renamed.
- **An image a snapshot is in is not deleted with what used it.** `efivars.qcow2` stays with BIOS on,
  a removed disk's image stays as any other.
- **A disabled TPM leaves the `tpm/` directory.** The keys in it belong to the machine; only
  `DeleteMachine` deletes them.
- **Templates and hardware live only in `qvirt-lib`** (`template`, `hardware`). The daemon, the
  command and the window take the numbers and the hardware of a template from there and do not write
  them again; a new template is a `TEMPLATES` entry that passes the test
  `every_template_is_one_a_daemon_can_build`.
- **Impossible hardware is rejected by `Hardware::conflict`.** The daemon refuses `CreateMachine`,
  the window does not let a machine be created. UEFI with an `ide` disk is a conflict: an `ide` disk
  sets the i440FX chipset (`Hardware::chipset`).
- **The machine type is written with a version.** `CreateMachine` expands the chipset alias (`q35`,
  with an `ide` disk `pc`) through `qemu::resolve_alias`, and only the type with a version reaches
  `machine.toml` and the command line. An alias without a version is not written: with it a new QEMU
  changes the guest hardware. A board's type (`raspi3b`, `raspi4b`) is the exception: QEMU gives
  it no versions.
- **A key in `CreateOptions` and in `MachineChanges` that the daemon does not know is rejected.** A
  missing key in `CreateOptions` is taken from the template, in `MachineChanges` it keeps the value
  of the machine; a hardware value that is not in the list is a refusal, not a default.
- **The UEFI variables are a separate copy for every UEFI machine, `efivars.qcow2`, in qcow2 from the
  moment of creation.** The template from the descriptor is converted with `qemu-img convert -O
  qcow2`; neither raw nor the template itself is attached for writing: `savevm` refuses a machine
  that has a writable block device that is not qcow2. A BIOS machine has no `[firmware]` and no such
  file, but for the snapshots kept in it.
- **The firmware is chosen by the QEMU descriptors** (`firmware::find_uefi`), the paths to the OVMF
  files are not written in the code. A descriptor with a requirement from `REQUIREMENTS` does not
  suit an ordinary machine; for a `uefi-secure-boot` machine only a descriptor with `secure-boot`
  suits, none of whose requirements lies outside `SECURE_BOOT`.
- **The TPM is a separate swtpm unit per machine** (`qvirt-<uuid>-tpm.service`), started before QEMU
  and going away together with it (`--terminate`). The `tpm/` directory is created with mode 0700.
- **Each shared folder is a separate virtiofsd unit** (`qvirt-<uuid>-folder-<n>.service`), started
  before QEMU and going away together with it. It runs as the user, never as root, and what the
  guest makes in the folder is the user's own.
- **A machine without shared folders keeps its command line.** Shared memory and the folders'
  devices are there only with folders, and after every other device: a saved state of a machine
  that has none loads as before.
- **A shared folder open for writing trusts the guest with all of it.** What runs in the guest can
  change and delete every file there; a home directory shared so gives it the user's account
  (`.bashrc`, `.ssh`). QVirt shares only what the user names, and nothing by itself.
- **A machine takes nothing that a guest can replace.** No disk, no imported file and no shared
  folder is looked up in a folder a guest writes in, and no such folder holds a disk, a shared
  folder or QVirt's own directories; `swap::through` is the one check, at the change and at every
  start. A new way to give a machine a file of the host asks it first, about the path as the user
  gave it, before any link in it is resolved.
- **An image of a folder a guest writes in is opened by the daemon**, without following a link in
  the folder, and goes to QEMU as a descriptor, never as a path.
- **What the rule does not cover:**
  - a link the guest left in a folder that was taken off the machine or made read-only since: the
    folder is the user's again, and the link in it is followed as any other;
  - a directory from inside the folder mounted elsewhere (`mount --bind`): a path through that
    mount does not show that a guest writes there;
  - the content of an ISO. A guest can rewrite an image that lies in its folder, and a machine
    installed from it gets the system the guest made. An image for another machine belongs in a
    folder no guest writes in, or in a read-only one.
- **A uuid from a call becomes a path only after it is parsed as a UUID** (`Manager::load`).
- **`machine.toml` is written only by `Dirs::save`:** whole, as a new file next to the old one and
  renamed over it. A failed write leaves the previous file. The write happens under the lock
  `Shared::creating` (`CreateMachine`, `ImportMachine`, `UpdateMachine`, `SetGroup`).
- **`~/.qvirt` is readable only by its owner** (mode 0700, `Dirs::prepare`): it holds the disks, the
  memory and the recorded traffic of the guests.
- **Text written by a guest or an image is shown without control characters.** The host name from
  the agent goes through `qga::printable`, the ISO label through `iso::volume_label`; an agent reply
  longer than `MAX_LINE` is rejected.
- **The virtio-win image is downloaded only over HTTPS and checked by size.** The part left from a
  previous download is continued only if the server leads to the same file (`drivers::part_of`).
- **A guest may ignore `Shutdown`.** Without a guest agent, and when the agent refused
  `guest-shutdown`, it is the ACPI power button (`system_powerdown`): a guest without a handler for
  it keeps running. The sure way to stop a machine is `PowerOff` (`quit`), in the command `qvirt
  kill`.
- **`qvirt` depends on `qemu-ui-opengl`, although the screen runs without OpenGL.** The
  `qemu-ui-dbus` module is loaded only next to it and does not pull it in itself; without it QEMU
  answers `Display 'dbus' is not available`, and no machine starts.

## USB devices

- **The helper trusts the caller with a port's name and nothing else.** No path, no name of a device
  or a machine and no option comes from the caller; `Port` is the only way into a path. A new method
  or argument of `fun.wmde.QVirtUsb` is a matter of the system's security and is reviewed apart.
- **Nothing of the device is given before polkit allowed it, and everything is checked again after.**
  A check that is made only before the question does not count.
- **A disk is given only under a claim** (`O_EXCL` on the whole disk, held until the host's driver is
  off). A list of mounts is no answer: it misses swap, LUKS, LVM, md and other namespaces.
- **All unsafe code of the core is in `qvirt-usb/src/usbfs.rs`,** but for the calls in
  `usb::Watch::new` and `usb::Mounts::new` of the daemon, which tokio wants for any descriptor.
- **No device goes to a machine past `Shared::connect_usb`.** QEMU and the kernel take the same device
  for two machines without an error; that lock is what keeps them apart.
- **Without a password only the group `qvirt-usb` gives a device,** which a package makes and leaves
  empty, and only from the active session at the computer. The helper checks all the same for it.
- **The guest's port is always named,** by `guest_ports`, and the number of ports of a controller does
  not change: states saved before would not load.

## Screen and input

- **An optional listener interface is not put into `Interfaces` until the client serves it.**
  `Listener::interfaces` in `qvirt-lib/src/display.rs` returns an empty list. QEMU starts calling an
  interface named there, so it is added to the list only together with an implementation at
  `/org/qemu/Display1/Listener`.
- **The own end of the listener starts to be built before the `RegisterListener` call, not after**
  (`Display::connect`).
- **The right Ctrl is reserved for the window.** It never goes to the guest, from the built-in
  screen or from a screen window: while the guest has the keyboard, pressing it returns the keyboard
  to the host. With Alt+Tab in the guest too it is the one way out by the keyboard.
- **A menu in a window with a screen is drawn in `MenuKeys`**, or the keys pressed while it is open
  go to the guest. Neither the event's status nor the menu's closing tells them.
- **The keyboard leaves the guest only together with releasing the held keys.** Every screen gives
  it up only through `App::release_keyboard`, which calls `Console::release_keys`, and names itself
  there: a call for the built-in screen takes nothing from a screen window. A new path by which the
  keyboard leaves a machine goes through the same: a key released when the pointer is no longer over
  the guest would stay pressed in it.
- **`App::keyboard` and libcosmic navigation change as a pair:** `take_keyboard` sets the screen and
  turns `keyboard_nav` off, `release_keyboard` clears it and turns `keyboard_nav` on. Nothing else
  writes either.
- **The compositor's shortcuts follow `App::keyboard` in `App::update` alone.** Given back anywhere
  else they would stay with the guest on the way that was forgotten, and the desktop without Alt+Tab.
  They are not asked for while Alt or Win is down: Alt+Tab may be passing the window by.
- **The focus coming back is not the user coming back.** The compositor takes it for its own menus
  and for a move of the window. After right Ctrl a screen window gives the guest the keyboard only
  by a click or once it has stopped being the active window.
- **`wmde-qvirt` opens the machine display only for the built-in screen** (`App::sync_screen`). The
  screen window receives an already open `Console` through "Відкріпити" and makes no `OpenDisplay` of
  its own; a machine has at most one screen window.
- **The key table is not edited by hand.** `qvirt-lib/src/keymap_table.rs` is rewritten by the script
  `qvirt-lib/keymap.py` from `data/keymaps.csv` of keycodemapdb; the command is in
  [02-architecture.md](02-architecture.md). The sorting is kept by the test
  `the_table_is_sorted_for_the_search`. The winit names that differ from W3C are reduced in `qnum`,
  not added to the table.

## API and crates

- **The bus name, the object path and the interface name change together in all places:** the
  constants `BUS_NAME`, `OBJECT_PATH`, `INTERFACE` and the attribute `#[zbus::proxy]` in
  `qvirt-lib/src/lib.rs`, the attribute `#[zbus::interface]` in `qvirtd/src/manager.rs`, the files
  `res/fun.wmde.QVirtd.service` and `res/qvirtd.service`. The macros accept only literals; the tests
  `the_proxy_addresses_the_daemon` and `the_daemon_serves_the_interface_its_clients_call` compare the
  literals with the constants.
- **An interface that has reached the public repository is not changed incompatibly.** A new version
  of such an interface is a new number in the name (`Manager2`), the previous one stays as it is. The
  number in the interface name is its version (`qvirt_lib::INTERFACE`).
- **A group is one level: a name, not a path.** `/` in a name is an ordinary character, there are no
  nested groups.
- **The shape of a group name is set only by `group::normalize`, the order of the list only by
  `group::arrange`.** The daemon passes a name from a call through `normalize` (`CreateMachine`,
  `SetGroup`, `UpdateMachine`) and writes only the result to `machine.toml`. The window compares and
  sends the name from the "Група" field in "Налаштування" only in the `normalize` form
  (`SettingsForm::changes`) and builds the list and the choice of the first machine by `arrange`.
  Neither the daemon nor the frontends write their own trimming, validation or sorting of groups.
- **`SetGroup` with the same group writes nothing and sends no signal.**
- **The window sends to `UpdateMachine` only what differs from the machine**
  (`SettingsForm::changes`); a field that the machine state does not allow to change is shown as
  text, not as a disabled input. The hardware fields of the "Налаштування" page and of the expert
  form are drawn by one `fields::rows`.
- **Frontends in Rust take the proxy, the API types, `describe`, the templates, the hardware, the
  shape of the group name, the list order, the display client, the frame and the key table from
  `qvirt-lib`** and do not declare them themselves. `qvirt-lib` depends neither on a toolkit nor on
  the daemon; the display client is behind the feature `display`, the daemon and the command are
  built without it.
- **There is one version:** `[workspace.package].version` of the root `Cargo.toml`, the core members
  take it through `version.workspace = true`. It equals the pkgver prefix; `version_check` in the
  WMDE `tools/build-packages.sh` compares it. `version` in `frontends/wmde/Cargo.toml` changes
  together with it; the build that the window shows is given by `qvirt_lib::BUILD` of the core.
- **The core does not depend on libcosmic.** The graph of the root workspace has neither libcosmic
  nor iced: it is built without WMDE and without access to `Lin-WMDE`.
- **The window for WMDE is a separate workspace and is built only with the libcosmic override.** In
  the manifest libcosmic is the git `Lin-WMDE/libcosmic`, branch `wmde`; this branch takes the
  settings daemon bindings by paths next to itself, and a git checkout does not build it. `just
  patch-libcosmic` writes the table `[patch."https://github.com/Lin-WMDE/libcosmic"]` pointing to the
  path `QVIRT_LIBCOSMIC_PATH` for all crates of this source (`libcosmic`, `cosmic-config`,
  `cosmic-config-derive`, `cosmic-theme`, `iced` and `iced_*`), and every cargo run for the window
  receives it through `--config`. A crate of this source that is not in the table would come from
  git; without the variable the window recipes refuse. A standalone build of the window outside WMDE
  is not provided.
- **The libcosmic feature set in `frontends/wmde/Cargo.toml` matches `wmde-archiver`.** Then the
  toolkit built for the archiver in the shared cache is reused.

## Packages and window

- **Every GUI change goes to all graphical frontends.** A new setting, page, switch or action
  is made in the WMDE window (`frontends/wmde`) and in `qvirt-gtk` (`frontends/gtk`) alike; a
  frontend does not get ahead of the other.
- **What the graphical frontends share and no toolkit draws is `qvirt-ui`'s.** The interface
  text (`qvirt-ui/i18n`), the names, the sizes, the lines of the Overview and the Hardware list,
  the forms of the New dialog and of Settings and their checks, the sections and the
  lights under a screen live there and nowhere else; a frontend draws them. A string or a rule a frontend
  needs that the other would need too goes into `qvirt-ui`, not into the frontend.
- **The GTK window follows the WMDE window in layout and features.** `qvirt-gtk` has the WMDE
  window's sections, panels, rows and actions in the same places and does what it does; where
  GTK has no like widget, it takes the nearest one and keeps the place and the behaviour.
- **`wmde-qvirt` depends on `qvirt` of the same version** (`qvirt=$pkgver-$pkgrel`).
- **`qvirt` depends on `swtpm`:** a machine with a TPM, and the Windows 11 template is one, does not
  start without it. `tools/verify-packages.sh` checks the dependency.
- **`qvirt` depends on `virtiofsd`:** a machine with a shared folder does not start without it.
- **Only the WMDE frontend carries the prefix `wmde-`.** The daemon and the command are the package
  `qvirt`, a frontend for another environment is the package `qvirt-<toolkit>`.
- **The application name `QVirt` is not translated:** `Name` and `Name[uk]` are the same, `GenericName`
  is translated into Ukrainian.
- **The rows of the machine list are drawn by the stack's shared module `cosmic::wmde_sidebar`**
  (`entry_with_detail`, `header`, `rule`) (`src/wmde_sidebar.rs` of libcosmic WMDE), the same one as
  the Files sidebar and the file chooser dialog. QVirt has no row or divider helpers of its own;
  what is missing is added to the shared module.
- **The load graphs are drawn by the stack's shared module `cosmic::wmde_graph`**
  (`src/wmde_graph.rs` of libcosmic WMDE), the same one as in the system monitor applet and the task
  manager. QVirt has no graph widget of its own; what is missing is added to the shared module.
- **Every window opens with `APP_ID`** (`WindowType::settings(APP_ID)`): without it the window is
  not grouped with the main one and does not find the desktop entry and the icon. The one exception
  is the screen window, a program of its machine's own on the panel: it opens with
  `qvirt_ui::desktop::machine_app_id` and the desktop entry written for it.
- **The title of a secondary window is set immediately on opening** (`set_window_title` after
  `window::open`): the compositor reads it once, when the window opens.
