app-title = QVirt
# The main window's title with a machine selected.
window-title = { $name } [{ $state }] - QVirt
no-machines = No virtual machines yet
new-machine = New machine
choose-machine = Choose a machine
loading = Loading...
unknown = Unknown

## Sections

section-overview = Overview
section-screen = Screen
section-log = Log
section-settings = Settings
group-general = General
group-system = System
group-storage = Storage
group-devices = Devices
# The line under a machine's name in the list and in the Overview.
machine-summary = { $state }, { $os }
settings-unsaved = There are unsaved changes.
eject = Eject
field-icon = Icon
icons-systems = Systems
icons-services = Services
icons-software = Software
icons-other = Other
icon-web = Web
icon-mail = Mail
icon-files = Files
icon-storage = Storage
icon-printing = Printing
icon-network = Network
icon-security = Security
icon-monitoring = Monitoring
icon-utilities = Utilities
icon-computer = Computer
icon-server = Server
icon-games = Games
icon-development = Development
icon-terminal = Terminal
icon-multimedia = Multimedia
icon-office = Office
icon-graphics = Graphics
icon-science = Science
on = On
off = Off
settings-hint-running = The machine is running: only its name, icon, ISO image, port forwarding, cable, traffic recording, guest agent and USB devices of the host change. Stop it to change the rest.
settings-hint-saved = The machine's state is saved: only its name, icon, port forwarding, cable, traffic recording, guest agent and USB devices of the host change. Start it or discard the saved state to change the rest.
settings-disk-shrink = A disk can only grow.
settings-group-bad = The group name has a control character or is longer than 64 characters.

## A machine

state-running = Running
state-stopped = Stopped
state-paused = Paused
state-saved = Saved
start = Start
resume = Resume
pause = Pause
save-state = Save state
discard-state = Discard saved state
shutdown = Shut down
power-off = Power off
delete = Delete
delete-title = Delete { $name }?
delete-body = The machine is deleted with its disk. This cannot be undone.

## Overview

field-group = Group
no-group = No group
apply = Apply
field-cpus = Processors
field-memory-size = Memory
field-disk-size = Disk
disk-usage = { $size } ({ $used } used)
field-iso = ISO image
field-image = Image
no-iso = None
field-machine-type = Machine type
field-firmware = Firmware
field-board = Board
boot-from-card = Kernel from the SD card
field-arch = Architecture
platform-x86-32 = x86 (32-bit)
field-os = Operating system
field-hardware = Hardware
load-cpu = Processor
load-memory = Memory
load-disk = Disk
disk-rates = read{"\u00A0"}{ $read }, write{"\u00A0"}{ $write }
disk-read = read{"\u00A0"}{ $read }
disk-write = write{"\u00A0"}{ $write }
percent = { $value }%
memory-of = { $used } of { $total }

## Screen

machine-stopped = The machine is stopped
machine-saved = The machine's state is saved
waiting-screen = Waiting for the screen...
menu-machine = Machine
menu-view = View
menu-input = Input
menu-devices = Devices
menu-fullscreen = Full screen
menu-fit-guest = Fit the screen
menu-attach = Back into the main window
menu-reset = Reset
menu-cable = Network cable
menu-cable-n = Network cable { $number }
menu-no-drives = No drives
screen-detached = The screen is in a window of its own
attach = Bring back
detach = Detach
ctrl-alt-del = Ctrl+Alt+Del
screen-hint-click = Click the screen to control the machine
screen-hint-captured = The keyboard is in the machine. Right Ctrl gives it back.

## Log

refresh = Refresh
log-empty = No entries

## New machine

