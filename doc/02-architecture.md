# Architecture

## Machine creation

`Manager::create_machine` in `qvirtd/src/manager.rs`, after the checks from
[01-overview.md](01-overview.md); by this point the name is trimmed at the edges and the group name
is normalized by `group::normalize`:

1. Template: `template::find(os)`. Numbers are taken from `options`, and what is missing there from
   the template; `hardware_of` assembles the hardware (shared with `UpdateMachine`; the base is the
   template hardware): values are parsed by the `parse` of the enums, then `Hardware::conflict`.
2. Machine type: `-machine help` of the architecture's QEMU (`qemu::binary`); the chipset alias (`Hardware::chipset`: `q35`,
   `pc` with an `ide` disk) is expanded to a type with a version (`machine_type_of`,
   `qemu::resolve_alias`). This type is written to `machine.toml`, and the machine stays on it when
   QEMU is updated.
3. Firmware (`find_firmware`): `bios` has none; `uefi` and `uefi-secure-boot` use
   `firmware::find_uefi` for the machine's architecture, this type and the Secure Boot flag.
4. Storage devices: the disk `disk.qcow2` (`Disk::first`), a CD drive with the ISO from `options` or
   empty and, if the hardware has `drivers`, a drivers drive after it. A board has its SD card
   `disk.img` and no drive ([05-templates.md](05-templates.md)).
5. uuid v4 and the directory `~/.qvirt/machines/<uuid>/`. Then `Shared::build`:
   - `make_disk`: `qemu-img create -q -f qcow2 disk.qcow2 <disk_gib>G`; with a system image the disk
     is made of it (`import_image`). How large an `.img.xz` is unpacked nobody knows before, and a
     small one may hold terabytes of zeros: `unpack` writes what `xz` gives, and stops when less
     than `SPARE` (1 GiB) would stay free, by `statvfs` and by what was free before less what it
     wrote - a file system may count the last writes later (`roomy`). `convert`, which makes the
     disk of the image, looks at the same every `ROOM_LOOK` (100 ms) and ends `qemu-img`;
   - for a machine with TPM, the directory `tpm/` with mode 0700 (`create_tpm_state`): the TPM keys
     are a secret of the machine;
   - for a UEFI machine (`create_efivars`), `qemu-img convert -q -f <template format> -O qcow2
     <variables template> efivars.qcow2` - its own copy of the UEFI variables, in qcow2 at once; a
     BIOS machine has no such file;
   - `machine.toml` through `Dirs::save`.
6. A failure of any step deletes the whole directory. Success is `MachinesChanged`; for a machine
   with a drivers drive, also `Shared::fetch_drivers`.

Programs are looked up in `PATH` (`which`); a missing program is a refusal
`<program> is not installed`.

### Import from VirtualBox

`qvirt_lib::vbox::plan` reads a VirtualBox machine's settings file (`.vbox`) into a `Plan` of a
QVirt machine and `ImportNote`s on what does not come along. It reads the layout of VirtualBox
6.1 and 7.0, where the processors, the chipset and the clock are in `Machine/Hardware`, and the
one of 7.1 (settings 1.20), which moved them into `Machine/Platform`; a `Platform` of another
`architecture` than `x86` is refused (`an ARM VirtualBox machine is not imported`).

| VirtualBox | QVirt |
|---|---|
| `Machine@name`, the first part of `Groups/Group@name` | the name; the group, a nested path noted (`nested-group`) |
| `Machine@OSType` | the template (`vbox::template_of`, [05-templates.md](05-templates.md)): its id and icon only |
| `Hardware/Memory@RAMSize` (MiB), `CPU@count` | memory, processors |
| `Hardware/Firmware@type` `EFI`, `EFI32`, `EFI64`, `EFIDUAL` | `uefi`, noted (`uefi-variables`: the NVRAM file, its boot entries and Secure Boot, stay); anything else `bios` |
| `Hardware/TrustedPlatformModule@type` `v2_0`, `Swtpm` | a TPM, noted (`tpm-state`); `v1_2` none, noted (`tpm-1.2`) |
| `RTC@localOrUTC` `UTC` | `utc`; anything else, and none, `localtime`, as VirtualBox's default |
| `Hardware/Paravirt@provider` `HyperV` | Hyper-V; `Default` or none the template's; any other none |
| `Hardware/USB/Controllers/Controller@type` `XHCI` or `EHCI`, or none | `xhci`; `OHCI` alone `uhci` |
| `Hardware/Display` | `vga`; `accelerate3D` noted (`3d`) |
| `StorageController@type` `AHCI`, `PIIX3`/`PIIX4`/`ICH6`, `VirtioSCSI` | `sata`, `ide`, `virtio`; any other (`NVMe`, `LsiLogic`, `BusLogic`, `LsiLogicSas`, `USB`) `sata`, noted (`controller`) |
| `AttachedDevice` `HardDisk`, in controller, port, device order | the disks; the image from the machine's `MediaRegistry/HardDisks` by uuid, relative to the settings file's directory, `VDI`, `VMDK`, `VHD`, `VHDX`; the first is the machine's bus |
| `AttachedDevice` `DVD` | a CD drive with the image of `MediaRegistry/DVDImages`; an image not there or a host drive an empty drive, noted (`cd-empty`) |
| `AttachedDevice` `Floppy` | none, noted (`floppy`) |
| `Hardware/Network/Adapter` with `enabled="true"`, by `slot` | the cards: the model (`Am79C970A`, `Am79C973`, `Am79C960` `pcnet`; `82540EM`, `82543GC`, `82545EM` `e1000`; `82574`, `82583V` `e1000e`; `virtio`; any other `e1000`, noted), `MACAddress`, `cable` |
| `Adapter/NAT/Forwarding` | NAT and its forwards: `proto` 0 UDP and 1 TCP, an empty `hostip` every address (`0.0.0.0`) as VirtualBox has it |
| `Adapter/InternalNetwork@name` | an internal network of that name, what `network::valid_name` refuses a dash |
| `BridgedInterface name=<device>` | a bridged card on the bridge `bridge::bridge_for` finds for the device - the device itself when it is a bridge, else the bridge it is a port of - if the ACL file allows it (or cannot be read); else NAT, noted (`bridge`). `read_import` does it, so `InspectImport` shows what `ImportMachine` makes; with `ImportOptions::bridges` false `ImportMachine` puts every bridged card on NAT instead (`drop_bridges`, noted `bridge-off`), the cable as it was |
| any other attachment (`HostOnlyInterface`, `NATNetwork`, ...) | NAT, noted (`network-mode`); no attachment: NAT with the cable out, noted (`not-attached`) |
| `Machine@stateFile` | nothing: the machine comes powered off, noted (`saved-state`) |
| `Snapshot`, `currentSnapshot` | noted (`snapshots`) |
| `Hardware/SharedFolders/SharedFolder`, up to `MAX_FOLDERS` | the shared folders: `hostPath`, `name` as a tag (`folder::free_tag`: `My docs` is `My-docs`), read-only without `writable="true"`; noted that the guest mounts them anew (`folders-mount`). A directory that is not there or closed to the user stays behind, noted (`folder-missing`): the machine would not start with it. One for writing may come read-only (`folder-read-only`) and one may stay behind (`folder-replaceable`): "What a guest can replace" below tells which. An appliance's folders all stay, noted (`shared-folders`): their paths are the computer's it was exported on, and here would give the guest whatever has the same path |

What is refused: a file that is not a VirtualBox machine, a machine without a disk, a disk not in
the machine's own media registry (VirtualBox's global one, of settings older than VirtualBox 4,
is not read), a disk of another format, and a disk that is a difference image - a nested
`HardDisk` of the registry, which a machine with snapshots runs on: QEMU does not read
VirtualBox's difference images (`the machine has snapshots: ... delete the snapshots in
VirtualBox and import it again`). The machine's video is VGA and its drivers drive none; a UEFI
machine's IDE first disk goes on SATA (`ide-to-sata`), as IDE makes an i440FX machine that boots
BIOS; the other disks go on the controller the machine has, as a change of bus moves them. More
disks, drives or cards than a machine has stay behind, noted (`too-many`), and so do the disks off
virtio and the drives the controller has no place for (`storage::controller_places`: 6 SATA ports,
4 IDE places), the drives before the disks: the plan `InspectImport` shows is the machine
`ImportMachine` makes.

`InspectImport` reads the file (16 MiB at most, an absolute path) and returns the plan
(`ImportPlan`) with each disk's size and what it takes (`qemu-img info`) and `sources`, every
file of the host the import reads - the disks and the images - and every directory it shares
with the guest. `ImportMachine` reads the file
again under the creation lock and refuses, before anything is written:

- a source not among `sources` when the caller gave them, both canonicalized: the settings file
  changed since it was inspected, or names a file the caller did not allow;
- a disk that is not there, that another process of the user has open (a VirtualBox running the
  machine, found by the links in `/proc/<pid>/fd`), or that `qemu-img` finds in another format
  than the settings file says (an image reading another file is refused as an attached one is);
- a taken name the caller gave; VirtualBox's name, taken, gets " (2)" and on;
- without `link`, copies larger than the free space of `~/.qvirt/machines` (`statvfs`).

Then it makes the machine as `CreateMachine` does: the machine type, the UEFI code and
`efivars.qcow2`, the TPM's directory, and the disks: without `link` each copied into qcow2
(`qemu-img convert -p`, `disk.qcow2`, `disk-2.qcow2` and on), with `link` the VirtualBox images by
their absolute paths, which VirtualBox and QVirt then share. A failure removes the machine's
directory; the VirtualBox machine is not touched in either way.

The copy is one long call, so its progress goes out as signals. `convert_progress` reads the
`(12.34/100%)` lines `qemu-img convert -p` prints on its stdout, each ended by a carriage return
(`progress_of`), and sets the bytes done over all disks, each disk weighed by what its image
takes, in a `tokio::sync::watch`. A task of its own sends the latest value as `ImportProgress`,
waits `PROGRESS_STEP` (400 ms) and the next change, so a fast copy sends few signals; it sends
`total` before the call answers.

### Import of an appliance

An appliance is an `.ova`, a tar archive of a descriptor (`.ovf`), a manifest (`.mf`), maybe a
certificate (`.cert`) and the disks, or an `.ovf` with those files beside it.
`qvirtd/src/appliance.rs` reads one by its extension (`ova::is_appliance`); every other file is
read as a `.vbox`.

- `.ova`: `ova::index` reads the archive's headers in place - ustar, pax's `path` and `size`, GNU
  tar's long names and base-256 sizes, each header's checksum - into `Member`s: a name (without a
  leading `./`), the offset of its bytes, a size. A file running past the archive's end, a header
  that does not read and more than 4096 files are refused. The descriptor is the first `.ovf`,
  the manifest the first `.mf`; a `.cert` is noted (`signature`): the signature is not checked.
- `.ovf`: its files are under its directory by relative names - a URL, an absolute name or `..`
  is no file of it - and its manifest and certificate are the files of its name with `.mf` and
  `.cert`. The manifest is read before a caller sees what the import reads, so one that leads
  out of the descriptor's directory (a link, by the canonical paths) is refused, not read.

A manifest's refusal names its line by number and quotes nothing of it: the file may be any file
a link points to.

`ovf::plan` reads the descriptor. When its `VirtualSystem` has VirtualBox's own `vbox:Machine`
(every VirtualBox export), that element goes through `vbox::machine_plan` as a `.vbox`'s `Machine`
does, with the table above and the same notes; its drives' disks are the appliance's `Disk`s by
`vbox:uuid` (braces and case ignored). Otherwise the standard sections make the machine:

| Of the descriptor | Becomes |
|---|---|
| `VirtualSystem/Name`, else `@ovf:id` | the name; no group |
| `OperatingSystemSection` | the template: VirtualBox's `vbox:ostype` or `vbox:OSType` through `vbox::template_of`; `VMware`'s `vmw:osType`; the CIM number `@ovf:id` (the table of VirtualBox's `ovfreader.h`, up to Windows 10); the words of `Description`; else the generic one |
| `DeploymentOptionSection` | the items of its default configuration (`ovf:default`, else the first) are read, those of the others not |
| `Item` 3, 4 | processors; memory in MiB by `AllocationUnits` (`byte * 2^20`, `MegaBytes` and the like) |
| `Item` 5, 6, 20 | controllers: IDE; virtio-scsi as virtio; AHCI as SATA; another SCSI or storage controller (`lsilogic`, `VirtualSCSI`, NVMe) as SATA, noted (`controller`) |
| `Item` 17 | the disks, by their controller's place in the section and `AddressOnParent`; `HostResource` `ovf:/disk/ID` names the `Disk`, its `fileRef` the `File` |
| `Item` 15, 16 | empty CD drives; one with a file of the appliance noted (`cd-empty`) |
| `Item` 14 | noted (`floppy`) |
| `Item` 10 | a NAT card: `E1000`, `E1000e`, `PCNet32`, `virtio` as they are, another model (`VmxNet3`) as e1000, noted (`nic-model`); a `Connection` other than NAT or `None` (`VMware`'s word for no network) noted (`network-named`); the MAC of `Address` when it has one, else the machine's own, which the plan shows empty |
| `Item` 23 | xHCI for an xHCI or EHCI controller, else UHCI |
| `vmw:Config` `firmware=efi` | UEFI, noted (`uefi-variables`); else BIOS |
| the rest | the template's video, clock, Hyper-V and TPM |

`StorageItem` and `EthernetPortItem` of OVF 2 are read as `Item`s. What is refused: a file that is
no OVF appliance, several machines (`VirtualSystemCollection`), none, a machine without hardware
or without a disk, a disk without a file, compressed (`ovf:compression` other than `identity`),
in chunks (`ovf:chunkSize`), of another format than VMDK (`ovf:format`) or whose file is not there.

The disks are never unpacked. `Import::qemu_name` names a disk in an `.ova` for QEMU as the
archive's bytes at its offset, `json:{"file":{"driver":"raw","offset":N,"size":S,"file":{"driver":"file","filename":ARCHIVE}}}`,
and `qemu-img` gets `-f vmdk` beside it; a disk of an `.ovf` is its file. What its copy takes is
what `qemu-img measure -O qcow2` reckons (`copy_size`): `ImportDisk.used` and the space check use
it, as the archive's VMDK is compressed; `ImportMachine` refuses a disk it cannot reckon. `link` is
refused: the disks are in the archive, and QEMU writes no streamOptimized VMDK.

A VMDK may be a descriptor that names other files as the disk's parts, and a guest given such a
disk would read whatever file of the user's it names. So `InspectImport` and `ImportMachine` take
a disk in an archive only when it stands alone (`member_format`):

- its bytes begin with `KDMV` and its header gives a size (`Archive::sparse_vmdk`). One without a
  size has a descriptor in it, and QEMU opens the files that names before it says anything: it is
  refused before `qemu-img` sees it;
- `qemu-img info` finds one extent, itself.

The archive is opened once, in `read_ova`, and stays open to the end of the import (`Archive`): the
index, the check of the disks, the manifest's sums and the copies all read this file, by the name
`/proc/<pid>/fd/<n>`. The copies take minutes, and whoever may delete the archive and put another
one in its place meanwhile gets nothing of the second one copied.

The manifest's sums are checked by coreutils' `sha1sum`, `sha256sum` or `sha512sum`, fed the
file's bytes (`appliance::verify`): `InspectImport` checks the descriptor's, `ImportMachine` the
disks' before it copies them, on the same `ImportProgress` (its `total` is the bytes checked and
the copies' together). A sum that differs refuses the import (`... does not match the sum in the
appliance's manifest`). A file the manifest gives no sum for is not checked.

### Machine update

`Manager::update_machine` holds the lock `Shared::creating` the whole time: a name that was checked
to be free stays free until the write, and `SetGroup` does not write a file over it. Order:

