app-title = QVirt
# The main window's title with a machine selected.
window-title = { $name } [{ $state }] - QVirt
no-machines = No virtual machines yet
choose-machine = Choose a machine
loading = Loading...
unknown = Unknown

## Sections

section-screen = Screen
section-log = Log
# The line under a machine's name in the list.
machine-summary = { $state }, { $os }

## Machine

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

## Screen

machine-stopped = The machine is stopped
machine-saved = The machine's state is saved
waiting-screen = Waiting for the screen...
ctrl-alt-del = Ctrl+Alt+Del
screen-hint-click = Click the screen to control the machine
screen-hint-captured = The keyboard is in the machine. Right Ctrl gives it back.
screen-detached = The screen is in a window of its own
attach = Bring back
detach = Detach
drive-disk = Disk
drive-cd = CD/DVD drive
drive-drivers = Drivers disk

## Log

refresh = Refresh
log-empty = No entries

## Builds

outdated-title = QVirt was updated
outdated-window = This window is of the previous version and does not understand the new QVirt service. Restart it; the machines keep running.
outdated-daemon = The QVirt service is of the previous version. It restarts together with the window; the machines keep running.
restart = Restart
restart-failed = The window could not restart: { $error }

## Systems

os-other-linux = Other Linux
os-other = Other system
os-32-bit = { $name } (32-bit)
os-arm64 = { $name } (ARM 64)

## Dialogs

cancel = Cancel
error-title = Something went wrong
ok = OK
