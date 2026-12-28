# Build and verification

## Build

One PKGBUILD yields all four packages: `pkgbase=wmde-qvirt`, `pkgname=('qvirt' 'wmde-qvirt' 'qvirt-gtk' 'qvirt-web')`,
source `git+https://github.com/Lin-WMDE/qvirt.git#branch=master`. `build()` runs `just build-core`,
`just build-gtk` and `just build-web` with `-C target-cpu=x86-64` at the end of `RUSTFLAGS`, so `qvirt`,
`qvirt-gtk` and `qvirt-web` run on any x86_64 processor, and `just build-window` with `x86-64-v3`, the level of WMDE: `wmde-qvirt`
needs AVX2. `check()` runs `just test` and `just test-web` with the core's level, in the debug profile, apart from what the
packages take. The packages are built by the WMDE build: it substitutes the local
QVirt tree and sets `QVIRT_LIBCOSMIC_PATH` to its own libcosmic. The GTK window needs GTK 4,
`gtk4` in `makedepends` and in the WMDE build image; QVirt in a browser needs `pam`.

The version is QVirt's own, not that of the WMDE stack:
`<major>.<minor>.<release>.<commits since tag pre-<version>>.g<hash>`. The prefix in `pkgver()`
equals the version in the root `Cargo.toml`. The builds before the first release were numbered
1.12.1, so pacman takes 0.1.0 for older than them: over such a build it is installed with
`pacman -U`.

| `just` recipe | What it does |
|---|---|
| `build-debug` | `build-core`, `build-window`, `build-gtk`, then `build-web` |
| `build-release` | the same with `--release`; the default recipe |
| `build-core` | `cargo build -p qvirtd -p qvirt-usb -p qvirt -p qvirt-mcp` |
| `build-window` | `patch-libcosmic`, then `cargo build --manifest-path frontends/wmde/Cargo.toml --config <table>` |
| `build-gtk` | `cargo build --manifest-path frontends/gtk/Cargo.toml` |
| `build-web` | `cargo build --manifest-path frontends/web/Cargo.toml`; needs libpam |
| `test` | `cargo test -p qvirt-lib -p qvirtd -p qvirt-usb -p qvirt -p qvirt-mcp -p qvirt-ui`: without the window, so as not to build the whole toolkit in the debug profile; the Settings form's tests are `qvirt-ui`'s |
| `test-window` | the window built with its tests, libcosmic substituted |
| `test-gtk` | GTK window tests (the frame's fit, the key code, the load graph's scale and points, the width of the Overview's screen in a low room, that every icon it draws is its own) |
| `test-web` | the tests of QVirt in a browser (the sign-in, what the server lets through, the page) |
| `check` | `cargo clippy --workspace --all-targets` of the core, `-W clippy::pedantic` |
| `check-window` | the same for the window, with libcosmic substituted |
| `check-gtk` | the same for the GTK window |
| `check-web` | the same for QVirt in a browser |
| `patch-libcosmic` | without `QVIRT_LIBCOSMIC_PATH` - refusal; otherwise writes `libcosmic-patch.toml` with a `[patch."https://github.com/Lin-WMDE/libcosmic"]` table pointing to that path into the window build directory |
| `install-qvirt` | `qvirtd`, `qvirt`, `qvirt-mcp`, the activation file, the unit, `qvirt-usb` with its system unit, activation, bus and polkit files and its group, the application icon |
| `install-ice` | `wmde-qvirt`, the desktop entry |
| `install-gtk` | `qvirt-gtk`, its desktop entry |
| `install-web` | `qvirt-web`, `qvirt-web-login`, `qvirt-web-session`, their units, user and preset, the PAM stack `pam` names (`arch`, `fedora`, `debian`; `just pam=fedora install-web`), `web.toml` ([08-web.md](08-web.md)) |
| `clean` | `cargo clean` in every workspace |

The build directory is `CARGO_TARGET_DIR`; without it the core uses `target/`, the window
`frontends/wmde/target/`, the GTK window `frontends/gtk/target/` and QVirt in a browser
`frontends/web/target/`.

## Package contents

| Package | Files |
|---|---|
| `qvirt` | `usr/bin/qvirtd`, `usr/bin/qvirt`, `usr/bin/qvirt-mcp`, `usr/share/dbus-1/services/fun.wmde.QVirtd.service`, `usr/lib/systemd/user/qvirtd.service`, `usr/lib/qvirt/qvirt-usb`, `usr/lib/systemd/system/qvirt-usb.service`, `usr/share/dbus-1/system-services/fun.wmde.QVirtUsb.service`, `usr/share/dbus-1/system.d/fun.wmde.QVirtUsb.conf`, `usr/share/polkit-1/actions/fun.wmde.QVirt.policy`, `usr/share/polkit-1/rules.d/fun.wmde.QVirt.rules`, `usr/lib/sysusers.d/qvirt-usb.conf`, `usr/share/icons/hicolor/scalable/apps/fun.wmde.QVirt.svg`, `distributor-logo-alpine.svg`, `distributor-logo-armbian.svg` and `tux.svg` beside it |
| `wmde-qvirt` | `usr/bin/wmde-qvirt`, `usr/share/applications/fun.wmde.QVirt.desktop` |
| `qvirt-gtk` | `usr/bin/qvirt-gtk`, `usr/share/applications/fun.wmde.QVirt.Gtk.desktop` |
| `qvirt-web` | `usr/bin/qvirt-web`, `usr/lib/qvirt/qvirt-web-login`, `usr/lib/qvirt/qvirt-web-session`, in `usr/lib/systemd/system` `qvirt-web.service`, `qvirt-web-login.socket` and `qvirt-web-login@.service`, in `usr/lib/systemd/user` `qvirt-web-session.service`, `qvirt-web-mcp.service` and its link in `default.target.wants`, `usr/lib/systemd/system-preset/80-qvirt-web.preset`, `usr/lib/sysusers.d/qvirt-web.conf`; `etc/pam.d/qvirt-web` and `etc/qvirt/web.toml`, both in `backup`; the scripts of `qvirt-web.install` |

The application icon is `qvirt`'s: every graphical frontend wears it and depends on `qvirt`, and a
file has one package.

| Package | Dependencies |
|---|---|
| `qvirt` | `glibc`, `gcc-libs`, `dbus`, `systemd`, `qemu-system-x86`, `qemu-img`, `qemu-ui-dbus`, `qemu-ui-opengl`, `qemu-hw-display-virtio-vga`, `qemu-hw-display-virtio-gpu`, `edk2-ovmf`, `swtpm`, `virtiofsd`, `curl`, `xz`, `polkit`, `qemu-hw-usb-host`; for ARM machines `qemu-system-aarch64`, `edk2-aarch64`, `qemu-hw-display-virtio-gpu-pci` |
| `wmde-qvirt` | `qvirt=$pkgver-$pkgrel`, `glibc`, `gcc-libs`, `noto-fonts`, `wayland`; optional `wmde-icons-base` |
| `qvirt-gtk` | `qvirt=$pkgver-$pkgrel`, `glibc`, `gcc-libs`, `glib2`, `gtk4` |
| `qvirt-web` | `qvirt=$pkgver-$pkgrel`, `glibc`, `gcc-libs`, `pam`, `systemd` |

WMDE `tools/verify-packages.sh`, section `qvirt, wmde-qvirt`, checks:

- the files of both packages from the table above;
- `SystemdService=qvirtd.service` in the activation file and `BusName=fun.wmde.QVirtd` in the unit;
- the dependencies of `qvirt` from the table above, all but `glibc`, `gcc-libs`, `dbus` and `systemd`;
- the dependency of `wmde-qvirt` on `qvirt=`.

Its section `qvirt-gtk` checks the files of `qvirt-gtk` and its dependencies on `qvirt=` and `gtk4`,
and that the icon `fun.wmde.QVirt.svg` is in exactly one of the three packages. Its section `qvirt-web` checks
the files, the dependencies on `qvirt=` and `pam`, and that the package enables its service.

The line `wmde-qvirt|fun.wmde.QVirt|QVirt|QVirt` in the application-names check verifies `Name` and
`Name[uk]` of the desktop entry, the absence of the brand in the names, and `WMDE;` in `Keywords`.

## Packages for Fedora and Ubuntu

`packaging/` builds `qvirt`, `qvirt-gtk` and `qvirt-web` as rpm and deb, in containers of the distributions, out of a
clean `git archive` of a commit. `wmde-qvirt` is not among them.

| Command, in `packaging/` | What it does |
|---|---|
| `make rpm`, `make deb` | build with the distribution's own Rust, `just test` and `just test-web`, pack; the packages come to `target/packages/fedora` and `target/packages/ubuntu` |
| `make check-rpm`, `make check-deb` | install them in fresh containers, Fedora 45, Ubuntu 26.04 and 26.10, and check what QVirt needs of the system, and that `qvirt-web` is enabled and answers (`check.sh`) |
| `make version` | the version the packages get, the same as in the Arch package; it needs the tag `pre-<version>` |

The dependencies of the rpm are in `qvirt.spec`, those of the deb in `build.sh`. What the installation of
`qvirt-web` starts and its removal stops is in the scriptlets of `qvirt.spec`, in `packaging/deb/` and, for
Arch, in `qvirt-web.install` ([08-web.md](08-web.md), "The package"). A change of the
package contents above goes there too.

The workflow `.github/workflows/packages.yml` runs the same commands on GitHub:

- the tag `<version>` makes a draft of the release with the six packages, the text of
  `packaging/notes/<version>.md` and the checksums (`packaging/notes.sh`). `{qvirt-gtk.rpm}` in that text
  becomes the name of the package's file; a package it names and the release lacks stops the draft. Without the file, or with
  another version in `Cargo.toml`, it stops before the build. A person publishes the draft;
- a branch `release-*`, or a run by hand, does the same but for the draft: the packages stay as files of
  the run, the text is in its log. The notes have to be there for it too.

The steps of a release: the version in the root `Cargo.toml` and in `PKGBUILD`, the notes, then the tag. The
tag `pre-<version>` has to be on GitHub before it.

## Tests

The tests need neither the bus nor QEMU; the switch test binds sockets in a temporary directory,
`a_new_disk_takes_a_free_name` writes a file into a temporary directory. The tests of
`qvirtd/src/snapshots.rs` make their images with `qemu-img` and `qemu-io`, and those of a running
machine have them held by `qemu-storage-daemon`, the test answering for the guest; those of
`qvirtd/src/manager.rs` on images need `qemu-img`, one `xz`, and the one of whole imports asks
`qemu-system-x86_64` for its machine types; on a host
without these programs they pass with the line `skipped`. What the graphical frontends share is `qvirt-ui`, a crate of the core's workspace without a toolkit: `just test` and
the package's `check()` run its tests (the Settings form, the hardware rows, sizes, the lights
under a screen). `just test-window` runs the WMDE window's own (`frontends/wmde/src/menu_keys.rs`): the
toolkit's menus in memory, without a screen. `just test-gtk` runs the GTK
window's own (`frontends/gtk/src/screen.rs`, `frontends/gtk/src/graph.rs`, `frontends/gtk/src/columns.rs`, `frontends/gtk/src/icons.rs`).