create-title = New virtual machine
field-name = Name
choose-iso = Choose...
choose-iso-title = Choose an ISO image
choose-system-image-title = Choose an ISO image or a system image (.img, .img.xz)
board-needs-image = A board needs an image of its system, .img or .img.xz: Raspberry Pi OS, for one.
iso-choose = Choose an image
iso-eject = Eject the disk
drive-disk = Disk
drive-cd = CD/DVD drive
drive-drivers = Drivers disk
light-network = Network
light-network-unplugged = Network: unplugged
field-network = Network
field-network-mode = Mode
network-nat = NAT
network-internal = Internal network
network-tunnel = UDP tunnel
network-none = Not attached
field-nat-net = NAT network
field-forwards = Port forwarding
forward-add = Add
forward-remove = Remove the rule
forward-host-port = host
forward-guest-port = guest
field-internal = Network name
field-tunnel-port = Local port
field-tunnel-remote = Remote end
field-mac = MAC address
field-link = Cable connected
field-capture = Record traffic
field-capture-file = Traffic record
network-unplugged = cable disconnected
network-summary-nat = NAT, { $net }
network-bridge = Bridged
network-summary-bridge = Bridge { $name }
field-bridge = Bridge
bridge-wifi-hint = Wired networks only: a bridge over Wi-Fi carries nothing
bridge-help = How to make a bridge
bridge-none = This computer has no bridge QEMU may join a machine to
bridge-helper-missing = QEMU's qemu-bridge-helper is not installed: no bridge can be used
bridge-helper-not-root = qemu-bridge-helper does not run as root: no bridge can be used
bridge-gone = This computer has no bridge { $name }
bridge-not-allowed = The bridge { $name } is not allowed in /etc/qemu/bridge.conf
bridge-wireless = The bridge has a Wi-Fi port: the machine will most likely not get through it
network-summary-internal = Internal network { $name }
network-summary-tunnel = UDP tunnel, port { $port } -> { $remote }
settings-network-bad = Check the network: the NAT address, the ports, the network name, the tunnel or the MAC address.
field-clock = Guest clock
clock-utc = UTC
clock-localtime = Local time
field-hyperv = Hyper-V for Windows
section-hardware = Hardware
group-boot = Boot
group-boot-order = Boot order
boot-up = Up
boot-down = Down
settings-boot-bad = Choose at least one device the machine boots from.
group-clock = Clock
field-sync-time = Sync the clock after a restore
group-agent = Guest agent
field-agent-state = State
field-agent-shutdown = Shut down through the agent
agent-off = the machine is not running
agent-answers = answers, { $host }
agent-silent = does not answer
agent-unknown = not asked yet
settings-devices-hint = The machine's devices are on the "Hardware" tab.
device-add = Add a device
device-remove = Remove
device-memory = Memory
device-cpus = Processors
device-disk = Disk
device-cd = CD/DVD drive
device-disk-n = Disk { $number }
device-cd-n = CD/DVD { $number }
device-new-disk = Hard disk
device-new-disk-hint = new and empty, qcow2
device-image = Existing disk image
device-image-hint = qcow2, raw, VDI, VMDK or VHDX
device-cd-hint = empty or with an ISO image
choose-image-title = Choose a disk image
field-disk-file = File
disk-file-new = A new file in the machine's folder
field-disk-format = Format
format-unknown = Found when applied
field-read-only = Read-only
read-only-mark = read-only
no-disk = None
settings-storage-bad = Check the disks and drives: the bus, read-only, or how many devices the controller has.
device-network = Network card
device-network-n = Network card { $number }
field-network-n = Network { $number }
device-video = Video card
device-usb = USB
device-network-hint = NAT, bridge, internal network, tunnel
device-tpm-hint = Windows 11 needs it
device-folder = Shared folder
device-folder-n = Shared folder { $number }
device-folder-hint = a folder of this computer in the guest
choose-folder-title = Choose a folder to share with the guest
settings-folder-bad = The name of a shared folder: letters, digits, "-", "_" and ".", a letter or a digit first, up to 36 bytes, each folder its own.
group-folder = Folder
field-folder-path = Path
field-folder-name = Name in the guest
field-folder-state = State
# The states as words on the folder's page; the short ones stand after its name in the lists.
folder-new = Comes to the guest once applied and started
folder-ready = Ready for the machine's start
folder-shared = The guest has it
folder-missing = unavailable
folder-missing-why = The folder is not on this computer or cannot be read: the machine will not start. Put the folder back or remove it from the machine.
folder-lost = lost
folder-lost-why = The program that served the folder has ended: the guest's programs that touch the folder hang. Turn the machine off and start it again.
folder-lost-title = Shared folder lost
folder-lost-body = The machine { $name } has lost { $count ->
    [one] the shared folder { $folders }
   *[other] shared folders: { $folders }
}. The guest's programs that touch { $count ->
    [one] it
   *[other] them
} hang. Turn the machine off and start it again; if it does not turn off, press "Power off".
group-folder-guest = Mounting in a Linux guest
folder-command = Command
folder-fstab = Line for /etc/fstab
folder-writers = Root and the user with uid 1000, usually the first of the system, write to the folder. The guest's other users only read what is open to everyone.
folder-readers = Root and the user with uid 1000, usually the first of the system, read the folder. The guest's other users read only what is open to everyone.
group-folder-windows = Drive in a Windows guest
folder-windows-asking = Asking Windows...
folder-windows-off = Turn the machine on to connect the folder as a drive.
folder-windows-silent = The guest agent does not answer: Windows is still starting or has no guest tools. The tools are on the drivers disk.
folder-windows-no-tools = Windows has no guest tools with shared folders. Install them from the drivers disk.
folder-windows-connecting = Connecting the folders. The first time it takes a few minutes.
folder-windows-none = Not connected
folder-windows-drive = Connected as the drive { $drive }
folders-connect = Connect in Windows
folders-connect-hint = Connects all the shared folders of the machine. After you change the folders, press it again.
winfsp-installs = The first time WinFsp is installed in Windows, the licence is { $license }.
copy = Copy
group-medium = Medium
group-connection = Connection
group-adapter = Adapter
field-disk-used = Used on the host
field-tpm-kind = Emulation
device-tpm-detail = swtpm; its keys are kept with the machine
forward-list = Rules
outdated-title = QVirt was updated
outdated-window = This window is of the previous version and does not understand the new QVirt service. Restart it; the machines keep running.
outdated-daemon = The QVirt service is of the previous version. It restarts together with the window; the machines keep running.
restart = Restart
close = Close
restart-failed = The window could not restart: { $error }
field-disk = Disk, GB
field-memory = Memory, MB
create = Create
cancel = Cancel
field-disk-bus = Disk bus
field-nic = Network card
field-video = Video card
video-fit-hint = The screen fits the window with VirtIO only
field-usb = USB
field-addresses = IP addresses
field-drivers = virtio-win drivers disk
field-drivers-image = Drivers disk
drivers-absent = Not downloaded
drivers-downloading = Downloading: { $done } of { $total }
drivers-downloading-unknown = Downloading: { $done }
drivers-failed = Download failed
expert-mode = Expert mode
basic-mode = Basic mode
os-other-linux = Other Linux
os-other = Other system
os-32-bit = { $name } (32-bit)
os-arm64 = { $name } (ARM 64)
template-summary = { $memory } of memory, { $cpus ->
    [one] { $cpus } processor
   *[other] { $cpus } processors
}, { $disk } disk
conflict-uefi-ide = UEFI does not work with an IDE disk: such a disk makes an old i440FX chipset, which boots BIOS only here.
conflict-board = A board has its own hardware: an SD card, a screen, USB and USB Ethernet. Only the clock changes, and an SD card is a board's alone.
conflict-arm = An ARM machine boots UEFI without Secure Boot only and has VirtIO disks and video, USB 3, no TPM and no Hyper-V.