1. `Manager::load`, the machine lock (`Shared::hold`, section "One request per machine"), the state:
   a machine with QMP is `running` (paused is not told apart from it), otherwise `Shared::at_rest`.
   For a machine without QMP the QEMU unit must not be active (`Shared::not_running_unheld`).
   `allowed(state, changes)` refuses while nothing on disk is touched: for a machine with QEMU and
   for `saved` - if `MachineChanges::needs_stopped`.
2. Checks before the first change on disk, in order: the name (`valid_name`, not taken by another
   machine), the icon (`icons::known`), the memory and processor ranges; disks (`plan_disks`,
   below); hardware (`hardware_of`: the base is the machine hardware, the machine bus is the bus of
   the first disk from `disks` if it is given, then `Hardware::conflict`); disk buses
   (`storage::settle_buses`); drives (`CdInfo::to_cd`: the image path is absolute; an image new to
   its drive is a file and passes `guard::image`) and whether drives may change in this state (for `saved` - not at all, for
   a machine with QEMU - only images, `only_media_changes`, and the boot places of the drives do not
   change either); the hardware `drivers` against the drives; `storage::check`; for changed
   hardware - the machine type and firmware (table below); network cards (`cards_of`,
   `follow_machine_model`, for a machine that is not `stopped` - `only_live_changes`, and the boot
   places of the cards do not change either); the boot places of disks, drives and cards are closed
   up (`boot::Places::settle`) when at least one of the three lists changes. Every checked value
   goes into the in-memory copy of `Machine`.
3. Steps 3-7 are done by `Manager::apply`, each step done is recorded in `Undo`. Disks: a new one -
   `make_disk` (`qemu-img create -q -f qcow2 <file> <N>G`, the `info` line
   `disk <path> made for <name> with <N> GiB`), a growing one - `qemu-img resize -q -f <format>
   <path> <bytes>`.
4. Hardware files: `create_efivars` on a switch to UEFI, `create_tpm_state` for TPM without the
   directory `tpm/`.
5. Images in drives. A machine without QEMU - only a write to `machine.toml`. A machine with QEMU -
   QMP for every drive except the drivers drive whose image changed (`change_medium`, `id` is
   `qemu::cd_id`): image set - `blockdev-change-medium` (`id`, `filename`, `format` = `raw`,
   `read-only-mode` = `read-only`, `force` = true), one of a folder a guest writes in by its
   descriptor (section "What a guest can replace"); image removed - `eject` (`id`, `force` =
   true). `force` in both: the guest keeps the tray locked while the disc is mounted, and QEMU
   would refuse.
6. Network: live changes, section "Network" below.
7. `Dirs::save`, the `info` line `machine <name> changed`; for a machine with a drivers drive -
   `Shared::fetch_drivers`; `MachinesChanged`.

A failure at steps 3-7 returns the error of that step, `machine.toml` stays as it was, and
`Undo::run` reverts what was done, the last first: the cards of a running QEMU get the reverse
change (`apply_network` with the new card as the old one), the drives get their previous images
(`change_medium`), new disks and a new `efivars.qcow2` are deleted. A grown disk stays grown: the
file holds no volume. A revert that failed is an `error` line in the journal.

Hardware and machine type on update:

| Change | What is done |
|---|---|
| chipset (`Hardware::chipset`: machine bus `ide` against the others) | machine type anew from `machine_type_of`, the new type with version in `machine.toml` |
| firmware, or the machine has no `[firmware]` | `find_firmware` for the new type and firmware; in `machine.toml` the new code and format, or no `[firmware]` |
| from BIOS to UEFI | `create_efivars`: its own `efivars.qcow2`; the one snapshots kept, if there is one (section "Snapshots") |
| from UEFI to BIOS | `efivars.qcow2` is deleted after `machine.toml` is written; a failed deletion is an `error` line in the journal. It stays while a snapshot is kept in it |
| between `uefi` and `uefi-secure-boot` | `efivars.qcow2` stays, the firmware code changes |
| TPM on | `swtpm` must be in `PATH`; no directory `tpm/` - `create_tpm_state` |
| TPM off | `tpm/` stays: the keys in it belong to the machine |
| `folders` | `folder::check`; a directory the machine did not share before must open; `guard::folder` for one it did not share before or shared read-only, so that a folder refused today keeps no other from being changed; with at least one folder virtiofsd must be installed |

`plan_disks` parses `disks` one by one and touches nothing on disk:

| `DiskInfo` | What happens |
|---|---|
| empty `file` | a new qcow2 disk on `bus`: the volume is `size` rounded up to GiB, 1-65536 GiB; the file is `machine::new_disk_file` among the disks of the machine and those already parsed |
| `file` is a disk path of the machine (`Disk::path`) | the same disk with new `bus` and `read_only`. `size` above the current one (`disk_sizes`) is growth, if the format grows (`Format::grows`: `qcow2`, `raw`) and the volume is at most 65536 GiB; below - refusal; `size` 0 or an unreadable current volume - the volume does not change |
| another `file` | an image given to the machine: an absolute path to a file, not in a folder a guest writes in (`guard::file`), not a disk of any machine (`swap::same`: by device and inode, as the path may have links in it), not ISO 9660 (`iso::volume_label`: the guest would overwrite an installation image, it belongs in a drive). `qemu-img info --output=json` (`image_format`) without `-U`: an image that another program holds open for writing is rejected here, not at start. Parsing is `image_of`: a format from `format`, not from `storage::Format` - refusal; `full-backing-filename` or `backing-filename` present - refusal `it reads another file`, `data-file` in `format-specific.data` present - refusal `its data is in another file`; VMDK parts (`format-specific.data.extents[].filename`) after `canonicalize` lie in the same directory as the image itself, otherwise refusal `its part ... is not beside it`. `qemu-img` has `IMAGE_ANSWER` (30 s) to answer, here and wherever it is asked about an image: a part may be a pipe nobody writes to, and the daemon holds `Shared::creating` meanwhile; `measure` has `MEASURE_ANSWER` (300 s). An image from the directory of the machine itself becomes its own disk again: the file name is written to `file` |

A disk that is not in `disks` leaves `machine.toml`, and its image file stays: an own one - in the
machine directory until `DeleteMachine`, a given one - where it lay.

The command line of a running QEMU is not changed by `UpdateMachine`: it always defines CD drives,
with an image or without, so an image change goes through QMP, not through a restart. The machine
gets new hardware, numbers and disks at the next `Start`.

### Firmware

Firmware selection applies only to `uefi` and `uefi-secure-boot`; `bios` boots the SeaBIOS of QEMU
itself, without descriptors. `qvirtd/src/firmware.rs` reads the QEMU firmware descriptors
(`*.json`) from three directories, from general to specific:

| Directory |
|---|
| `/usr/share/qemu/firmware` |
| `/etc/qemu/firmware` |
| `$XDG_CONFIG_HOME/qemu/firmware`, without the variable `~/.config/qemu/firmware` |

A file of a later directory replaces the same-named file of an earlier one, an empty file hides it.
The remaining descriptors are walked by file name, the first fitting one wins. A descriptor fits
(`firmware::choose`) when:

- `interface-types` contains `uefi`;
- `mapping.device` = `flash`, `mapping.mode` is absent or `split`, and `executable` and
  `nvram-template` are present;
- there is a target with the machine's `architecture` whose template from `machines` (`*` and `?`)
  covers the machine type with version (for Secure Boot it is always q35);
- `features` has, for an ordinary machine (`uefi`), none of the requirements from `REQUIREMENTS`:
  `secure-boot`, `enrolled-keys`, `requires-smm`, `host-uefi-vars`, `intel-tdx`. Capabilities such
  as `amd-sev` do not interfere;
- for `uefi-secure-boot`, `features` has `secure-boot`, and from `REQUIREMENTS` only `SECURE_BOOT`:
  `secure-boot`, `requires-smm`, `enrolled-keys`. `host-uefi-vars` and `intel-tdx` do not fit.

No fitting one is a refusal `no UEFI firmware for <arch> <type>; install edk2-ovmf`, for Secure
Boot - `no Secure Boot UEFI firmware for <arch> <type>; install edk2-ovmf`; for `aarch64` the
package is `edk2-aarch64`. The code file and its
format go to `machine.toml`; the variables template is needed only at creation.

## Start

`Manager::start`:

1. The machine lock (`Shared::hold`); the machine must not be running.
2. The unit `qvirt-<uuid>.service` is active (`unit::active`: `GetUnit`, then the `ActiveState` of
   the unit is neither `inactive` nor `failed`) - its QEMU is running, and the daemon does not hold
   it. QMP answered within `TAKE_OVER_TIMEOUT` (2 s) - the machine is taken over
   (`Shared::take_over`, as in `reattach`), the reply carries no error; one left in the middle of
   its start is stopped, and this start goes on. It did not answer - the
   daemon waits for the unit to end for up to `UNIT_END_TIMEOUT` (3 s, `unit::ended_within`: a QEMU
   unit that has just exited goes a little after its QMP); the unit did not go - a refusal with the
   hint `systemctl --user stop qvirt-<uuid>.service`.
3. `storage::check` checks the disks and drives from `machine.toml`, as on update: the file could
   have been edited by hand; then the cards and ports (section "Network"), then the shared folders:
   `folder::check`, and each directory must open (`folders::present`). `guard::machine` refuses a
   disk or a folder a guest can replace, and `guard::image` opens the images of the CD drives that
   lie in a folder a guest writes in (section "What a guest can replace"). `lone_images` asks
   `qemu-img info -U -f <format>` about each image the machine was given, but a raw one: it was
   checked when it was given, but its file may have been replaced before `machine.toml` was written
   or at any time after, by one that reads another file. An image that does so is refused as in
   `plan_disks`.
4. `$XDG_RUNTIME_DIR/qvirt/<uuid>/` is created with the file `starting` in it, the `qmp.sock`, `qga.sock` and the sockets of all
   `MAX_CARDS` cards left there are deleted: their QEMU is gone, its unit is not active.
5. KVM is enabled if the user opens `/dev/kvm` for reading and writing (`qemu::kvm_usable`). By
   udev's rules anybody does on Arch and Fedora; on Debian and Ubuntu it takes a login at the
   computer itself or the group `kvm`, which a user who comes by ssh has to join.
6. argv: the absolute path of `qemu-system-<arch>` from `PATH`, followed by `qemu::args`.
7. For a machine with TPM, `Shared::start_tpm`, for one with shared folders `Shared::start_folders`
   (sections below). A refusal here stops what of them already runs (`Shared::stop_helpers`).
8. `unit::start`: `StartTransientUnit` of the user systemd manager, mode `fail`, the unit
   `qvirt-<uuid>.service` with the properties `Description` = `QVirt machine <name>`, `ExecStart` =
   argv with every `$` doubled (`exec_argv`: systemd puts the environment in for `$NAME` and
   `${NAME}` and makes `$$` one `$`, so a `$` in a path or a name reaches QEMU as it is), `CollectMode` = `inactive-or-failed`: a crashed machine leaves no unit that would block
   the next start. systemd did not accept the unit - only the units started at step 7 are
   stopped, and a refusal.
9. The daemon connects to `qmp.sock` every 100 ms up to `START_TIMEOUT` (10 s), an attempt not
   longer than the deadline. Failed - `Shared::stop_units` stops the units (`unit::stop`,
   `StopUnit` in mode `replace`) of QEMU, swtpm and virtiofsd; a still-living QEMU does not hold the unit and
   does not block the next `Start`. A refusal with the hint
   `journalctl --user -u qvirt-<uuid>.service`. They are stopped the same way if the saved
   state did not load, and at a failure of step 10.
10. With images opened at step 3 QEMU was started with their drives empty and, unless it loads a
   state, with `-S`: each image goes into its drive (`insert_image`), then `cont`.
11. The file `starting` goes: for a saved machine once its state is loaded, before `state.sav` is
   removed, for another one when its guest runs.
12. `Shared::attach`: the machine is running, `StateChanged` with `running`.

The machine lives in its own unit, separate from `qvirtd.service` and from the window: closing the
window and restarting the daemon do not stop it.

### swtpm

For a machine with TPM (`hardware.tpm`) the daemon starts the TPM 2.0 emulator with
`Shared::start_tpm` before QEMU:

1. The path of the state directory `~/.qvirt/machines/<uuid>/tpm` and of the socket
   `$XDG_RUNTIME_DIR/qvirt/<uuid>/swtpm.sock` contains no comma: swtpm reads options as
   comma-separated lists and cannot escape the comma. Otherwise a refusal.
2. A `swtpm.sock` left from a previous start is deleted.
3. The unit `qvirt-<uuid>-tpm.service` (`unit::tpm_name`), description `QVirt TPM of <name>`,
   command `swtpm socket --tpm2 --tpmstate dir=<tpm/> --ctrl type=unixio,path=<swtpm.sock>
   --terminate`, `swtpm` from `PATH`. The unit was not accepted - what is left is stopped, a pause
   of one second and one more attempt: a swtpm to which QEMU never connected is still alive.
4. The daemon waits for `swtpm.sock` to appear for up to `START_TIMEOUT`, and no longer than
   `HELPER_START` (2 s) when the unit is gone by then; it did not appear - the
   swtpm unit is stopped and a refusal with the hint
   `journalctl --user -u qvirt-<uuid>-tpm.service`. Steps 3 and 4 are `Shared::start_helper`, which
   starts virtiofsd too.

`--terminate` ends swtpm when its control connection closes, that is, together with QEMU. There is
no separate stop of swtpm after the machine runs; the swtpm unit is stopped only after a failed
start. The TPM state lies in `tpm/`; `DeleteMachine` removes it together with the machine
directory.

### What a guest can replace

A guest writes in a shared folder with the user's rights: it moves a file away and leaves a link of
the same name to any file the user can open. Whatever the host opens by a path through that folder
is then the guest's choice: a disk behind it reads and writes the user's file, a folder shared from
inside it is any directory. So a machine is given no such path. The rule is `swap::through`
(`qvirt-lib/src/swap.rs`), one for the daemon and the frontends that check paths:

- the path is walked name by name as the kernel does, every link on the way followed, up to 40;
- a name looked up in a directory that is a shared folder open for writing is the guest's, and the
  answer is that folder, the directory and the rest of the path. Directories are compared by device
  and inode (`~/.qvirt` may be a link, a folder may be shared by two paths);
- the folder's own directory is looked up in its parent, so one folder is shared with two machines;
- the folders of all machines count by `machine.toml`, those of stopped machines too: a link left
  in a folder stays.

`guard.rs` asks it with the folders `guard::written` lists:

| Where | What |
|---|---|
| `guard::file` | an image given as a disk, `image` of `CreateMachine`, the file to import and its disks, copied or linked; an image a snapshot is taken in or deleted from |
| `guard::folder` | a shared folder, by the rule; one for writing also must not hold a disk or a shared folder of any machine, now or in a snapshot (`snapshots::settings`: going back gives the machine both again), nor QVirt's directories (`Dirs::own`: `~/.qvirt`, its `machines` and `drivers`, `$XDG_RUNTIME_DIR/qvirt`), nor lie in these |
| `guard::import` | the shared folders of a machine to import, below |
| `guard::machine` | both for a whole machine, at `ImportMachine`, before `RestoreSnapshot` does anything and at every `Start`: the folders of the other machines change |
| `guard::image` | an image of a CD drive, below |

Paths are kept and shown as they were given. `qvirt` makes them absolute and leaves the links in
them: a path with its links resolved no longer says that it led through the folder.

**An image in a CD drive** may lie in such a folder: the guest reads it and never writes it, and a
folder of downloads is the usual place of an ISO. The daemon opens it and gives QEMU the open file,
so what the guest leaves under the name later changes nothing:

1. `openat2` from the folder's directory with `RESOLVE_BENEATH`, `RESOLVE_NO_SYMLINKS` and
   `RESOLVE_NO_MAGICLINKS`: a link inside the folder is a refusal. `O_NONBLOCK`, so that a FIFO does
   not hold the daemon, and only a regular file passes.
2. QMP `add-fd` with the drive's id as `opaque`, then `blockdev-change-medium` with `filename` =
   `/dev/fdset/<N>`, `format` = `raw`, `force` = true.
3. `query-fdsets` and `remove-fd` for the drive's other descriptors (`qmp::fdsets`), after an
   `eject` too: QEMU keeps one it is given until it is told.

At `Start` this happens before the guest runs or the state is loaded, on a live change at once. Any
other image goes to QEMU by its path, and its command line is what it was. A state saved with an
image of one kind loads with the other: it does not hold how the image was opened.

The images in drives keep no folder from being shared for writing.

**The folders of an import.** VirtualBox shares the home directory for writing as it does any other,
and only VirtualBox could change that before the import. So `guard::import`, called by
`read_import`, settles what `guard::machine` would refuse, and `InspectImport` shows it:

- a folder in one that another machine's guest writes in stays behind, for writing or not
  (`folder-replaceable`);
- one for writing comes read-only (`folder-read-only`) when it holds what `guard::folder` names, the
  machine's own disk or another of its own folders, or a link through which a CD drive of its own
  reads its image. Of two folders one in the other the outer one is closed, the inner one stays as
  it was.

The machine's own disk closes the folder when it is copied too: the plan is shown before `link` is
chosen, and is what `ImportMachine` makes either way. The user opens the folder for writing
afterwards, if `guard::folder` then lets it. `guard::machine` is still asked last.

### Shared folders

A shared folder is a directory of the host the guest mounts over virtiofs. Each has a virtiofsd of
its own, which QEMU connects to by a socket and which reads and writes the guest's memory itself;
so the memory of a machine with folders is shared (`memory-backend-memfd`). `Shared::start_folders`
starts them before QEMU:

1. `virtiofsd` is found in `/usr/lib`, `/usr/libexec` or `/usr/lib/qemu` (`folders::virtiofsd`): it
   is not in `PATH`.
2. The sockets `fs<n>.sock` and the files `fs<n>.sock.pid` of all `MAX_FOLDERS` folders left there
   are deleted.
3. For each folder, `Shared::start_helper` with the unit `qvirt-<uuid>-folder-<n>.service`
   (`unit::folder_name`, n from zero), description `QVirt folder <tag> of <name>`, and the command
   of `folders::command`. It ended or its socket did not appear - a refusal that names the folder.

virtiofsd runs as the user, without root: `--sandbox=namespace` puts it into a user namespace where
the user is the only one there is (`--uid-map=:0:<uid>:1:`, `newuidmap` and `newgidmap` make the
map). The options `--translate-uid` and `--translate-gid` then make every file the guest makes the
user's own, whoever in the guest makes it, and show every file to the guest as its user 1000's. The
guest's kernel checks the rights: root and the user 1000 write, another user reads what everybody
may read. A `read_only` folder has `--readonly`: root of the guest does not write it either.

virtiofsd ends with QEMU, when its connection closes, and leaves its socket and its `.pid`: the
task of `Shared::attach` that waits for the end of QMP removes them (`Shared::remove_folder_sockets`).

**A virtiofsd that ends under its machine.** QEMU does not connect to another one, and every
program of the guest that touches the folder hangs for good; the guest's other folders and the rest
of it work on. `Shared::watch_folder`, one task per folder from `attach` on and so after a restart
of the daemon too, waits for the end of the unit (`unit::gone`), then `FOLDER_LOST_DELAY` (3 s) for
the machine to end: a QEMU that quits takes its virtiofsd with it. The machine still runs - the
folder's number goes to `Live::lost_folders`, an `error` line in the journal, `FoldersChanged`;
`MachineFolders` gives the state `lost`. `SaveState` refuses then: QEMU would ask the lost virtiofsd
for its part of the state. The folder comes back with the next `Start`.

Only systemd's own word ends the wait of `unit::gone`: `NoSuchUnit`, or a unit that is `inactive` or
`failed`. It is asked at the first look, after its signal `UnitRemoved` and when its name on the bus
changes hands. The signal alone says nothing: `daemon-reload` sends it for each unit that goes on.
No answer says nothing either: pacman, after every package with a user's unit, has the user's
systemd restart itself (`systemctl reload 'user@*.service'`), and it is silent for a moment. It is
asked again every half a second (`ASK_AGAIN`) until it answers, and each time for its signals too
(`Subscribe`), as a systemd that restarted may not know who listens.

**The saved state.** virtiofsd puts its part into `state.sav`: the paths of the files the guest
knows and what it holds open (`--migration-mode=find-paths`, `--migration-confirm-paths`). What
happened in the folder meanwhile, the guest sees after the restore as after a pause:

| What changed on the host | The guest that had the file open |
|---|---|
| the file was edited | reads what is there now |
| the file was renamed, replaced or deleted | gets an I/O error until it opens the file again |
| nothing, but the guest itself had deleted the file it kept open | the same error: such a file is gone |

`--migration-verify-handles` tells a file from one that took its place: without it the guest would
read and append to a file it never opened. `--migration-on-error=guest-error` keeps the machine
running: by default one lost file ends QEMU at the restore. The form of this part is virtiofsd's
own, and a state may not load in another version of it; the refusal of `Start` says so, and
`state.sav` stays. A folder that is not there at `Start` is a refusal before anything starts.

What the guest wrote to a folder is on the host at once and no part of a state or a disk: going back
to an older state of the machine does not take it back.

**Open files.** virtiofsd holds one descriptor for every file the guest has looked at and not
forgotten, 20000 files - 20000 descriptors and 14 MiB of memory, up to the hard limit of the
process (524288 under systemd). Past it the guest gets "Too many open files in system" until its
kernel drops its caches.

**Mounting.** A Linux guest since the kernel 5.4 needs nothing installed: `mount -t virtiofs <tag>
<directory>` (`folder::mount_command`), or a line of `/etc/fstab` (`folder::fstab_line`, with
`nofail`, so that the guest starts without the folder too).

### Shared folders in Windows

Windows mounts no virtiofs by itself. The guest tools of the virtio-win disk bring the driver
(`viofs.sys`) and `virtiofs.exe`, which makes one folder a drive, and lack the file system layer it
needs. That is WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
<https://github.com/winfsp/winfsp>, licensed under the GPLv3; its licence lets free software hand on
the unmodified installer and asks for this notice in the interface and in the documentation.

`ConnectFolders` (`Manager::connect_folders`, `windows::connect`) does the rest through the guest
agent, whose programs run there as `SYSTEM`:

1. The program of the tools' own service `VirtioFsSvc` tells that the tools are there and where
   `virtiofs.exe` lies. That service serves one folder on demand; it is not used and not changed.
2. No `HKLM\SOFTWARE\WinFsp`: the installer (`winfsp.rs`) is written beside `virtiofs.exe`, run by
   `msiexec /qn /norestart` and deleted, whatever came of it. In a directory open to everyone
   another user of the guest could change it before `SYSTEM` runs it.
3. The services `QVirtFolder-*` of folders the machine no longer has are stopped and deleted.
4. Each folder has a service of its own that starts with Windows, `virtiofs.exe -t <tag> -F NTFS -m
   <letter>:`. A new one gets the first free letter from `Z` down; taken are the drives there are,
   the letters of the other folders and those the users who are logged in keep for the network. A
   folder keeps its letter unless something else took it while the service did not run. A service
   that runs without its drive is stopped and started again.
5. The answer comes once every folder is a drive, `APPEAR` (40 s) at most.

The service is named `QVirtFolder-` and the tag's bytes in hexadecimal: Windows takes `Docs` and
`docs` for one service, `sc` and `reg` print other scripts in the guest's code page, and a name that
gives the tag back tells whose service it is. No other service is touched.

Every program is run by itself with its arguments, not through `cmd`, which reads quotes in its own
way; only the deletion is a command of `cmd`. What a program says in the language of the guest is not
read: exit codes, registry keys and numbers are.

Every step first looks at what is there, so a second call goes on after a break at any point and
changes nothing when all is done. The machine is held in `Shared::connecting`: a second call
meanwhile is refused, `GuestFolders` answers `connecting`. The agent is taken for one request at a
time (`AgentGuest`), so other requests go between the steps while the installer runs. A guest busy
with it answers late: it gets `PROGRAM_ANSWER` (30 s) for an answer and `AGENT_SILENCE` (60 s) to
come back.

**The installer.** `~/.qvirt/drivers/winfsp-2.2.26323.msi` is one release, whose address and SHA-256
sum are in `winfsp.rs`: downloaded by curl over https the first time a guest needs it, checked by
`sha256sum` every time and never installed when the sum differs. A new release is a new address,
name and sum there.

**Fast startup.** "Shut down" of Windows 10 and 11 saves the system part and starts from it.
`virtiofs.exe` ends when Windows goes down that way, and an automatic service starts only with a
full start, so the drives would be gone. The service is set to restart after a failure, 5 s later,
which brings them back before the desktop.

**The name NTFS.** `virtiofs.exe` calls the file system `VirtIO-FS` unless told otherwise. Windows
then refuses to start a program from the drive that asks for the administrator's rights: "Windows
cannot access". The guest tools set NTFS for their service for the same reason, in the registry,
which `virtiofs.exe` reads only when it has no arguments.

| What Windows does with a folder | Why |
|---|---|
| makes a directory `System Volume Information` in a folder open for writing | it does so on every fixed drive; it is empty and may be deleted, Windows makes it again |
| says "A device attached to the system is not functioning" when it writes to a read-only folder | the driver's word for a read-only file system |
| a service whose folder was taken off the machine runs without a drive | `virtiofs.exe` waits for its device; the next `ConnectFolders` deletes it |

**The saved state** holds a Windows guest's folders like a Linux one's: a program that was writing to
a drive goes on after the restore.

### QEMU command line

`qemu::args` in `qvirtd/src/qemu.rs` is a pure function of the machine and the host (`qemu::Host`:
the machine directory, the path of `qmp.sock`, KVM). Values in option lists are escaped by
`qemu::escape`: a comma is doubled; a bridge's name too, which Linux allows a comma in. The emulator is `qemu-system-<arch>` (`qemu::binary`) by the
machine's `arch`. KVM (`Host::kvm`) is on only for a guest of the host's own architecture
(`std::env::consts::ARCH`) whose user opens `/dev/kvm`; an ARM machine on an x86 host runs under
TCG. `QVIRT_NO_KVM` in the daemon's environment, set to anything but empty or `0`, keeps every
machine under TCG (`qemu::kvm_usable`): for a host where KVM is not to be trusted, such as a
virtual machine with nested virtualization, where a QEMU under KVM took the whole virtual
machine down. The daemon is a unit of the user's manager, so the variable goes into a drop-in,
`~/.config/systemd/user/qvirtd.service.d/no-kvm.conf` with `[Service]` and
`Environment=QVIRT_NO_KVM=1`, then `systemctl --user daemon-reload` and a restart of
`qvirtd.service`. An ARM machine (`Hardware::arch` = `aarch64`, machine `virt`) differs where the table says;
an x86 machine's command line is the same as before there was ARM.

| Arguments | What |
|---|---|
| `-nodefaults -no-user-config` | no default devices and no user configs: everything the guest sees is listed below |
| `-name guest=<name>`, `-uuid <uuid>` | the name and uuid of the machine |
| `-machine <type>[,smm=on][,pflash0=fw-code,pflash1=fw-vars][,memory-backend=mem]` | the type with version from `machine.toml`; `smm=on` for Secure Boot; `pflash` and the firmware nodes only for a machine with `[firmware]`; `memory-backend` only with shared folders |
| `-global driver=cfi.pflash01,property=secure,value=on` | only for `uefi-secure-boot` |
| `-global ICH9-LPC.disable_s3=1`, `-global PIIX4_PM.disable_s3=1` | the first for a q35 machine, the second for an i440FX one, none for the others: the firmware does not offer the guest S3, as a sleeping guest has no snapshots (section "Snapshots") |
| `-accel kvm -cpu host[,<Hyper-V flags>]` | with KVM; the flags with `hyperv`, see [05-templates.md](05-templates.md) |
| `-accel tcg -cpu max` | without KVM, no Hyper-V |
| `-smp <cpus>`, `-m <memory_mib>M` | processors and memory |
| `-object memory-backend-memfd,id=mem,size=<memory_mib>M,share=on` | the memory shared with virtiofsd; only with shared folders |
| `-rtc base=localtime` | only with `clock = localtime` |
| `-blockdev` `fw-code-file` -> `fw-code` | the UEFI code, read-only, the driver is `code_format`; only for a machine with `[firmware]` |
| `-blockdev` `fw-vars-file` -> `fw-vars` | `efivars.qcow2`, driver `qcow2`, its file with `discard=unmap`; only for a machine with `[firmware]` |
| `-blockdev` `<node>-file` -> `<node>`, `-device <disk>` | one node pair and one device per disk; the node is `qemu::disk_node`: `disk` for the first, `disk1`, `disk2`... for the following. The file node is the image path (`Disk::path`), and `discard=unmap` for a qcow2 one the guest writes: what the image lets go of, a deleted snapshot's data above all, returns to the host; the guest's own TRIM stops at the format node, the format node is the `format` driver of the disk; for a `read_only` disk, `read-only=on` on both. The device is `virtio-blk-pci,drive=<node>` for a virtio disk, `ide-hd,drive=<node><place>` for a disk on a controller; `bootindex` is its place in the boot order, a disk outside the order has none |
| `-device ide-cd,id=<id>[,drive=<medium>][<place>][,bootindex=<N>]` (ARM: `scsi-cd`) | one device per CD drive, with an image and without: an empty drive accepts an image live. The id is `qemu::cd_id`: `cdrom` for the first drive, `cdrom<N>` for the following, where N is the number of the drive from zero (`cdrom1` for the second), `drivers` (`qemu::DRIVERS`) for the drivers drive in any position. `bootindex` is the place of the drive in the boot order |
| `-device virtio-scsi-pci,id=scsi` | ARM only, and only with CD drives: the controller they sit on, as `virt` has neither AHCI nor IDE |
| `-blockdev` `<file>` -> `<medium>`, `drive=<medium>` in the drive | the image of the drive, driver `raw`, read-only; only with an image: the ISO of the drive, for the drivers drive the virtio-win image when the file exists (`Host::drivers`). A drive of `Host::handed` has none: its image goes in over QMP. Nodes: `cd-file` and `cd` for the first drive, `cd<N>-file` and `cd<N>` for the following, `drivers-file` and `drivers-medium` for the drivers drive |
| `-netdev <by mode>,id=net<N>`, `-device <card>,netdev=net<N>[,romfile=],mac=<MAC>[,bootindex=<N>]` | one pair per network card in order (`netdev`, section "Network" below); a machine without cards has neither. The model is the `nic` of the card, without it the `nic` from `[hardware]`: `virtio-net-pci`, `e1000e`, `e1000`, `rtl8139`, `pcnet`; the MAC is `Network::mac_for`. A card outside the boot order gets `romfile=`: without a boot ROM the firmware does not try it. A card in the order gets the QEMU ROM (`efi-<card>.rom`, `pxe-<card>.rom` from `qemu-common`), the firmware boots over the network through it, and with `bootindex` |
| `-object filter-dump,id=capture<N>,netdev=net<N>,file=<capture file>` | recording of the card traffic (`capture_object`); only with `capture` |
| `-device <video>` | the screen by `video`: `virtio-vga`, `VGA`, `cirrus-vga`; an ARM machine's `virtio` is `virtio-gpu-pci` |
| `-device <controller>,id=usb`, `-device usb-tablet,bus=usb.0` | the controller by `usb`: `qemu-xhci`, `piix3-usb-uhci`; the tablet is an absolute pointer: the window sends positions, the mouse is not grabbed |
| `-device usb-kbd,bus=usb.0` | ARM only: `virt` has no PS/2 keyboard |
| `-device usb-host,id=absent-<P>,bus=usb.0,port=<P>,hostbus=255,...` | one per port of `state.usb`, only for `saved` (`usb::stand_in`): a device that is not there, in the place of one that was when the state was saved (section "USB devices of the host") |
| `-chardev socket,id=tpm-chr,path=<swtpm.sock>`, `-tpmdev emulator,id=tpm,chardev=tpm-chr`, `-device tpm-crb,tpmdev=tpm` | only for a machine with TPM; on ARM `tpm-tis-device,tpmdev=tpm`, which only a hand-written `machine.toml` reaches: `Conflict::NotOnArm` refuses a TPM to an ARM machine |
| `-device virtio-serial-pci,id=serial`, `-chardev socket,id=qga,path=<qga.sock>,server=on,wait=off`, `-device virtserialport,bus=serial.0,chardev=qga,name=org.qemu.guest_agent.0` | the guest agent channel, on every machine: the agent in the guest finds it by name, a guest without an agent does not open it. A command line with the channel differs from the earlier one, and a state saved without it may fail to load |
| `-chardev socket,id=fs<N>-chr,path=<fs<N>.sock>`, `-device vhost-user-fs-pci,id=fs<N>,chardev=fs<N>-chr,tag=<tag>,queue-size=1024` | one pair per shared folder, N from zero. They come after every other device, so a folder more or less moves no other device to another PCI slot. A machine without folders has the command line it had before there were any |
| `-display dbus,p2p=yes` | D-Bus display without a bus; clients are added by QMP |
| `-qmp unix:<qmp.sock>,server=on,wait=off` | the monitor for the daemon |
| `-pidfile <qemu.pid>` | the PID of QEMU for `MachineStats` |
| `-incoming defer` | only for `saved` (`Host::incoming`): QEMU waits for the state to load instead of booting the guest |