| Test | Where | What it holds |
|---|---|---|
| `processor_share_is_of_all_processors` | `qvirt-lib/src/stats.rs` | the processor share is of all processors of the machine |
| `no_more_is_used_than_the_machine_was_given` | `qvirt-lib/src/stats.rs` | the processor and memory shares are clamped to 1, the memory held to the machine's; less than that stays as it is |
| `disk_rates_are_per_second` | `qvirt-lib/src/stats.rs` | disk rates are bytes per second |
| `no_time_or_a_restart_gives_nothing` | `qvirt-lib/src/stats.rs` | with no elapsed time, or with a counter that went backwards, there is no load |
| `the_proxy_addresses_the_daemon` | `qvirt-lib/src/lib.rs` | the proxy attributes equal `BUS_NAME`, `OBJECT_PATH`, `INTERFACE` |
| `a_daemon_of_another_build_reads_as_outdated` | `qvirt-lib/src/lib.rs` | `describe` gives `OUTDATED` on `UnknownMethod` and on `SignatureMismatch`, an ordinary refusal - with its own text |
| `states_cross_the_bus_as_their_names` | `qvirt-lib/src/lib.rs` | `State::parse` inverts `State::as_str` for all four states, a foreign string gives `None` |
| `a_guest_program_s_status_crosses_the_bus_as_documented` | `qvirt-lib/src/lib.rs` | the signature of `GuestExecStatus` is `(bxxayaybb)` |
| `drivers_states_cross_the_bus_as_their_names` | `qvirt-lib/src/lib.rs` | `DriversState::parse` inverts `as_str` for all four image states, a foreign string gives `None` |
| `only_running_and_paused_machines_have_a_qemu` | `qvirt-lib/src/lib.rs` | `State::alive` is true for `Running` and `Paused`, false for `Stopped` and `Saved` |
| `names_are_trimmed` | `qvirt-lib/src/group.rs` | `normalize` trims the name at the edges, leaves `/`, spaces give an empty name |
| `bad_names_are_refused` | `qvirt-lib/src/group.rs` | a control character gives `Control`, a name of 65 characters gives `TooLong`, one of 64 passes |
| `machines_without_a_group_come_first_then_groups_by_name` | `qvirt-lib/src/group.rs` | `arrange`: machines without a group first, then groups by name, inside a group the input order |
| `no_empty_first_group_when_every_machine_has_one` | `qvirt-lib/src/group.rs` | with no machines outside a group there is no empty first pair; `"Сервери"` and `" Сервери "` are one group |
| `the_table_is_sorted_for_the_search` | `qvirt-lib/src/keymap.rs` | `TABLE` is strictly sorted by name |
| `plain_keys_keep_their_set_1_code` | `qvirt-lib/src/keymap.rs` | keys without the `0xE0` prefix keep their own set 1 code |
| `prefixed_keys_carry_the_high_bit` | `qvirt-lib/src/keymap.rs` | keys with the `0xE0` prefix carry the high bit |
| `winit_names_for_the_meta_keys` | `qvirt-lib/src/keymap.rs` | `SuperLeft` and `SuperRight` give the numbers of `MetaLeft` and `MetaRight` |
| `unknown_keys_have_no_number` | `qvirt-lib/src/keymap.rs` | an unknown name gives `None` |
| `linux_key_codes_give_the_same_numbers_as_names` | `qvirt-lib/src/keymap.rs` | `qnum_of_evdev`: `KEY_A` 30 is `0x1e`, `KEY_RIGHTCTRL` 97 `0x9d`, `KEY_LEFTMETA` 125 `0xdb`, `KEY_KPENTER` 96 the number of `NumpadEnter`; 0 and an unknown code give `None`; `EVDEV_TABLE` is strictly sorted |
| `keys_go_by_their_code_or_a_short_name` | `qvirt-lib/src/keymap.rs` | `key`: a W3C code in any case, `Ctrl`, `AltGr`, `win`, `Esc`, `del`, `Return`, `PgDn`, `f5`, a letter in either case, a digit; `aa` and an unknown name - `None` |
| `a_number_gives_its_key_back` | `qvirt-lib/src/keymap.rs` | `code`: `AltLeft` for `Alt`, `ArrowLeft` for `Left`, for every number of the table a key with that number; `None` for 0 |
| `what_is_held_reads_as_a_list` | `qvirt-lib/src/input.rs` | `HeldInput` as text: the keys, then the buttons with their word; empty when nothing is held |
| `a_chord_names_its_keys` | `qvirt-lib/src/keymap.rs` | `chord`: `Ctrl+Alt+Delete` and ` Shift + F10 ` give their names; `Ctrl++` (an empty key) and `Ctrl+Hyper` (no such key) are errors naming the part |
| `text_types_on_a_us_layout` | `qvirt-lib/src/keymap.rs` | `text_chords`: a capital and `!` with `ShiftLeft`, a line feed is `Enter`, `ї` is an error; every printable ASCII character has a key, and every key is in the table |
| `scanout_turns_rows_with_padding_into_rgba` | `qvirt-lib/src/framebuffer.rs` | `scanout` removes the row alignment and gives RGBA; the rows' length gives the buffer's width |
| `update_draws_only_its_rectangle` | `qvirt-lib/src/framebuffer.rs` | `update` does not touch pixels outside the rectangle |
| `update_outside_the_frame_is_refused` | `qvirt-lib/src/framebuffer.rs` | a rectangle beyond the frame and a negative coordinate give `OutOfFrame` |
| `other_formats_and_short_data_are_refused` | `qvirt-lib/src/framebuffer.rs` | a foreign format gives `Format`, too little data gives `Short`, the frame does not change |
| `a_resized_frame_keeps_what_both_sizes_share` | `qvirt-lib/src/framebuffer.rs` | `resize` keeps the part common to both frames, the rest is black, the buffer is as wide as the frame; a row that did not fit is drawn after it |
| `sixteen_and_twenty_four_bit_frames_become_rgba` | `qvirt-lib/src/framebuffer.rs` | `r5g6b5`, `x1r5g5b5` and `r8g8b8` (rows with alignment) give RGBA, the full scale stays full |
| `choices_go_by_their_strings` | `qvirt-lib/src/hardware.rs` | `parse` inverts `as_str` of `Firmware` and `Nic`, a foreign string gives `None` |
| `the_disk_bus_decides_the_chipset` | `qvirt-lib/src/hardware.rs` | a disk on `ide` gives i440FX, anything else q35; UEFI with `ide` gives `Conflict::UefiWithIde`, BIOS with `ide` gives no conflict |
| `a_virtualbox_7_1_windows_machine` | `qvirt-lib/src/vbox.rs` | a Windows 10 machine of VirtualBox 7.1 (`Platform`): name, first group, template, 8192 MiB and 4 processors, UEFI, TPM, local time, Hyper-V by default, USB 3; the NVMe disk first and on SATA, the VDI after it relative to the settings file; an ISO not there an empty drive; five cards: NAT with a TCP forward on every address and a UDP one on 127.0.0.1 and the address `08:00:27:a1:b2:c3`, an internal network `my-lab` on virtio, a bridged one that keeps VirtualBox's device until the host's bridge is found for it and goes on NAT without one, one attached to nothing with its cable out, a host-only one on NAT; the notes; `sources`; `info` |
| `a_virtualbox_6_1_ubuntu_machine` | `qvirt-lib/src/vbox.rs` | an Ubuntu machine of 6.1 (everything in `Hardware`): BIOS, IDE, UTC, `pcnet`, no Hyper-V, an empty drive and no notes |
| `what_cannot_come_is_refused_or_noted` | `qvirt-lib/src/vbox.rs` | UEFI with IDE goes on SATA, noted; a difference image (snapshots), an iSCSI disk, an ARM machine, no machine and no XML are refused; a saved state is noted; four more SATA disks of a BIOS machine move onto IDE's four places, one disk and the drive stay behind, noted `disks 5` and `cd 1`, and the rest passes `storage::check` |
| `shared_folders_come_where_their_directories_are` | `qvirt-lib/src/vbox.rs` | a `.vbox`'s folders with their names made tags, a taken one numbered, read-only without `writable`; a directory not there stays behind, noted; the directories are among `sources`; `resolve_folders` closes and leaves folders with a note before `folders-mount`, which goes with the last of them; `leave_folders` leaves all with one note; ten are cut to `MAX_FOLDERS` |
| `guest_types_name_templates` | `qvirt-lib/src/vbox.rs` | `template_of` for Windows 11, 10 32-bit, 7, XP, Server 2019, Debian 12, Ubuntu 22 LTS, Fedora, openSUSE Leap, Arch, a generic Linux and FreeBSD |
| `import_takes_a_settings_file_and_its_options` | `qvirt-cli/src/main.rs` | `qvirt import FILE --link --name --group --dry-run`; without a file and with an unknown option a usage error; `--link` with an `.ova` refused, an `.OVF` taken |
| `an_archive_s_files_are_found_where_they_are` | `qvirt-lib/src/ova.rs` | a tar of ustar, a GNU long name, a pax path and a directory: three files at their offsets and sizes; a base-256 size; no tar, a file past the end and a damaged header refused |
| `an_appliance_is_named_by_its_extension` | `qvirt-lib/src/ova.rs` | `.OVA` and `.ovf` are appliances, `.vbox` and a name without an extension not |
| `a_manifest_gives_the_sums` | `qvirt-lib/src/ova.rs` | SHA1 and SHA256 lines, with and without spaces, the sum lowercased; MD5, a short sum and a line of no sum refused by the line's number, quoting nothing of it |
| `virtualbox_s_export_reads_as_its_machine` | `qvirt-lib/src/ovf.rs` | Windows XP as VirtualBox exports it: its `vbox:Machine` read, the disk in the archive by its UUID in other case and braces, BIOS, IDE, `pcnet`, the bridged card waiting for the host's bridge, `sources` the archive alone, no notes; a disk of another UUID refused; a shared folder of it stays behind, noted, and is no source |
| `another_program_s_export_reads_from_the_standard_sections` | `qvirt-lib/src/ovf.rs` | Photon OS as `VMware` exports it: the default configuration's processors, memory, UEFI, the two disks of a `VirtualSCSI` controller in their order on SATA, a CD drive, a `VmxNet3` card on "VM Network" as e1000 on NAT and with no MAC in the plan, xHCI, the notes; a card on `None` not noted; the large configuration, `windows9_64Guest` and the CIM number 94 |
| `what_an_appliance_cannot_bring_is_refused` | `qvirt-lib/src/ovf.rs` | a compressed disk, one in chunks, one not there, a qcow2, no disk, several machines, no OVF and no XML refused |
| `a_disk_in_an_archive_is_read_where_it_is` | `qvirtd/src/appliance.rs` | a disk in an archive is a `json:` name of `raw` at its offset and size, a path with quotes escaped |
| `an_appliance_s_files_are_found_and_checked` | `qvirtd/src/appliance.rs` | an `.ova` written by hand: the disk found at its offset, the descriptor's and the disk's sums checked by `sha256sum`, the bytes read told, a changed byte refused, another file by the archive's name not read; an `.ovf` with its files beside it; a file named `../etc/passwd` is none of it; a manifest linked out of the directory is refused and one of no sums named by its line, neither quoting the file |
| `the_screen_window_s_menus_follow_the_machine` | `qvirt-ui/src/screen_menu.rs` | four menus; running: pause, reset and shutdown, no resume; each card's cable after the drives, checked as it is; the drivers drive left out, the other keeps its index and image; paused: resume, no shutdown; busy: the machine's items gray, view and keys not; an adapter that cannot fit: a gray line, no check; `guest_size` rounds and floors; the chords' codes, each known to `qnum` |
| `a_graphical_guest_follows_its_window` | `qvirt-ui/src/screen_size.rs` | a size is asked once the area has held for half a second, once; a part of the old buffer for half a second is not asked back; `again` asks once more; a lower mode long after a request is the guest's own |
| `a_guest_that_makes_new_buffers_gets_the_width_as_it_is` | `qvirt-ui/src/screen_size.rs` | the height made less four times in a row: asked 8 pixels narrower the first time alone; after a mode of the guest's own (a reboot) narrower again, and the console's part is asked back |
| `a_console_that_comes_up_right_after_a_request_is_no_new_buffer` | `qvirt-ui/src/screen_size.rs` | a console whose driver loads within the time of an answer, in the size asked: the next lower size is asked narrower |
| `a_text_console_is_asked_back_to_its_whole_buffer` | `qvirt-ui/src/screen_size.rs` | a buffer of 1280x800 with a smaller window, a larger one (the guest answers 1280x768) and one as wide and lower (asked at 1272): each asked back to 1280x800 after a second, and no more |
| `a_part_that_stays_is_asked_back_once_for_each_size` | `qvirt-ui/src/screen_size.rs` | a buffer never seen whole is asked back in the shape of 1280x800; a guest that does not obey is asked once for each size of the window; none while the window is being resized |
| `a_screen_back_in_the_main_window_is_whole_too` | `qvirt-ui/src/screen_size.rs` | without an area nothing new is asked, and a part shown is asked back |
| `padded_rows_are_no_part` | `qvirt-ui/src/screen_size.rs` | rows padded by less than 8 pixels, and no frame yet: nothing asked |
| `a_machine_s_window_is_a_program_of_its_own` | `qvirt-ui/src/desktop.rs` | the app id of a uuid; the entry's keys, its name escaped; written, rewritten with another icon, pruned once the machine is gone while another program's file stays, removed |
| `an_appliance_s_disks_are_always_copied` | `qvirt-ui/src/import.rs` | an `.ova` cannot link and sends no link with the toggle on, its lines show the copy; its progress line is another than a `.vbox`'s; `PATTERNS` |
| `the_form_sends_what_it_shows_and_the_sources_it_read` | `qvirt-ui/src/import.rs` | the dialog begins with VirtualBox's name and group and a copy; its options carry the plan's sources, none for an empty name; what the copies take; six lines with the disk's file and format, another disk line with `link`; each note worded, one on a folder with both its lines, an unknown code in English; progress taken only while busy and only for its own file, its share and percent, all cleared at the end |
| `a_board_has_its_own_hardware_and_the_clock_alone_changes` | `qvirt-lib/src/hardware.rs` | a board's hardware is `Chipset::Board` with the board's name as alias and its machine type, without a conflict, with the clock changed too; another disk bus, firmware, card, a TPM or `x86_64` give `Conflict::Board`, and so does the bus `sd` on a machine that is no board; `Board::size` of the Pi 4 is 2048 MiB and 4 processors, `virt-11.1` and `pc-q35-11.1` are no board |
| `an_arm_machine_is_virt_with_uefi_and_virtio` | `qvirt-lib/src/hardware.rs` | an `aarch64` machine is `Chipset::Virt` (alias `virt`) and without a conflict on the default hardware; `bios`, `uefi-secure-boot`, a SATA disk, VGA, UHCI, a TPM and Hyper-V each give `Conflict::NotOnArm`; `Arch::parse` knows `aarch64`, not `riscv64` |
| `every_group_has_icons_and_only_logos_have_titles` | `qvirt-lib/src/icons.rs` | every group has icons; only the system logos have a title |
| `every_template_wears_an_icon_of_the_list` | `qvirt-lib/src/icons.rs` | the icon of every template and `FALLBACK` are in `ICONS`, no foreign name |
| `the_icons_qvirt_carries_are_there_and_on_the_list` | `qvirt-lib/src/icons.rs` | every name of `OWN` is in `ICONS` and has its file in `res/icons/hicolor/scalable/apps`; `distributor-logo` is not on the list |
| `every_template_is_one_a_daemon_can_build` | `qvirt-lib/src/template.rs` | template ids do not repeat, none has a conflict, numbers are within the limits of `CreateMachine`; `FALLBACK` and `other` exist |
| `labels_of_linux_media` | `qvirt-lib/src/template.rs` | `detect` by the labels of Arch, Ubuntu, Kubuntu, Mint, Debian, Fedora, openSUSE, Alpine; an unknown label gives `None` |
| `board_templates_are_the_boards_and_images_find_theirs` | `qvirt-lib/src/template.rs` | `rpi5` is the `raspi4b` board with 2048 MiB and 4 processors; a template is of `Family::Board` exactly when it has a board, and its numbers are the board's; `detect_image` gives `rpi4` for Raspberry Pi OS and Ubuntu's `+raspi` image, `armbian-arm64` for Armbian's `Uefi-arm64` image, none for an Armbian board image or another name |
| `labels_of_arm_media_give_arm_templates` | `qvirt-lib/src/template.rs` | labels with `aarch64` or `arm64` of Alpine, Debian, Ubuntu, Fedora and openSUSE give their `-arm64` template, of Arch Linux and of no known system `linux-arm64`; a template is `aarch64` exactly when its id ends with `-arm64` |
| `labels_of_windows_media` | `qvirt-lib/src/template.rs` | `detect` by the labels of Windows 11/10 (32-bit), 8.1, 7, Vista, XP and Server |
| `windows_10_and_later_get_the_drivers_disk` | `qvirt-lib/src/template.rs` | `drivers` is set for Windows 10, 11 and servers from 2016; not for 10 (32-bit), 8.1, 2012 R2, 7, XP, Linux and `other` |
| `the_label_comes_from_the_primary_descriptor` | `qvirt-lib/src/iso.rs` | `volume_label` reads the label from sector 16 without control characters; a non-ISO 9660 file and a short file give `None` |
| `a_machine_of_before_keeps_its_places` | `qvirt-lib/src/storage.rs` | `places`: disk, CD drive and drivers drive are `Sata(0)`, `Sata(1)`, `Sata(2)` on SATA, `Ide(0, 0)`, `Ide(1, 0)`, `Ide(1, 1)` on IDE; a disk on virtio leaves the first port to the CD drive; `Place::properties` on IDE is `,bus=ide.1,unit=1` |
| `a_board_has_its_sd_card_alone` | `qvirt-lib/src/storage.rs` | a board's controller is `sd`, its raw card `disk.img` takes no place and passes; a CD drive, a second disk or no disk are refused with `a board has its SD card, and no other disk and no CD drive`, a qcow2 card too; `sd_size` gives the next power of two, a GiB at least |
| `an_arm_machine_has_its_cd_drives_on_scsi_and_its_disks_on_virtio` | `qvirt-lib/src/storage.rs` | an ARM machine's controller is `virtio`, its CD drives take `Place::Scsi(0)` and on (`,bus=scsi.0,scsi-id=1`), its disks no place; a SATA disk is refused with `an ARM machine takes VirtIO disks only` |
| `more_disks_take_the_places_after_the_cd_drives` | `qvirt-lib/src/storage.rs` | a second disk on SATA takes the place after the CD drive, disks on virtio take no places; four IDE disks and a CD drive do not fit into four IDE places |
| `buses_settle_with_the_chipset` | `qvirt-lib/src/storage.rs` | `settle_buses` when a machine moves from SATA to IDE: the first disk keeps no bus of its own, a disk on SATA moves to IDE and keeps no bus, a disk on virtio stays; `controller` is IDE, `check` passes |
| `what_a_machine_cannot_have_is_refused` | `qvirt-lib/src/storage.rs` | `check` rejects an IDE disk on q35, "read-only" not on virtio, two disks on one file, `file` with `..`, two drivers drives, a drivers drive with an ISO; "read-only" on virtio and one drivers drive pass |
| `disks_cross_the_bus_with_their_values` | `qvirt-lib/src/storage.rs` | `DiskInfo::of`: path, format, bus and `own` for a given VDI image and for the machine's own disk (full path in the machine directory, the machine's bus); `Format::parse`; `grows` for `raw`, not for `vdi` |
| `a_machine_without_places_boots_as_before` | `qvirt-lib/src/boot.rs` | without places: the first disk, then the first CD drive; the drivers drive does not boot; without disks - the CD drive; the place of the CD drive is 2 |
| `an_order_goes_onto_the_devices_as_the_bus_carries_them` | `qvirt-lib/src/boot.rs` | `set_order`: `net1,disk2` gives the second disk place 2 and the card place 1; the default order clears the places; a device the machine has not - `the machine has no cd2` |
| `places_give_the_order_and_back` | `qvirt-lib/src/boot.rs` | `set` and `order` through each other; the default order has no places; a device that does not exist is absent from the places too, the places close up; equal places go in the order of the kinds |
| `boot_devices_have_names` | `qvirt-lib/src/boot.rs` | `BootDevice::name` and `parse`: `disk1`, `cd2`, `net8`; `disk0` and a foreign kind do not parse |
| `a_machine_survives_its_file` | `qvirtd/src/machine.rs` | `machine.toml` is written and read back, with and without an ISO |
| `a_group_is_written_only_when_there_is_one` | `qvirtd/src/machine.rs` | an empty group is absent from `machine.toml`, a non-empty one is written and read back |
| `a_bios_machine_from_a_template_survives_its_file` | `qvirtd/src/machine.rs` | a machine of the `windowsxp` template: `os` and `[hardware]` are written and read, a BIOS machine has no `[firmware]` |
| `the_file_reads_as_written_by_hand` | `qvirtd/src/machine.rs` | a file written by hand, without `group`, `iso`, `os`, `disk`, `cd` and `[hardware]`, reads with default hardware, one `disk.qcow2` and one empty CD drive |
| `the_arch_of_the_file_is_the_hardware_s` | `qvirtd/src/machine.rs` | an `aarch64` machine writes `arch = "aarch64"` and no `arch` in `[hardware]`, and reads back with `Hardware::arch` = `Aarch64`; `riscv64` is refused with `unknown arch 'riscv64'`; a Pi 4 machine writes `machine = "raspi4b"`, `disk_bus = "sd"`, its card and no CD drive, and reads back with its board |
| `config_txt_names_what_the_firmware_loads` | `qvirtd/src/raspi.rs` | Raspberry Pi OS's `config.txt` gives `kernel8.img` with `auto_initramfs`, Ubuntu's `vmlinuz` with `initrd.img`; sections of another model and `[gpio4=1]` until `[all]` are not the board's, `[pi3]` and `[pi4]` are the boards'; an empty file gives the defaults; `initramfs_2712` goes with `kernel_2712.img` |
| `the_start_loads_what_the_card_names` | `qvirtd/src/raspi.rs` | on an SD card made in the test (an MBR and a FAT partition), Raspberry Pi OS's files give the kernel, `initramfs8`, the Pi 3's or the Pi 4's device tree by the board, and the first line of `cmdline.txt` after `FIRMWARE_CMDLINE`; `os_prefix`, an initramfs `config.txt` names and a mainline device tree in `broadcom/` are found; a card with `kernel7.img` alone is refused |
| `the_pi_4_s_usb_is_turned_on` | `qvirtd/src/raspi.rs` | in a device tree made in the test, `/soc/usb@7e980000` with `status = "disabled"` gets `okay` and five NULs, the tree keeping its length; a node that is on, another path and bytes that are no tree change nothing; the Pi 4 turns that node on |
| `a_card_without_a_fat_partition_does_not_start` | `qvirtd/src/raspi.rs` | a card without an MBR is refused with `the SD card has no partition table` |
| `disks_and_cd_drives_survive_their_file` | `qvirtd/src/machine.rs` | a machine with one `disk.qcow2` and one empty CD drive has neither `[[disk]]` nor `[[cd]]`; a given VDI image on SATA and two CD drives (an ISO and a drivers drive) give two `[[disk]]` and two `[[cd]]`; without disks and CD drives - `disk = []` and `cd = []`; everything reads back |
| `a_file_of_before_gets_its_drives` | `qvirtd/src/machine.rs` | a file with `iso` at the root and `[hardware] drivers = true` reads with one `disk.qcow2`, a CD drive with this ISO and a drivers drive after it; with `cd = []` there are no CD drives and `drivers` is false |
| `a_new_disk_takes_a_free_name` | `qvirtd/src/machine.rs` | `new_disk_file` skips the file in the directory (`disk-2.qcow2`) and the machine's disk (`disk-3.qcow2`): `disk-4.qcow2` |
| `names` | `qvirtd/src/machine.rs` | `valid_name`: an empty name, spaces, a line feed, 65 characters are rejected |
| `the_screen_table_is_written_only_when_fitting_is_off` | `qvirtd/src/machine.rs` | fitting on writes no `[screen]`; off writes `[screen]` with `fit = false` and reads back |
| `the_agent_table_holds_only_what_is_off` | `qvirtd/src/machine.rs` | a machine with both agent switches on writes no `[agent]`; `shutdown` off writes `[agent]` with `shutdown = false` alone; both off read back |
| `a_machine_is_the_directory_it_is_in` | `qvirtd/src/machine.rs` | in a temporary directory: a copy of `machine.toml` in a directory with another uuid and in the `backup` directory does not get into `load_all`, `load` refuses the copy, the original reads |
| `the_daemon_serves_the_interface_its_clients_call` | `qvirtd/src/main.rs` | the interface name of the daemon equals `INTERFACE` |
| `what_a_machine_takes_in_each_state` | `qvirtd/src/manager.rs` | `allowed`: `stopped` accepts everything; `running` and `paused` accept the name, icon and `cds`, not the memory, not the disk bus and not `disks`; `saved` accepts the name, icon and `cds` (CD drives are resolved after reading), not the memory and not `disks` |
| `an_image_that_reads_another_file_is_refused` | `qvirtd/src/manager.rs` | `image_of`: a plain qcow2 passes; a backing file and a data file are rejected with the path in the text; for VMDK the part files are returned; a format not from `storage::Format` is rejected |
| `an_icon_off_the_list_gives_way_to_the_template_s` | `qvirtd/src/manager.rs` | `icon_of`: a machine of `alpine`, `armbian-arm64` or `linux` that wears `distributor-logo` shows its template's icon, so does one without an icon; an icon from the list stays; an unknown template gives `computer` |
| `a_screen_dump_tells_the_size_of_the_screen` | `qvirtd/src/manager.rs` | `png_size` reads 1280x800 from a PNG header, a short header and a GIF give nothing |
| `input_is_checked_before_any_goes` | `qvirtd/src/input.rs` | `key_numbers`: `Ctrl+Alt+Delete` and `a` give their numbers; an unknown key, an empty chord and 4097 chords are errors; `chord_time` of three keys is 80 ms; `controls` takes a key and a button and not one for the other; `button`, `wheel` and `drag_time` at their limits |
| `the_end_of_the_daemon_does_not_wait_for_a_machine_that_is_saved` | `qvirtd/src/input.rs` | `let_go_at_end` with one machine that is being saved: the other one's Alt goes up, and it ends in `END_WAIT`; at once with none in the way |
| `a_pixel_is_where_the_screen_shows_it` | `qvirtd/src/input.rs` | `Point::on_screen` puts 0, the middle and the last pixel at 0, 16383 and 32741; a point off the screen is an error with its size |
| `a_held_key_stays_down_through_what_comes_after_it` | `qvirtd/src/input.rs` | what a stand-in for QEMU is given: with Alt held `send-key` is without Alt in Alt+Tab too, a click and the wheel follow; a chord of Alt alone is an error; held again, nothing is sent |
| `what_is_not_held_is_not_let_go_of` | `qvirtd/src/input.rs` | `Release` with one that is not held sends nothing; the last one down goes up first; `ReleaseAll` twice; 17 at once are an error |
| `a_drag_goes_in_steps` | `qvirtd/src/input.rs` | the points of a drag, near each other at both ends, and its time; the pointer led without a button comes from the side, with one held it goes in the steps of a drag; a click and a drag by the held button are errors |
| `who_stops_the_guest_does_not_wait_for_a_drag` | `qvirtd/src/input.rs` | `let_go` in the middle of a long drag lets go of its button and of Alt at once, and the drag ends with an error and no more moves |
| `a_forgotten_key_is_let_go_of` | `qvirtd/src/input.rs` | after `HELD_FOR` of silence, counted from the last input, the last question what is held or another sign; `lapsed` names it once |
| `a_client_takes_only_its_own_keys_along` | `qvirtd/src/input.rs` | `client_left` lets go of what that client pressed, not of what another one or nobody holds; it waits for the request under way and takes its keys too |
| `a_guest_that_stands_is_let_go_of_when_it_goes_on` | `qvirtd/src/input.rs` | a guest that does not run is sent no release until `went_on` |
| `a_unit_is_not_gone_when_systemd_reads_its_configuration_anew` | `qvirtd/src/unit.rs` | `gone` with a stand-in for systemd: `UnitRemoved` of a unit that is there does not end the wait, that of one not there does |
| `a_unit_is_not_gone_while_systemd_does_not_answer` | `qvirtd/src/unit.rs` | `gone`: a systemd that says a unit is removed and then answers with an error for a while does not end the wait; back, it was asked for its signals anew, and the end of the unit is heard of by the signal |
| `a_unit_that_ended_while_systemd_did_not_answer_is_gone` | `qvirtd/src/unit.rs` | `gone`: a unit that ended while systemd did not answer is found gone without a signal |
| `a_dollar_reaches_the_program_as_it_is` | `qvirtd/src/unit.rs` | `exec_argv` doubles every `$` of the argv given to systemd, in a name, a path and before `{` |
| `a_board_s_card_needs_the_room_it_grows_into` | `qvirtd/src/manager.rs` | `sd_room`: a card of 8 GiB passes with 8 GiB free, or 2 free and 6 taken; with 1 taken and 3 free it is refused with how much more it takes and what is free; `free_space` of a directory not made yet measures the file system it would be on |
| `a_file_in_another_machine_s_directory_is_that_machine_s` | `qvirtd/src/manager.rs` | `plan_disks`: a file another machine left out in its directory is refused for a second machine, by its own path and by a way round through `..`, with `... lies in the directory of a, which goes with that machine`; a disk of that machine by a link, and an image in the folder its guest writes in |
| `appliances_and_virtualbox_machines_come_with_their_disks` | `qvirtd/src/manager.rs` | `inspect_import` and `import_machine` of an `.ova`, an `.ovf` and a `.vbox`, the last one with `link` too: the disk's size and what its copy takes, the machine, and the disk's bytes read back; an archive that is refused leaves no machine and no directory |
| `what_is_copied_of_an_archive_is_what_was_checked` | `qvirtd/src/manager.rs` | an archive checked, then replaced by one with a descriptor in the disk's place that names another file: the sizes, the reckoning and the copy are of the first one |
| `a_file_a_disk_of_an_archive_names_is_not_looked_for` | `qvirtd/src/manager.rs` | `inspect_import` of an archive whose disk names another file: one refusal, whether the file is there or not; a disk that does not begin as a VMDK |
| `a_machine_does_not_start_with_a_disk_that_reads_another_file` | `qvirtd/src/manager.rs` | `start_held` on a bus with no systemd: an image given to the machine and replaced by one with a backing file is refused; one that stands alone and a raw disk of the same bytes go on to where the start needs QEMU |
| `an_image_is_unpacked_while_the_disk_has_room` | `qvirtd/src/manager.rs` | `unpack`: 8 MiB of zeros with room for them; with less room, and on a disk that fills meanwhile, it stops and has not written all; a file that is no `.xz` |
| `an_image_is_converted_while_the_disk_has_room` | `qvirtd/src/manager.rs` | `convert`: with room for it the disk is made, with too little free the conversion is ended and names the image; `roomy` counts what the file system has not counted yet |
| `a_program_that_does_not_answer_is_ended` | `qvirtd/src/manager.rs` | `ask`: a program that sleeps is refused after the limit, and its process is gone |
| `qemu_img_is_not_waited_for_without_end` | `qvirtd/src/manager.rs` | `image_format`, `disk_sizes` and `copy_size` of a VMDK whose part is a pipe nobody writes to end by their limits |
| `a_running_machine_changes_only_the_images_in_its_drives` | `qvirtd/src/manager.rs` | `only_media_changes`: another image in a CD drive passes; another number of CD drives and another drivers drive are rejected |
| `the_acl_reads_as_the_helper_reads_it` | `qvirt-lib/src/bridge.rs` | comment lines, blanks and tabs; a `#` after a rule is part of its argument; an include's rules after the file's; a deny wins over an allow in any order, no rule is no, `allow all` and `deny all`; an include loop, an unknown line and an unreadable file are errors; bridge names |
| `a_card_is_offered_the_bridges_qemu_may_join` | `qvirt-ui/src/bridges.rs` | the allowed bridges, the card's own when not among them with why; a Wi-Fi bridge, a bridge gone, no bridge and no helper give a problem, the last two the help; an ACL file that cannot be read offers every bridge with no problem, and a card made bridged takes the first; before the daemon answers the card's own alone |
| `qemu_img_s_progress_reads_as_a_fraction` | `qvirtd/src/manager.rs` | `progress_of`: `(12.50/100%)` with or without spaces is 0.125, 0 and 100 too; an empty line and an error line are none |
| `a_card_on_the_machine_model_follows_it_when_it_changes` | `qvirtd/src/manager.rs` | `follow_machine_model`: a card with the old or the new machine model loses its own model, a card with its own model keeps it |
| `the_agent_switches_go_alone` | `qvirt-ui/src/settings.rs` | either agent switch changed alone gives `MachineChanges` with only `agent_shutdown` or `sync_time`; `reset` leaves the form clean |
| `a_board_has_its_own_devices` | `qvirt-ui/src/settings.rs` | the form of a `raspi4b` machine has the board, its first disk the bus `sd` alone, an Add menu of a network card only, no video and USB devices, and no changes untouched |
| `a_reading_that_says_the_same_reads_the_same` | `qvirt-ui/src/settings.rs` | `reads_as`: the same details, and a disk that takes 64 KiB more on the host, read the same as the form shown; a disk that takes 1 GiB more, another memory size, an ejected ISO and a shared folder `lost` after `shared` do not |
| `an_arm_machine_keeps_its_disks_on_virtio` | `qvirt-ui/src/settings.rs` | the form of an `aarch64` machine offers only VirtIO for the first disk and makes no changes untouched; VGA gives `Invalid::Conflict(NotOnArm)`, the Add menu has no TPM; an x86 machine's first disk takes every bus |
| `only_what_differs_is_sent` | `qvirt-ui/src/settings.rs` | a form without edits gives an empty `MachineChanges`; edits of the name (trimmed), group, icon, memory and image go alone, the image as `cds` with all CD drives; `reset` returns the form |
| `a_disk_does_not_shrink_and_uefi_needs_no_ide` | `qvirt-ui/src/settings.rs` | a disk smaller than the current one gives `Invalid::Shrink`, a larger one gives `disks` with the new size in bytes; IDE on the first disk with UEFI gives `Invalid::Conflict`; a non-number gives `Invalid::Number`, and so do GiB that overflow bytes, which the Hardware list shows as typed |
| `disks_and_drives_come_and_go_in_the_fields` | `qvirt-ui/src/settings.rs` | `addable` - disk, image, CD drive, card, shared folder, TPM; a new disk goes without a file, with 16 GiB on the machine's bus, a given image with a path, without a size, read-only; a CD drive becomes a drivers drive; `bus_choices` of a second disk - virtio and SATA; a first disk on SATA does not take "read-only"; BIOS and IDE on the first disk move a SATA disk to IDE; two IDE disks and three CD drives give `Invalid::Storage`; without disks and CD drives empty `disks` and `cds` go, the machine's bus stays |
| `the_boot_order_goes_with_the_devices` | `qvirt-ui/src/settings.rs` | default rows: the disk and the CD drive boot, the card does not; the card up, the disk cleared - `cds` and `networks` go with places 2 and 1, no `disks`; the default order - nothing changes; no devices at all - `Invalid::Boot` and rows without checkboxes; the first disk removed - the order shifts and is the default again |
| `a_machine_with_an_iso_under_kvm` | `qvirtd/src/qemu.rs` | the whole QEMU command line for default hardware: KVM, firmware, disk, ISO, CD drive `id=cdrom`, devices, guest agent channel, display, QMP, `-pidfile`, no `-incoming` |
| `qvirt_no_kvm_keeps_the_machines_under_tcg` | `qvirtd/src/qemu.rs` | `QVIRT_NO_KVM` unset, empty or `0` lets the daemon use KVM, `1` or any other value does not |
| `a_board_starts_its_card_s_kernel_with_its_own_devices` | `qvirtd/src/qemu.rs` | a `rpi4` machine on a host with KVM: `-machine raspi4b`, `-accel tcg` and no `-cpu`, `-smp 4 -m 2048M`, `-kernel`, `-initrd`, `-dtb` and `-append` from `raspi::Boot`, the card as `-drive if=sd,...,node-name=disk`, and `usb-kbd`, `usb-tablet` and `usb-net` alone: no `-blockdev`, no `-chardev` |
| `a_shared_folder_adds_itself_and_shared_memory_alone` | `qvirtd/src/qemu.rs` | for `linux`, `windows11` and `alpine-arm64`: the command line of a machine without folders has neither `memory-backend` nor `vhost`; with two folders, one with a comma in its path, it gains the memory object, `memory-backend=mem` and a chardev and a device per folder, and nothing else differs; the folders' devices are the last ones |
| `a_folder_is_served_as_the_user_s_own` | `qvirtd/src/folders.rs` | the whole command line of virtiofsd, a comma in the path as it is; `--readonly` for a read-only folder; the `.pid` beside the socket |
| `a_missing_folder_is_named` | `qvirtd/src/folders.rs` | `present`: a directory passes, a missing one is named with the way out, another one for a saved machine; a file is no folder |
| `shared_folders_are_tables_of_their_own` | `qvirtd/src/machine.rs` | a machine without folders writes no `folder`; two folders give two `[[folder]]`, `read_only` only where it is on, and are read back |
| `a_folder_crosses_the_bus_as_documented` | `qvirt-lib/src/folder.rs` | the signature `(ssbs)`; `FolderState::parse` and `as_str` are mutually inverse; `of`, `to_folder`, `state` |
| `a_tag_goes_into_a_command_as_it_is` | `qvirt-lib/src/folder.rs` | `valid_tag`: Cyrillic, digits and 36 bytes pass; a space, a comma, `;`, `$`, `/`, a leading dash or dot, a line break and 37 bytes do not |
| `a_folder_s_name_makes_a_free_tag` | `qvirt-lib/src/folder.rs` | `free_tag`: dashes for what a tag has not, `share` for a name that gives none, a number for a taken one, a long name cut between letters; what it gives passes `valid_tag` |
| `a_machine_s_folders_are_checked` | `qvirt-lib/src/folder.rs` | `check`: one directory under two tags passes; two equal tags, a relative path, a bad tag, nine folders and a folder of a board are rejected |
| `a_linux_guest_mounts_it_by_its_tag` | `qvirt-lib/src/folder.rs` | `mount_command` and `fstab_line` |
| `snapshots_cross_the_bus_as_documented` | `qvirt-lib/src/snapshot.rs` | the signatures `(ssa(sssxt))` and `(a(sssa(ssqq)sqssbbsys)a(ssbs)(a(sssbttby)a(sby)))` |
| `a_snapshot_is_found_by_its_name_and_its_id` | `qvirt-lib/src/snapshot.rs` | `named` and `with_id`, a snapshot called like another one's id among them |
| `a_disk_the_guest_writes_is_qcow2` | `qvirt-lib/src/snapshot.rs` | `obstacle`: a writable raw disk by its index, a read-only one is none, a board, no disks |
| `a_guest_s_folders_cross_the_bus_as_documented` | `qvirt-lib/src/windows.rs` | the signature `(sa(ssb))`; `GuestFoldersState::parse` and `as_str` are mutually inverse; `drive` tells `docs` from `Docs`; `is_windows` believes the guest before the template |
| `a_service_s_name_holds_the_folder_s` | `qvirtd/src/windows.rs` | `service_name` and `tag_of` are mutually inverse in any case and script, ASCII, apart for `Docs` and `docs`; other services are not ours |
| `the_registry_s_answers_are_read` | `qvirtd/src/windows.rs` | `value`, `keys`, `program_of` (a path in quotes and spaces, one with letters lost), `drive_of` |
| `the_guest_s_language_does_not_matter` | `qvirtd/src/windows.rs` | drives and a service's state out of what `fsutil` and `sc` print in another language; `free_letter` |
| `every_folder_becomes_a_drive` | `qvirtd/src/windows.rs` | three folders in a Windows of the test: letters from `Z` down past the user's network drive, the installer in the tools' directory and gone, a second call that changes nothing |
| `a_change_of_the_folders_leaves_the_others_their_letters` | `qvirtd/src/windows.rs` | a folder taken away loses its service, a new one gets a letter, the one that stays keeps its own |
| `a_folder_whose_letter_was_taken_gets_another` | `qvirtd/src/windows.rs` | the letter of a service that does not run went to another drive |
| `a_service_that_runs_without_its_drive_begins_anew` | `qvirtd/src/windows.rs` | a service with no letter in its command line, or running with another one, is stopped, set and started |
| `broken_off_anywhere_it_goes_on_when_done_over` | `qvirtd/src/windows.rs` | the agent lost at each kind of step: the second call ends with every drive, its restart after a failure and no installer left |
| `what_windows_refuses_is_told` | `qvirtd/src/windows.rs` | no guest tools, an installer busy, failed (it goes all the same) or wanting a restart, which is an error only when the drives do not appear |
| `only_the_release_itself_goes_into_a_guest` | `qvirtd/src/winfsp.rs` | the sum of known bytes; a missing file and another one are not the release |
| `folder_edits_go_onto_the_folders_the_machine_has` | `qvirt-cli/src/main.rs` | the options go to the folder just added or to `--folder`; a taken name gets a number; `--remove-folder`; a number that is not there is refused; `qvirt folders` |
| `a_name_looked_up_in_the_folder_is_the_guests` | `qvirt-lib/src/swap.rs` | `through`: a file, a subdirectory and a name not there yet are in the folder, the folder's own directory and what is beside it are not; a folder that is not there holds nothing; a relative path is none |
| `dots_leave_the_folder_only_by_names_that_are_not_in_it` | `qvirt-lib/src/swap.rs` | `share/../safe` is outside, `share/sub/../../safe` is not: `sub` is the guest's |
| `a_link_does_not_hide_the_folder` | `qvirt-lib/src/swap.rs` | absolute, relative and chained links into the folder, a link inside it that leads out, the folder shared by a link's path; a link to itself ends the walk |
| `the_outer_folder_is_found_first` | `qvirt-lib/src/swap.rs` | of a folder inside another one the outer is the answer; `/` holds every path |
| `one_directory_by_two_paths_is_the_same` | `qvirt-lib/src/swap.rs` | `same`; what is not there is not the same as itself |
| `a_disk_comes_from_no_folder_a_guest_writes_in` | `qvirtd/src/guard.rs` | `file` and `machine`: a disk in the folder is refused by the name of the other machine, for a machine that had it before too; with the folder read-only it passes |
| `a_folder_a_guest_can_replace_is_not_shared` | `qvirtd/src/guard.rs` | `folder`: a folder inside one a guest writes in, read-only or not; the outer one for writing while the inner is shared; one folder for two machines passes |
| `what_a_machine_uses_and_qvirts_own_are_not_opened_for_writing` | `qvirtd/src/guard.rs` | `folder`: the directory of a machine's disk, the home, `.qvirt` and what is in it, the runtime directory, also with `.qvirt` a link to another place; read-only all of them pass |
| `a_folder_no_guest_may_write_in_is_imported_read_only` | `qvirtd/src/guard.rs` | `read_import` of a `.vbox`: the home, a folder with the machine's own disk, one with another machine's, now or only in a snapshot of it, one with a CD image behind a link and the outer of two folders come read-only with a note of what is in them; one with nothing in it and the inner of the two come for writing. `machine` passes what comes, the disk copied or linked |
| `a_folder_a_guest_can_replace_is_not_imported` | `qvirtd/src/guard.rs` | the same: a folder in one another machine's guest writes in stays behind, noted, for writing or not; that very folder comes |
| `an_image_of_a_written_folder_is_opened_without_following_the_guest` | `qvirtd/src/guard.rs` | `image`: a file outside is left to QEMU, one in the folder is opened, by the user's link to the folder too; a link to a file, a link to a directory, a `..`, a directory and a FIFO are refused |
| `what_a_snapshot_has_is_not_opened_for_writing_either` | `qvirtd/src/guard.rs` | `folder`: a disk and a shared folder that only a snapshot has keep their directory from being shared for writing; read-only it passes |
| `the_list_reads_as_documented` | `qvirtd/src/snapshots.rs` | `snapshots.toml` as the architecture chapter shows it, written and read |
| `what_goes_on_from_a_deleted_snapshot_goes_on_from_its_parent` | `qvirtd/src/snapshots.rs` | `Index::forget`: two children and `current` move to the parent, to none from the first one |
| `a_snapshot_tells_what_the_machine_has_again_without_its_images` | `qvirtd/src/manager.rs` | `snapshot_info` of a machine whose images are not there: its own disk and a given read-only one with their paths and no sizes, an ISO, the drivers drive, a bridged card, a folder that is `missing` |
| `the_settings_of_a_snapshot_are_its_own_or_an_error` | `qvirtd/src/snapshots.rs` | `settings_of`: the snapshot's settings and not the machine's present ones; an unfinished snapshot, an unknown id and a path in place of one are no such snapshot; a `machine.toml` that is not there or is none is an error |
| `a_machine_goes_back_and_on_from_there` | `qvirtd/src/snapshots.rs` | images of `qemu-img`: a stopped and a saved machine's snapshots, going back to each, a second line from the first; the disks, the UEFI variables, the TPM, the memory and the settings are what they were, the name and the group are not; a deleted one is in no image; `leave` clears the given image only |
| `a_guest_that_runs_stands_for_its_snapshot_and_goes_on` | `qvirtd/src/snapshots.rs` | the QMP commands and their order for a running and a paused guest, each left as it was; `delete` through QEMU, also of one left in `postmigrate`; a read-only disk of it is refused; `restore` has the memory and the disks |
| `a_guest_goes_on_when_its_snapshot_fails_and_nothing_is_left_of_it` | `qvirtd/src/snapshots.rs` | a failure before and after the memory is written: the guest runs or stands as before, no image and no directory has anything of the snapshot; a QEMU with a saved state and one still writing are refused |
| `a_guest_that_sleeps_is_refused_and_sleeps_on` | `qvirtd/src/snapshots.rs` | a guest in S3, and one paused in it: `create` is refused with neither `transaction` nor `migrate` sent, the status is what it was, no entry and no tag |
| `a_guest_does_not_go_back_to_folders_that_are_not_there` | `qvirtd/src/snapshots.rs` | `check` with a shared folder gone: refused by its path for a snapshot with memory, passes for one without |
| `an_image_in_use_is_refused_before_anything_is_done` | `qvirtd/src/snapshots.rs` | with the given image open in `qemu-io`, `create`, `restore`, `delete` and `leave` are refused by its name and change nothing |
| `what_cannot_be_gone_back_to_is_said_before_anything_is_done` | `qvirtd/src/snapshots.rs` | an unknown id, a disk that is another machine's now, one not there, one without the tag; an image where a guest writes; a snapshot whose image is gone is deleted |
| `only_a_machine_of_qcow2_disks_has_snapshots` | `qvirtd/src/snapshots.rs` | a writable raw disk is refused by its number and file, a read-only one is left out; a blank name |
| `the_next_operation_clears_what_one_before_left` | `qvirtd/src/snapshots.rs` | `unfinished` entries, one with a tag in one image of two, are not listed and go with the next `create` |
| `a_machine_half_way_back_goes_back_first` | `qvirtd/src/snapshots.rs` | with `going` set `create` and deleting that snapshot are refused; going back to another one ends it |
| `a_drive_whose_image_is_handed_over_starts_empty_and_the_guest_waits` | `qvirtd/src/qemu.rs` | with `Host::handed` the drive's device is the same without `drive=`, its image is not in the command line, `-S` is; none with `-incoming`; the other drive keeps its image |
| `a_drives_descriptors_are_told_from_another_drives` | `qvirtd/src/qmp.rs` | `fdsets`: the sets by `opaque`, `cdrom` apart from `cdrom1`, one without a name is nobody's |
| `an_arm_machine_is_virt_with_its_own_devices` | `qvirtd/src/qemu.rs` | an `alpine-arm64` machine with TPM: `-machine virt-11.1` with the firmware, `-accel tcg -cpu max`, and the whole device list: `virtio-blk-pci`, `virtio-scsi-pci`, `scsi-cd` on `scsi-id=0`, `virtio-net-pci`, `virtio-gpu-pci`, `qemu-xhci`, `usb-tablet`, `usb-kbd`, `tpm-tis-device`, the agent's channel; without CD drives no `virtio-scsi-pci` |
| `windows_11_gets_secure_boot_a_tpm_and_sata` | `qvirtd/src/qemu.rs` | `smm=on`, `cfi.pflash01 secure=on`, S3 off, Hyper-V flags, `-rtc base=localtime`, SATA, `e1000e`, `VGA`, `tpm-crb` with `-chardev` and `-tpmdev` |
| `the_drivers_drive_takes_the_place_after_the_cd_drive` | `qvirtd/src/qemu.rs` | the `drivers` CD drive with an image on `ide.2` on SATA, on `ide.1,unit=1` on IDE, on `ide.1` on virtio; without a drivers drive there is no image on the command line, even when the file exists |
| `more_disks_and_cd_drives_come_after_the_first` | `qvirtd/src/qemu.rs` | a second CD drive (`cdrom1`, nodes `cd1-file` and `cd1`), a second qcow2 disk (`disk1`) and a given read-only VDI image (`disk2`, driver `vdi`, `read-only=on` on both nodes) come after the first disk and the first CD drive; a machine on virtio leaves the first CD drive without a place and names those of the others, a machine on SATA writes `ide.0`...`ide.3`, a disk on virtio takes no place; without disks and CD drives there is neither `drive=` nor `ide-cd` |
| `a_machine_boots_in_its_own_order` | `qvirtd/src/qemu.rs` | its own order (card, second disk): `-boot strict=on`, `bootindex=1` on the card without `romfile=`, `bootindex=2` on the second disk, the first disk and the CD drive have no `bootindex`; the default order has no `-boot` |
| `windows_7_boots_bios_with_usb_1` | `qvirtd/src/qemu.rs` | without `pflash` and `fw-*`, `e1000`, `piix3-usb-uhci`, without `-tpmdev` |
| `windows_xp_gets_an_i440fx_machine_with_ide` | `qvirtd/src/qemu.rs` | `pc-i440fx-*`, `-cpu host` without Hyper-V, S3 off, disk and ISO with `unit=0`, `rtl8139`, `cirrus-vga`, `piix3-usb-uhci` |
| `hyper_v_needs_kvm` | `qvirtd/src/qemu.rs` | without KVM a Windows machine gets the `max` processor |
| `a_saved_machine_waits_for_its_state` | `qvirtd/src/qemu.rs` | `Host::incoming` gives `-incoming defer` |
| `the_status_says_whether_the_guest_runs` | `qvirtd/src/qmp.rs` | `paused`: the `running` flag from `query-status`; without the flag - not paused |
| `a_qemu_that_quits_is_told_from_one_that_hangs` | `qvirtd/src/qmp.rs` | `quit` of a stand-in for QEMU that answers, that closes the monitor and that does neither: an answer, an error and nothing |
| `a_migration_is_over_when_completed_or_failed` | `qvirtd/src/qmp.rs` | `migration`: `completed`, `failed` and `cancelled` with text, anything else and an empty reply give `Active`; `migrating`: not after the end, and not for a QEMU that never had one |
| `processor_time_is_counted_after_the_name` | `qvirtd/src/proc.rs` | `cpu_ticks` takes `utime + stime` after the last `)`, a short line gives `None` |
| `resident_memory_is_read_in_kib` | `qvirtd/src/proc.rs` | `resident_bytes` converts `VmRSS` from KiB to bytes, without the line - `None` |
| `disk_totals_sum_every_drive` | `qvirtd/src/proc.rs` | `disk_totals` sums all devices, without `stats` - skipped, not an array - zeros |
| `drives_are_told_apart_by_node_name_and_device_id` | `qvirtd/src/proc.rs` | `drive_activity`: a disk by node name, CD drives by `qdev` and with a foreign node name, firmware dropped, order `disk`, `cd`, `drivers`; disks `disk` and `disk2` are summed into `disk`, CD drives `cdrom` and `cdrom1` into `cd`, the node `disk-file` is not counted; an empty CD drive without `stats` gives zeros; not an array gives empty |
| `the_architecture_comes_first_and_lists_its_systems` | `qvirt-ui/src/create.rs` | the architectures are x86-64, x86 (32-bit) and ARM 64; `debian` is x86-64, `windowsxp` 32-bit, `rpi4` ARM 64; a new form is x86-64 with `linux`, its list x86-64 alone; to ARM 64 Debian goes to `debian-arm64` and the list holds "Debian" without "ARM" and `rpi5`; without a namesake `rpi3` goes to `linux` on x86-64, `windows11` to `linux-arm64`; Windows 10 to `windows10-32`, Debian on 32-bit to the first of the list; a system taken by its template, as an image names one, takes its architecture along |
| `a_gray_create_says_why` | `qvirt-ui/src/create.rs` | `obstacle` and `request`: UEFI with IDE in expert mode, a board without an image; none in basic mode, with an image, and for a form that can go |
| `a_machine_s_buses_are_the_first_of_all` | `qvirt-ui/src/fields.rs` | `MACHINE_BUSES` is `DiskBus::ALL` without its last, `sd`, so a position in it is one in `DiskBus::ALL` |
| `every_line_of_the_journal_has_its_priority` | `qvirt-ui/src/log.rs` | an error's line starts with `<3>`, a warning's with `<4>`, both lines of a warning of two, then `<6>` and `<7>`; no colour codes |
| `the_journal_s_stream_is_told_by_device_and_inode` | `qvirt-ui/src/log.rs` | `JOURNAL_STREAM` names the standard error only when both its numbers do; anything but `device:inode` names nothing |
| `sizes_scale_as_the_stack_prints_them` | `qvirt-ui/src/units.rs` | bytes below 1000 whole, then KB in tenths; 999.5 KB is 1.0 MB, no "1000 KB"; 100 KB whole; the last unit is TB; a comma when the locale says so |
| `the_numeric_locale_names_the_decimal_sign` | `qvirt-ui/src/units.rs` | `uk_UA.UTF-8` and `de_DE@euro` write a comma, `en_US.UTF-8`, `C` and `POSIX` a point |
| `a_chosen_language_adds_no_invisible_letters` | `qvirt-ui/src/localize.rs` | no isolation marks around a placeable after a language is chosen, in both languages |
| `a_number_stays_with_its_unit` | `qvirt-ui/src/localize.rs` | in both languages a size keeps its unit and "read" and "write" their rates by no-break spaces; the only plain space of `disk-rates` is the one after the comma |
| `a_key_pressed_at_a_menu_never_reaches_the_guest` | `qvirt-ui/src/keys.rs` | the press, what the key repeats once the menu is closed and the release are kept; pressed anew it is the guest's |
| `a_key_the_guest_holds_comes_up_under_a_menu` | `qvirt-ui/src/keys.rs` | a key pressed before the menu opened repeats and is released in the guest |
| `a_keyboard_that_leaves_lets_go_of_the_guest_s_keys_alone` | `qvirt-ui/src/keys.rs` | `leave` gives the guest's keys once and forgets the menu's |
| `every_key_is_the_open_menu_s` | `frontends/wmde/src/menu_keys.rs` | a menu bar of libcosmic: no key is told with the menu closed, Enter, an arrow, a letter and Escape with it open, none after Escape |
| `enter_presses_the_item_once_and_is_the_menu_s` | `frontends/wmde/src/menu_keys.rs` | a menu bar of libcosmic: Enter on the item an arrow has selected, and on one of a folder opened by an arrow, is told as the menu's and then presses the item once; the menu is closed after it |
| `the_shortcuts_go_with_the_keyboard` | `frontends/wmde/src/shortcuts.rs` | `Shortcuts`: asked for once with the keyboard and given back once with it; a key and the focus without the grab ask for nothing |
| `the_shortcuts_go_from_one_screen_to_another` | `frontends/wmde/src/shortcuts.rs` | asked for anew for each screen the keyboard goes to, and once more with the first key there |
| `a_request_before_the_focus_is_made_again` | `frontends/wmde/src/shortcuts.rs` | asked for again with the focus, and once more with the first key |
| `alt_tab_passes_a_screen_by` | `frontends/wmde/src/shortcuts.rs` | with Alt down as the focus comes, nothing asked for by it, by a key or by the loss of the focus; asked for by the release of Alt in the window |
| `shortcuts_taken_back_are_left_alone` | `frontends/wmde/src/shortcuts.rs` | not asked for again until the next grab |
| `a_light_s_tooltip_is_no_menu` | `frontends/wmde/src/menu_keys.rs` | a context menu on something with a tooltip: no key is told under the tooltip alone, every one with the menu open, none after Escape or a click elsewhere |
| `a_device_is_busy_when_its_counts_moved` | `qvirt-ui/src/lights.rs` | `devices_after`: the first reading lights nothing, a shift in `writes` lights the drive, a device without a previous reading does not light |
| `the_network_s_light_shows_the_cables_and_has_their_menu` | `qvirt-ui/src/lights.rs` | `lights`: one cable in is the plain icon, every cable out the disconnected one with another name; the menu only on the network and only with the cards read |
| `a_card_is_told_by_its_model` | `qvirtd/src/traffic.rs` | `cards`: the card's own model before the machine's, a card of mode `none` left out, a board's cards never virtio; `net_paths` takes `virtio-net` alone |
| `the_mark_moves_with_a_packet_and_the_filter_goes_when_nobody_looks` | `qvirtd/src/traffic.rs` | `Traffic::look` against a monitor the test answers: the filter's commands and ids; the mark stands without a packet and moves with one of either kind of card; under dense traffic it moves at every look with the filter off in between, stands at the first look after it, a packet caught before the filter was off not counted again, and the filter is on again; the filter goes after `WATCH` and is back with the next look; a machine without a card gives `None` |
| `modes_cross_the_bus_as_their_names` | `qvirt-lib/src/network.rs` | `Mode::parse` and `as_str` are mutually inverse, `macvtap` is unknown |
| `forwards_read_as_the_command_line_writes_them` | `qvirt-lib/src/network.rs` | `Forward::parse`: TCP and `127.0.0.1` by default, `hostfwd` and `host_side`, refusal without a port, with a foreign protocol, a zero port or a name instead of an address; `clashes` - the same protocol and port |
| `a_nat_network_leaves_room_for_the_dhcp_addresses` | `qvirt-lib/src/network.rs` | `parse_net`: N from 8 to 27, host bits zero; `guest_address` is `.15` |
| `a_mac_address_is_of_one_card_and_stays_with_the_machine` | `qvirt-lib/src/network.rs` | `parse_mac` lowercases and rejects a group address, a foreign format and a pair with a sign (`+2`); `default_mac` is constant for a uuid and differs between different ones |
| `names_and_remote_ends_keep_out_of_qemus_option_syntax` | `qvirt-lib/src/network.rs` | `valid_name` and `parse_remote` do not let through a comma, a slash, a leading dot, a long name, a zero port |
| `a_machine_without_a_network_table_is_nat_with_the_cable_in` | `qvirt-lib/src/network.rs` | `Network::default`: NAT, cable, no capture; `check` rejects two rules on one port and an internal network without a name, accepts a tunnel |
| `cards_are_checked_together_and_cross_the_bus_both_ways` | `qvirt-lib/src/network.rs` | `default_mac_for`; `free_mac` skips a taken address regardless of case; `check_cards`: a forward of one port by two cards, a shared MAC, nine cards and a card without a mode are rejected; `NetworkInfo::of` gives the values in force, `to_card` returns defaults as empty, rejects a foreign mode |
| `card_edits_go_onto_the_cards_the_machine_has` | `qvirt-cli/src/main.rs` | `CardEdits::apply`: `--add-card` adds a NAT card with an address the remaining card does not have, and `--card 2` changes it; `--network none` removes the card, a number that does not exist is an error |
| `a_network_with_every_value_survives_its_file` | `qvirtd/src/machine.rs` | `[network]` with all keys, an unplugged cable, capture and two forwards is written and read back; two cards give two `[[network]]`, no cards give `[network]` with `mode = "none"`, both forms read back; a machine with one default card has no table |
| `the_network_card_follows_the_mode` | `qvirtd/src/qemu.rs` | `-netdev` for NAT without and with a network and forwards, for an internal network and a tunnel; `mac=` default and given; `filter-dump` when capturing; without cards no backend, no card, no capture; a `pcnet` card; the second card is `net1` with its own model, a MAC address by `default_mac_for`, the socket `net1.sock` and the capture `capture1` into `network-2.pcap`, the first stays `net0`; a bridge with its helper, a comma in the bridge's name doubled |
| `a_frame_goes_to_every_other_member_and_a_gone_one_leaves` | `qvirtd/src/hub.rs` | the switch on real sockets: a member joins with its first frame, a frame goes to all the others and does not return, a member with a removed socket leaves, the rest keep receiving |
| `set_takes_the_network` | `qvirt-cli/src/main.rs` | the network keys of `set`: `--network`, `default` and `auto`, `--forward`, `--no-forward` with and without a protocol, `--tunnel`; refusal on an unknown mode and on an unparsable forward and tunnel; the `network` command; `--no-sync-time` with `--agent-shutdown`, `--clock localtime` with `--no-hyperv` |
| `forward_edits_go_onto_the_list_the_machine_has` | `qvirt-cli/src/main.rs` | `ForwardEdits::apply`: a new rule on a taken port replaces the old one, `--no-forward` removes its own, a rule of another protocol stays, `--no-forwards` clears |
| `optional_devices_come_and_go_in_the_fields` | `qvirt-ui/src/settings.rs` | `devices`: memory, processors, `Disk(0)`, `Cd(0)`, card, video, USB; `add` of TPM and a second card (NAT, machine model, its own MAC address) gives `tpm` and two cards in `networks`, TPM disappears from `addable`; the first card goes - the second moves up with its old address; without cards `networks` is empty; the video card is not removable |
| `shared_folders_come_and_go_in_the_fields` | `qvirt-ui/src/settings.rs` | a new folder is named after its directory, free of the other names, and renamed with another directory until its name is typed; the machine's own keeps its name; equal and impossible names give `Invalid::Folder`; the state is known only for the machine's directory and follows it under edited fields; no more than `MAX_FOLDERS` |
| `a_shared_folder_tells_what_is_wrong_and_what_to_do` | `qvirt-ui/src/text.rs` | the Overview's lines: numbered when there are several, read-only, `missing` and `lost` as a problem; the commands of a Linux guest, none for a Windows one or an impossible name; `windows_folder`: the drive or what is wrong, the button only in the states that take it; the dialog's text only with a `lost` folder |
| `a_page_asks_until_the_folders_are_drives` | `qvirt-ui/src/guest_folders.rs` | `Watch`: a machine that does not run is not asked; one question at a time, the next after a wait; a connected guest is asked again only on a signal |
| `a_change_under_a_question_asks_again` | `qvirt-ui/src/guest_folders.rs` | a signal under a question is kept for its answer; `connecting` is asked about again after a wait; an answer about another machine is dropped |
| `the_guest_is_believed_before_the_template` | `qvirt-ui/src/guest_folders.rs` | `is_windows` by the answer; the button is off while the folders are being connected |
| `the_newest_snapshot_is_first_and_its_time_the_users` | `qvirt-ui/src/snapshots.rs` | `Page`: the order, the time in the zone given, the memory, the mark of the one the machine goes on from |
| `what_stands_in_the_way_is_named` | `qvirt-ui/src/snapshots.rs` | a board, and a disk of another format by its number and file, an unknown format too: no new snapshot, the old ones are listed; half-way back to one it cannot be deleted |
| `a_new_snapshot_has_a_name_no_other_has` | `qvirt-ui/src/snapshots.rs` | the name offered steps over one taken; a blank, a taken and a long name give no `Request`, the last two a problem in words |
| `going_back_takes_the_present_state_first_unless_told_not_to` | `qvirt-ui/src/snapshots.rs` | `Question::restore`: the switch is on, absent for a machine that cannot have a snapshot taken; the words say that the present state will be lost unless the switch is on, and add what becomes of a machine that runs |
| `the_network_sends_what_differs_and_checks_it` | `qvirt-ui/src/settings.rs` | the card form: a new rule without ports gives `Invalid::Network`; a rule and the cable go into `networks` as a whole list; a second rule on a port is rejected; an internal network without a name is rejected, with a name the mode, name, model and MAC address go as typed |
| `without_kvm_and_without_an_iso` | `qvirtd/src/qemu.rs` | without KVM - `tcg` and `-cpu max`; without an ISO the CD drive `ide-cd,id=cdrom,bootindex=2` exists and is empty, the nodes `cd-file` and `drive=cd` are absent |
| `commas_in_values_are_doubled` | `qvirtd/src/qemu.rs` | `escape` doubles a comma |
| `aliases_resolve_to_versioned_types` | `qvirtd/src/qemu.rs` | `resolve_alias` finds the versioned type in the output of `-machine help` |
| `only_the_answer_to_this_sync_counts` | `qvirtd/src/qga.rs` | synchronization with the agent is closed only by the reply with its id |
| `answers_and_errors` | `qvirtd/src/qga.rs` | the `return` of an agent reply and the `desc` of its error |
| `addresses_skip_loopback_and_link_local_and_put_ipv4_first` | `qvirtd/src/qga.rs` | `addresses` without `lo`, `127.0.0.1`, `::1`, `fe80::`, `169.254.`; IPv4 before IPv6 |
| `a_program_s_status_comes_out_of_base64` | `qvirtd/src/qga.rs` | `exec_status`: a running program has only `exited` false; an exited one has its code, decoded output and truncation flags; a killed one its signal and code 0; no `exited` and output that is not base64 are errors |
| `a_program_is_not_taken_for_a_forgotten_one_of_its_process_id` | `qvirtd/src/qga.rs` | `Agent::program` with an agent of the test: ended programs of the same `pid` are passed over, the wanted one still running or ended; an unknown `pid` is an error; an agent gone after the answer leaves the answer; one with an answer for every question does not hold the call |
| `what_the_guest_wrote_loses_its_control_characters` | `qvirtd/src/qga.rs` | `printable` removes control characters and cuts by length |
| `the_last_content_length_is_the_file_s` | `qvirtd/src/drivers.rs` | the image size is the last `Content-Length` after redirects; without the header - `None` |
| `the_address_is_where_the_redirects_ended` | `qvirtd/src/drivers.rs` | `effective_url` is the line `qvirt-url: ` after the headers; an address that is not `https://` and output without the line give `None` |
| `a_part_goes_on_only_as_the_beginning_of_the_same_file` | `qvirtd/src/drivers.rs` | `part_of`: a part of the same file smaller than the size gives `Resume`, an equal one gives `Whole`; a larger one, an empty one, one of another version, one without a record of the source or without a server reply gives `Fresh` |
| `plain_firmware_fits_q35` | `qvirtd/src/firmware.rs` | plain OVMF firmware fits `pc-q35-*` |
| `firmware_that_demands_secure_boot_or_smm_does_not_fit` | `qvirtd/src/firmware.rs` | firmware with `secure-boot` and `requires-smm` does not fit an ordinary machine |
| `other_machines_and_mappings_do_not_fit` | `qvirtd/src/firmware.rs` | microvm, another architecture and an empty descriptor do not fit |
| `a_secure_boot_machine_takes_the_secure_build_on_q35_only` | `qvirtd/src/firmware.rs` | a Secure Boot machine fits the descriptor with `secure-boot` on q35, not on i440FX, and not the plain one |
| `descriptors_go_by_file_name_and_later_dirs_replace` | `qvirtd/src/firmware.rs` | order by file name, an empty file in a later directory hides one of the same name, an ordinary machine and a Secure Boot machine each find their own; writes into a temporary directory |
| `globs` | `qvirtd/src/firmware.rs` | the patterns `*` and `?` in `machines` |
| `a_port_is_nothing_but_a_port` | `qvirt-usb/src/lib.rs` | `Port`: the kernel's names of ports and nothing else, paths and interfaces refused |
| `a_card_reader_is_read_with_its_disks` | `qvirt-usb/src/lib.rs` | `Host::device` on a tree like sysfs's: the numbers, the name, the driver, the disks without their partitions; a link round in a circle is not followed |
| `what_the_host_is_worked_with_through_is_told_from_buttons` | `qvirt-usb/src/lib.rs` | `is_worked_with` on the `capabilities` of real devices: a mouse, a keyboard, VirtualBox's tablet, a headset, media keys; a touch screen, a graphics tablet, a gamepad and its touchpad by the numbers of their buttons |
| `a_hub_keeps_what_is_plugged_into_it_apart` | `qvirt-usb/src/lib.rs` | `Host::devices`: the order of the ports, a hub's interfaces without those of its devices, one unplugged on the way left out |
| `another_device_in_the_port_is_another_device` | `qvirt-usb/src/lib.rs` | `is_same`: the same kind in the same port with another number is another device |
| `a_name_brings_nothing_but_words` | `qvirt-usb/src/lib.rs` | `plain`: no control characters, markup, `$` or marks that turn the text around; the length |
| `a_node_that_is_no_usb_device_is_not_opened` | `qvirt-usb/src/lib.rs` | `Host::open` refuses a file and a link in the node's place |
| `the_calls_have_the_kernel_s_numbers` | `qvirt-usb/src/usbfs.rs` | the call numbers of `linux/usbdevice_fs.h` |
| `a_hub_and_a_device_held_stay` | `qvirt-usb/src/take.rs` | `refuse`: a hub, a device with the driver `usbfs` |
| `a_device_is_away_until_its_drivers_are_back` | `qvirt-usb/src/take.rs` | `is_away`: before the guest sets the device up, with it set up, with a driver back and one not, in another configuration, and a device without a driver |
| `a_node_that_is_not_the_disk_is_no_claim` | `qvirt-usb/src/take.rs` | `claim`: a node that is no disk is refused, one that is not there is to be looked at again |
| `a_password_is_for_one_device_in_one_port_of_one_caller` | `qvirt-usb/src/main.rs` | `Grant` and `Callers`: another port, product or caller has none, a caller that left is forgotten |
| `a_caller_has_one_question_at_a_time` | `qvirt-usb/src/main.rs` | `Callers::question`: one per caller, 16 in all |
| `a_question_is_over_when_its_caller_takes_it_back_or_leaves` | `qvirt-usb/src/main.rs` | `Callers::take_back` and `Question::over`: the caller's own question only, not the next one and not another caller's; what was allowed stays; a caller forgotten |
| `what_is_installed_names_the_service_as_it_is` | `qvirt-usb/src/main.rs` | the unit, the activation, bus and polkit files name what the program has; the policy asks everybody for an administrator's password; the rule without a password is of this action, the group `qvirt-usb`, the local and active session, and the group is made empty |
| `devices_cross_the_bus_as_documented` | `qvirt-lib/src/usb.rs` | the signatures of `HostDevice` and `MachineDevice`, the strings of the states and kinds |
| `a_guest_has_the_ports_its_own_devices_leave` | `qvirt-lib/src/usb.rs` | `guest_ports`: x86, ARM, USB 1.1, a board |
| `a_device_is_known_again_by_its_id_in_qemu` | `qvirtd/src/usb.rs` | `Who` to an id and back; ids of other devices are none |
| `two_alike_are_told_apart_by_their_ports` | `qvirtd/src/usb.rs` | `find`: two of a kind, one that moved, more remembered than there are |
| `what_needs_care_is_told` | `qvirtd/src/usb.rs` | `kind`: a disk, a card reader, a keyboard, a headset's buttons, a tablet |
| `what_the_host_has_mounted_of_a_disk` | `qvirtd/src/usb.rs` | `mounts` of a `mountinfo`: a space in the path, btrfs, `sdab1` that is not of `sda`, `mmcblk0p1` |
| `the_ports_beside_a_state_are_read_as_written` | `qvirtd/src/usb.rs` | `noted_ports`: a file and none |
| `a_device_qemu_does_not_take_leaves_no_descriptor_there` | `qvirtd/src/usb.rs` | `in_qemu` and `plug` with a QEMU of the test: the port, the arguments of `device_add`, `remove-fd` after a refusal |
| `a_device_taken_away_takes_its_password_window_along` | `qvirtd/src/usb.rs` | `Way::take` with a stand-in for the helper whose window nobody answers: `Cancel` ends it, a password given at the last moment brings the device all the same, and taken away before the question nobody is asked |
| `a_machine_that_ends_takes_the_password_window_of_its_device_along` | `qvirtd/src/manager/usb.rs` | `Shared::attach` with stand-ins for QEMU, the helper and two sticks of the host: QEMU ends under the password window, the question is taken back, the turn is free, neither stick counts as failed and the next start asks again |
| `a_machine_turned_off_under_the_password_window_is_no_error_to_show` | `qvirtd/src/manager/usb.rs` | `AttachUsb` with the same stand-ins: QEMU ends under the password window, the answer is one `is_by_user` knows and says why, the device is not remembered |
| `a_device_plugged_in_is_seen_also_on_a_new_bus` | `qvirtd/src/usb.rs` | `Watch` on a temporary directory: a node, a new bus, a node in it, one that goes; nothing twice |
| `usb_devices_are_tables_of_their_own` | `qvirtd/src/machine.rs` | `[[usb]]` to TOML and back, no table without devices |
| `the_menu_gives_a_device_and_takes_it_away` | `qvirt-ui/src/usb.rs` | `Devices::menu` and `request`: the checks, two alike, a mouse, a device held, one that failed, no place, a password window open |
| `a_machine_without_a_controller_has_no_such_menu` | `qvirt-ui/src/usb.rs` | no devices, a board |
| `the_page_says_what_giving_a_device_does` | `qvirt-ui/src/usb.rs` | `offered` and `given`: what will be unmounted, another machine's device, a keyboard, the reason of a failure |
| `usb_devices_are_listed_given_and_taken_away` | `qvirt-cli/src/main.rs` | `usb` and `usb NAME` with each option; `--input` only after `--attach` |
| `usb_devices_print_with_who_has_them` | `qvirt-cli/src/main.rs` | the blocks of `usb` and `usb NAME`; `--detach` by port and by id, and when either names two |
| `create_takes_its_options_in_any_order` | `qvirt-cli/src/main.rs` | the options of `create`, including `--group`, in any order, omitted ones without a value (the daemon decides by the template) |
| `create_takes_a_template_and_hardware` | `qvirt-cli/src/main.rs` | `--os`, `--nic`, `--disk-bus`, `--tpm` and `--no-tpm` (the latter wins), the `templates` command |
| `set_takes_what_changes` | `qvirt-cli/src/main.rs` | `set` takes `--name`, `--memory`, `--eject`, `--no-tpm`, `--icon` in any order, `--eject` goes into the CD drive edits; without options, and `--iso` together with `--eject`, is a parse error |
| `set_takes_the_disks_and_drives` | `qvirt-cli/src/main.rs` | the disk and CD drive options of `set` go into `DriveEdits`; `--disk-bus` with disk options or `--boot` is the disk bus, alone it is the machine's `disk_bus`; `--remove-cd 0` is a parse error |
| `drive_edits_go_onto_the_drives_the_machine_has` | `qvirt-cli/src/main.rs` | `DriveEdits::apply_disks`: new and given disks go onto the machine's bus, options go onto the disk `--disk-number`, then removal; `--disk` grows the first; a number that does not exist is an error. `apply_cds`: a new CD drive and an image in it, an image in the drivers drive is an error, `--no-drivers` removes it, `--drivers` adds nothing when it is present. `size`: `0 B`, `1.5 GiB`, `20 GiB` |
| `a_guest_s_program_ends_with_its_code` | `qvirt-cli/src/main.rs` | `exit_code`: 0, 3 and 255 are the program's, signal 9 is 137; 256, 512, -1 and a negative signal (a Windows crash) are 1 |
| `boot_orders_go_onto_the_devices` | `qvirt-cli/src/main.rs` | `--boot net1,disk2` parses, `floppy1` is an error; `BootOrder::apply` sets places 1 and 2, `default` clears all; a device that does not exist is an error |
| `screen_keys_clicks_and_the_guest_s_programs_and_files` | `qvirt-cli/src/main.rs` | `screenshot`, `keys` (chords parsed, an unknown key and no chord are errors), `type` (the text as chords, a character with no key is an error), `click` with `--double` and `--button`, `exec` with `--timeout` and the program's own `--help`, `exec --help` is help, `cat` and `put`, an extra argument is an error |
| `the_pointer_the_wheel_and_what_is_held` | `qvirt-cli/src/main.rs` | `pointer`, `drag` with and without `--time` and `--button`, `scroll` with and without a count, `hold` with a chord, a key and a button, `release` and `release --all`; what is missing, unknown or too much is an error |
| `commands_on_a_machine_need_its_name` | `qvirt-cli/src/main.rs` | a command on a machine needs exactly one name |
| `move_takes_a_name_and_a_group` | `qvirt-cli/src/main.rs` | `move` takes a name and a group; without a group it is a parse error |
| `nobody_reading_is_no_error` | `qvirt-cli/tests/output.rs` | the built `qvirt` with its output in a pipe nobody reads ends with 0 and says nothing; with its errors in one, a wrong command still ends with 2 |
| `a_full_disk_is_told` | `qvirt-cli/tests/output.rs` | with the output in `/dev/full` it says so in one line and ends with 1 |
| `snapshots_are_listed_taken_gone_back_to_and_deleted` | `qvirt-cli/src/main.rs` | `snapshots NAME` with no option and with each of the three; an option without a name, a foreign one and two names are errors |
| `the_snapshots_print_in_the_zone_of_the_user` | `qvirt-cli/src/main.rs` | `snapshot_list`: the blocks, the time in a given zone, the parent, the one the machine goes on from, the line of a going back that did not finish |
| `bad_input_is_a_usage_error` | `qvirt-cli/src/main.rs` | an empty call, a non-numeric value, a foreign option and command are a parse error; `--help` and `-h` after a command give help; `create` with an option in place of the name is an error |
| `the_guest_agent_and_the_drivers_image` | `qvirt-cli/src/main.rs` | `guest NAME`, `drivers` and `drivers --download`, a foreign option of `drivers` is an error; `--drivers` of `set`, `--no-drivers` of `create` |

