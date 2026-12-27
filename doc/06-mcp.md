# MCP server

`qvirt-mcp` is QVirt's MCP server: an AI assistant's MCP client starts it and talks to it over
stdin and stdout. To the daemon it is one more client on the session bus, as `qvirt` and the
windows are. Crate and directory `qvirt-mcp/`, binary `qvirt-mcp`, package `qvirt`.

- **stdio only.** The MCP client starts the program; a server that is not in the client's
  configuration is off. From another computer the client starts `ssh HOST qvirt-mcp`. The server
  listens on no port and has no HTTP transport.
- **The boundary is the set of tools.** The daemon does not tell one caller from another: what an
  assistant may do is decided in `qvirt-mcp` by its options, not by a setting of QVirt.
- **`--guest` and `--manage` are separate levels.** The first is a danger to the guests' data, the
  second to the host.

| Module | What is in it |
|---|---|
| `qvirt-mcp/src/main.rs` | options, the log to stderr, the session bus, one MCP session on `rmcp::transport::stdio` |
| `qvirt-mcp/src/policy.rs` | `parse`, `USAGE`, `Policy` (`sees`, `group_for`, `host_file`, `host_iso`, `import_file`, `import_sources`, `folders`, `going_back`), `Settings`, `normalize`, `check_unwritten`, `check_cards`, `check_internal`, `FORWARD_ADDR` |
| `qvirt-mcp/src/server.rs` | `Server`, the routers `always_tools`, `guest_tools`, `manage_tools`, `tools`, the parameters of each tool, `get_info` with the instructions |
| `qvirt-mcp/src/shape.rs` | what the tools give and take: `Card`, `CardForward`, `SharedFolder` and `folders`, `Details`, `UsbDevice`, `Import`, `SnapshotList`, `places`, `boot_order`, `png_size`, `clip`, `FROM_THE_GUEST` |

The SDK is `rmcp` with `default-features = false` and the features `server`, `macros` and
`transport-io`: no HTTP, no TLS. `cargo tree -p qvirt-mcp -e normal` lists none of `ring`,
`rustls`, `reqwest`, `hyper`, `openssl`. The parameters' schemas come from `schemars` 1, the
major version `rmcp` takes; screenshots and files that are not text go out in base64 (`base64`);
`jiff` writes the time a snapshot was taken.

## Options

| Option | What it does |
|---|---|
| none | the tools of the first level only |
| `--guest` | adds the tools that work inside the guests |
| `--manage` | adds the tools that create, change and delete machines and their snapshots |
| `--allow-dir DIR` | with `--manage` only: a directory whose files a machine may get - ISO images, system images, a VirtualBox machine or an appliance to import with its disks, folders shared for reading; may be given more than once. Without it no tool takes a file of the host |
| `--group GROUP` | the assistant sees and touches only the machines of this group and creates machines in it; `""` is the machines of no group |
| `-h`, `--help` | the help, `USAGE` |
| `-V`, `--version` | `qvirt-mcp <version>` |

`parse` refuses, with exit code 2 and the help: an unknown option (`--listen` too), an option
without its value, `--group` twice, a group name with a control character or longer than
`group::MAX_LENGTH`, an `--allow-dir` that is not a directory, `--allow-dir` without `--manage`.
`--allow-dir` and `--group` are made into their one form when the server starts: the directory
canonical (`std::fs::canonicalize`), the group through `group::normalize`.

The log goes to stderr, stdout carries the protocol: `warn` by default, `RUST_LOG` overrides,
without colours. Without a session bus the program ends with exit code 1 before the session. What it
says as it ends goes through `tell` (`qvirt-mcp/src/main.rs`): a reader that has gone, as a client
that ended first, changes nothing, and what cannot be written for another reason is exit code 1.
A log nobody reads does not end the session either (`log_internal_errors` off).

## Tools

`Server::new` takes the router of each level the options turn on (`tools`): `always_tools`, plus
`guest_tools` with `--guest`, plus `manage_tools` with `--manage`. A tool of another level is not
in `tools/list`, and calling it is the protocol error `tool not found`.