A board ([05-templates.md](05-templates.md)) has a command line of its own (`board_args`): it has
its devices whatever `-nodefaults` says, and its own processor, which no `-cpu` names and KVM does
not run.

| Arguments | What |
|---|---|
| `-nodefaults -no-user-config`, `-name`, `-uuid` | as above |
| `-machine raspi3b` or `raspi4b` | the board, `machine.toml`'s machine type |
| `-accel tcg`, `-smp 4`, `-m <memory_mib>M` | the board's processors and memory, `Board::size` |
| `-kernel`, `-initrd`, `-dtb`, `-append` | what the card's boot partition names, see "Start of a board" below; `-initrd` only with an initramfs |
| `-drive if=sd,index=0,format=raw,file=<disk.img>,node-name=disk` | the SD card; the node is `disk` as the first disk's, for `query-blockstats` |
| `-device usb-kbd`, `-device usb-tablet` | on the board's USB (a hub on its DWC2 controller) |
| `-netdev <by mode>,id=net<N>`, `-device usb-net,netdev=net<N>,mac=<MAC>` | each card is a USB Ethernet adapter: QEMU's boards have no network chip of their own (the Pi 4's GENET comes after QEMU 11.1); the recording as above |
| `-display`, `-qmp`, `-pidfile`, `-incoming defer` | as above |

No video device, no USB controller, no TPM, no CD drive and no guest agent channel: the board's
framebuffer is its screen, and it has no PCI for virtio.

### Start of a board

On the board its firmware reads `config.txt` on the SD card's first FAT partition and loads what
it names. QEMU's `raspi` machines have no such firmware, so before each start the daemon reads the
same (`raspi::prepare` in `qvirtd/src/raspi.rs`, on a blocking thread) and hands it to QEMU; a
kernel the guest updates boots the next time. The partition is found in the card's MBR (the types
of FAT: `0x01`, `0x04`, `0x06`, `0x0b`, `0x0c`, `0x0e`) and read with the `fatfs` crate through a
read-only window on the file: the start writes nothing to the card.

Of `config.txt` it takes `kernel` (`kernel8.img` when none), `initramfs FILE followkernel` and
`ramfsfile` (the first of its list), `auto_initramfs=1` (`initramfs8` with `kernel8.img`),
`device_tree`, `cmdline` (`cmdline.txt` when none), `os_prefix` and `upstream_kernel`. A
conditional section of a model (`[pi3]`, `[pi4]`, `[cm4]`, `[none]` and the others of the list)
holds until another model's or `[all]`; `[pi3]` is the Pi 3 board's, `[pi4]` the Pi 4's. Any other
condition (`[tryboot]`, a GPIO, a display, a serial number) is not met until `[all]`. Overlays are
not applied: the kernel finds the framebuffer of the base device tree. `os_prefix` goes before
every name, and a file it does not have is taken without it. The device tree is the one
`device_tree` names, or the board's: the Raspberry Pi kernel's name (`bcm2710-rpi-3-b.dtb`,
`bcm2711-rpi-4-b.dtb`), the mainline one (`bcm2837-rpi-3-b.dtb`), then `broadcom/` with it;
`upstream_kernel=1` puts the mainline name first. The command line is the first line of
`cmdline.txt` after what the start puts before it, as the board's firmware puts its own there
(`FIRMWARE_CMDLINE`): `8250.nr_uarts=1`, the mini UART of the `serial0` console, and
`watchdog_disarm=0 systemd.watchdog_sec=off`. QEMU's BCM2835 watchdog resets the board the moment
it is started instead of when it runs out, and Raspberry Pi OS starts it twice: its initramfs
(`scripts/init-top/rpi_wd`) opens it to disarm it unless `watchdog_disarm=0` is given, and systemd
arms it with the `RuntimeWatchdogSec=1m` the system sets
(`/usr/lib/systemd/system.conf.d/40-rpi-enable-watchdog.conf`). Without them the board reset
right after udev started, at every boot. A program in the guest that opens `/dev/watchdog`
resets the board all the same.

The device tree is copied with the nodes `enabled_nodes` names turned on, as an overlay would
(`enable_node`: `status = "disabled"` becomes "okay" in place, the value keeping its length with
NULs after the word). The Pi 4's USB ports are on PCI Express through a VL805, which QEMU 11.1 has
not; its DWC2 OTG port `/soc/usb@7e980000` is off unless the `dwc2` overlay turns it on, and it is
the USB QEMU gives the board: without it the guest had no keyboard, tablet or network card. The
Pi 3's tree has its USB on.

The kernel, the initramfs and the device tree are copied to `$XDG_RUNTIME_DIR/qvirt/<uuid>/boot/`
(`kernel`, `initrd`, `board.dtb`), 256 MiB at most a file. What stops the start, in the refusal of
`Start`: the card's room on the host (`sd_room`, [05-templates.md](05-templates.md)),
`the SD card has no partition table`, `the SD card has no FAT boot partition`, `the boot
partition of the SD card does not read as FAT`, `the SD card has no kernel kernel8.img: QVirt boots
a Raspberry Pi system's 64-bit kernel` (a 32-bit system's card), `the SD card has no initramfs
<name>`, `the SD card has no device tree of the board, <name>`.

The boot order is `boot::Places::of` by the `boot` keys of disks, drives and cards, `order`: every
device in the order gets `bootindex` by its place starting from 1, the others get none. Without
places - the default order: the first disk boots first, the first drive, if it is not the drivers
drive, second; an installed system starts from the disk while the ISO is still attached, and the
command line is the same as that of the machine before the order was chosen. A custom order adds
`-boot strict=on`: the firmware boots only from the devices in it.

Disks and drives go in the order: the first disk, the CD drives in order, the other disks. In the
same order the drives and non-virtio disks take places on the controller (`storage::places`): on
q35 a SATA controller (AHCI), six ports `bus=ide.0`...`bus=ide.5`; on i440FX an IDE controller
(PIIX), four places `bus=ide.0,unit=0`, `bus=ide.1,unit=0`, `bus=ide.1,unit=1`, `bus=ide.0,unit=1`.
A virtio disk takes no place. The place is written to the command line of every device except the
device on the first port of a machine with a virtio bus: QEMU puts it on `ide.0` itself, as it put
the drive of such a machine before several drives. A second device without a place is put by QEMU
on the second unit of the same port, which AHCI does not have, and the machine does not start.
Not enough places - `storage::check` refuses. An ARM machine has no such controller
(`storage::controller` gives `virtio`): its disks are all on virtio, and its CD drives take the
targets of the virtio-scsi controller in order, `bus=scsi.0,scsi-id=0` and on (`Place::Scsi`).

The node names, ids and places of the first disk, the first drive and the drivers drive right after
it are permanent (`disk`; `cdrom` and `cd`; `drivers` and `drivers-medium`; for SATA `ide.0`,
`ide.1`, `ide.2`, for IDE `ide.0,unit=0`, `ide.1,unit=0`, `ide.1,unit=1`): the saved state of the
machine finds its devices by them.

## Network

The backend of card number N from zero is `net<N>` (`qemu::netdev_id`): the first has `net0`, as
before several cards, so its command line and saved states do not change. `netdev` in
`qvirtd/src/qemu.rs` chooses it by `Network::mode`. QVirt runs nothing as root: a bridged card's
tap device is made by QEMU's own helper, which is.

| Mode | `-netdev` | What |
|---|---|---|
| `nat` | `user,id=net0[,net=<network>][,hostfwd=<rule>]..` | slirp NAT in QEMU. `net=` only when the network is not `10.0.2.0/24`: a machine whose network was not changed keeps the earlier command line. The gateway `.2`, DNS `.3` and the guest address `.15` are derived by slirp from the network itself. The rule is `Forward::hostfwd`, `tcp:127.0.0.1:2222-:22`: the guest address is given by the slirp DHCP |
| `internal` | `dgram,id=net<N>,local.type=unix,local.path=<net.sock or net<N>.sock>,remote.type=unix,remote.path=<net/<name>.sock>` | frames go from the card socket to the switch of the network in the daemon and back |
| `tunnel` | `dgram,id=net0,local.type=inet,local.host=0.0.0.0,local.port=<port>,remote.type=inet,remote.host=<host>,remote.port=<port>` | frames in UDP datagrams to the other end, another QEMU |
| `bridge` | `bridge,id=net<N>,br=<bridge>,helper=<helper>` | QEMU starts `qemu-bridge-helper`, set user id root, which makes a tap device and puts it on the host's bridge if `/etc/qemu/bridge.conf` allows the bridge; the machine is another computer of the host's network, its address from the network's DHCP |
| `none` | none | a machine without a network card |

**Bridges** (`qvirt_lib::bridge`, `qvirtd/src/bridge.rs`). The bridge is the host's to make, with
its network manager; QVirt only joins one. The helper is the first of `HELPERS` that is there
(`/usr/lib/qemu/` on Arch and Debian, `/usr/libexec/` on Fedora and openSUSE); it runs as root
when it is set user id root (Arch's `qemu-common` ships it so, mode 4755) or has
`security.capability`. Its ACL file is read as the helper reads it: a line that begins with `#`
is a comment (a `#` after a rule is part of its argument, so `allow br0 # LAN` allows no `br0`), a line
is `allow NAME|all`, `deny NAME|all` or `include FILE`, anything else makes the helper refuse
every bridge; a bridge is allowed when some rule allows it and none denies it, whatever the order.
Arch's file allows `virbr0` alone. The bridges are the devices with `/sys/class/net/<name>/bridge`;
a port is Wi-Fi when it has `wireless` or `phy80211`. A Wi-Fi card in station mode cannot be a
bridge's port: frames of other addresses do not go through, so a bridge over Wi-Fi carries
nothing, and the window says so under the bridge. `Start` of a machine with a bridged card
(`bridge::check`) refuses when the helper is missing or not root, when the host has no such
bridge, and when the ACL file does not allow it (with the line to add); an ACL file the user
cannot read is left to the helper, which reads it as root and refuses with "access denied by acl
file".

The tap device is put on the bridge once, at the machine's start. When the bridge is taken apart
under a running machine, the tap stays without one, and a new bridge of the same name does not take
it: the guest's cable looks connected and no packet passes. A reset of the guest changes nothing;
the machine turned off and started again gets a new tap on the new bridge.

The default MAC address (`network::default_mac`) is the QEMU prefix `52:54:00` and three bytes of
FNV-1a of the machine uuid: constant for a machine, different for different machines. A card always
gets `mac=`, including for a machine without `[network]`. For the other cards the default address
is `default_mac_for`: FNV-1a of the uuid and the card number; the window, when adding a card,
writes its own address to it at once.

**The switch of an internal network** (`qvirtd/src/hub.rs`) is a datagram unix socket
`$XDG_RUNTIME_DIR/qvirt/net/<name>.sock`, one per network. The daemon raises it at `Start` of a
machine of this network and when taking over a running machine (`Shared::start_hub`, the set
`Shared::hubs`), until the daemon ends. A socket left by the previous daemon is deleted before
binding. A participant is the sender address: a machine joins the network with its first frame,
every frame goes to all other participants and does not return to the sender, there is no address
learning. Sending does not wait (`try_send_to`): a full queue of a participant loses the frame, the
participant stays; another error (the socket is gone - the machine stopped) removes the
participant. A sender without a socket name is skipped.

**Before start** (`Start`) the daemon checks the cards (`check_cards`) and the ports, and after the
checks deletes the old sockets of all `MAX_CARDS` cards. Ports: for NAT every host port of a
forward, for a tunnel its own UDP port is opened by a trial bind (`port_free`); a failure is a
refusal with the OS reason. A cable pulled in `machine.toml` is pulled by `set_link` of its card
at the end of `Start`: QEMU has no option for a card without a cable. A restored machine
has every card's cable as it was saved, and the cable may have changed since (a saved machine takes
that change): each of its cards gets `set_link` with the cable `machine.toml` has. A failed
`set_link` is a `warn` line in the journal, the card keeps the cable it has.

**Live** (`apply_network` in `UpdateMachine` for a machine with QEMU), before `machine.toml` is
written but after the trial serialization of the machine (`Machine::to_toml`): QEMU gets a change
only when the file will surely accept it, and they do not diverge.

- NAT forwards - the difference between the old and new lists of the card: first `port_free` of
  every new port except a port held by a departing rule of the same protocol (`Forward::clashes`);
  then `hostfwd_remove net<N> <protocol>:<address>:<port>`, then for every new one `port_free` and
  `hostfwd_add net<N> <rule>` through `human-monitor-command`. A `hostfwd_remove` reply with
  `not found` is a `warn` line; a non-empty `hostfwd_add` reply is a refusal with its text;
- cable - QMP `set_link` `net<N>`;
- capture - QMP `object-add` `filter-dump` with id `capture<N>` (`qemu::capture_id`: `capture` for
  the first) and the file path of the card, or `object-del` of it.

Each card gets its changes by its own number; the number of cards of a machine with QEMU does not
change (`only_live_changes`). The steps of a card are recorded (`CardStep`); a failed step reverts
the steps of this card already done, in reverse order: a removed rule returns, an added one is
removed, the cable and capture as they were. A revert that failed is an `error` line.

### Whether packets pass

The network's indicator under a screen lights when a packet passed a card. QEMU counts no packets,
so `Traffic::look` (`qvirtd/src/traffic.rs`) tells it in one of two ways, by the model of the card:

| Card | How | Cost |
|---|---|---|
| virtio | `x-query-virtio` names QEMU's virtio devices once per QEMU, `x-query-virtio-queue-status` gives `used-idx` of queues 0 and 1 of each `virtio-net`: how far QEMU has used the ring, a number that moves with every packet | two commands per look |
| any other, the USB cards of a board too | a `filter-mirror` on the card's `netdev` writes a copy of every packet into a character device `ringbuf` of one byte; `ringbuf-read` takes the byte, and a byte there is a packet since the look before | a copy of every packet while the filter is on |

Both make one number per machine that moves with a packet and counts nothing; it is kept by the
daemon, so two front ends that look at one machine both see it move. A packet to the card is one
too, whoever sent it: on a bridge the broadcasts of the host's network light the icon every now and
then though the guest is quiet.

- **The registers of a card are not read.** An emulated card counts packets in them, but the guest
  may move the registers at any time, and a read of the old address then reaches another device,
  where reading may change something.
- **The filter is on only while somebody looks.** The first look puts it on (`chardev-add`, then
  `object-add`, both with the id `traffic<N>`), and it goes two seconds after the last one
  (`WATCH`). A daemon that takes a running machine over takes away what the one before left
  (`traffic::clear`). It stands beside the recording of the traffic (`capture<N>`) and does not
  touch it; the filter lets every packet on unchanged.
- **Under dense traffic the filter is on for a moment of each look.** A look that found a packet
  waits for one more (`SAMPLE`, 5 ms); where one comes, the filter is turned off (`qom-set` of its
  `status`) until the next look, which turns it on for the same moment. The first look that
  catches nothing leaves the filter on: packets that come seldom are all seen. What it saves, on
  an e1000e card that receives 250 MB over HTTP through NAT under TCG on an i9-14900KF, with a
  look every 250 ms:

  | Filter | Speed | Processor time of QEMU |
  |---|---|---|
  | none | 252-264 MB/s | 4.1-4.3 s per GB |
  | on all the time | 182-207 MB/s | 5.3-6.0 s per GB |
  | on for 5 ms a look | 241-243 MB/s | 4.4-4.6 s per GB |

- **Nothing of it is on the command line**: a QEMU without the filter still starts the machine.
- **A failure turns the light off and nothing else.** `x-query-virtio` has no promise to stay, and a
  QEMU without it, or without the filter, leaves the mark where it is. The journal gets a `warn`
  line; `DeviceActivity` answers for the drives as before.

## Guest agent

The agent is `qemu-guest-agent` in the guest (in Windows - the installer from the virtio-win disk);
QVirt does not install its own agent. The daemon talks to it through the channel of the machine, the
client is `qga::Agent` in `qvirtd/src/qga.rs`. The channel holds one client, and the agent may be
absent altogether, therefore:

- every request opens its own connection to `qga.sock` and closes it after the reply;
- requests to one machine go in turn: `Shared::agent` holds the mutex `Live::agent` until the end of
  the request;
- first `guest-sync-delimited` with its own id (`sync_id`, a clock within 53 bits). The reply comes
  after the byte `0xFF`; bytes before it and replies with a foreign id are leftovers of past
  sessions, they are skipped. No reply within `SYNC_TIMEOUT` (1 s) - there is no agent;
- a command waits for the reply `COMMAND_TIMEOUT` (3 s), the sending included; a command that
  carries data - a file's piece, a program's input or its output - `DATA_TIMEOUT` (10 s)
  (`Agent::request`); a reply with `error` is a refusal with its `desc`;
- a reply line is not longer than `MAX_LINE` (1 MiB), otherwise a refusal: the guest writes it.
  The reply to `guest-exec-status` may be `STATUS_MAX_LINE` (48 MiB): the agent keeps 16 MiB of
  each output, and base64 makes them a third larger;
- the host name from the agent passes `qga::printable`: no control characters, not longer than 255.

| What | Agent command | When |
|---|---|---|
| `GuestInfo` | `guest-get-host-name`, `guest-network-get-interfaces` | on request; a refusal of either gives an empty field |
| `Shutdown` | for a machine with `[agent] shutdown` on (`AgentUse::shutdown`, the default; off - straight to QMP `system_powerdown`, the agent is not asked): `guest-shutdown` with `mode: powerdown` (`Agent::send_only`): the agent has no reply on success, it sends an error at once, so the reply is awaited for `REFUSAL_TIMEOUT` (1 s); silence or a closed channel means the command was accepted | if the agent answered the sync; otherwise, on a send error or an agent refusal - QMP `system_powerdown` |
| clock sync | `guest-set-time` with the host time in nanoseconds (`Shared::set_guest_time`) | in the background after `Start` of a saved machine and after `Resume`, for a machine with `[agent] sync_time` on (`AgentUse::sync_time`, the default); the agent is silent - the clock stays as it is |
| `GuestExec` | `guest-exec` with `path`, `arg`, `capture-output: true` and, for input that is not empty, `input-data` in base64 | on request; an agent that does not answer is a refusal, not an empty answer |
| `GuestExecStatus` | `guest-exec-status` with `pid` (`Agent::program`), again after each program that exited, until the agent knows none of this `pid`; `qga::exec_status` decodes `out-data` and `err-data` from base64 | on request |
| `GuestReadFile` | `guest-file-open` with mode `r`, `guest-file-seek` (`whence: set`) for an offset over 0, `guest-file-read` in pieces of `GUEST_FILE_PIECE` (512 KiB) up to the length or the end of the file, `guest-file-close` | on request; a read that brings neither data nor the end stops |
| `GuestWriteFile` | `guest-file-open` with mode `w` or, with `append`, `a`; `guest-file-write` in pieces of 512 KiB, each one checked by its `count`; `guest-file-close` | on request |

Both switches are read from `machine.toml` at the moment of the call; a file that does not read
counts as both on.

A file the agent opened is closed whatever the read or write did; a close that fails is a `warn`
line, as the data went or came already. Each of these requests holds `Live::agent` for itself
only: a long program is started by one call and followed by others.

The agent keeps a program that exited until `guest-exec-status` is asked about it. One nobody asks
about any more - the time given for it is over, the daemon died - stays in its list, while the guest
gives the process id to another program, Windows within seconds. The agent answers with the oldest
of that id and forgets it, so an answer that a program exited is the wanted one only when it is the
last: `Agent::program` asks again until the agent knows no such `pid`, `MAX_FORGOTTEN` (100) times at
most. When the agent falls silent in between, the answer there is stands: the program may have
turned the guest off.

## Screen, keys and the mouse

`CaptureScreen` and the calls that take a point of the screen (`Click`, `MovePointer`, `Drag`,
`Scroll`) take the screen from QMP `screendump` with `format: png` into
`$XDG_RUNTIME_DIR/qvirt/<uuid>/screendump-<N>.png` (`Shared::screendump`; `N` from the counter
`Shared::next_dump`, so two dumps at once do not mix). The file is read and removed whatever
happened; a removal that fails is an `error` line. `MachineScreenshot` stays the picture of a saved
machine.

`SendKeys`, the four calls above and `Hold`, `Release` and `ReleaseAll` go only to a running guest
(`Shared::input`: no QEMU or a paused guest - a refusal). `qvirtd/src/input.rs` has the machine's
keyboard and mouse: each `Live` has an `Input`, and each of these calls takes its `Turn` for the
whole call, so the keys and clicks of two calls do not interleave.

- **Keys.** Every name of every chord passes `keymap::key` before anything is sent
  (`key_numbers`): up to `MAX_CHORDS` (4096) chords of 1 to `MAX_CHORD_KEYS` (16) keys. Each chord
  is one QMP `send-key` with the keys as `{"type": "number", "data": <qnum>}` and no hold time:
  QEMU presses them in order and releases them in reverse, spacing the events by its default delay
  of 10 ms (`KEY_EVENT`). The next chord waits `chord_time`: two events per key and two more.
  QEMU's keyboard queue drops what goes past 1024 events, and `input-send-event`, which gives a
  batch at once, would overflow the guest's PS/2 queue; `send-key` with these pauses does neither.