## Verification on the VM

Install the packages first and check that the installed and the running builds are the ones under
test. The commands below run on the VM in the user's session, the window in a live session, and the
result on the screen is captured with a VM screenshot. An Alpine ISO of the virt variant is
needed; the path to it below is `$ISO`.

1. Daemon: `qvirt --version; qvirt ping; systemctl --user is-active qvirtd`. `qvirt ping` prints
   `qvirtd <version>`, the unit after it is `active`.
2. Machines in groups:

   ```bash
   qvirt create alpine --group ' Тест ' --iso "$ISO" --memory 512 --disk 2
   qvirt create spare --group 'Тест/Linux' --disk 1
   qvirt create solo --disk 1
   qvirt list
   ```

   `create` prints `created NAME (UUID) from template ID`: for `alpine` it is `alpine` (template
   by the ISO label), for `spare` and `solo` it is `linux`. The `GROUP` column shows `Тест` (name
   trimmed), `Тест/Linux` (one name, `/` in it is an ordinary character), empty for `solo`; the
   `machine.toml` of `solo` has no `group` key.
3. Start: `qvirt start alpine`, `qvirt list` shows `running`. The journal
   `journalctl --user -u qvirtd` has the line `machine alpine started, kvm <true|false>`: without
   `/dev/kvm` the machine runs on TCG. The QEMU output is `journalctl --user -u 'qvirt-*'`.