| Tool | Level | Daemon calls | `readOnlyHint` / `destructiveHint` |
|---|---|---|---|
| `list_machines` | always | `ListMachines`, the machines `Policy::sees` | true / - |
| `machine_info` | always | `MachineDetails`, `MachineStorage`, `MachineNetworks`, `MachineFolders`, `MachineUsb`; for a machine with QEMU `GuestInfo` | true / - |
| `list_snapshots` | always | `MachineSnapshots` | true / - |
| `machine_log` | always | `Log`, `lines` 100 when left out | true / - |
| `start` | always | `Start` | false / false |
| `pause`, `resume`, `save_state` | always | `Pause`, `Resume`, `SaveState` | false / false |
| `shutdown`, `power_off`, `reset` | always | `Shutdown`, `PowerOff`, `Reset` | false / true |
| `screenshot` | always | a running or paused machine `CaptureScreen`, then `HeldInput`; a saved one `MachineScreenshot`; a stopped one is refused | true / - |
| `send_keys` | `--guest` | `SendKeys`, each item through `keymap::chord` | false / true |
| `type_text` | `--guest` | `SendKeys` with the chords of `keymap::text_chords`, `CHORDS_PER_CALL` (1024) chords a call | false / true |
| `click` | `--guest` | `Click`, `count` 2 for `double` | false / true |
| `move_pointer` | `--guest` | `MovePointer` | false / false, `idempotentHint` true |
| `drag` | `--guest` | `Drag`, `duration_ms` `input::DRAG_MS` (500) when left out | false / true |
| `scroll` | `--guest` | `Scroll`, `clicks` 1 when left out | false / false |
| `hold_input` | `--guest` | `Hold` with `tied` true, each key through `keymap::chord` | false / true, `idempotentHint` true |
| `release_input` | `--guest` | `Release`; with neither keys nor a button `ReleaseAll` | false / true, `idempotentHint` true |
| `guest_exec` | `--guest` | `GuestExec`, then `GuestExecStatus` until the program ends or the time is up | false / true |
| `guest_read_file` | `--guest` | `GuestReadFile` | true / - |
| `guest_write_file` | `--guest` | `GuestWriteFile` | false / true |
| `create_machine` | `--manage` | with `iso` or `image` `MachineFolders` of every machine of the host, then `CreateMachine` | false / false |
| `import_machine` | `--manage` | `MachineFolders` of every machine of the host, `InspectImport`, with `--group` `MachineNetworks` of each machine of the group, then, unless `dry_run`, `ImportMachine` | false / false |
| `update_machine` | `--manage` | for `networks` and `boot_order` `MachineNetworks`, with `--group` and `networks` of each machine of the group, for `boot_order` `MachineStorage`, for `folders` `MachineFolders` of it and of every machine of the host, then `UpdateMachine` | false / true |
| `insert_iso`, `eject_iso` | `--manage` | for `insert_iso` `MachineFolders` of every machine of the host; `MachineStorage`, then `UpdateMachine` with `cds` | false / false, `idempotentHint` true |
| `discard_state`, `delete_machine` | `--manage` | `DiscardState`, `DeleteMachine` | false / true |
| `create_snapshot` | `--manage` | `CreateSnapshot` | false / false |
| `restore_snapshot` | `--manage` | `MachineSnapshots`, `SnapshotSettings`, `MachineNetworks`, `MachineFolders` and `MachineStorage` of the machine, with `--group` `MachineNetworks` of each machine of the group, `MachineFolders` of every machine of the host, then `RestoreSnapshot` | false / true |
| `delete_snapshot` | `--manage` | `MachineSnapshots`, `DeleteSnapshot` | false / true |

Every tool has `openWorldHint` false. A tool that only reads has `readOnlyHint` true and no
`destructiveHint`; every other one says both; the test
`every_tool_says_whether_it_reads_or_destroys` holds this.

A machine is named by its name or its uuid, as `list_machines` gives them: `Server::find` looks for
the name first, then the uuid, among the machines the assistant sees.

### Keys and buttons held across calls

`hold_input` presses keys or a mouse button and leaves them down, `release_input` lets go of them.
Between the two the other tools go with what is held: Alt held, `send_keys` with Tab twice,
`screenshot` with the list of windows on it, `release_input`; or `move_pointer` to a title bar,
`hold_input` of the left button, `move_pointer` to the edge of the screen, `screenshot`,
`release_input`. One call with a delay would leave no place for the screenshot.

- **The daemon keeps what is held**, not this server ([02-architecture.md](02-architecture.md),
  "Screen, keys and the mouse"), and lets go of it by itself after `input::HELD_FOR` of silence and
  before the machine is paused, saved, reset, shut down or has a snapshot taken. Input, `HeldInput`
  and the programs and files of the guest break the silence. So `screenshot`, which asks
  `HeldInput`, keeps a key down too; `CaptureScreen` alone does not, as the page asks for it every
  two seconds.
- **A client that is gone holds nothing** (`tied` of `Hold`): the daemon lets go at once of what a
  client held that has left the bus. So the end of an MCP session on stdin and stdout, also of a
  `qvirt-mcp` that was killed, needs no code here.
- **An agent that comes by HTTP** ([08-web.md](08-web.md)) has no connection the daemon could see
  end: all agents share that of the process that answers them, and MCP has no sessions over HTTP
  that would end. What such an agent forgot goes by the silence alone, or with that process.
- **Every answer to an input tool says what is held** (`Server::input`, `Server::held`:
  `HeldInput` after the call), a refusal too, and so does `screenshot`: a forgotten key changes all
  that follows, and nothing on the screen says why. What was let go of by the silence
  (`HeldInput::lapsed`) is told once, by the first of these answers after it: an assistant that
  thought for longer learns that its click went without Ctrl.

### Answers

- The answer is text: JSON (`serde_json::to_string_pretty`) or one line. A refusal of the daemon or
  of the server is a result with `isError` and the text of `qvirt_lib::describe`; parameters that
  do not fit the schema (an unknown key too: every parameter struct has `deny_unknown_fields`)
  are the same, with the text of `rmcp`.
- `screenshot` gives a line - name, state and, from the PNG header (`png_size`), the size in
  pixels - and the image as `image/png`. `click`, `move_pointer`, `drag` and `scroll` take points in
  those pixels. When keys or mouse buttons are held, the line names them.