## Errors

error-title = Something went wrong
ok = OK

# Sizes, as the WMDE stack prints them: powers of 1024, labelled as Windows labels them.
# The space is a no-break one: a line breaks before a number, never before its unit.
size-b = { $value }{"\u00A0"}B
size-kb = { $value }{"\u00A0"}KB
size-mb = { $value }{"\u00A0"}MB
size-gb = { $value }{"\u00A0"}GB
size-tb = { $value }{"\u00A0"}TB
size-rate = { $size }/s

# Import of a VirtualBox machine or an appliance.
import = Import
import-title = Import a machine
choose-import-title = Choose a machine to import: VirtualBox (.vbox), OVA or OVF
import-filter = VirtualBox machines, OVA and OVF
import-hardware = Hardware
import-link = Use the disks where they are
import-link-hint = Without a copy: VirtualBox and QVirt share the disks, so never run the machine in both. Otherwise the disks are copied, and VirtualBox's machine stays as it was.
import-copy-total = The copies of the disks take about { $size }.
import-disk-copy = { $file }, { $format }, { $bus }, { $size }; a copy takes about { $used }
import-disk-link = { $file }, { $format }, { $bus }, { $size }; used where it is
import-notes = What does not come along
import-preparing = Preparing the import...
import-copying = Copying the disks: { $percent }% ({ $done } of { $total })
import-checking = Checking and copying the disks: { $percent }% ({ $done } of { $total })
import-confirm = Import
import-mode-bridged = a bridged adapter
import-mode-host-only = a host-only network
import-mode-nat-network = a NAT network
import-note-saved-state = The machine has a saved state, which does not come along: it comes powered off, as if its power was cut. Shut the system down in VirtualBox first if you can.
import-note-snapshots = The snapshots do not come along, only the machine's current state.
import-note-uefi-variables = The UEFI variables do not come along: the boot entries and the Secure Boot state. The firmware boots the disk's default loader.
import-note-tpm-state = The TPM comes empty: its keys stay with VirtualBox. BitLocker will ask for its recovery key.
import-note-tpm-12 = QVirt has no TPM 1.2: the machine comes without a TPM.
import-note-controller = QVirt has no { $controller } controller: its disks go on SATA, and Windows may not boot from them.
import-note-ide-to-sata = The IDE disk of a UEFI machine goes on SATA.
import-note-network-mode = Network card { $card } is on { $mode }, which QVirt has not: it comes on NAT.
import-note-bridge = Network card { $card } is bridged to { $device }, but no bridge here that QEMU may join holds it: it comes on NAT.
import-note-bridge-off = Network card { $card } is bridged to { $device } in VirtualBox: it comes on NAT, as the import asked.
import-note-not-attached = Network card { $card } is attached to nothing: it comes on NAT with its cable out.
import-note-nic-model = Network card { $card } is a { $model }, which QVirt has not: it comes as Intel e1000.
import-note-cd-empty = The CD image { $image } is not there: the drive comes empty.
import-note-floppy = Floppy drives do not come along.
import-note-shared-folders = Shared folders ({ $count }) do not come along.
import-note-folder-missing = The shared folder { $path } is not on this computer or cannot be read: it does not come along.
import-note-folder-read-only = The shared folder { $path } comes read-only: writing in it, the guest could replace { $used }.
import-note-folder-replaceable = The shared folder { $path } does not come along: it lies in a folder the guest of { $machine } writes in, which could replace it.
import-note-folders-mount = The shared folders are to be connected in the guest anew: the folder's page in "Hardware" tells how, for Windows it has a button.
import-note-3d = 3D acceleration does not come along: the screen is VGA.
import-note-too-many = More than a QVirt machine has ({ $what }): the rest stay behind.
import-note-nested-group = The group { $group } is nested: the machine comes into the first group of the path.
import-note-network-named = Network card { $card } is on the network { $network }, which QVirt has not: it comes on NAT.
import-note-signature = The OVA's signature is not checked, only the sums of its files.