4. List: `wmde-qvirt`. At the top, without a heading, `solo`; below it a bold heading "Тест" with
   `alpine`, then a heading "Тест/Linux" with `spare`. The rows have a colored template icon (the
   Alpine hexagon for `alpine`, Tux for `spare` and `solo`), under the name the state and the
   system (`machine-summary`):
   "Працює" for `alpine`, "Вимкнена" for the others. The window title is `alpine [Працює] - QVirt`,
   after a click on `solo` it is `solo [Вимкнена] - QVirt`. A click on a heading does nothing, a
   click on a row selects the machine and highlights the row. The look is checked against the
   Files sidebar. Narrowed to its minimum width of 900, the window has the strip under the title
   as icons, "Видалити" too, none cut by the right edge, each with its name in a tooltip on
   hover; widened again, the names come back. The page tabs stand right by the list's rule, and
   the line under them runs on to the right edge of the content, 7 px short of the window's border
   as the pages are.
5. Move: `spare`, "Налаштування", type ` Інше ` into the "Група" field and "Застосувати". The
   field shows `Інше`, `spare` moves under the heading "Інше". While the name in the field after
   trimming equals the machine's group, "Застосувати" is unavailable. `qvirt move spare ''` -
   `spare` at the top without a heading, the window list changes by itself. A repeated
   `qvirt move spare ''` gives no new `moved to group` line in `journalctl --user -u qvirtd`.