- `machine_info` gives `Details`: the hardware of `MachineDetails` with `arch` and the guest
  agent's switches `sync_time` and `agent_shutdown`, `disks`, `cd_drives` and
  `networks` in the order of the daemon (numbered from 1 in the tools), `boot_order` - the names
  `disk1`, `cd1`, `net1` of `Places::order` - and, for a machine with QEMU, `guest`. `folders` has
  each shared folder's `path`, `tag`, `read_only`, `state` (`FolderState::as_str`) and, unless the
  template is of Windows, `linux_mount` - `folder::mount_command`. The tool's description says
  what each state means: nothing tells an assistant of `FoldersChanged`. `usb_devices` has the USB
  devices of the host the machine is given, those of `MachineUsb`: `name`, `id`, `port`, `state`
  (`LinkState::as_str`) and, of a `failed` one, `reason`; `usb` is the guest's controller.
- `list_snapshots` gives `SnapshotList`: `snapshots` in the order they were taken, each with its
  `name`, `taken` in UTC (ISO 8601), `after` - the name of its parent -, `memory_mib` - null for a
  machine that was turned off - and `current`; `unfinished_restore`, the name of the snapshot a going
  back to which did not finish, only when there is one. The other tools take a snapshot by its
  name, which no two of one machine share; the ids stay out of the answers.
- `guest_exec` asks `GuestExecStatus` after 50 ms, doubling the pause up to 1 s, until
  `timeout_seconds` (30 when left out, held to 1-600). An ended program gives `exit_code`, or
  `signal` when a signal ended it, and `stdout` and `stderr`, each cut at `MAX_OUTPUT` (64 KiB) with
  a line saying how many bytes were left out (`clip`) and a line when the guest agent cut it. A
  program still running gives `exited` false and its `pid`: it goes on in the guest.
- `guest_read_file` reads `length` bytes from `offset`, 64 KiB when left out, at most `MAX_READ`
  (1 MiB); valid UTF-8 comes as text (`encoding` `utf8`), anything else in base64.
- `guest_write_file` takes `content` as text, or as base64 with `encoding` `base64`, and `append`.
- `import_machine` with `dry_run` gives `Import`: the machine `InspectImport` plans, with the
  `name` and `group` given, the forwards on `127.0.0.1`, a bridged card on NAT and the notes in
  words (`vbox::note_text`, without those on how shared folders come and are mounted, then a line
  on the folders left behind, one for each forward that moves to `127.0.0.1` and one for each card
  taken off a bridge). Without `dry_run` it gives a line with the name and uuid of the new machine,
  whether its disks are copies or VirtualBox's own (`link`), and the same notes.

What comes from inside a guest - output, file contents, what its agent reports - carries the note
`FROM_THE_GUEST` in the answer, and the tool's description says so; the server's instructions
(`get_info`) say it for the screen too. The name of a USB device is what the device says of itself,
and the description of `machine_info` says so in the same words.

## What the server checks

- **Files of the host only from `--allow-dir`** (`Policy::host_file`: `image` of `create_machine`,
  `path` of `import_machine` and the manifest beside an `.ovf` through `Policy::import_file`, every
  file of the plan's `sources` through `Policy::import_sources`; `Policy::host_iso`: `iso` of
  `create_machine` and `insert_iso`, the CD images among the `sources`). The path must be absolute. It is made canonical - symbolic links and `..` resolved -
  and must be a regular file inside one of the directories, compared by whole components
  (`Path::starts_with`: `/a/bc` is not in `/a/b`). The daemon gets the canonical path. A file that is
  not there is refused in the same words as one outside: the answer does not tell which files of the
  host exist. Without `--allow-dir` every path is refused.
- **New shared folders for reading only, from `--allow-dir`** (`Policy::folders`). A new folder must
  be a directory inside one of the `--allow-dir` directories, or one of them, checked as a file is,
  and `read_only`, which is what a folder without the key is: the guest gets nothing the assistant
  could not give it as an image. One open for writing is refused: the guest could change and delete
  everything in it, and the assistant's `--allow-dir` is leave to read. A folder the machine has
  passes as it is, wherever it is and whether the guest writes in it or not; it may be made
  read-only, not opened for writing. `import_machine` sends `ImportOptions::folders` false:
  VirtualBox's shared folders stay behind, with a note, and their directories, which the plan has
  among its `sources`, are not asked of `--allow-dir`.
- **Nothing a guest can replace** (`check_unwritten`, `Server::written_folders`): `image`, `path` of
  `import_machine` with its manifest, the disks among the `sources` and a new shared folder are
  refused when their path goes through a shared folder open for writing. QEMU and virtiofsd open
  what a machine was given by its path at every start, and a guest that writes in the folder could
  have put a link there, to a key or to the user's home: the check of `--allow-dir` would hold only
  until the next start. The rule is the daemon's, `swap::through`
  ([02-architecture.md](02-architecture.md), "What a guest can replace"), asked of the path as it
  was given: where a link the guest left leads does not show that the guest chose it. The folders of
  every machine of the host count, those outside the `--group` too; the server's refusal does not
  name the machine.
- **An ISO may lie in such a folder** (`Policy::host_iso`), as the daemon opens it there without
  following links. A path that goes through a link or a `..` inside the folder is refused here
  already. What is left lies in the folder by its canonical path too, so the daemon, which gets that
  path, sees the folder and opens the image itself.
- **Forwards on `127.0.0.1` only** (`check_cards`, `FORWARD_ADDR`). A forward without `host_addr`
  gets `127.0.0.1`. A forward on another address passes only when the machine has the same forward -
  protocol, address and both ports - on any of its cards: the assistant keeps what the user set up.
  `import_machine` sends `ImportOptions::forward_addr` `127.0.0.1`: every forward of the imported
  machine listens there, whatever address VirtualBox had (an empty one there is every interface).
