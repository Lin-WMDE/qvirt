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
settings-hint-running = The machine is running: only its name, icon, ISO image, port forwarding, cable, traffic recording and guest agent change. Stop it to change the rest.
settings-hint-saved = The machine's state is saved: only its name, icon, port forwarding, cable, traffic recording and guest agent change. Start it or discard the saved state to change the rest.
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
disk-rates = read { $read }, write { $write }
percent = { $value }%
memory-of = { $used } of { $total }

## Screen

machine-stopped = The machine is stopped
machine-saved = The machine's state is saved
waiting-screen = Waiting for the screen...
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
device-network-hint = NAT, internal network or tunnel
device-tpm-hint = Windows 11 needs it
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
restart-failed = The window could not restart: { $error }
field-disk = Disk, GB
field-memory = Memory, MB
create = Create
cancel = Cancel
field-disk-bus = Disk bus
field-nic = Network card
field-video = Video card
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
size-b = { $value } B
size-kb = { $value } KB
size-mb = { $value } MB
size-gb = { $value } GB
size-tb = { $value } TB
size-rate = { $size }/s