6. Built-in screen: `alpine`, "Екран". The guest console in the main window, under it "Клацніть по
   екрану, щоб керувати машиною", "Ctrl+Alt+Del" and "Відкріпити".
7. Keyboard capture: typing through `ydotool` before a click on the screen does not reach the
   guest. After a click on the screen - the hint "Клавіатура в машині. Правий Ctrl - повернути.",
   the typed text appears in the guest console. Right Ctrl - the previous hint, typing no longer
   reaches the guest. A key pressed during capture and not released does not repeat in the guest
   console after right Ctrl, a page change or the focus moving to another window.
   The compositor's shortcuts with it. In the guest console, one line for every input event, its
   type, code and value at the end:
   `for e in /dev/input/event*; do cat $e & done | od -An -v -td2 -w24`. After a click on the
   screen Alt+Tab, Win, Alt+Space and Alt with a drag of the left button print there and do nothing
   on the host: no switcher, no Start menu, no window menu, the window stays. The same when the
   click on the screen is the one that gives the window the focus, ten times in a row. After right
   Ctrl, a page change, another machine, "Відкріпити", the machine turned off and a click on another
   window each of them is the host's again.
8. Mouse: in the guest console `od -An -tx1 -w3 /dev/input/mice`, then right Ctrl and `ydotool`
   moves the pointer and clicks over the picture. Each movement and press is a line of three
   bytes: the mouse goes to the guest even without keyboard capture.