- **Tunnels are not made or changed.** A card of mode `tunnel` passes only when the machine has a
  tunnel with the same `tunnel_port` and `tunnel_remote`: a tunnel listens on every address of the
  host.
- **Bridges are not made or changed.** A card of mode `bridge` passes only when the machine has a
  bridged card on the same `bridge`: it puts the machine in the host's network, as another
  computer there. Its cable and its model stay the assistant's to change, and so does a mode that
  takes it off the bridge. `import_machine` sends `ImportOptions::bridges` false: every card
  VirtualBox bridges comes on NAT, its cable as it was, whatever bridges the host has.
- **`--group`** (`Policy::sees`, `group_for`). `list_machines` and every lookup see only the group;
  `create_machine` and `import_machine` put the machine into it, a `group` that is another one is
  refused; `update_machine` refuses a `group` that is another one. A refusal of the daemon and a
  note on an import go to the assistant as they are and may name a machine outside the group, as the
  one whose guest writes in the folder a disk to import lies in, and so may the `reason` of a USB
  device another machine has: a name is no secret, and the machine stays out of reach.
- **Internal networks within the group** (`check_internal`, `Server::group_networks`). With
  `--group` a card of mode `internal` passes only on a network a machine of the group is on: the
  machines on one network see each other, and a machine of another group, which the assistant
  does not see, is not reached over a network of its own. `update_machine` checks the `networks`
  it is given; `import_machine` checks the plan's cards, also with `dry_run`, and a card the
  VirtualBox machine has on another internal network refuses the import. A network of the group's
  own is made in QVirt itself. Without `--group` any name goes.
- **Going back to a snapshot opens nothing** (`Policy::going_back`). `RestoreSnapshot` gives the
  machine the settings of then, and the user may have closed since what was open: a forward on every
  address, a tunnel, a bridge, a folder the guest wrote in. `restore_snapshot` holds the cards and
  the folders of `SnapshotSettings` against those the machine has now, by the rules of
  `update_machine` above, and refuses before the machine is touched, naming everything the snapshot
  would open. What the machine still has comes back, and so does less. The user goes back to such
  a snapshot in the window or with `qvirt snapshots NAME --restore SNAPSHOT`; the refusal says only
  that it is done in QVirt itself.
- **Nor does it bring back an image the user took away** (`Policy::storage`), a part of the same
  check against `MachineStorage`. The disks QVirt made come back always, and so does an image the
  machine has now, an ISO also from another drive. Another disk for reading only comes back when
  `Policy::host_file` takes it, another ISO when `Policy::host_iso` does, as if it were given now. A
  disk the guest does not write now, taken away or made read-only, does not come back for writing,
  from `--allow-dir` neither: that is leave to read, and going back also takes the content of the
  image to the snapshot, so what was written there since would be lost. An installation ISO from
  outside `--allow-dir`, taken out once the system was installed, refuses the snapshots taken while
  it was in the drive.
- **USB devices of the host are told of, not given.** No tool calls `HostUsb`, `AttachUsb` or
  `DetachUsb`: what a machine is given the user sets in QVirt itself. `Policy::going_back` does not
  look at them, as `RestoreSnapshot` leaves the machine those it is given now. They are connected
  when the machine starts, by `start` or as a running one goes on from a snapshot with memory: a
  disk is unmounted from the host, and a password window may open before the user, who did not
  start the machine. The descriptions of `start` and `restore_snapshot` say so.

`update_machine` sends only what was given: `name`, `group`, `cpus`, `memory_mib`, `sync_time`,
`agent_shutdown` as they are; `folders` replaces every shared folder (`shape::folders`): one
without `tag` gets a free one made of its directory's name (`folder::free_tag`), and `state` and
`linux_mount`, which `machine_info` gives, are taken and not read, so its list goes back as it is;
`networks` replaces every card (`Card::to_info`), and what `Card` lacks - the recording and the
boot place - is that of the card in the same place before; a bridged card's `bridge` comes in
`Card`, as `machine_info` gives it. `boot_order` is device names or
`["default"]` (`shape::boot_order`, `None` for the default); `boot::set_order` puts it on the
devices, and `disks`, `cds` and `networks` go together, so a boot order needs a stopped machine.
`insert_iso` and `eject_iso` change the image of drive `drive` (1 when left out) in the list of
`MachineStorage` and send it as `cds`; the drivers drive is refused.

`create_machine` takes the template `os`; an unknown one is refused with the ids of
`template::TEMPLATES`. Without `os` the template is the one the ISO's label names
(`iso::volume_label`, `template::detect`), else the one the file name of the system image names
(`template::detect_image`), else `template::FALLBACK`, as `qvirt create` does (`template_for`).
`image`, a system image `.img` or `.img.xz`, goes to `CreateOptions::image`: the daemon makes the
first disk of it.