- **Points.** The screen size is the PNG header of a fresh screen dump (`png_size`: width and height
  of `IHDR`), one for the whole call (`Shared::points`); a point off it is a refusal. QMP
  `input-send-event` with the `abs` axes `x` and `y` scaled to 0-0x7fff (`Point::on_screen`, the
  scaling QEMU gives a display's pointer) leads the pointer there.
- **The pointer led without a click.** `MovePointer` puts it `ASIDE` of the point first and on the
  point `CLICK_STEP` later (`Turn::hover`). To a program of the guest the first event is a pointer
  that enters, and a tooltip waits for one that moves on the button.
- **Clicks.** The pointer goes to the point, then for each of `count` presses a `btn` event down and
  one up, each in a call of its own after `CLICK_STEP` (20 ms): in one batch a pointer that reports
  its state, the USB tablet among them, would show neither. QEMU gives the events to the absolute
  pointer the guest switched on last: the machine's `usb-tablet`, or the VMware mouse of a q35
  machine (`vmport`) when the guest drives it, as a Linux guest does; either one lands on the same
  point.
- **The wheel.** `wheel-up` and `wheel-down` are buttons to QEMU; a click of the wheel is a press and
  a release in one `input-send-event`, the next one `CLICK_STEP` later. The USB tablet has no
  horizontal wheel.
- **A drag.** The pointer goes to the first point, the button goes down, the pointer stands for
  `DRAG_REST` (200 ms), goes to the second point in steps, one every `DRAG_STEP` (16 ms) for as long
  as the call says, stands again and the button goes up. A program takes a pointer that is at its
  goal at once for no drag, or drops at the place where it was before. The way starts and ends
  slowly (`Point::on_way`): in equal steps the first one of a long way leaves the title bar it
  started on, and the window does not follow. `MovePointer`, and a `Click` or a `Scroll` elsewhere,
  with a mouse button held lead the pointer in the same way from where the daemon led it last
  (`Down::pointer`), in `DRAG_MS`.

### What is held down

`Hold` presses a key or a button by `input-send-event` and no release follows. The daemon keeps the
list (`Down::held`), the client does not: every `qvirt` is a client of its own. `HeldInput` tells
what is held, and `qvirt` prints it after each command of input.

- **`send-key` lets go of every key it presses**, one that was down before it too. So a chord is sent
  without its held keys (`Down::free`): Alt+Tab with Alt held is Tab. A chord of held keys alone is a
  refusal: a key that is down cannot go down.
- **What is held is let go of by itself:**
  - `HELD_FOR` (60 s) after the last sign of a client (`Input::heard`). A sign is a call of input,
    when it ends, `HeldInput` and the calls that run programs and move files in the guest; a picture
    of the screen is none, nor are the loads and `GuestInfo`: windows and the page in a browser ask
    for these by a timer, and under an open one nothing would ever be let go of. A `Turn` that ends
    with something held starts the wait, one at a time (`Input::let_go_when_silent`). What it let go
    of is told by the next `HeldInput`, once (`Down::lapsed`): whoever held it counts on it;
  - when the client that pressed it with `tied` has left the bus, by `NameOwnerChanged` of its
    unique name (`Shared::follow_client`, one watch a client for all machines;
    `Input::client_left`). A client that was killed lets go of nothing itself. The name is watched
    within the turn the key is pressed in and the letting go waits for a turn, so a client that
    leaves in the middle of its `Hold` leaves nothing. What two clients hold is the first one's;
  - before `Pause`, `SaveState` and `CreateSnapshot` stop the guest, and before `Reset` and
    `Shutdown` (`Shared::let_go`). QEMU drops input for a guest that stands, and the guest would
    go on from the pause, the saved state or the snapshot with the key down and nobody left who
    knows of it. The guard these calls hold keeps anything from going down until the guest stands.
    They do not wait for a call of input to end: `Input::down` is locked for one press or release,
    `Input::turn` for the whole call. A drag cut short by them ends at once with an error, as each of
    its steps looks whether a button is still down;
  - when the daemon ends by SIGTERM: the machines run on, and the next daemon knows of nothing held.
    The end waits `END_WAIT` (2 s) at most, for all machines at once (`let_go_at_end`): `SaveState`
    and `CreateSnapshot` keep the guard to their end, with nothing down, and a QEMU that hangs does
    not answer. A daemon that is killed leaves the keys down.
  - `RestoreSnapshot` and `PowerOff` need nothing: the QEMU ends with what it held, and a snapshot
    has nothing held.
- **A guest QEMU itself has stopped** - the host has no room for its disk - keeps what was held: it
  hears no release until it goes on, and then it gets it, before it is given other input
  (`Input::went_on`, called at QEMU's `RESUME`).

## The virtio-win image

The image holds the virtio drivers for Windows and the agent installer, the stable build of the
virtio-win project (`drivers::URL`, fedorapeople.org; the server redirects to the versioned file).
One file for all machines: `~/.qvirt/drivers/virtio-win.iso`.

The download is started by `Shared::fetch_drivers` if the file does not exist and no download is
running:

| When | What |
|---|---|
| `CreateMachine` of a machine with `drivers` | after creation; the image is needed by the already installed system, and by its installation it is downloaded |
| `UpdateMachine`, after which the machine has `drivers` | after the write |
| `Start` of a machine with `drivers` without the image file | the machine starts at once, with an empty drivers drive |
| `DownloadDrivers` | on request; a failed download is repeated the same way |

The download is done by curl (`drivers::Download`): it is present on any Arch system, while an HTTP
client in Rust pulls in TLS code that the package build cannot handle. Every curl call goes with
`--proto =https --proto-redir =https` (`HTTPS_ONLY`): neither the address nor a redirect leads to
HTTP.

1. `drivers::probe`: `curl --head` through redirects with `--write-out` of the line
   `qvirt-url: %{url_effective}`. The source (`Source`) is the address of the versioned file where
   the redirects ended (`effective_url`, only `https://`) and the last `Content-Length`
   (`content_length`). The server did not answer - there is no source.
2. A part of a past download (`virtio-win.iso.part`) is checked against the source (`part_of`):
   next to it lies `virtio-win.iso.part.from` with the address it was downloaded from. The same
   address and the part is smaller than the size - resume; equal - the file is whole, curl is not
   needed; larger, another address, no record or no source - the part is deleted.
3. The address is written to `.part.from`, curl with `--fail --location --retry 3 --continue-at -`
   downloads it (without a source - `drivers::URL`) to `.part`. Every `PROGRESS_INTERVAL` (1 s) the
   daemon looks at the size of `.part` and, if it grew, sends `DriversChanged`.
4. Success: the size of `.part` equals the announced one - `.part` becomes `virtio-win.iso`,
   `.part.from` is deleted; not equal - both files are deleted, a refusal
   `the image came with N bytes, the server announced M`. A curl refusal leaves `.part` and
   `.part.from` for the next download; the last stderr line of curl is remembered. No curl - a
   refusal `curl is not installed`.

A whole image is inserted by `Shared::insert_drivers` into the `drivers` drive of every running
machine with `drivers` (`change_medium`). A refusal is written to the
journal. A machine starting later gets the image in the command line.

## QMP and state

`qvirtd/src/qmp.rs`: one JSON object per line. `Qmp::connect` waits for the greeting
`GREETING_TIMEOUT` (5 s), checks it for `"QMP"` and leaves the negotiation mode
(`qmp_capabilities`). Commands carry an `id`, replies are matched by it. A command waits for the
reply `COMMAND_TIMEOUT` (20 s): the daemon's commands answer at once, migrations run in the
background; only `transaction` and `blockdev-snapshot-delete-internal-sync` answer when they are
done and have `snapshots::PATIENCE` (300 s, `execute_within`). Longer silence is a refusal
`QEMU did not answer <command> in 20 s`, a late reply is discarded. Events are written to the journal at level `debug` and go by name to a channel
(`Qmp::events`) that one receiver takes; events from the moment of connection accumulate in it
until it is taken. `execute_with_fd` sends a descriptor as `SCM_RIGHTS` together with the first
chunk of the command line.

QMP accepts one client, and this client is the daemon. A second daemon would see running machines as
stopped, so the name on the bus is not to be taken from the first (`RequestNameFlags::DO_NOT_QUEUE`
alone): the second one ends with an error. A machine has a QEMU while the daemon holds
its QMP (`Shared::running`, a `Live` record with the connection and the pause flag). `attach` asks
`query-status` (`qmp::paused`: the `running` flag is false), puts the record into the table, takes
the event channel and sends `StateChanged` with `running` or `paused`. For a running guest `attach`
deletes `state.sav` if it exists: the guest has moved ahead of it, a `warn` line. `Shared::follow`
changes the pause flag on the events `STOP` and `RESUME` and sends `StateChanged` only when it
changed. The closing of the connection on the QEMU side (`Qmp::closed`) removes the machine from
the table and sends `StateChanged` with `Shared::at_rest`: `saved` if `state.sav` exists,
otherwise `stopped`. Commands that were waiting for a reply get `QEMU closed the monitor` on a
break. Both the end of the stream and any read error count as the end of the connection. A
connection reset (`ConnectionReset`, which is how QEMU leaves on `quit`) is written to the journal
at level `debug`, another read error as a warning.

`Shutdown` is `system_powerdown`, a press of the ACPI power button: whether to shut down is decided
by the guest. `PowerOff` is `quit`: QEMU exits and may close the monitor before the reply, so the
daemon does not return the reply error. The machine becomes stopped on the QMP break, not on the
reply to the command (`Shared::quit`). A QEMU that closed the monitor instead of replying may still
be writing to its disks: if its unit is active 3 s later (`UNIT_END_TIMEOUT`), the daemon stops it
(`StopUnit`), which asks QEMU once more and gives it systemd's 90 s. A QEMU that neither replies nor
closes the monitor in 20 s has its main loop stuck, and `SIGTERM` would wait in the same loop: the
daemon kills the unit at once (`unit::kill`, `KillUnit` with `SIGKILL`). Only a refusal of systemd
is returned.

## Pause, save and restore

`Pause` is `stop`, `Resume` is `cont`; the state is changed not by the replies but by the events
`STOP` and `RESUME`. `Resume` holds the machine lock and before `cont` deletes `state.sav`,
`state.usb` and `screen.png` if they exist: this is the state of a machine whose QEMU did not exit after
`SaveState`, and the guest would move ahead of it; `state.sav` was not deleted - a refusal, the
guest stands. `SaveState` also holds the machine lock.

The state of a machine is saved by a QEMU migration into a file (`SaveState`):

1. `stop`: the guest freezes, memory pages no longer change.
2. `screendump` into `screen.png` (`Dirs::screenshot`), format `png`: the screen as the guest left
   it, for the "Огляд" page of the saved machine. A refusal is written to the journal, the save
   goes on without a snapshot.
3. `migrate-set-capabilities` with `mapped-ram` (`set_mapped_ram`): every page has its own place in
   the file, the file is not larger than the guest memory, a page written again is not duplicated.
   Enabled on both sides. `migrate-set-parameters` with `max-bandwidth` 0: QEMU otherwise writes
   128 MiB a second at most, and the guest stands all the while.
4. `migrate` with the channel `file_channel`: `transport: file`, the path in the field `filename`,
   not in a URI, so a comma or space in the path means nothing. `state.sav.part` is written.
5. `wait_migration`: `query-migrate` every `MIGRATION_POLL` (200 ms) until `completed`
   (`qmp::migration`); `failed` and `cancelled` are a refusal with the `error-desc` of QEMU. Then
   `query-status` until it is no longer `finish-migrate`: QEMU calls the migration completed a
   moment before it takes a `cont`. Steps 3-5 are `write_state`, and a snapshot of a running machine
   is written by it too.
6. `state.usb` is written or, without a device of the host in the guest, removed (`usb::note_ports`);
   `state.sav.part` is flushed to the disk and renamed to `state.sav`: an unfinished file is not
   taken for a saved machine, after a power cut either.
7. `quit`; the QMP break sends `StateChanged` with `saved`.

A refusal at steps 3-6 deletes `.part`, `state.usb` and `screen.png` and returns `cont` to a guest that was
running before the save. Between steps 1 and 7 the window sees the machine as `paused`.
`MachineScreenshot` returns `screen.png` as is; no snapshot - an empty array.

`Start` of a machine with `state.sav` starts QEMU with `-incoming defer`, after the QMP connection
`load_state`: `mapped-ram`, `migrate-incoming` from `state.sav` with the same `file_channel`,
`wait_migration`. The state carries the stop with which `SaveState` began, and the loaded guest
stands. Before `cont`, `state.sav`, `state.usb` and `screen.png` are deleted: the guest will move ahead, and the
disk with it, and loading the same state again would return the guest memory to a disk that is
already different. `state.sav` was not deleted - the units are stopped, a refusal; the guest did
not run, the state is intact. Then `cont`: a started machine runs even if it was saved paused; a
`cont` refusal is a `warn` line, the machine stays paused. The state did not load - the unit is
stopped, `state.sav` stays; `DiscardState` deletes it together with the other two, and the next
`Start` boots the guest anew.

The devices of the machine do not change between save and restore: the QEMU command line is a pure
function of `machine.toml` and the host, and `UpdateMachine` for `saved` accepts no hardware, no
numbers, no disks, no folders and no changes in drives. swtpm at `Start` is started anew on the
same directory `tpm/` (section "swtpm"), virtiofsd on the same directories (section "Shared
folders"). A state saved under KVM does not load without KVM: the processor there
is different (`host` against `max`).

`Manager::reattach` at daemon start, before the object is exposed: for every machine that has a
`qmp.sock`, the daemon tries to connect, `TAKE_OVER_TIMEOUT` (2 s) per machine. QEMU answered - the
machine is taken over (`Shared::take_over`: the switches of its internal networks and `attach`),
unless the file `starting` is there and the guest does not run: the daemon before was stopped in
the middle of `Start`, a drive may still wait for its image or the state may not be loaded, so the
units are stopped, a `warn` line, and the machine is `stopped` or, its `state.sav` being there
still, `saved`;
not - the machine is considered stopped, and its QEMU, if it is nevertheless running, is taken over
by the next `Start`.

`DeleteMachine` holds the machine lock and refuses while its QEMU unit is active
(`not_running_unheld`, like `DiscardState`). It deletes the directory `~/.qvirt/machines/<uuid>/`
whole, together with its own disks, and after it, if it exists, `$XDG_RUNTIME_DIR/qvirt/<uuid>/`
with the leftover socket, and sends `MachinesChanged`. Images given to the machine lie outside the
directory and stay, without the machine's snapshots: `snapshots::leave` takes them out before the
directory goes (section "Snapshots"). `UpdateMachine` gives no machine a file from another
machine's directory, a disk that machine left out too, by its real path (`... lies in the directory
of <name>, which goes with that machine`).
`CreateMachine` and `ImportMachine` hold the lock `Shared::creating` while they check the name and
again while they write `machine.toml`, not while the disks are made: unpacking an image, checking
an appliance's sums and copying disks take minutes, and `UpdateMachine`, `SetGroup` and another
creation of other machines go on meanwhile. The new machine's name is held in `Shared::making`
from the check until it is written or given up (`Shared::hold_name`, let go when its guard goes);
`Shared::taken_names` gives the names of the machines and of those being made, so two machines with
one name do not both pass, a rename to such a name neither.
Methods that read a machine from disk (`MachineDetails`, `MachineStorage`, `MachineFolders`, `UpdateMachine`,
`SetGroup`, `Log`, `DeleteMachine`, `Start`) first parse the uuid as a UUID (`Manager::load`), so
the path does not leave the machines directory.

### One request per machine

`Start`, `SaveState`, `Resume`, `Reset`, `UpdateMachine`, `DiscardState`, `DeleteMachine`,
`CreateSnapshot`, `RestoreSnapshot` and `DeleteSnapshot` hold the machine lock (`Shared::hold`: a
`tokio::sync::Mutex` per uuid in `Shared::busy`) until the end of the call. The lock is taken without
waiting: a second such call to the same machine while the first runs gets a refusal `the machine is
busy with another request`. Other machines are not affected by the lock.

A QEMU unit that is active although the daemon does not hold the machine (`reattach` did not wait
for its QMP) is taken over by `Start`. `UpdateMachine` of a machine without QMP, `DiscardState` and
`DeleteMachine` refuse with such a unit (`Shared::not_running_unheld`: the unit did not go within
`UNIT_END_TIMEOUT`): what is done to a stopped machine is not done under a running one.

## Snapshots

A snapshot is a machine as it was: the disks its guest writes, the UEFI variables, the TPM, the
settings and, of a machine that was not turned off, the memory. The code is
`qvirtd/src/snapshots.rs`.

The disks and `efivars.qcow2` are kept as internal snapshots of their qcow2 images. The memory is a
file beside them, the `state.sav` that `SaveState` writes: QEMU's own `snapshot-save` puts the
memory into one of the disks and writes it in QEMU's main loop, where the monitor says nothing until
it is done, and going back would load the memory in a second way. So a machine that went back to a
snapshot with memory is an ordinary `saved` one: `Start` goes on from it, and when the state does
not load on this host any more, `DiscardState` leaves the snapshot's disks to boot from.

`snapshots.toml`:

```toml
current = "<id>"      # the snapshot the present state goes on from; no key - none
going = "<id>"        # only while going back is not finished

[[snapshot]]
id = "<uuid>"
name = "Before the update"
created = "2026-12-24T12:31:07Z"
parent = "<id>"       # no key - taken after no other
images = ["disk.qcow2", "/data/x.qcow2", "efivars.qcow2"]
unfinished = true     # not all there yet, or being deleted
```

- The tag in the images is the `id`. The user's name would not do: `qemu-img` takes a name like `2`
  for the number of a snapshot, and lets two snapshots have one name.
- `parent` and `current` make the snapshots a tree: a machine that went back to an older snapshot
  and had another one taken has two lines from it.
- An entry is `unfinished` from before the first image is touched until everything is there, and
  again from `DeleteSnapshot` until the last image is rid of it. Nobody is told of such an entry;
  the next `CreateSnapshot`, `RestoreSnapshot` or `DeleteSnapshot` clears it (`Index::sweep`), so
  nothing a failure or a killed daemon left stays in an image for ever.

**Taking one** (`create`): `snapshot::obstacle`, the name, `guard::file` and `qemu-img info` of each
image, without `-U`, so that one in use is refused first; the entry, `unfinished`; `qemu-img
snapshot -c` in each image; the directory with the TPM (without swtpm's `.lock`), the saved state,
its screen and `machine.toml`; the entry finished and `current`. `qemu-img` changes one image at a
time, and a failure on the way clears the entry with all it has made. The saved state is a hard
link: it takes no room, and nothing writes in the file after `SaveState` renamed it, `Start` only
removes its name and QEMU opens it for reading. The screen is a copy, as `screendump` writes into
the file that is there.

**Of a machine with a QEMU** the same is taken through it (`take_running`), as no other program
changes the images it has open. `Images::node` tells which those are, by the machine's disks:

1. `stop`, then `screendump` into the snapshot's directory.
2. `transaction` with a `blockdev-snapshot-internal-sync` for the node of each disk the guest writes
   and for `fw-vars`: in all the images or in none.
3. `write_state` into the snapshot's `state.sav`, as `SaveState` does.
4. `tpm/` is copied, now and not before: QEMU has waited for the last thing the guest asked of the
   TPM, and swtpm has it in its files.
5. `go_on`: `cont`. A guest that was paused gets `stop` right after it: a QEMU that has written a
   state (`postmigrate`) holds its images no more and refuses to write another until the guest has
   run.

Only then is the state flushed to the disk and the entry finished, or, after a failure, cleared: in
`postmigrate` the images answer that they have no internal snapshots. A daemon that dies on the way
leaves the machine paused and the entry `unfinished`; `Resume` goes on, and the next operation on
the snapshots clears the entry, after a `cont` and a `stop` of its own if nobody resumed the machine
(`Images::ready`). The guest's clock is set afterwards, as after a pause.

A guest that sleeps (S3, `suspended`) is refused before the entry is written (`awake`): QEMU has no way
from `postmigrate` to `suspended` and aborts on that `cont`, and what the guest had in memory goes
with it. The status of a paused guest is `paused` whether it sleeps or not, so it gets `cont`,
`query-status` and `stop` first. `SaveState` has no such refusal: its QEMU ends without a `cont`,
and the next one loads a sleeping guest.

**Going back** (`restore`) checks everything first: the settings of the snapshot as `Start` checks
them, that each disk is there and is no other machine's now, that each image holds the tag. Then
`going` is written; `qemu-img snapshot -a` in each image; `tpm/`, `state.sav`, `state.usb` and
`screen.png` of the snapshot in the place of the machine's; `machine.toml` with the name, the group,
the icon and the USB devices the machine has now; `current` in the place of `going`. Any step can be done twice, so a going back cut
short is done again, to the same snapshot or to another one. Until then some of the disks are the
snapshot's and the others are not: `Start`, `UpdateMachine` and `CreateSnapshot` refuse
(`Index::settled`).

A machine with a QEMU is checked while the guest still runs (`check`), its images through QMP, and
for a snapshot with memory that its shared folders are there, as `Start` will need them. Then
its QEMU ends as with `PowerOff` (`Shared::end`, up to `QUIT_TIMEOUT`, 60 s: it writes out what its
disks have not taken yet), and everything is checked again without it. If the snapshot has memory,
the machine is started (`Manager::start_held`, under the same machine lock).

What changed since the snapshot:

| What | After going back |
|---|---|
| the USB devices of the host the machine is given | stay the present ones |
| a disk added after it | leaves the machine, the image stays, as after a removal |
| a disk removed after it | is the machine's again; its file is not there, or is another machine's disk - a refusal |
| a disk grown after it | has the size it had; later snapshots keep theirs |
| a disk read-only then and written since | is read-only again, with what was written: a snapshot does not hold a disk the guest could not write |
| `tpm/` of a machine that had no TPM then | stays, as when the TPM is turned off: it is used again when the TPM is on again |
| `efivars.qcow2` of a machine that booted with BIOS then | stays with the snapshots in it |

**Deleting one** (`delete`): the images are asked first, then one write of the file makes its
children the parent's, moves `current` there if it was on it and makes the entry `unfinished`; the
images (`qemu-img snapshot -d`) and the directory follow, then the entry goes. An image that is not
there took the snapshot along: a `warn` line. In an image a QEMU has open it is
`blockdev-snapshot-delete-internal-sync`, and the guest stands until QEMU has done it; one it has
open read-only is refused, as QEMU would end on a write there. What the images let go of returns to
the host by `discard=unmap` of their files (section "QEMU command line").

**The UEFI variables** stay in the directory while a snapshot is in them (`Index::keeps`): a machine
moved to BIOS keeps the file and takes the same one when it goes back to UEFI, so `Undo` has
nothing of it to delete.

A machine's disks outside its directory outlive it. `DeleteMachine` takes the machine's snapshots
out of them (`leave`) before it deletes anything: one that is in use is a refusal with its name.

All three hold the machine lock. Of a machine without a QEMU they wait until swtpm has ended
(`Shared::without_qemu`), as it holds `tpm/`. `RestoreSnapshot` holds `Shared::creating` too: it
writes `machine.toml`, and no other machine is given one of the disks meanwhile; it lets go of it
before the start.

## USB devices of the host

### The helper `qvirt-usb`

The node of a USB device in `/dev/bus/usb` is root's, and QEMU runs as the user. QEMU takes a device
as an open descriptor too, so somebody with the right to open the node has to do it: the system
service `qvirt-usb.service`, which the system bus starts on the first call and whose method
`Open(port) -> h` gives it. It is not a program under `pkexec`, whose password window would not name
the device and which would be given the caller's environment.

The caller gives the name of a port, `1-6.3`, and nothing else; `Port` parses it, and the paths are
made of it alone. `Helper::open`:

1. The caller is the sender's unique name, which the bus vouches for. One question of a caller at a
   time, 16 of all callers.
2. `polkit::may_ask`: whom polkit would not even ask for is refused before anything is opened. The
   policy asks everybody, so it is a rule of the administrator that forbids it. polkit is told of the
   device what the question tells it, so such a rule may go by it: `device`, `id` and `port`.
3. `take::open`: `Host::open` opens the node, checks that it is the character device of the bus and
   the number sysfs names, and compares the vendor and the product in the device's own descriptor.
   The descriptor is of that very device and dead once it is unplugged, so what the user is asked
   about is what is given, also when another device takes the port meanwhile.
4. Refusals, before a password is asked for: a hub, a device a program holds (the driver `usbfs`) or
   a machine has (`Given`), a disk the host uses.
5. `polkit::ask`: the action `fun.wmde.QVirt.usb`, `auth_admin`. The window names the device by what
   it says of itself, cut to 60 characters, letters, digits and plain punctuation (`plain`), by vendor
   and product and by the port, which tells two alike apart. The machine is not named: only the
   caller would say which. Whoever is not at the computer, in a browser or over ssh, is asked for the
   same password, if a program that shows the question, a polkit agent, is registered for the caller;
   without one the answer is `NobodyToAsk`.
6. `Opened::take`: the checks of steps 3 and 4 again, for the window may have been open for minutes,
   and the host's drivers go off the device. `Taken` puts them back if the caller left meanwhile or
   one of them did not go: closing the descriptor puts none back.

**Whether the host uses a disk the kernel says.** `claim` opens the whole disk with `O_EXCL`. The
kernel answers `EBUSY` while a file system, swap, LUKS, LVM or md has the disk or a partition of it,
in whichever mount namespace. A disk that is just being set up or taken down (`ENXIO`, no node), as
after a QEMU that let go of the device, is waited for, 3 s at most, and so is one that came while the
others were opened. While the helper holds the claims nobody else can have the disks, and under them
it takes the host's drivers off the interfaces (`detach_driver`): the disks are gone before the
descriptor is given, and there is no moment in which both the host and a guest have one. This is
done to every interface, as not every disk tells that it is one: a card reader may have none until a
card is in it, or a class of its own. QEMU puts the drivers back at `device_del` and at its end, for
it marks an interface found without a driver as detached (`usb_host_detach_kernel`).

What `O_EXCL` does not see is a program that has the disk open without a claim: a loop device over
it, a QEMU with it as a raw disk, a running `dd`. The disk is unplugged from under it, as by hand.

**A device given looks free.** QEMU claims its interfaces when the guest sets the device up, and a
guest without a driver for USB never does. The helper does not claim them for it: `usbfs` cannot
stand a reset of the device, so with one the kernel would let go of the claim and give the disk back
to the host. So the helper keeps what it gave (`Given`), each device as it was before, and refuses it
with `Held` until the host's drivers are back (`is_away`) or it is unplugged. Of a device the host had
no driver for nothing tells, and it is given again. `detach_driver` takes no interface from another
program: `USBDEVFS_DISCONNECT_CLAIM` with `EXCEPT_DRIVER`, which also claims it, and the claim is
let go of at once.

**The password is asked for once** per caller, port, vendor and product (`Grant`), for as long as
the caller is on the bus: for qvirtd that is until the end of the session, or on past it when the
user's services linger (`loginctl enable-linger`). `auth_admin_keep` is not used, for it allows the
action, any device, for some minutes. When the caller leaves the bus its grants are forgotten and an
open window is closed. The service ends 10 s after its last caller left (`LINGER`), but not while a
device is away: a machine outlives its qvirtd.

**A question can be taken back.** `Cancel()` ends the open question of its caller, and of nobody
else (`Callers::take_back`): polkit is told so, the window goes away and `Open` answers `Denied`. An
`Open` that has not come to its question yet is refused without one. What was allowed before stays
allowed. Each question has a number of its own for polkit, which may still have the one before when
the next one comes.

qvirtd calls it when the device is to stay with the host after all (`Connecting::stop`,
`usb::open`): `DetachUsb` took it away from the machine, or the machine's QEMU ended. Every way a
machine ends comes to `Shared::end_usb`, as the monitor's connection closes: turned off, by its
guest too, saved, gone back to a snapshot, QEMU killed. Without that every other device would wait
for an answer which somebody in a browser, at another computer, cannot give. A machine that was
turned off (`Refusal::TurnedOff`) is no failure of the device: it stays the machine's, and the next
start asks for it. Nor is it an error to show: `AttachUsb` answers it as a closed password window,
with `AccessDenied`.

**The group `qvirt-usb` is asked no password.** The package makes it (`res/qvirt-usb.sysusers`) and
puts nobody into it; the administrator does: `sudo usermod -aG qvirt-usb $USER`. The rule
`res/fun.wmde.QVirt.rules` answers yes for the action `fun.wmde.QVirt.usb` alone, to a member in the
active session at the computer, and is silent otherwise: a member who is not there is asked for the
password as anybody else. Everything the helper checks it checks for members too. The price is that
any program of a member takes any USB device that no one uses, the keyboard included, without a
question.

qvirtd has the groups its user's systemd manager was started with, so a new member is asked until
that manager starts anew. It outlives a logout by some seconds, and by far with lingering on: logging
in again at once is not enough, restarting the computer is.

The errors have names of their own under `fun.wmde.QVirtUsb.Error` (`take::Refusal`): `Invalid`,
`Gone`, `Hub`, `Held`, `InUse`, `Denied`, `NobodyToAsk`, `Failed`.

The unit runs as root, the owner of the nodes, without a single capability: no network, a read-only
file system, `DevicePolicy=closed` with the USB nodes for reading and writing and block devices for
reading. The disks of USB devices are not a group of their own there, so it is all of them.

### Which device needs care

`usb::kind` tells two kinds from the others. `storage` has disks or is of the class for them; the
disks are unmounted before a machine gets it. `input` is what the host is worked with: without it the
user may be left with no mouse. The class and the protocol of the interface (HID, 1 or 2) say so of
most keyboards and mice, but tablets, touch screens and many mice have protocol 0, as the buttons of
a headset do. So `Host::device` looks at the input devices the host's driver made of the interface
(`Interface::input`), at their `capabilities` in sysfs, and goes by the marks udev does: all keys from
Escape to S for a keyboard, the left button with two axes for a mouse, a touch or a pen with a place
for a screen or a tablet. A headset, media keys and a gamepad, its touchpad included, have none of
these.

The host's driver has the interface only once the device is set up, and not while a machine has the
device, so `Interface::input` is false then. `Host::device` therefore reads `bConfigurationValue`
first: the kernel does not answer it before the device is set up.

### Which device a machine has

A machine is given devices, not ports: an entry of `[[usb]]` is a vendor and a product, and the serial
number is not looked at, as devices of one maker may share one. `usb::find` gives each entry a
device: the one of its kind in the port it was in last, then, for those that moved, what is left of
the kind in order.

`Shared::connect_usb` connects one device at a time for all machines (`Devices::turn`): there is one
password window at a time, and no two machines go after one device. The kernel would let them, two
QEMU take the same device without an error, and the helper refuses only what it can tell is away. It
goes for a device when the user asks
(`AttachUsb`), when a machine starts or is taken over and when something is plugged in
(`settle_usb`):

1. A device another machine has is a refusal by that machine's name; a machine without a free port
   is one too, before anybody is asked for a password.
2. `Way::take`. A device that is no disk and that the user may open is opened by the daemon itself;
   the others come from the helper. Before that the daemon unmounts what is mounted of the disk
   through udisks2 (`Filesystem.Unmount` with `auth.no_user_interaction`): what the user did not
   mount, or what is in use, stays, and that is a refusal by its path. The host may mount the disk
   behind the password window, or be at it when a QEMU has just let go of the device, so a refusal
   for a disk in use is tried again, four times in all and 300 ms apart (`ATTEMPTS`), with the disks
   read anew; the helper asks no second password. If it gave another device, plugged into the port
   meanwhile, that one goes back to the host. If the device is not given after all,
   the file systems are mounted back; a daemon stopped meanwhile leaves them unmounted, and so does
   a failure of the steps below, which gives the device back to the host and mounts nothing.
3. The lock of the machine is waited for (`Shared::wait`), not refused as `hold` does: the window may
   have been open for minutes, and a save may go on.
4. `usb::plug`: `add-fd`, `device_add` of `usb-host` with `hostdevice=/dev/fdset/N`, `remove-fd`. The
   guest's port is named, the first free one of `guest_ports`: left to itself QEMU puts a USB 1.1 hub
   into the last port, and what comes after is slow. xHCI has four ports and UHCI two, the tablet has
   one and on ARM the keyboard another: three devices, two on ARM, one with USB 1.1. More ports would
   not load the states saved before.
5. The device is written into `machine.toml`, or its new port.

The id in QEMU is `host-<port>-<vendor>-<product>-<number>`, the number being the kernel's for this
time the device is plugged in. So a daemon started anew knows from `qom-list` which devices its
machines have (`adopt_usb`), and a device plugged in again is told from the one before.

A device that failed is left alone (`Failure`) until its number is another, the machine starts or
the user asks: the window is not put up again and again. A device taken away behind the window
stays out (`Connecting::dropped`).

`Watch` is an inotify watch of `/dev/bus/usb` and the directory of every bus. 300 ms after a change
the devices are read again: an unplugged one is taken out of QEMU, which has no event for it and
keeps the object, and a new one is connected. `Mounts` waits for changes of `/proc/self/mountinfo`
(`EPOLLPRI`): a disk is mounted a while after it is plugged in, and `UsbChanged` is sent again then.

**Going back to the host.** QEMU puts the host's drivers back at `device_del` and at its end; one
that was killed does not, and a disk stays without a driver until it is plugged in again. The daemon
keeps a copy of the descriptor (`Link`), which is the same open file as QEMU's: once the unit has
ended it releases the interfaces and attaches the drivers itself (`give_back`), as it does when QEMU
did not take the device. After `device_del` it does the same, and it finds nothing to do. A daemon
that took the machine over has no copy: a QEMU killed under it, or one killed together with the
daemon, leaves the device to be plugged in again.

**A saved state** has the device's place in it: QEMU loads it only into a command line with a
`usb-host` in the same port. `state.usb` says which ports those are; a stand-in for a device that is
not there takes each (`usb::stand_in`). After `cont` the stand-ins are taken out, so the guest sees
its device unplugged, and what is plugged in is connected as at any start. Whether it is the same
device does not matter. A snapshot with memory holds `state.usb` too. Which devices the machine is
given is not the snapshot's to say: `[[usb]]` stays as it is now, and a device given away since does
not come back by itself.

## Group, details, journal

| Method | How |
|---|---|
| `SetGroup` (`Manager::set_group`) | the lock `Shared::creating`, as in `UpdateMachine`: a later write does not overwrite an earlier one; `Manager::load`, the name through `group::normalize`. The same group - a reply without a write and without a signal; otherwise `Dirs::save`, the `info` line `machine <name> moved to group '<group>'`, `MachinesChanged`. The state of the machine is not checked |
| `MachineDetails` (`Manager::machine_details`) | fields from `machine.toml`; the volume and the used space of the first disk are `virtual-size` and `actual-size` from `qemu-img info -U -f <format> --output=json <image>` (`disk_sizes`). `-U` reads a disk held by a running QEMU; `-f` is the format from `machine.toml`: a raw disk is written by the guest, and a header it wrote there is not read as an image header. No `qemu-img`, it ended with an error, did not answer in 30 s or gave non-JSON - both numbers are 0, no refusal; for a machine without disks also 0. `iso` is the image of the first drive |
| `MachineStorage` (`Manager::machine_storage`) | `Manager::load`; one `DiskInfo::of` per disk with `disk_sizes` of its image and one `CdInfo::of` per drive |
| `MachineFolders` (`Manager::machine_folders`) | `Manager::load`; one `FolderInfo::of` per folder: with QEMU `lost` by `Live::lost_folders`, else `shared`; without it `ready` or `missing` by `folders::there`, which `Start` asks too |
| `HostUsb`, `MachineUsb` (`Shared::host_usb`, `Shared::machine_usb`) | `qvirt_usb::Host::devices`, read from sysfs at every call, and what the daemon knows of its machines' devices, section "USB devices of the host" |
| `SnapshotSettings` (`Manager::snapshot_settings`) | `Manager::load`, then `snapshots::settings_of`: the `machine.toml` in the snapshot's directory, which is what `RestoreSnapshot` reads; `snapshot_info` makes the answer of it: the cards and the folders by the functions of `MachineNetworks` and `MachineFolders`, `DiskInfo::of` per disk without `disk_sizes`, `CdInfo::of` per drive. Without `Shared::hold`: it only reads, and a snapshot's `machine.toml` never changes |
| `Log` (`Manager::log`) | `journalctl --user --unit qvirt-<uuid>.service --lines <N> --output short-iso --no-pager --quiet`, `journalctl` from `PATH`; stdout is cut into lines. `--quiet` removes the line `-- No entries --`: an empty journal is an empty list |

## Screen handover

### Daemon: `OpenDisplay`

`Manager::open_display`:

1. A Unix socket pair.
2. QMP `getfd` with one end (`SCM_RIGHTS`) under the name `qvirt-display-<n>`; the counter `next_fd`
   separates simultaneous openings.
3. QMP `add_client` with `protocol` = `@dbus-display` and the same `fdname`: QEMU serves a display
   client on this end.
4. The other end goes to the caller as `h`.

After that the daemon takes no part in the display protocol.

### Client: `qvirt_lib::display`

`Display::connect` (inside the Tokio runtime), the protocol is `ui/dbus-display1.xml` of QEMU:

1. A p2p connection over the received socket, without a bus: QEMU is the server, the client
   addresses objects by path. The destination `org.qemu` addresses nothing in the proxy. Properties
   are not cached (`CacheProperties::No`).
2. `/org/qemu/Display1/VM`, the property `ConsoleIDs`; a console is
   `/org/qemu/Display1/Console_<id>`, the first one with `Type` = `Graphic` is taken. None - the
   error `the machine has no graphical console`.
3. On the console path - the proxies `org.qemu.Display1.Keyboard` and `org.qemu.Display1.Mouse`.
4. The listener: its own socket pair. On its own end a p2p connection is built (QEMU is the server
   again) that serves `org.qemu.Display1.Listener` at `/org/qemu/Display1/Listener`
   (`LISTENER_PATH`); the other end goes to `Console.RegisterListener`. The building of its own end
   is started before the call: QEMU first answers `RegisterListener` and only then starts the
   handshake.

| Listener member | What it does |
|---|---|
| `Scanout` | replaces the whole frame |
| `Update` | draws a rectangle of the frame |
| `ScanoutDMABUF`, `UpdateDMABUF`, `Disable`, `MouseSet`, `CursorDefine` | nothing; provided so that the call does not end in an error on the QEMU side |
| property `Interfaces` | an empty list: neither shared memory nor DMA-BUF, frames arrive as pixels in `Scanout` and `Update` |

An `Update` that does not fit in the frame means that QEMU changed the screen size without
`Scanout`: on a surface change QEMU only remembers it, and sends a full frame only when the update
covers the whole screen. The VGA text mode (SeaBIOS) arrives line by line and never as a full
frame. Then the listener asks the console for the properties `Width` and `Height` (`ConsoleProxy`),
at a different size calls `Framebuffer::resize` and draws the rectangle once more. A frame not
drawn (unknown format, too few bytes, a rectangle outside the frame even at the console size, the
console did not answer) is a warning in the journal, the frame stays as it was.

| `Display` | What |
|---|---|
| `send(Input)` | puts input in a queue; input arrives in the order of sending; `MouseMove` is clamped to the frame, without a frame it is dropped |
| `size()` | the size of the guest screen in pixels |
| `screen()` | the same with the width of the guest's buffer, the `stride` of the last `Scanout` in pixels: more than the screen's width when the guest shows a part of the buffer. After a size taken from the console (`resize`) it is the screen's width: rows sent one by one say nothing of the buffer |
| `take_frame()` | a copy of the frame `Frame` (width, height, RGBA) if it changed since the last call |

The queue is handled by a separate task: `KeyPress`/`KeyRelease` -> `Keyboard.Press`/`Release`,
`MouseMove` -> `Mouse.SetAbsPosition`, `ButtonPress`/`ButtonRelease` -> `Mouse.Press`/`Release`,
`ScreenSize(width, height, width_mm, height_mm)` -> `Console.SetUIInfo` (offsets 0). QEMU passes
that size on to the video adapter's `ui_info`, which only virtio-gpu has (`virtio-vga`,
`virtio-gpu-pci`): it becomes the preferred mode of the display's EDID and a display-change event
to the guest, and the guest takes it or not: Linux with `virtio_gpu`, Windows with `viogpudo` and
the service `vgpusrv` of virtio-win ([01-overview.md](01-overview.md)). The standard VGA, QXL and a
board's framebuffer have no `ui_info`: QEMU refuses the call with "SetUIInfo is not supported". QEMU
11.1 has no `org.qemu.Display1.UIInfo` and its `Supported` yet, so a frontend decides by the
hardware (`qvirt_ui::screen_menu::fit_supported`). QEMU waits no time before passing a D-Bus size
on, so the caller lets a size settle first (`qvirt_ui::screen_size::Follow`,
[01-overview.md](01-overview.md)).
A QEMU refusal is written at level `debug`, the next input goes on. Dropping the `Display` closes
both connections.

Buttons are the `InputButton` numbers of QEMU (`display::button`):

| Constant | Number |
|---|---|
| `LEFT` | 0 |
| `MIDDLE` | 1 |
| `RIGHT` | 2 |
| `WHEEL_UP` | 3 |
| `WHEEL_DOWN` | 4 |

### Frame: `qvirt_lib::framebuffer`

Without a toolkit and D-Bus: one buffer for all interfaces. It accepts five pixman formats: QEMU
sends the format of the guest itself when it shares video memory with it, and an old system in 16
or 24 bits gives a non-32-bit frame. The output is RGBA with alpha `0xff`, rows without alignment.

| Constant | Code | Format |
|---|---|---|
| `PIXMAN_X8R8G8B8` | `0x20020888` | the word `0xXXRRGGBB` in native byte order, 4 bytes |
| `PIXMAN_A8R8G8B8` | `0x20028888` | the same, alpha ignored, 4 bytes |
| `PIXMAN_R8G8B8` | `0x18020888` | `0xRRGGBB`, 3 bytes per pixel |
| `PIXMAN_R5G6B5` | `0x10020565` | the word `RRRRRGGGGGGBBBBB`, 2 bytes |
| `PIXMAN_X1R5G5B5` | `0x10020555` | the word `XRRRRRGGGGGBBBBB`, 2 bytes |

Short channels are widened to eight bits by repeating the high bits into the low ones (`widen`): the
full scale stays full. `Framebuffer::resize` gives the frame a new size: the part shared with the
previous frame stays, the rest is black.

| Error | When |
|---|---|
| `Error::Format` | a pixman format not among the five above |
| `Error::Short` | less data than the height and the row stride require, or the stride is smaller than the row |
| `Error::OutOfFrame` | the `Update` rectangle goes outside the frame or has a negative number in its coordinates and size |

On an error the buffer does not change.

## The screen in the WMDE window

The screen of a machine is `Console` in `frontends/wmde/src/console.rs`: a `Display` behind an
`Arc`, the last frame, the flag of the pointer over the frame and the keys pressed and not yet
released (`qvirt_ui::keys::Keys`). Dropping the `Console` closes the display connection.

### Where the screen is: `Screen`

`App::screen` in `frontends/wmde/src/main.rs` is the screen of the selected machine:

| Variant | What |
|---|---|
| `Closed` | the display is not open |
| `Opening(uuid)` | `OpenDisplay` and `Display::connect` are in progress for this machine |
| `Embedded(Console)` | the embedded screen of the "Екран" page |
| `Detached(window::Id)` | the screen in its own window; its `Console` lies in `App::windows` |

`App::sync_screen` brings the screen in line with the selection, the page and the machine state. It
is called by a machine change, a page change, every list re-read, the closing of the screen window
of the selected machine and the closing of the error dialog.

1. No machine selected - the embedded screen is closed.
2. The selected machine has its own screen window - `Detached` with this window.
3. The embedded screen or the opening already belongs to this machine, and it is running - nothing
   changes. Leaving for another page therefore does not close the embedded screen.
4. Otherwise the embedded screen is closed, and for a running machine with the "Огляд" or
   "Екран" page open an opening starts: `Opening`, then `OpenDisplay` and `Display::connect`, the reply is
   `DisplayOpened`.

`DisplayOpened` for a machine that is no longer awaited is dropped together with the connection. An
opening error of a machine still awaited reads the list again first (`screen_error_after_list`):
a machine killed while its `OpenDisplay` waits gets the error before its new state. If the list
still has the machine running and its screen `Opening`, the error is a dialog and the screen
`Closed`, and the closing of the dialog starts the opening anew; if the machine stopped, or
another was selected before or meanwhile, it is a `warn` line in the journal alone, as is the
error when the list cannot be read.

### Detaching and returning

"Відкріпити" (`App::detach`) returns the keyboard to the window, moves the `Console` of the embedded
screen into a new window `CONSOLE_WINDOW` titled with the machine name and sets `Detached`. The
display connection is the same, there is no new `OpenDisplay`. The embedded screen is not opened
for a machine that already has a window, so a machine has one screen window.

The screen window gives the keyboard back (`App::release_keyboard`) when it loses focus and when it
closes: by the cross, by the "Повернути" button (`Message::Attach` closes the window) or
because the machine stopped running (`App::close_stopped_windows`). A closed window of the selected
machine (`Detached`) returns the `Console` to the embedded screen on the same connection if the
machine is running and the "Екран" page is open; otherwise the screen is `Closed`; then
`sync_screen`. A closed window of another machine closes its connection.

### Frame and input

| What | How |
|---|---|
| Frames | the timer `FRAME_INTERVAL` (33 ms) runs while there is an embedded screen or at least one screen window; `Console::refresh` takes `take_frame` and builds `image::Handle::from_rgba`. The previous frame of the same size stays in `Console::previous`; a frame of another size resets it |
| Layers | the screen and the thumbnail of the "Огляд" page draw `Console::layers` as a stack (`layered`, `Stack`): the previous frame below, the new one above, both of one size. The wgpu renderer puts an image larger than 2 MiB (`MAX_SYNC_SIZE` in `iced/wgpu/src/image/cache.rs` of libcosmic WMDE) into video memory with a background thread and draws nothing in its place until the load ends; the guest frame is larger, and without the lower layer the screen would go dark on every picture change. `image::allocate` does not suit this: the allocation goes into the renderer of the first window, and the screen window has its own renderer |
| Indicators | the timer `ACTIVITY_INTERVAL` (250 ms) runs together with the frame timer; `App::read_activity` asks `DeviceActivity` of the machine of every open screen (`App::consoles`: the embedded one and the windows), while the previous question of this screen is unanswered there is no new one (`Console::devices_pending`). The reply goes to `Console::devices` through `console::devices_after`: a device is busy if its `reads` or `writes` moved since the last reading; one that was absent in the last reading, including the first one, is not busy. A refusal clears `devices` and is written to the window journal at level `debug` |
| Scale | `frame` in `frontends/wmde/src/view.rs`: inside `responsive` the scale is the smaller of the ratios of the sides of the place and of the frame, the picture is centered, proportions are kept; before the first frame - `waiting-screen` |
| Pointer | a `mouse_area` on the picture; the position is divided by the scale and goes as `MouseMove` in frame pixels. For the embedded screen - without a keyboard grab |
| Mouse buttons | the subscription `event::listen_with` with the `window::Id` of the window; the left, middle and right buttons reach the guest, and only while the pointer is over the picture (`Console::pointer_inside`: set by every movement over the picture, cleared by the exit from `mouse_area`; there is no `on_enter` entry - a movement that brings the pointer in would publish only an entry without a position, and a click right after it would land where the guest pointer was before). For the embedded screen - without a keyboard grab |
| Wheel | `on_scroll` of `mouse_area`; in lines - the rounded absolute value of `y`, at least one click, in pixels - one click per event; `y > 0` is `WHEEL_UP`, otherwise `WHEEL_DOWN`; a click is a press and a release |
| Keys | the same subscription, `KeyPressed` and `KeyReleased` with the physical key. A screen gives them to the guest while it has the keyboard, but those pressed while a menu is open. A key without a code is dropped |
| "Ctrl+Alt+Del" | `Console::ctrl_alt_del`: presses of `ControlLeft`, `AltLeft`, `Delete`, then releases in reverse order; the button is under the embedded screen and in the page while the screen is detached |

### Keyboard grab

One screen at a time has the keyboard, the embedded one or a window's (`App::keyboard`, a
`Target`); with none the keys are the host's. `App::take_keyboard` gives it to a screen, and the
one that had it lets go of its keys first.

- A click on the frame (`on_press` of `mouse_area`, `Message::Capture`) grabs the keyboard; the
  click itself also goes to the guest. A screen window grabs it with the focus too, without a click
  (`Message::Focused`): when it opens, and when the focus comes back to it, unless right Ctrl gave
  the keyboard to the host (`App::handed_back`). Then it stays there until a click on the frame or
  until another window has been the active one (`Message::Deactivated`, the toplevel's `activated`
  state gone). The focus alone does not tell that: the compositor takes it and gives it back around
  its Start menu, its window menu and a move of the window by Alt with a drag, with the window
  active all along. A full screen window is active in `wmde-comp` only while it has the focus, so
  there the Start menu counts as another window.
- While the keyboard is grabbed, `core.set_keyboard_nav(false)`: the libcosmic navigation keys (Tab,
  Shift+Tab, Escape, F11, Ctrl+F) are not taken by the window.
- `App::keyboard_hint` says who has it: `screen-hint-captured` or `screen-hint-click`, under the
  embedded screen and at the left of a screen window's status line.
- The keyboard is returned by `App::release_keyboard`: it is called by a right Ctrl press and by the
  screen's window losing the focus (`window::Event::Unfocused`); for the embedded screen also by a
  page change, a machine change, its closing, "Відкріпити" and a dialog over the main window
  (`App::dialog_open`), whose keys would go to the guest behind it; for a screen window by its
  closing. It names the screen that is to give the keyboard up and does nothing when another one has
  it: what happens in the main window takes no keyboard from a screen window. It releases in the
  guest every key the guest holds (`Console::release_keys`) and turns `keyboard_nav` back on.
- The right Ctrl never goes to the guest: with the keyboard grabbed its press returns the keyboard,
  the release is dropped.
- The compositor's own shortcuts go to the guest with the keyboard, Alt+Tab, Win and Alt with a
  click among them (`Shortcuts` in `frontends/wmde/src/shortcuts.rs`). `App::update` compares
  `App::keyboard` with it after every message, so no way the keyboard leaves by is left out, and
  asks by `keyboard-shortcuts-inhibit` (iced's `inhibit_shortcuts`). iced keeps one request for the
  program, a new one in the place of the old, so the keyboard that goes from screen to screen asks
  anew. It asks for the surface that has the focus as it knows it then, and drops the request
  without a word when none has; the keyboard is grabbed with the focus or by the click that brings
  it, and the answer (`ShortcutsInhibited`) names no surface. So the window asks again when the
  focus comes after the click, and once more with the first key. A compositor that takes the
  shortcuts back leaves the keyboard with the guest and is not asked before the next grab; one
  without the protocol keeps its shortcuts all along.
- The shortcuts are not asked for while Alt or Win is down since before the focus: with the window
  switcher that shows no list (`window_switcher.style: None`) every Tab of Alt+Tab gives the focus
  to the next window, and the round would end at the first screen window. The toolkit tells the
  modifiers right after the focus (`Message::Modifiers`), so the request waits for that word; with
  one of the two down it is made at its release in the window. The guest hears neither the press,
  which came before the focus, nor the release: `Console::key` drops one without a press.
- libcosmic's Escape and F11 do not act in a screen window with the keyboard at the host either:
  `App::on_escape` and `App::on_fullscreen` do nothing while one has the focus
  (`App::console_focused`), so its Escape closes no dialog and its F11 does not maximize the main
  window.
- A mouse press on the main window while a dialog is up (`App::dialog_open`) does not go to the
  embedded screen: the dialog's layer takes it, and the screen hears no pointer leave meanwhile. A
  release goes, for a press made before the dialog.

### Keys pressed at a menu

A key pressed while a menu of the screen is open - the menu bar's of the screen window, or the
cables' of the network's light, there and under the embedded screen - does not go to the guest,
whether the menu has a use for it or not. The menus of libcosmic are walked with the arrows, Home,
End, Enter and Escape; any other key does nothing in them and would act in the guest unseen.

- The status of the event does not tell such a key: a menu captures its own keys and lets a letter
  or a function key by. So both menus are drawn in `MenuKeys` (`frontends/wmde/src/menu_keys.rs`),
  which puts its own overlay around the menu's. The overlay sends `Message::MenuKey` for each press
  before the menu hears the key, for Enter and Escape close it. The widget under the overlay would
  not do: what the menu captures does not come to the widgets. The message is handled before the
  `Message::Key` of the same press, which comes through the subscription whether the event was
  captured or not. A tooltip is an overlay too, so for the light the window also keeps whether its
  menu is open (`Message::LightMenu`).
- `Keys` gives a key from its press to its release to one of the two. What a key repeats after it
  closed the menu, and its release, are not the guest's; a key the guest got before the menu opened
  is released in the guest under the menu, or it would stay pressed there.

## Key layout

The guest gets the physical key, not the symbol: the layout is applied by the guest. The window
takes the iced physical key code (`key::Physical::Code`), its `Debug` is the name by W3C UI Events
(`KeyboardEvent.code`). `keymap::qnum` in `qvirt-lib/src/keymap.rs` translates the name into the
QEMU number `qnum`: an AT set 1 scan code, the prefix `0xE0` folded into the high bit (`0xE0xx` ->
`0x80 | (xx & 0x7f)`). The winit names `SuperLeft` and `SuperRight` are reduced to the W3C
`MetaLeft` and `MetaRight` in `qnum` itself. For a key without a number `qnum` gives `None`, the
window writes `debug` and sends nothing.

A toolkit that gives the key's hardware code instead of a name, GTK among them, has the Linux
input code (evdev, `KEY_*`; X11 and Wayland add 8 to it): `keymap::qnum_of_evdev` translates it
by `EVDEV_TABLE` the same way.

`TABLE` and `EVDEV_TABLE` lie in `qvirt-lib/src/keymap_table.rs` and are included in `keymap.rs`
through `include!`. The file is written by the script `qvirt-lib/keymap.py` from
`data/keymaps.csv` of keycodemapdb (columns `HTML code`, `Linux Keycode` and `AT set1 keycode`) by
the rule above, `TABLE` sorted by name and `EVDEV_TABLE` by code for binary search:

```bash
curl -s https://gitlab.com/keycodemap/keycodemapdb/-/raw/master/data/keymaps.csv \
    | python3 -I qvirt-lib/keymap.py > qvirt-lib/src/keymap_table.rs
```