9. "Ctrl+Alt+Del" under the screen reboots Alpine; `qvirt list` shows `running` the whole time.
10. Pause and save: `qvirt pause alpine` - `list` shows `paused`, in the window "На паузі" under
    the row's name, the title `alpine [На паузі] - QVirt`, the screen frame stands still, "Процесор" is
    around 0 %; `qvirt resume alpine` - `running` again. Type a line in the guest console,
    `qvirt save alpine` - `list` shows `saved`, the machine directory has `state.sav`, there is no
    QEMU process; on the "Екран" page "Стан машини збережено". `qvirt start alpine` - the same
    line is in the console, `state.sav` is gone. `qvirt save alpine; qvirt discard alpine` -
    `stopped`, no `state.sav`.
11. Load: `qvirt stats alpine` twice in a row - `time_usec` and `cpu_usec` grow. "Огляд" of
    `alpine`: on the right under the screen the rows "Процесор", "Памʼять", "Диск" with graphs and
    numbers, renewed once a second. In the guest console `yes > /dev/null &` raises "Процесор" to
    the share of one processor out of `cpus`; `dd if=/dev/vda of=/dev/null bs=1M` gives a read in
    MB/s at "Диск"; meanwhile "Памʼять" is never more than the machine's memory, though
    `qvirt stats` may say so. For `solo` the values are empty.
12. Detach: "Відкріпити" - the screen moves to a window titled `alpine`, with the page "Екран в
    окремому вікні", "Повернути" and "Ctrl+Alt+Del". In the screen window the typed text goes to
    the guest without a click; a key held down in the screen window does not repeat in the guest
    after the focus leaves it. The keyboard there, with the shortcuts of step 7: the guest has it as
    the window opens and whenever the focus comes to it, by its title too, and the line under the
    frame says "Клавіатура в машині. Правий Ctrl - повернути."; the same in full screen. After right
    Ctrl it says "Клацніть по екрану, щоб керувати машиною", nothing typed reaches the guest, and
    Alt+Tab, Win, Alt+Space and Alt with a drag are the host's, one after another: the Start menu
    and the window menu closed by Escape, and the window moved, leave the keyboard with the host. A
    click on the frame gives the guest the keyboard again, and so does Alt+Tab to another window and
    back; a click on the menu bar does not. With `(style: None)` in
    `~/.config/wmde/fun.wmde.Comp/v1/window_switcher` (put it back afterwards) Alt held and Tab
    pressed several times goes round every window, the screen window among them; Alt let go of on
    the screen window, the next Alt+Tab is the guest's. A dialog over the main window takes the
    keyboard from the built-in screen and not from the screen window. "Повернути" closes the window
    and the screen is built-in again; the window's close button does the same.
    The menus of the screen window act on its machine, with another one selected in the list too.
    "Машина": "Пауза" and "Продовжити", "Скинути", the save, the shutdown and the power-off, each
    gray in a state that has no such action. "Вигляд": "На весь екран" and back; with "Підгонка
    розміру екрана" on, a Linux guest with the virtio card takes the window's size half a second
    after it is resized, with it off the guest keeps its mode; "Повернути в головне вікно".
    A text console stays whole: in Alpine after `seq 60` the last line and the prompt show within two
    seconds of "Відкріпити", of the window made smaller, larger than 1280x800, only lower at the same
    width and full screen, and of "Повернути" right after a resize; the same with the guest rebooted
    in the open window. `cat /sys/class/graphics/fb0/virtual_size` names the buffer. A graphical
    guest keeps the window's size, not asked back, and so does Windows with `viogpudo` and the
    service `vgpusrv` ([01-overview.md](01-overview.md)); without the service it stays at its size.
    "Введення": `Ctrl+Alt+F2` of its folder brings the guest's second console, `Ctrl+Alt+F1` the
    first one back, `Ctrl+Alt+Del` reboots it. "Пристрої": the image of the CD drive goes out and
    in again, "Кабель мережі" takes the guest's `carrier` away and back; "USB" is step 41.
    Keys at a menu, with `cat -v` running in the guest: with a menu of the window open, and with the
    menu of the network's light, the arrows, Home and End move the selection, right and left open and
    close "USB" and "Ctrl+Alt+F1...F12", Enter does what the item says, once, a letter does nothing
    and Escape closes one level of the menu; none of them comes to the guest, held down too. With the
    menu closed they all go to the guest. The same with the light's menu under the built-in screen
    that has the keyboard.
13. Journal: `alpine`, "Журнал" - the same lines as the last 200 of
    `journalctl --user -u qvirt-<uuid>.service -o short-iso`; "Оновити" requests again. For
    `solo`, which was never started, - "Записів немає".
14. Take-over: `systemctl --user restart qvirtd` with a running machine; `qvirt list` shows
    `running` again, the journal has `machine alpine runs, taken over`.
15. Stop: "Відкріпити", then `qvirt stop alpine`; if the guest did not shut down,
    `qvirt kill alpine`. `list` shows `stopped`, the screen window closes by itself, on the "Екран"
    page - "Машину вимкнено" and "Запустити", "Вимкнена" under the name of the `alpine` row in the
    list, the window title is `alpine [Вимкнена] - QVirt`.
    A QEMU that hangs: with `alpine` running, `kill -STOP` of its `qemu-system-x86_64`, then
    `qvirt kill alpine`: within 30 s the machine is `stopped`, no unit of it is left, the journal has
    `does not answer: it is killed`, and the machine starts again.
16. Template by label and refusals:

    ```bash
    qvirt create probe --iso "$ISO" --disk 1
    qvirt create plain --disk 1
    qvirt create forced --os windows10 --iso "$ISO" --disk 1
    qvirt templates
    qvirt create bad --disk 1 --firmware uefi --disk-bus ide
    qvirt create bad --disk 1 --nic foo
    qvirt create bad --os nope
    ```

    `probe` - `from template alpine`, `plain` - `linux`, `forced` - `windows10`: `--os` overrides
    the label. `qvirt templates` prints a header and a line for each of the 38 templates, with the
    same hardware numbers as `TEMPLATES`. The
    last three commands refuse with the daemon's text: about IDE and i440FX,
    `unknown network card 'foo'`, `there is no template nope`; there are no `bad` machines in the
    list, no directory in `~/.qvirt/machines/`. The `machine.toml` of `probe` has `os = "alpine"`,
    the tables `[hardware]` and `[firmware]`.
17. Windows machines without an ISO: `qvirt create w11 --os windows11 --disk 1`,
    `qvirt create w7 --os windows7 --disk 1`, `qvirt create xp --os windowsxp --disk 1`, then
    `qvirt start` for each. `list` shows `running`; the "Екран" page shows a frame with the
    firmware screen (there is no boot device), colors are right in any of the five frame formats
    (for `xp` with the Cirrus card the frame may not be 32-bit).
    The command line is `ps -o args= -p "$(cat $XDG_RUNTIME_DIR/qvirt/<uuid>/qemu.pid)"`:

    | Machine | `machine.toml` and directory | On the command line |
    |---|---|---|
    | `w11` | `firmware = "uefi-secure-boot"`, `tpm = true`, `[firmware]` with the code `secboot`, `efivars.qcow2`, `tpm/` with mode 700 | `pc-q35-...,smm=on,pflash0=...`, `cfi.pflash01`, `-cpu host,hv-relaxed,...`, `-rtc base=localtime`, `tpm-crb` |
    | `w7` | `firmware = "bios"`, without `[firmware]` and `efivars.qcow2` | `pc-q35-...` without `pflash`, `e1000`, `piix3-usb-uhci` |
    | `xp` | `disk_bus = "ide"`, without `[firmware]` and `efivars.qcow2` | `pc-i440fx-...`, `ide-hd,...,unit=0`, `rtl8139`, `cirrus-vga` |

    In the window list the rows have the `windows` icon. "Огляд" of `w7` and `xp`: "Операційна
    система" is `Windows 7` and `Windows XP (32-біт)`, "Прошивка" is `SeaBIOS`, "Обладнання" is
    the hardware line of the template; for `w11` "Прошивка" is the OVMF code file, "Обладнання"
    ends in `TPM 2.0`.
18. TPM and screens: for a running `w11` `systemctl --user is-active qvirt-<uuid>-tpm.service` is
    `active`, `$XDG_RUNTIME_DIR/qvirt/<uuid>/swtpm.sock` exists, the QEMU command line
    (`/proc/<pid>/cmdline`) has `-tpmdev emulator,id=tpm,chardev=tpm-chr` and `-device
    tpm-crb,tpmdev=tpm`. The `w11` screen in the window is the TianoCore splash and `BdsDxe` lines
    about the `Sata` disk. The `w7` and `xp` screens are the whole SeaBIOS text, up to "No bootable
    device.", including when the "Екран" page is open before the machine starts. `qvirt kill w11` -
    the unit `qvirt-<uuid>-tpm.service` is not `active` after that.
19. Saving with TPM: `qvirt start w11`, `qvirt save w11` - `list` shows `saved`, the TPM unit is
    not `active`, `tpm/` is in place. `qvirt start w11` - `running`, the TPM unit is `active`,
    no `state.sav`.
20. The new-machine form. "Нова машина" opens the window in basic mode: the fields "Назва", "Образ",
    "Архітектура" ("x86-64"), "Операційна система" ("Інший Linux"), "Група" (the group of the selected machine), two
    rows under them - memory, processors and disk of the template, and its hardware. The button
    "Експертний режим" is on the left. Choosing the Alpine ISO sets "Alpine Linux" with an icon in
    the list, the rows under the fields change to the numbers and hardware of the `alpine`
    template. Choosing "Windows 11" in the list gives the hardware
    `UEFI + Secure Boot, SATA, Intel e1000e, VGA, USB 3, TPM 2.0`. "Експертний режим" - the window
    becomes taller, the fields "Памʼять, МБ", "Процесори", "Диск, ГБ" and seven hardware fields are
    filled from the template; choose `IDE` in "Шина диска" with "Прошивка" `UEFI + Secure Boot` -
    over the buttons, seen without scrolling, the text "UEFI не працює з диском IDE: ...",
    "Створити" is unavailable; "Прошивка" `BIOS` - the text is gone and the fields take its place,
    "Створити" is available. With the name of a machine there is "Створити" shows the refusal `a
    machine named ... exists` in the same place, in both modes. Close the form and open it
    again - it opens in expert mode; after restarting `wmde-qvirt` - in basic mode. Creating in
    expert mode with changed memory gives a machine with this number in "Огляд"; in basic mode,
    with the numbers of the template.