`import_machine` takes a VirtualBox machine's settings file (`.vbox`) or an appliance (`.ova`, or
`.ovf` with its files beside it; `ova::is_appliance`). It checks the file and, beside an `.ovf`,
its manifest (`.mf`) when there is one: the daemon reads the manifest with the descriptor, before
the plan is there to check, so the server holds it to `--allow-dir` first, as every other file of
the host an import reads. Then it asks `InspectImport` for the plan and checks every file of
its `sources` - the disks, or the archive they are in, and the CD images - before anything is made;
one outside `--allow-dir` refuses the import, also with `dry_run`. The canonical paths go as
`ImportOptions::sources`: the daemon reads the file again and refuses an import that would read
another file, as when the file changed between the two calls. `link` goes as it is, false when
left out: the disks are copied into qcow2. An appliance with `link` is refused before the daemon
reads it: its disks are always copied, after the daemon checks the manifest's sums; its signature is
not checked, and a note says so. The call lasts as long as the copying; a client
that stops waiting cancels its request, not the import, and the machine shows in `list_machines`
when the daemon is done.

`create_snapshot`, `restore_snapshot` and `delete_snapshot` last as long as the daemon's calls: a
guest that runs stands while its memory is written, and the server sets no time limit of its own. A
client that stops waiting does not stop them either. What cannot have a snapshot taken - a board, a
disk that is not qcow2, a sleeping guest - is refused by the daemon, in its words. The answer to
`restore_snapshot` says what state the machine is in now.

## Connecting a client

An MCP client gets the command and its arguments in its configuration of stdio servers:

```json
{ "mcpServers": { "qvirt": { "command": "qvirt-mcp", "args": ["--guest"] } } }
```

From another computer the command is ssh:

```json
{ "mcpServers": { "qvirt": { "command": "ssh", "args": ["HOST", "qvirt-mcp", "--guest"] } } }
```

Over ssh the program runs in the remote user's session: it finds the session bus at
`$XDG_RUNTIME_DIR/bus`, which the user's systemd manager gives an ssh login.

## Tests

The tests need neither the bus nor the daemon: those of snapshots and of `machine_info` in
`server.rs` talk to a stand-in of it (`Daemon`) over a socket pair.
`host_files_come_only_from_the_allowed_directories`, `a_guest_s_link_gives_no_file`,
`an_ovf_s_manifest_comes_from_the_allowed_directories`,
`new_shared_folders_are_for_reading_and_from_the_allowed_directories` and
`going_back_brings_no_image_the_user_took_away` make files and links in a temporary directory.