## Snapshots

# A date with its time in lists: the parts have their leading zeros.
date-time = { $year }-{ $month }-{ $day } { $time }
snapshot-name = Snapshot { $number }
snapshot-memory = { $date }, with { $size } of memory
snapshot-off = { $date }, the machine was off
snapshot-current = The present state goes on from this snapshot
section-snapshots = Snapshots
snapshots-empty = No snapshots yet
snapshot-take = Take a snapshot
snapshot-restore = Go back
snapshot-no-board = Boards have no snapshots: their SD card is a raw image, and only qcow2 has them.
snapshot-no-disk = No snapshot can be taken: disk { $number }, { $file }, is in the { $format } format, and only qcow2 has snapshots.
snapshot-unfinished = Going back to the snapshot "{ $name }" did not finish: the machine does not start until you go back to it again or to another snapshot.
snapshot-take-title = New snapshot
snapshot-take-body = The machine stops while its memory is being written and goes on by itself.
snapshot-name-taken = There is a snapshot of this name already.
snapshot-name-long = The name is longer than { $max } characters.
snapshot-restore-title = Go back to the snapshot "{ $name }"?
snapshot-restore-body = The machine's disks, settings and memory will be what they are in the snapshot. The USB devices of the host stay the present ones.
snapshot-restore-lost = The present state will be lost.
snapshot-restore-starts = The machine restarts and goes on from the snapshot.
snapshot-restore-off = The machine will be turned off: this snapshot has no memory in it.
snapshot-restore-first = Take a snapshot of the present state first
snapshot-delete-title = Delete the snapshot "{ $name }"?
snapshot-delete-body = The machine's present state and the other snapshots stay. This cannot be undone.
snapshot-taking = Taking the snapshot...
snapshot-taking-running = Taking the snapshot. The machine stands while its memory is being written...
snapshot-restoring = Going back to the snapshot...
snapshot-deleting = Deleting the snapshot...

# USB devices of the host given to a machine.
usb-none = No devices
usb-unnamed = Device { $id }
usb-name-port = { $name } ({ $port })
usb-name-busy = { $name } (in use)
usb-give = Connect to the machine
usb-connect = Connect
usb-input-menu = The host will do without it
usb-place = Port { $port }, { $id }
usb-connected = Connected to the machine
usb-connecting = Being connected, a password may be needed
usb-ready = Will be connected when the machine starts
usb-absent = Not plugged in: will be connected once it is
usb-failed = Not connected: { $reason }
usb-other-machine = Connected to the machine "{ $name }"
usb-held = In use by another program
usb-input = An input device: the host does without it while the machine has it
usb-mounted = Mounted in { $path }: will be unmounted if it was mounted for you
usb-full = No place left: to add a device, take another one away
group-usb-given = Devices of the host in the machine
group-usb-offered = Plugged into the host
usb-given-none = The machine has no device of the host
usb-given-hint = The machine is given these devices whenever they are plugged in.