21. Changing a stopped Alpine machine (`qvirt create alpine2 --iso "$ISO" --memory 512 --disk 2`):

    ```bash
    qvirt set alpine2 --memory 768 --cpus 2 --disk 3
    qvirt set alpine2 --disk 2
    qvirt set alpine2 --disk-bus ide
    qvirt set alpine2 --firmware bios --disk-bus ide
    qvirt set alpine2 --disk-bus sata
    qvirt set alpine2 --firmware uefi
    qvirt set alpine2 --tpm
    qvirt set alpine2 --no-tpm
    qvirt set alpine2
    qvirt set alpine2 --iso "$ISO" --eject
    ```

    The first command is silent; `qemu-img info ~/.qvirt/machines/<uuid>/disk.qcow2` shows
    `virtual size: 3 GiB`, `memory_mib = 768` and `cpus = 2` in `machine.toml`. The second
    refuses: `disk 1 only grows: it has 3 GiB`. The third refuses with text about IDE and i440FX
    (a UEFI machine). The fourth passes: `machine` in `machine.toml` becomes `pc-i440fx-...`, there
    is no `efivars.qcow2` and no `[firmware]` table. The fifth returns `pc-q35-...`, the sixth
    creates `efivars.qcow2` and `[firmware]` again. `--tpm` creates `tpm/` with mode 700 (no
    `swtpm` - refusal), `--no-tpm` leaves the directory. Without options - a parse error and help
    (code 2), `--iso` together with `--eject` - the same. A name taken by another machine, and
    `--name ''`, are refused.

    A running one, `qvirt start alpine2`: `qvirt set alpine2 --memory 1024` refuses (`the machine
    is running: stop it ...`), the same with `--disk`, `--nic` and `--tpm`.
    `qvirt set alpine2 --eject` - in the guest `dd if=/dev/sr0 of=/dev/null bs=2048 count=1` gives
    "No medium found", the `[[cd]]` table is gone from `machine.toml`; `qvirt set alpine2 --iso
    "$ISO"` - the first read gives an I/O error (the guest learns of the media change), the next
    ones read, `machine.toml` has `[[cd]]` with `iso` again.
    With the disc mounted in the guest, which locks the tray, another image goes in over it all the
    same, and after a new `mount` the guest reads the new one.
    `qvirt set alpine2 --name alpine3 --icon windows` passes with the machine running, the window
    list (icon and name) and the title change by themselves. `qvirt save alpine3`: `--name`
    passes, `--eject` and `--cpus` refuse (`the machine has a saved state ...`);
    `qvirt discard alpine3`.

    The window for a stopped machine. "Налаштування": the cards "Загальне", "Годинник", "Гостьовий
    агент", "Завантаження"; "Назва" with an icon button before the field (a click opens a popup of
    icons by the groups "Системи", "Сервіси", "Програми", "Інше", a choice closes it).
    "Обладнання": "Памʼять", "Процесори", at "Диск" the field "Диск, ГБ", "Шина диска" and "Лише
    читання", at "Привід CD/DVD" "Вибрати..." and "Вийняти" - all editable, there are no rows with
    a reason above the fields and no edit bar at the bottom. Editing a field brings up the bar "Є
    незбережені зміни." with "Скасувати" and "Застосувати"; "Скасувати" returns the fields and
    removes the bar. "Диск, ГБ" smaller than the current one - the bar shows "Диск можна лише
    збільшити.", "Застосувати" is unavailable; the same for a non-number. "Шина диска" `IDE` with
    "Прошивка" `UEFI` - "UEFI не працює з диском IDE: ...". Valid edits and "Застосувати": the
    fields are reread from the machine, "Огляд" shows the new numbers. A refusal by the daemon (a
    taken name) - a dialog with the text, the fields stay. For a running machine above the fields
    "Машина працює: змінюються лише назва, значок, образ ISO, ...", the memory, processors, disk
    and hardware are shown as text (`TPM 2.0` - "Увімкнено" or "Вимкнено"), the name, icon and
    image are editable; for a machine with a saved state - "Стан машини збережено: ...", the image
    buttons are gray, the name and icon are editable. Editing a field and rereading the list
    (`qvirt start` of another machine) do not wipe the form.
22. Guest agent on the machine `alpine` with an ISO. In the guest console: `ip link set eth0 up;
    udhcpc -i eth0 -q -n`, add the `main` and `community` branches of the ISO to
    `/etc/apk/repositories`, then `apk add -U qemu-guest-agent && qemu-ga -d`; `ls /dev/virtio-ports`
    shows `org.qemu.guest_agent.0`. `qvirt guest alpine` - `agent answers`, `hostname localhost`,
    `addresses 10.0.2.15 fec0::5054:ff:fe12:3456`. "Огляд" shows the row "IP-адреси" with the same
    addresses. `qvirt stop alpine` - the machine is `stopped`, the `qvirtd` journal has the line
    `guest agent of <uuid> asked to power off`. For a machine without an agent `qvirt guest` gives
    `agent no answer`, `qvirt stop` returns after about a second and sends ACPI: a live Alpine does
    not listen to it and keeps running.
23. The virtio-win image, an internet connection is needed. `qvirt drivers` - `absent`.
    `qvirt create w10 --os windows10 --iso "$ISO" --disk 2 --memory 1024` starts the download:
    `qvirt drivers` - `downloading N of <size> bytes`, then `ready virtio-win-<version>`; the file
    is `~/.qvirt/drivers/virtio-win.iso`. `qvirt start w10`: in `/proc/<pid>/cmdline` the nodes
    `drivers-file` and `drivers-medium`, `ide-cd,id=drivers,drive=drivers-medium,bus=ide.2` and
    the agent channel. "Огляд" of `w10` shows "CD/DVD 1" with the ISO and "CD/DVD 2" with the
    label of the virtio-win image. In the Alpine guest `blkid | grep iso9660` gives `/dev/sr1`
    with the label `virtio-win-<version>` and `/dev/sr0` with the label of the ISO.
24. Screenshot of a saved machine: `qvirt start alpine`, after the guest boots `qvirt save alpine`
    - the machine directory has the file `screen.png` next to `state.sav` (a PNG at the resolution
    of the guest screen). "Огляд" of `alpine` shows this picture in place of the screen.
    `qvirt start alpine` - `state.sav` and `screen.png` are deleted; `qvirt save alpine;
    qvirt discard alpine` - likewise.
25. Image from "Огляд". For a stopped `alpine` "Вийняти диск" - the row "Образ ISO" shows "Не
    вибрано", the "Вийняти диск" button is gray, the `machine.toml` of the machine has no `[[cd]]`
    table; "Вибрати образ" with the same ISO returns the file name and `[[cd]]` with `iso`.
    `qvirt start alpine`, after the guest boots "Вийняти диск" - in the guest `blkid /dev/sr0` is
    empty, "Вибрати образ" - with the ISO label again. While the file chooser is open, select
    another machine in the list: the image does not change on either. For a machine with a saved
    state both buttons are gray. "Обладнання" shows the same image after every change.
26. Indicators. A running machine on the "Екран" page: under the frame to the left of
    "Ctrl+Alt+Del" the icons of the disk and the CD drive, for a machine with `drivers` one more
    CD icon; the tooltips "Диск", "Привід CD/DVD", "Диск драйверів". While the guest boots and
    while files are copied the disk icon blinks in the color of accent text, for an idle machine all icons
    are the ordinary color. The detached screen window shows the same icons in the row under the
    frame.
    The network's icon follows them, "Мережа": `ping 10.0.2.2` in the guest blinks it, once a second,
    with a virtio card (`--nic virtio`) and with an e1000e one alike, and while the traffic is
    recorded too; `ping -f` keeps it lit, and it goes out with the end of the traffic. On a bridge
    the network's broadcasts blink it with a quiet guest too. With an e1000e card
    `qom-list /objects` on the QMP socket has `traffic0` while a screen is open and has not two
    seconds after it closed, nor after `qvirtd` restarted meanwhile.
    The right button on the icon, under the frame of the main window and of the screen window: the
    menu "Кабель мережі" with a check, and nothing in the guest's
    `od -An -tx1 -w3 /dev/input/mice`. A click on the item takes the check off, the icon becomes the
    disconnected one, "Мережа: відʼєднано", and the guest's `carrier` is 0; again - all as it was.
    With two cards the menu has "Кабель мережі 1" and "Кабель мережі 2", and the icon changes only
    with both out. A machine without a network has no such icon.
27. Network on `alpine` and a second machine `alpine2` with the same ISO. `qvirt network alpine` -
    `nat`, `10.0.2.0/24`, guest `10.0.2.15`, MAC `52:54:00:...`, different for the two machines.
    `qvirt set alpine --nat-net 10.0.3.0/24`, start: in the guest `ip link set eth0 up; udhcpc -i
    eth0` gives `10.0.3.15`. On a running machine `qvirt set alpine --forward 8022:8080` and in the
    guest `echo hello | nc -l -p 8080`: on the host `cat </dev/tcp/127.0.0.1/8022` prints `hello`;
    `--no-forward 8022` - no connection. `--no-link` - in the guest `cat /sys/class/net/eth0/carrier`
    gives 0, `--link` - 1. `--capture`, in the guest `ping -c 3 10.0.3.2`, `--no-capture`:
    `network.pcap` is larger than the 24-byte header. Both machines `--network internal --internal
    lab`, addresses `192.168.50.1/24` and `.2/24`: `ping` between them works, the `qvirtd` journal
    has the line `switch of network lab`. Both `--network tunnel`, one with `--tunnel
    5000:127.0.0.1:5001`, the other with `--tunnel 5001:127.0.0.1:5000`: `ping` works.
    `--network none`: only `lo` in the guest. `--nic pcnet`: in `/proc/<pid>/cmdline` the device
    `pcnet`. "Налаштування" show the card "Мережа" by mode, "Огляд" - the rows "Мережа",
    "Переспрямування портів", "MAC-адреса".
28. "Обладнання" on a stopped machine: on the left "Памʼять", "Процесори", "Диск", "Привід
    CD/DVD", "Мережева карта", "Відеокарта", "USB" with summaries; a click shows the fields of the
    device on the right. "Додати пристрій" opens a menu of six items: "Жорсткий диск", "Наявний
    образ диска", "Привід CD/DVD", "Мережева карта", "Спільна папка", "TPM 2.0"; TPM appears in
    the list and can be selected, the edit bar reports unsaved changes; "Застосувати" -
    `qvirt network` and `machine.toml` (`tpm = true`). "Видалити" on a network card - the card
    disappears from the list, after "Застосувати" - `mode = "none"`. "Налаштування" show
    "Загальне", "Годинник", "Гостьовий агент" and "Завантаження" with Hyper-V;
    `qvirt set NAME --clock localtime` changes the row "Годинник гостя".
29. Several network cards on `alpine`: "Обладнання" - "Додати пристрій" - "Мережева карта"; in the
    list "Мережева карта 1" and "2", the second has its own MAC address; set the mode of the
    second to "Внутрішня мережа" `lab`, "Застосувати". `qvirt network alpine` - two `card` blocks;
    `machine.toml` has two `[[network]]`. Start: in `/proc/<pid>/cmdline` `net0` and `net1`, `net1`
    has `dgram` to `net/lab.sock`; in the guest `ip -o link` - `eth0` and `eth1`. For a running
    machine `qvirt set alpine --card 2 --no-link` passes, `--card 2 --network nat` is rejected
    with "stop the machine". "Видалити" on the first card of a stopped machine - the second
    becomes the first with its old MAC address.
30. Several disks and CD drives. A machine saved (`qvirt save`) by a build that writes `iso` at the
    root of `machine.toml` and does not write `[[disk]]` and `[[cd]]`, after installing the new
    packages and `systemctl --user restart qvirtd`, is restored by `qvirt start`: the line typed
    in the guest console before saving is on the screen. Then on a stopped `alpine` (`qvirt kill
    alpine` if it runs) and an image `~/extra.raw`:

    ```bash
    qemu-img create -f raw ~/extra.raw 1G
    qvirt set alpine --add-disk 2 --attach-disk ~/extra.raw --add-cd --cd 2 --iso "$ISO"
    qvirt storage alpine
    ```

    `qvirt storage` prints three `disk` blocks - `disk.qcow2`, `disk-2.qcow2` with
    `size 2 GiB, ...` and `extra.raw` with `format raw` - and two `cd` blocks, the second with the
    ISO; `machine.toml` has three `[[disk]]` and two `[[cd]]`. `qvirt start alpine`: in
    `/proc/<pid>/cmdline` the nodes `disk1` and `disk2` and the CD drive `cdrom1`; in the guest
    `lsblk` shows three `vd*` disks (`extra.raw` is the one of 1 GiB) and the CD drives `sr0` and
    `sr1`. For a running machine `qvirt set alpine --cd 2 --eject` passes,
    `qvirt set alpine --add-disk 1` refuses (`the machine is running: ...`). `qvirt kill alpine`,
    `qvirt set alpine --disk-number 3 --read-only`, start: the 1 GiB disk has `RO` = 1 in `lsblk`,
    `dd if=/dev/zero of=<it> count=1` in the guest is refused a write. In the "Обладнання" window -
    "Диск 1", "Диск 2", "Диск 3", "CD/DVD 1", "CD/DVD 2"; the summary of the third disk has
    `extra.raw` and "лише читання"; "Огляд" shows the same disks and CD drives as the rows
    "Диск N" and "CD/DVD N". On a stopped machine "Видалити" on "Диск 3" and "Застосувати" - the
    disk is gone from `qvirt storage`, `~/extra.raw` is in place; the same for "Диск 2" -
    `disk-2.qcow2` stays in the machine directory.
31. Boot order on `alpine` with an ISO and a second disk: `qvirt set alpine --boot net1` -
    `qvirt storage alpine` gives `boot off` for the disk and the CD drive, `qvirt network alpine`
    gives `boot 1`; in `/proc/<pid>/cmdline` `-boot strict=on`, the card has `bootindex=1` and no
    `romfile=`; the screen shows a network boot (OVMF: "Start PXE over IPv4"). `--boot default` -
    the command line is as before, without `-boot`. In "Налаштування" - "Порядок завантаження": the
    checkbox at CD/DVD 1 and "Вище" make it first, "Застосувати" - the machine boots from the ISO;
    clear all checkboxes - the edit bar says `settings-boot-bad`. For a running machine the
    checkboxes and buttons are inactive.
32. One request per machine and take-over. Two `qvirt start alpine &` in a row: one starts the
    machine, the other refuses with `the machine is busy with another request` or
    `the machine is running`; the machine runs, `qvirt ping` and the screen are alive.
    `systemctl --user kill -s STOP` of the QEMU unit, `systemctl --user restart qvirtd`, then
    `kill -s CONT`: the machine is `stopped`; `qvirt start alpine`
    takes it over (`runs, taken over`), the guest keeps running without a reboot. Before the
    take-over `qvirt set alpine --memory 512` refuses (`lost hold of it`). A copy of the machine
    directory (`cp -r ~/.qvirt/machines/<uuid> ~/.qvirt/machines/<another uuid>`) does not appear
    in `qvirt list`, the `qvirtd` journal has the line `machine left out`. A qcow2 image with a
    backing file (`qemu-img create -f qcow2 -b ~/extra.raw -F raw ~/backed.qcow2`) is rejected in
    `--attach-disk` (`it reads another file`); put in the place of a disk the stopped machine has
    (`mv ~/backed.qcow2 <the disk>`), it is rejected by `qvirt start`. `stat -c %a ~/.qvirt` - `700`.