| Test | Where | What it holds |
|---|---|---|
| `options_turn_on_the_levels` | `qvirt-mcp/src/policy.rs` | `--guest`, `--manage`, `--group` with the name trimmed; `--help` and `-V` |
| `bad_options_are_refused` | `qvirt-mcp/src/policy.rs` | an unknown option, no value, `--group` twice, a control character, a missing `--allow-dir`, `--allow-dir` without `--manage` |
| `a_group_holds_the_assistant` | `qvirt-mcp/src/policy.rs` | `sees` and `group_for` without a group, with one, with `""` |
| `host_files_come_only_from_the_allowed_directories` | `qvirt-mcp/src/policy.rs` | inside, in a subdirectory, a link from outside to inside; refused: `..` out, a link out, a sibling whose name starts the same, a directory, a missing file in the words of one outside, a relative path, no `--allow-dir`; `import_sources` gives the canonical paths without the shared folders, or names the one file outside |
| `a_guest_s_link_gives_no_file` | `qvirt-mcp/src/policy.rs` | `host_file` refuses a file in a folder a guest writes in, by its path, by the user's link and by the guest's link to an allowed file outside, without the machine's name; a manifest that is a link into it too. `host_iso` takes an image there and gives a path that shows the folder, and refuses a link and a `..` inside it; `import_sources` tells a CD image from a disk |
| `an_ovf_s_manifest_comes_from_the_allowed_directories` | `qvirt-mcp/src/policy.rs` | `import_file` takes an `.ovf` with its manifest inside, an `.ovf` without one, and an `.ova` beside a manifest that is a link out (the daemon does not read it); refused: an `.ovf`, also `.OVF`, whose manifest is a link out, named as the link |
| `new_shared_folders_are_for_reading_and_from_the_allowed_directories` | `qvirt-mcp/src/policy.rs` | a new folder inside, the `--allow-dir` directory itself, a link from outside to inside; refused: for writing, outside, a link out, with the folder's number, a file, a missing directory, no `--allow-dir`; the machine's own folders stay wherever they are and may be closed for writing, not opened; a new one below a folder a guest writes in is refused, a link there too, that folder itself is not |
| `forwards_listen_on_the_host_alone` | `qvirt-mcp/src/policy.rs` | a new forward on `127.0.0.1`; the user's forward on another address stays on any card; a new one there is refused |
| `a_tunnel_stays_only_as_it_is` | `qvirt-mcp/src/policy.rs` | a tunnel the machine has stays; a new one and a moved one are refused |
| `a_bridge_stays_only_as_it_is` | `qvirt-mcp/src/policy.rs` | a bridged card the machine has stays on any place, with its cable and model changed; a new one and one on another bridge are refused |
| `a_group_joins_only_its_own_internal_networks` | `qvirt-mcp/src/policy.rs` | without a group any network; with one, a network of the group's machines; a NAT card's leftover name joins nothing; another network refused, naming the card; a group on no network joins none |
| `going_back_opens_nothing_the_user_closed` | `qvirt-mcp/src/policy.rs` | what the machine has now comes back, and less; a forward and a folder closed since are both named in one refusal; a tunnel, a bridge and a folder no longer shared are refused; with a group, an internal network of no machine of it |
| `going_back_brings_no_image_the_user_took_away` | `qvirt-mcp/src/policy.rs` | QVirt's own disks and what the machine has now come back, an ISO into another drive, a disk also for reading only; for writing neither a disk that is read-only now nor one taken away, inside `--allow-dir` too; a read-only disk and an ISO inside it come back, those outside, behind a link out or without `--allow-dir` do not; in a folder a guest writes in an ISO passes, a disk and the guest's link do not; each is named with its number, after the cards |
| `machine_info_tells_of_the_usb_devices_the_machine_is_given` | `qvirt-mcp/src/server.rs` | `usb_devices` of the machine asked about, a `reason` only for a `failed` one, an empty list for a machine without them; `usb` stays the controller |
| `a_machine_goes_back_only_to_what_it_may_have` | `qvirt-mcp/src/server.rs` | `RestoreSnapshot` with the id of the snapshot named, the state in the answer; an unknown name calls nothing |
| `a_refused_going_back_leaves_the_machine_alone` | `qvirt-mcp/src/server.rs` | a snapshot that opens more and has an ISO taken out since, and one whose settings the daemon cannot give: no `RestoreSnapshot`; the refusal names both and does not name the command that goes back |
| `the_snapshots_of_another_group_are_out_of_reach` | `qvirt-mcp/src/server.rs` | the four tools do not find a machine outside `--group`, by name or uuid, and call nothing |
| `a_card_goes_back_as_it_came` | `qvirt-mcp/src/shape.rs` | `Card::of` and `to_info` give the card back, the recording and the boot place from the card before; a new card has neither; a bridged card's bridge is its own |
| `a_forward_without_an_address_listens_on_the_host_alone` | `qvirt-mcp/src/shape.rs` | the defaults `tcp`, `127.0.0.1` and a plugged cable; an unknown key is refused |
| `a_shared_folder_goes_back_as_it_came` | `qvirt-mcp/src/shape.rs` | what `machine_info` gives of a folder is taken back as the same folder; no `linux_mount` for a Windows guest |
| `a_shared_folder_without_a_word_is_for_reading_and_named_after_its_directory` | `qvirt-mcp/src/shape.rs` | `read_only` true and a free tag when left out, one not among the tags given; an unknown key is refused |
| `boot_orders_name_devices` | `qvirt-mcp/src/shape.rs` | names in order, `["default"]` alone is `None`, an unknown name and `default` among others are refused |
| `the_boot_order_reads_from_the_places` | `qvirt-mcp/src/shape.rs` | `Places::order` sorts by place |
| `snapshots_go_by_their_names` | `qvirt-mcp/src/shape.rs` | parents and an unfinished going back by name, the time in UTC, the memory rounded up, none for a machine that was turned off; no snapshots - an empty list |
| `an_import_shares_no_folder` | `qvirt-mcp/src/shape.rs` | the note says how many folders stay behind, those on mounting them and on one that would come read-only are left out, one on a folder in another guest's reach stays; no folders, no note |
| `an_import_keeps_the_machine_off_the_network` | `qvirt-mcp/src/shape.rs` | `Import::of` puts every forward on `127.0.0.1` and a bridged card on NAT with its cable, and adds a note for each, after the daemon's notes |
| `png_headers_give_the_size` | `qvirt-mcp/src/shape.rs` | width and height from IHDR; no PNG or a short one - none |
| `long_output_is_clipped_with_a_note` | `qvirt-mcp/src/shape.rs` | the cut, the note with the bytes left out, a character split by the cut goes whole |
| `a_new_machine_takes_its_template_as_qvirt_create_does` | `qvirt-mcp/src/server.rs` | `os` as given, an unknown one refused with the list, `rpi4` from the name of a Raspberry Pi OS image, `linux` without a hint |
| `each_level_lists_its_own_tools_and_no_other` | `qvirt-mcp/src/server.rs` | the names of `tools` for each of the four combinations of `--guest` and `--manage` |
| `import_machine_copies_unless_told_to_link` | `qvirt-mcp/src/server.rs` | `link` and `dry_run` false when left out; a key the tool has not, `sources`, is refused |
| `every_input_says_what_is_held` | `qvirt-mcp/src/server.rs` | what each input tool asks of the daemon and that its answer, a refusal too, names what is held; nothing is said when nothing is; `release_input` of one key, of one not held, of everything and of nothing |
| `what_was_let_go_of_by_itself_is_told_once` | `qvirt-mcp/src/server.rs` | the first answer after the silence names the key and the seconds, the next one does not |
| `only_keys_there_are_get_held` | `qvirt-mcp/src/server.rs` | an unknown key is refused before the daemon is asked; `Ctrl+Shift` is two keys; a machine outside `--group` is not found |
| `hold_input_tells_when_a_forgotten_key_goes` | `qvirt-mcp/src/server.rs` | the description has the seconds of `HELD_FOR` and the screenshot in the middle |
| `update_machine_takes_the_guest_agent_switches` | `qvirt-mcp/src/server.rs` | `sync_time` and `agent_shutdown` reach `UpdateArgs`; a misspelt key is refused |
| `nobody_reading_is_no_error` | `qvirt-mcp/tests/output.rs` | the built `qvirt-mcp` with its output in a pipe nobody reads ends with 0 and says nothing; with its errors in one, a wrong option still ends with 2 and no session bus with 1 |
| `a_full_disk_is_told` | `qvirt-mcp/tests/output.rs` | with the output in `/dev/full` it says so and ends with 1 |
| `every_tool_says_whether_it_reads_or_destroys` | `qvirt-mcp/src/server.rs` | every tool has annotations, `openWorldHint` false, a reading tool no `destructiveHint`, every other one a `destructiveHint` |