33. Screen, keys, clicks and the guest's programs and files, on `alpine` started from the ISO.
    `qvirt screenshot alpine a.png` writes a PNG of the screen, and no `screendump-*.png` stays
    in the machine's runtime directory. `qvirt type alpine $'root\n'` logs in at the console, a
    long command with `&&`, `>>` and `/` is typed as it is, `qvirt keys alpine Ctrl+c` breaks a
    running command; `qvirt keys alpine Ctrl+Hyper` is a usage error, `keys` and `click` of a
    paused machine refuse (`the machine is paused`). With network and the guest agent typed in
    (`ip link set eth0 up && udhcpc -i eth0 -q`, the `main` and `community` repositories in
    `/etc/apk/repositories`, `apk add qemu-guest-agent && qemu-ga -d`): `qvirt exec alpine uname
    -sr` prints the guest's kernel and ends with 0, `/bin/sh -c 'echo out; echo err >&2; exit 3'`
    prints both lines and ends with 3, a shell that kills itself with 9 ends with 137,
    `--timeout 2 sleep 10` refuses with the process id. A file of 3 MB `qvirt put` into the guest
    and `qvirt cat` back is the same, and its `md5sum` in the guest matches; `cat` of a missing
    file refuses with the agent's reason. `qvirt click alpine 100 100` and `900 600 --button
    right` reach the guest's absolute pointer (`VirtualPS/2 VMware VMMouse`, its scale 0-65535,
    where the guest's kernel drives it, otherwise `QEMU QEMU USB Tablet`, 0-32767; `cat` of its
    `/dev/input/eventN` shows `ABS_X`, `ABS_Y` at those points of the scale and `BTN_LEFT`,
    `BTN_RIGHT` down and up); `5000 10` refuses as off the screen. `qvirt stop alpine` powers off
    the live system, which ignores ACPI, by the agent.
34. The guest agent switches, on `alpine` with the agent running in the guest (step 33). `qvirt
    guest alpine` of a stopped machine prints `agent the machine does not run`, `sync-time on`,
    `shutdown agent, then ACPI`, and `machine.toml` has no `[agent]`; `qvirt set alpine
    --no-agent-shutdown --no-sync-time` writes `[agent]` with both `false`, `--sync-time` leaves
    `shutdown = false` alone. Running: with the clock sync on, `date -s "2001-02-03"` in the guest
    and a pause and resume bring the guest's year back to the host's; with it off the guest stays
    in 2001. With shutdown by the agent off `qvirt stop alpine` presses the ACPI button only and
    the live system runs on, with it switched on while the machine runs the agent powers it off.
    In the window "Налаштування" shows "Звіряти час після відновлення" under "Годинник" and
    "Вимикати через агента" under "Гостьовий агент" as the machine has them; both stay switches
    while the machine runs, a change brings up the changes bar, and "Застосувати" writes it.
35. ARM. With `alpine-virt-3.25.0-aarch64.iso` (label `alpine-virt 3.25.0 aarch64`): `qvirt
    templates` lists the seven `-arm64` templates with `aarch64` in `ARCH`; `qvirt create aarm --iso
    <it> --disk 2` picks `alpine-arm64`, `machine.toml` has `arch = "aarch64"` and
    `machine = "virt-11.1"`, and the machine directory has `efivars.qcow2`. Started, its
    `/proc/<pid>/cmdline` has `-machine virt-11.1,pflash0=fw-code,pflash1=fw-vars`, `-accel tcg
    -cpu max`, `virtio-scsi-pci` with `scsi-cd` on `scsi-id=0`, `virtio-gpu-pci`, `usb-kbd`.
    In about a minute and a half the guest shows its login on the screen; typed in by `qvirt
    type`, `uname -m` is `aarch64`, `/sys/firmware/efi` is there, `/sys/block` has `sr0` (QEMU
    CD-ROM) and `vda`, the input devices are the USB tablet and keyboard, `udhcpc` gets
    10.0.2.15. The ISO goes out and in again while it runs (`--cd 1 --eject`, `--iso`); `qvirt
    save` and `start` bring it back where it was. `qvirt create` of an ARM template with
    `--firmware bios`, `--disk-bus sata` or `--firmware uefi-secure-boot`, and `qvirt set aarm
    --tpm`, are refused with the NotOnArm text. In the window "Огляд" says "Alpine Linux (ARM
    64)", "aarch64 virt-11.1" and "QEMU_EFI.fd", and "Екран" shows the guest; in the new machine
    form "Архітектура" "ARM 64" leaves the ARM templates and the boards in the system list, "Інший
    Linux" chosen.
36. Boards and system images. With `2026-12-16-raspios-trixie-arm64-lite.img.xz`: `qvirt
    templates` lists `rpi3`, `rpi4` and `rpi5` with `board raspi3b` or `raspi4b` and
    `armbian-arm64`. `qvirt create pi --os rpi4` is refused with `a board starts from an image of
    its system: give one`, with the Alpine ISO as `--image` with `... is an ISO image`, with
    `--memory 4096` with `a raspi4b has 2 GiB of memory and 4 processors, and no other`. `qvirt
    create pi4 --image <it>` picks `rpi4` by the name and writes `machine = "raspi4b"`, `disk_bus
    = "sd"`, `cd = []` and a raw `disk.img` of 8 GiB with the image's two partitions (`fdisk -l`).
    Started, `$XDG_RUNTIME_DIR/qvirt/<uuid>/boot/` has `kernel`, `initrd` and `board.dtb`, and the
    command line `-machine raspi4b`, `-append` with `8250.nr_uarts=1 watchdog_disarm=0
    systemd.watchdog_sec=off` before `cmdline.txt`. The guest grows its root partition, reboots
    once and in about five minutes asks the keyboard layout and a user: typed in by `qvirt keys` and
    `qvirt type`, it logs in; `uname -m` is `aarch64`, `/proc/device-tree/model` "Raspberry Pi 4
    Model B", the input devices are QEMU's USB keyboard and tablet, the card `eth0` or `usb0` by
    its address (`cdc_ether`) with a 169.254 address, and with a connection of its own (`nmcli con
    add type ethernet ifname eth0`) 10.0.2.15 and a ping of 10.0.2.2. The same image as `--os rpi3
    --disk 4` gives a 4 GiB card, `-machine raspi3b -m 1024M` and `bcm2710-rpi-3-b.dtb`, and the
    same first start. `qvirt save` of a board is refused by QEMU (`State blocked by
    non-migratable device '1.3/usb-net'`) and the machine runs on; `qvirt stop` with `a board has
    no power button`. In the window "Огляд" has "Плата" "Raspberry Pi 3 Model B", "Прошивка" "Ядро
    з SD-карти", the disk on SD and the card "USB Ethernet". With
    `Armbian_26.11.3_Uefi-arm64_trixie_current_6.18.65_minimal.img.xz`, `qvirt create arm
    --image <it>` picks `armbian-arm64`, makes a qcow2 of 8 GiB and `efivars.qcow2`; started, the
    guest boots UEFI to its first login setup in about two and a half minutes and takes the
    keyboard. A board's SD card grows to its whole size on the host as the guest writes it;
    with less free than that, `qvirt create` and `qvirt start` of the board refuse (`sd_room`).
37. Import from VirtualBox, with no VirtualBox on the machine: a VDI made by `qemu-img create -f
    vdi` holding a copy of the Alpine ISO's boot (`dd` of the ISO into it) and a `.vbox` written
    by hand in the 7.1 layout - an `Alpine Linux` machine (`OSType="Linux26_64"`), BIOS, the VDI
    on SATA, the ISO in a DVD drive, a NAT card with a forward `2222 -> 22` and an internal network
    card. `qvirt import <it> --dry-run` prints the plan and makes nothing; `qvirt import` copies the
    disk into `disk.qcow2` and makes the machine, which boots; `--link` makes one on the VDI itself.
    A `.vbox` with a nested `HardDisk` is refused with `the machine has snapshots`; a disk held open
    by another process (`sleep 1000 < disk.vdi &`) with `is open in process`. In the window
    "Імпорт" opens the chooser, then the dialog with the plan, the notes and the copy's size;
    "Імпортувати" makes the machine and selects it. The copy's progress, with a VDI of 5 GiB of
    `/dev/urandom` (an empty one copies at once): unthrottled it takes some 9 s on the VM, so the
    session's writes are held to 70 MB/s for the check (`systemctl set-property --runtime
    user@1000.service "IOWriteBandwidthMax=/dev/sda 70M"`, undone with `"IOWriteBandwidthMax="`)
    and the copy takes about a minute. `qvirt import` in a terminal (`script -qfc`) rewrites one
    line `copying the disks: N% (...)`; `dbus-monitor` sees `ImportProgress` every 400 ms, 0
    first and the total last. In the window the bar under the scroll grows with "Копіювання
    дисків: N% (... з 5,0 ГБ)" while the main window selects other machines; a dialog closed with
    "Скасувати" mid-copy and a second one opened stay apart - the first import's machine comes
    into the list, the second dialog stays as it was. Every copy takes as much as its disk: mind
    the VM's space.
    Appliances, with `~/.qvirt` a link to a disk of its own (`/data`) and the files in
    `/data/ova`: Photon OS 5.0 of packages.vmware.com (ovftool: UEFI, `VirtualSCSI`, `VmxNet3`, a
    SHA1 manifest and a certificate), the Ubuntu 24.04 cloud image (the same layout, SHA256) and
    a VirtualBox 7.2 export of Windows XP (OVF 1.0 with its `vbox:Machine`, 13 GB, no manifest).
    `--dry-run` reads each in under a second, with its notes; `--link` is refused. The imports
    copy out of the archive: the progress line `checking and copying the disks`, XP's 19 GB copy
    in under two minutes under the link's target (`statvfs` follows the link: the root had
    16 GB free). Under TCG Ubuntu boots to its login and XP to its desktop; Photon's GRUB starts
    from the copy under UEFI and its `-esx` kernel then shows nothing. One byte changed in the
    Ubuntu OVA's disk is refused by its sum (`... does not match the sum in the appliance's
    manifest`), and no machine is left. The `.ovf` of the unpacked Photon reads as its `.ova`.
    XP's archive deleted while its disks are copied: the import goes on to its end.
    In the window the chooser offers `import-filter`, the dialog has no toggle, the copy's size
    under the fields and no MAC line for a card that brings none, and the bar under it
    `import-checking`.
38. Shared folders, with a systemd guest of a kernel since 5.4 and two directories of the host, one
    of them with a comma and a space in its name. `qvirt set NAME --add-folder A --add-folder B
    --folder-read-only`: `qvirt folders` prints both `ready`; a directory that is not there, a file
    and a taken name are refused, and `machine.toml` stays as it was. A machine without folders has
    the command line of the package before.
    After `start` both are `shared`, there is a unit `qvirt-<uuid>-folder-<n>.service` for each, and
    the guest mounts them with the printed command. Root and the user with uid 1000 write to the
    first, and on the host the files are the user's; uid 1001 and a write to the second are
    refused. The same for a user without a line in `/etc/subuid` and `/etc/subgid`.
    `save` and `start` keep the mounts and the files the guest had open; with one directory renamed
    away the folder is `missing`, `start` refuses by its name and the state stays. After the guest's
    own power-off no unit of the machine and no `fs<n>.sock` are left.
    `systemctl --user kill -s KILL` of the first folder's unit: within seconds it is `lost`,
    `FoldersChanged` comes, the second folder and the guest work, `save` is refused; it stays `lost`
    over a restart of the daemon. With a program of the guest hung in that folder "Вимкнути" may not
    end the guest, `qvirt kill` does; the next `start` brings the folder back.
    `systemctl --user daemon-reload` with the machine running: the folders stay `shared`. So they do
    after `systemctl reload 'user@*.service'` as root, ten times in a row, and after `pacman -U` of
    a package with a user's unit: `save` and `snapshots --create` work, and a virtiofsd killed after
    that is `lost` within seconds.
    A saved state whose part of virtiofsd is damaged (in `state.sav` the bytes after the first
    `vhost-user-fs-backend`): `start` says that the state did not load and that virtiofsd may have
    been updated, the state stays, no unit is left.
    `qvirt import` of a `.vbox` with three folders, one of them not on the host: two come, the third
    is noted, and so says the import window. One with the home directory for writing: the plan and
    the window say it comes read-only and why, and the machine imported has it so, with `--link` too.
    The window: "Огляд" has a line for each folder, and one with a path of 130 characters breaks and
    leaves the screen its width, as do a disk and an ISO with a name of 90 characters without a space; the folder's page copies the command and the line of `/etc/fstab`,
    a Windows guest has neither; a wrong name closes "Застосувати" and the bar says why; a lost
    folder opens the dialog "Спільну папку втрачено".
    What a guest can replace, with a folder shared for writing. Refused by the texts of
    [01-overview.md](01-overview.md): a disk, a disk behind a link outside the folder, `--image`, a
    `.vbox` and a folder from inside it; the directory of a machine's disk and `~/.qvirt` for
    writing. A machine that had a disk there before does not start, and the window shows the whole
    text. An ISO in the folder boots, changes live and stays through `save` and `start`;
    `query-fdsets` has one set per such drive. With a link to a file of the host in its place the
    start and the live change are refused, no unit is left. A state saved with the ISO read by its
    path loads after its folder is opened for writing, and the other way round.
    The daemon killed between the start of QEMU and `cont`: the next one stops that QEMU, the
    machine is `stopped`, a saved one `saved`; a machine the user paused stays `paused`.
39. Shared folders of a Windows guest: Windows 10 or 11 with the guest tools of the drivers disk and
    two folders, one with a Ukrainian name, its page open in the window. Stopped, starting and with
    the tools missing, the button is off and the line says why; once Windows is up it is "Не
    підключена" by itself. The button: "Папки підключаються", the rest of the window works; the
    window closed meanwhile, the daemon goes on, and `qvirt folders NAME` ends with a drive for each.
    The first press installs WinFsp and takes minutes without KVM. In Windows both are drives of
    Explorer, `qvirt list` and `qvirt guest` answered meanwhile, no `.msi` is left beside
    `virtiofs.exe`, `VirtioFsSvc` is as it was.
    Pressed again nothing changes. `qvirt folders NAME --connect` with the page open: the page says
    "підключаються", then the letter.
    With "Завершити роботу" of Windows (fast startup) one folder is taken off the stopped machine and
    another added: after the start the one that stayed has its letter, the button drops the first
    and connects the second. `save` and `start` keep the drives and a program that writes there.
    `systemctl --user kill -s KILL qvirtd` in the middle of the first press: the next one ends it.
    The same under `qvirt folders NAME --connect` with the page open: it leaves "Папки
    підключаються" by itself.
40. Snapshots of a UEFI machine with a TPM and a second disk given from outside its directory.
    `qvirt snapshots NAME --create one`, start, a file written in the guest on both disks, `save`,
    `--create two`: `qemu-img snapshot -l` of every image shows two tags that are the ids,
    `snapshots NAME` one after the other. `--restore one`: `stopped`, the guest has no file;
    `--restore two`: `saved`, `start` goes on with the program that ran and the file is there.
    A processor and a new disk added after `one` are gone after going back to it, the new disk's
    file is not.
    The machine running, with a shared folder mounted and a program that counts in memory:
    `--create three` - the window says it is paused, then running, the program goes on, the folder
    and `/sys/class/tpm/tpm0/pcr-sha256/0` read. `--restore three` a minute later: it runs, the
    count is what it was then. `--delete three`: it runs on, `du` of the images is smaller.
    Paused, `--create` leaves it paused, and `save` of it works. `--restore one` turns it off.
    `systemctl --user kill -s KILL qvirtd` while `--create` writes the memory of a guest with a lot
    of it: the machine is paused, `resume` goes on once QEMU is done, and after the next `--create`
    `snapshots/` has no directory that is not listed.
    `cat /sys/power/mem_sleep` in a Linux guest has no `deep`, `powercfg /a` in Windows no S3.
    A guest put to sleep all the same (a write of `0x2400` to the port `0x604`): `--create` is refused,
    also when it was paused in its sleep, and its QEMU runs on.
    With BIOS on, `efivars.qcow2` stays, and UEFI on again boots with the same variables.
    A board, and a machine with a VDI disk: refused, the disk by its number and file.
    `qvirt delete NAME`: the given image has no snapshot left.
    The page "Знімки": six tabs fit the window at 900x480, at a zoom of 200 % too. "Створити знімок"
    opens the question with "Знімок N" selected, Enter takes it, a taken name says so. "Повернутися"
    with the checkbox on leaves one more snapshot; Escape and "Скасувати" change nothing. What
    `qvirt snapshots` does shows up by itself. A machine with a VDI disk: the button is gray, the
    reason beside it.
41. USB devices of the host. Without a stick at hand `modprobe dummy_hcd` and `modprobe g_mass_storage
    file=IMAGE removable=1` plug one in, `rmmod g_mass_storage` unplugs it. A running Linux guest,
    the stick mounted by the file manager. "Пристрої" -> "USB" of the screen window: the device is
    listed, chosen it asks for the password with the device's name; meanwhile the machine and the
    window work. Then: the check is on, the host has neither the mount nor the disk, the guest has
    it (`lsusb`, `lsblk`), `qvirt usb` names the machine. Unticked: the host mounts it again, the
    guest has none; ticked again no password is asked for.
    A keyboard or a mouse of the host is a folder of the menu, with the gray "Хост лишиться без
    нього" over "Підключити до машини", and the page "USB" warns of it too.
    `qvirt usb NAME --detach PORT` while the password window is open: the window goes away by
    itself, `--attach` ends with an error, and the next `--attach`, of this device or another, asks
    at once. The machine is given the device and the window is open: turned off by `stop` and by its
    guest, `save`, `snapshots --restore`, QEMU killed - the window goes away each time, another
    machine is given a device at once, and the next start asks for this one again. The same with the
    device being given from the menu or the page "USB": no window shows an error.
    The password refused: the machine runs on, the page "USB" says why, the disk is mounted back. A
    file open on the stick: refused by its path, and the same for a swap, LUKS or btrfs partition of
    root's. A second machine: refused by the first one's name.
    Unplugged and plugged in again: the guest loses it and gets it, without a password. The machine
    stopped and started: it has the device. `save` and `start`, `snapshots --create` and `--restore`
    with the device in and with it unplugged meanwhile: the guest goes on in both.
    `systemctl --user restart qvirtd`: `qvirt usb NAME` says `connected`, `--detach` works.
    `systemctl --user kill -s KILL qvirt-<uuid>`: the host has the disk again.
    From ssh `qvirt usb NAME --attach PORT` of a stopped machine is remembered; with nobody at the
    computer and the machine running it is refused with `there is no program in the session to ask`.
    What was given is refused to others. `echo 0 > authorized_default` of the guest's root hubs keeps
    it from setting the stick up; attached so, and after `USBDEVFS_RESET` in the guest too, the host
    has no driver on the stick and a second `Open` of the helper answers `Held`. Set up in the guest,
    with a reset after it: the guest reads on, the host has no disk, `Open` is refused. A caller of
    `Open` killed at any moment before the answer: the host's driver is on the stick. Storage without
    a disk (`echo 1 > /sys/block/sdX/device/delete`), a reader without a card (`g_mass_storage` without
    `file`) and a keyboard (`--input`) are given and come back. `save` or `kill` and `start` at once,
    and `start` after QEMU was killed, many times in a row: the guest has the stick each time.
    The group: outside it the password window comes; `usermod -aG qvirt-usb USER` and a restart of the
    computer, then none comes; from ssh `Open` answers `NobodyToAsk` to a member too. Take the user
    out again.
42. Window and daemon of different builds. Install the new packages without restarting the daemon
    and open the window: the dialog "QVirt оновлено" with text about the service; "Перезапустити"
    - the `qvirtd` journal has a new start and a take-over of running machines, the window opens
    again without the dialog, `qvirt ping` prints the build of the new package. A window opened
    before the installation, after it: `readlink /proc/<pid>/exe` ends in `(deleted)`. "Закрити",
    Escape and the close button of the dialog each end the program with its screen windows;
    `qvirt list` shows the machines still `running`.
43. Hover, drag, wheel and held keys, on a guest with a desktop. What the guest gets is read from
    its `/dev/input/event*`. `qvirt pointer` on a button of a panel shows its tooltip in the next
    `qvirt screenshot`. `qvirt drag` takes a window by its title bar to the edge of the screen; the
    same by `hold --button left`, `pointer` at the edge, `screenshot`, `release --button left`: the
    picture shows where the window is going to be. `hold Alt`, `keys Tab Tab`, `screenshot`,
    `release Alt`: the picture has the window switcher, and in the guest Alt goes down once and up
    once, also with `keys Alt+Tab`, `click` and `scroll` in between; each command prints `held:
    AltLeft`. `hold Ctrl` and two clicks pick two files. A key held and left alone is up after a
    minute, `qvirtd` logs it and the next command of input says so once; `exec` every half a minute
    keeps it down, and `screenshot` does not. `busctl --user call fun.wmde.QVirtd /fun/wmde/QVirtd
    fun.wmde.QVirt.Manager1 Hold sasasb UUID 1 Alt 0 true`: the key goes up as soon as `busctl`
    ends, and one held by a client killed with 9 goes up too. With a key and a button held, `pause`,
    `save`, `snapshots --create`, `reset` and `stop` let go of both before the guest stops; a drag
    with `--time 5000` ends in the `pause` with `the drag was cut short`; `snapshots --restore`
    comes back with nothing held; so does `systemctl --user restart qvirtd`, on a guest that runs
    on. Every name of `keymap_table.rs` held and released: QEMU lives, no key is left down.
44. Deletion: `qvirt delete` of every created machine (`alpine`, `alpine2` or `alpine3`, `spare`,
    `solo`, `probe`, `plain`, `forced`, `w11`, `w7`, `xp`, `w10`); the machine directories in
    `~/.qvirt/machines/` disappear, `~/extra.raw` stays, the window shows "Віртуальних машин ще
    немає".