## Verification on the VM

The steps run in the user's session on the VM, with an Alpine virt ISO in `~/qvirt-test`. Every
step feeds `qvirt-mcp` JSON-RPC on stdin: `initialize`, `notifications/initialized`, then
`tools/list` or `tools/call`, one object per line, and keeps stdin open until the answers are in.

1. Levels: without options `tools/list` has the twelve tools of the first level; `--guest` adds eleven,
   `--manage` adds ten others; `guest_exec` without `--guest` is `tool not found`.
2. Files: `--manage --allow-dir ~/qvirt-test`. `create_machine` with the ISO there creates a stopped
   machine of the template `alpine`; `insert_iso` with `/etc/passwd`, with
   `~/qvirt-test/../.ssh/authorized_keys` and with a link in `~/qvirt-test` to a file outside is
   refused in the same words.
3. Group: `--group Lab` with a machine in `Lab` and one outside: `list_machines` shows the first,
   `machine_info` of the second says there is no such machine in the group. With
   `--manage --group Lab`, the machine outside on the internal network `corp` and the one in
   `Lab` on `lab`: `update_machine` puts the `Lab` machine's card on `lab` and refuses `corp`;
   `import_machine` of a settings file whose card is on `corp` is refused, also with `dry_run`.
4. Screen: `start`, then `screenshot` gives the PNG and its size; the picture is the guest's console.
   `reset` of a machine without a system, at the firmware's "no bootable device": the next
   `screenshot` is the firmware starting again, smaller, and QEMU's process is the same; a paused
   machine stays paused after `reset`, a stopped one is refused.
5. Input: `type_text` with `root` and Enter logs in on the live Alpine, and what is typed before the
   shell's prompt loses characters; then a network, the repositories
   of a mirror (the ISO has no agent) and the agent: `setup-interfaces -a`,
   `rc-service networking start`, `setup-apkrepos -c -1`, `apk add qemu-guest-agent`,
   `qemu-ga -d`. `send_keys` with `Ctrl+L` clears the console; a character outside ASCII in
   `type_text` and a key name `send_keys` does not know are refused. With a desktop in the guest,
   step 14.
6. Agent: `guest_exec` with `uname` and `-a` gives exit code 0 and the kernel line;
   `guest_write_file` and `guest_read_file` of `/tmp/probe` give the same text back;
   `machine_info` gives `guest` with the host name and addresses.
7. ssh: from another computer `ssh USER@VM qvirt-mcp` with the same lines answers the same.
8. Import: `--manage --allow-dir ~/qvirt-test` and a settings file written by hand in
   `~/qvirt-test/vbox` - a VDI disk on SATA made by `qemu-img create -f vdi`, the Alpine ISO in the
   DVD drive, a NAT forward without `hostip` and one on `127.0.0.1`. `dry_run` gives the plan with
   both forwards on `127.0.0.1` and a note for the first; a settings file whose disk is outside the
   directory, and one whose disk is a link in it to a file outside, are refused. The import copies
   the disk into `disk.qcow2`; with `link` the VDI is the disk. The started machine's forwards
   listen on `127.0.0.1` (`ss -ltn`). `ImportMachine` called with `sources` that lack the disk is
   refused by the daemon. `--group Lab` puts the machine into `Lab` and refuses `group` `MCP`.
   `delete_machine` of the linked machine leaves the VDI.
9. Bridge: as root a bridge without ports, `ip link add br-mcp type bridge`, and `allow br-mcp`
   in `/etc/qemu/bridge.conf` (a copy of the file first); `qvirt bridges` lists it. A settings
   file like that of step 8 with a second card bridged to `br-mcp`: `qvirt import --dry-run` puts
   the card on the bridge, while `import_machine` with `dry_run` and without it puts it on NAT,
   its cable as it was, with the note; `update_machine` refuses to bridge it. After
   `qvirt set NAME --card 2 --network bridge --bridge br-mcp`, `machine_info` gives the card's
   `bridge`; `update_machine` changes its cable, refuses `br-other` and a card without `bridge`,
   and puts it on NAT. Then `ip link del br-mcp` and the file back from its copy.
10. Appliances: `--manage --allow-dir /data/ova --allow-dir /data/mcp-test`, the appliances on the
    larger disk. `import_machine` of an `.ova` (Photon, a VMware export) with `dry_run` gives the
    plan with the daemon's notes, the unchecked signature among them; with `link` it is refused
    before the daemon reads it. The import copies the disk out of the archive into `disk.qcow2`,
    and the answer says the appliance stays as it was. The same appliance as an `.ovf` with its
    disk, manifest and certificate beside it imports the same way. An `.ovf` whose manifest is a
    link to a file outside the directories is refused with and without `dry_run`, in words that
    name the link; `qvirt import` of it is refused by the daemon, which reads no manifest out of
    the appliance's directory.
11. Shared folders: `--manage --guest --allow-dir ~/qvirt-test`, a stopped machine with Linux and
    the agent, `~/qvirt-test/docs` with a file and `~/qvirt-test/open/sub`. `update_machine` with
    `folders` `[{"path": ".../docs"}]` shares it: `machine_info` gives the tag `docs`, `read_only`
    true, `ready` and `linux_mount`. Refused: the same with `read_only` false, `/etc`, and a link in
    `~/qvirt-test` to a directory outside. After `start` the state is `shared`; `guest_exec` of the
    mount command as root shows the file, and writing there fails with "Read-only file system".
    After `qvirt set NAME --add-folder ~/qvirt-test/open`, `update_machine` takes back the list of
    `machine_info` and refuses `open/sub` as a folder a guest could replace. With the ISO copied
    into `open` under another volume label and a link `open/chosen.iso` to the one outside it,
    `insert_iso` puts the copy into a second drive, also while the machine runs, and refuses the
    link; `create_machine` refuses the copy as `image`. The guest moves the copy away and leaves a
    link of its name, to a file outside `--allow-dir` and then to the allowed ISO: the drive, told
    from the boot one by the label, still reads the copy, a new `insert_iso` refuses either link,
    and so does `start` of the machine turned off with the copy in the drive. On the stopped machine
    `update_machine` makes `open` read-only and does not open it again. While a machine outside
    `--group` writes in `open`, the server's refusals do not name it. `import_machine` of a settings
    file with a shared folder leaves it behind, with the note, also with `dry_run`; one whose disk
    lies in a folder open for writing is refused, by the daemon, one whose CD image does is not.
12. Snapshots: `--manage --guest`, the machine of step 11, turned off, with a text at the start of its
    empty disk (`dd of=/dev/vda`). `create_snapshot` `off`, `start`, another text there and a file
    `/root/mark`, which a live system keeps in memory, `create_snapshot` `on`: the guest goes on, and
    `list_snapshots` gives both, `off` with `memory_mib` null and `on` after it, current. A second
    `on` and an unknown name are refused. Both texts changed again, `restore_snapshot` `on` ends with
    the machine running and both of then, `off` with it stopped and, once started, the first text on
    the disk. A snapshot of the machine after `save_state` gives a saved one back, which `start`
    brings to where it was. Without `--manage` there is `list_snapshots` only; with `--group` of
    another group the machine is not found.
    What the user closed: on the stopped machine `qvirt set NAME --forward 0.0.0.0:2299:22` and
    `--add-folder ~/qvirt-test/open`, `create_snapshot` `open`; `restore_snapshot` of it passes while
    both are there. After `update_machine` took the forward away and made the folder read-only, it
    is refused with both named, and the machine keeps the settings it has; so it is with the machine
    running, which runs on. `qvirt snapshots NAME --restore open` goes back.
    What the user took away: the stopped machine with a second disk from an image outside its
    directory and an ISO in the drive, `create_snapshot` `images`; `restore_snapshot` of it passes
    while both are there. After `qvirt set NAME --remove-disk 2` and `eject_iso` it is refused with
    both named, and the machine and the image stay as they are. With `--allow-dir` of the directory
    of both only the disk is named; so it is with the disk back as `--read-only`.
    `delete_snapshot` of each leaves the present state, of a running machine too.
13. USB devices of the host: a stick made as in step 41 of
    [04-build-and-verify.md](04-build-and-verify.md), mounted by the user, and the stopped machine of
    step 11. `machine_info` gives an empty `usb_devices`; after `qvirt usb NAME --attach PORT` it
    gives the stick, `ready`. After `start` it is `connecting` while the password window is open and
    `failed` with the reason once the window is closed: the machine runs on, and the stick is mounted
    on the host again. With the user in the group `qvirt-usb`, `start` ends with it `connected`: the
    host has neither the mount nor the disk, `guest_exec` of `cat /proc/partitions` shows it.
    `rmmod g_mass_storage` makes it `absent`. The running machine goes back with `restore_snapshot`
    to a snapshot with memory taken before the stick was given: it runs, the stick is `connected`.
    After `--detach`, going back to one taken with the stick leaves `usb_devices` empty. Take the
    user out of the group again.
14. Hover, drag, wheel and held keys: `--guest`, a machine with a desktop; the points are those of a
    `screenshot` before. The same over HTTP ([08-web.md](08-web.md)), each call a request of its own.
    - `move_pointer` to a button of the panel shows its tooltip.
    - `move_pointer` to a title bar, `hold_input` of the left button, `move_pointer` to the left
      edge, `screenshot`: the place of the window is lit up; after `release_input` the window has
      half of the screen. `drag` does the same in one call.
    - `drag` takes a file from one window of the file manager to another, moves the volume and
      selects text in an editor; `scroll` moves a list down and back.
    - `hold_input` of Alt, Tab twice, `screenshot` with the list of windows, `release_input`: the
      window chosen is in front. With Ctrl held two `click` pick two files; with Alt held `drag`
      from the middle of a window moves it, on a desktop that has this.
    - `hold_input` of Shift and `type_text`: capitals, and each answer names `ShiftLeft`. After a
      minute without any call the next `type_text` gives small letters and says once that the key was
      let go of. A `screenshot` in that minute keeps it down for another one.
    - `hold_input` of Shift and `qvirt-mcp` killed with KILL: the key is up at once. Over HTTP it is
      up once `qvirt-web-mcp.service` of the user stops.
    - The sign-in screen of the guest: a tooltip and a drag over the text of a field.
15. `power_off` and `delete_machine` take the machines of the steps away.
