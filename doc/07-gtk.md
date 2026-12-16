# The GTK window

`qvirt-gtk` is the QVirt window on GTK 4 for desktops other than WMDE: crate and directory
`frontends/gtk/`, binary `qvirt-gtk`, package `qvirt-gtk`. It is a client of the daemon like the
WMDE window and the command line, and takes from `qvirt-lib` what they take: the proxy, the API
types, the group order, the display client and the key tables.

- **GTK 4 alone, without libadwaita.** The toolkit is gtk4-rs (`gtk4` 0.11 with the feature
  `v4_10`: GTK 4.10 or newer). The window follows the desktop's GTK 4 theme; under X11 its title
  bar is the window manager's, under Wayland GTK's own. A desktop whose theme is GTK 3 only, as
  MATE's are, shows it in GTK's default theme.
- **Native under X11 and Wayland.** GDK picks the backend of the session; `GDK_BACKEND=x11` or
  `GDK_BACKEND=wayland` forces one. Nothing in the window depends on the backend but the keyboard
  grab below.
- **The same features as the WMDE window, as far as it goes.** What it has works as the WMDE
  window's does ([01-overview.md](01-overview.md), "Window"), with the same strings; what it does
  not have yet is in the table below. A change to a feature it has goes to both windows
  ([03-rules.md](03-rules.md)).

| Identifier | Value |
|---|---|
| Application id | `fun.wmde.QVirt.Gtk` (`APP_ID` in `frontends/gtk/src/window.rs`): the GTK application's name on the session bus, the Wayland app id, the X11 window class (the program name is set to it) and the desktop entry's name. Not the WMDE window's `fun.wmde.QVirt`: an application holds its id on the bus, and both windows may be installed. A second `qvirt-gtk` brings the open window forward |
| Icon | `fun.wmde.QVirt` (`ICON`), of the package `qvirt` |
| Desktop entry | `frontends/gtk/res/fun.wmde.QVirt.Gtk.desktop`, installed to `/usr/share/applications/`. It is no WMDE application: no `WMDE;` in `Keywords` |

| Module | Contents |
|---|---|
| `frontends/gtk/src/main.rs` | log, interface language, program name, the GTK application |
| `frontends/gtk/src/window.rs` | `App`: the main window, the list, the strip, the sections, the dialogs, the screen's state (`Screen`) and the keyboard grab |
| `frontends/gtk/src/screen.rs` | the widget `ScreenView` that draws the frame, `fit`, `evdev`; `Console`: the display, the keys the guest holds, the pointer and the buttons |
| `frontends/gtk/src/daemon.rs` | the bus runtime: `run`, `call`, `connect`, `changes` |
| `frontends/gtk/src/names.rs` | state and template names, the line under a machine's name |
| `frontends/gtk/src/localize.rs` | Fluent strings, `fl!` |

The strings are in `frontends/gtk/i18n/{en,uk}/qvirt_gtk.ftl`, Ukrainian and English, under the
WMDE window's keys and in its words.

## What it has

| WMDE window | `qvirt-gtk` |
|---|---|
| machine list by groups, window title | yes |
| strip: `start`/`resume`, `pause`, `save-state`, `shutdown`, `power-off`, `discard-state`, `delete` with its dialog | yes |
| strip: `new-machine` and the new machine form | not yet |
| "Огляд" | not yet; "Екран" is the section open at start |
| "Екран": the embedded screen, its hint, keyboard and mouse, "Ctrl+Alt+Del", the start button of a machine without QEMU | yes |
| "Екран": drive lights, the detached screen window | not yet |
| "Журнал" | yes |
| "Налаштування", "Обладнання" | not yet |
| error dialog, the dialog of a daemon of another build and the restart | yes |

## Threads

zbus and the display client need a Tokio runtime, and GTK keeps the main thread. `daemon::RUNTIME`
is a Tokio runtime of two threads (`qvirt-bus`); `daemon::run` spawns a future on it, and the window
awaits the result on the GTK loop (`glib::spawn_future_local`). `daemon::call` is one call to the
daemon with its refusal through `describe`. `daemon::changes` subscribes on a connection of its own
to `StateChanged` and `MachinesChanged` and gives one message per signal through a
`tokio::sync::mpsc` channel; the window lists the machines again on each.

The window's state is `App` behind an `Rc` on the main thread. The widgets' closures hold it
weakly; the window's `close-request` handler holds it strongly, so it lives as long as the window,
and closing the window closes the screen first, the keys the guest holds released.

## Window

The main window is 1280x800, at least 900x560. Under the strip, "Завантаження..." (`loading`) until
the first list, `no-machines` when there are no machines, otherwise the list on the left, of width
208, and on the right `choose-machine` or the section tabs (`gtk::StackSwitcher`) over the section.

| Place | How |
|---|---|
| strip | flat buttons with an icon and the action's name; `power-off` and `discard-state` are icons with the name in a tooltip. Order, icons, the states that allow each action, and `busy` as in the WMDE window, without `new-machine` |
| missing icons | no button is blank and no icon is GTK's missing image when the icon theme lacks one (`drawable`: the name, or for a symbolic name its full-colour form, as GTK falls back): `power-off` and `discard-state` show their name in place of the icon, the other strip buttons their name alone |
| list | a `gtk::ListBox` of style `navigation-sidebar`. A group's heading is its name in bold and selects nothing; a machine row is its icon of 24 px - `MachineInfo::icon`, else the first of `computer` and `computer-symbolic` the theme has, else none - its name, and under it `machine-summary` in small dim text. The list is built anew on every re-read; the selection stays on its uuid, else goes to the first machine of `group::arrange` |
| errors | `gtk::AlertDialog` `error-title` with the text and `ok`. One at a time: an error while one is open goes to the log at `warn`. Closing it checks the screen again |
| another build | after connecting, `Version` against `qvirt_lib::BUILD`, and the text `OUTDATED`: a dialog `outdated-title` with the one button `restart`, which restarts as the WMDE window does |
| delete | a dialog `delete-title`, `delete-body` with `cancel` (the default) and `delete` |

## Screen

`App::screen` is `Closed`, `Opening(uuid)` or `Open(Console)`. `App::sync_screen` keeps the screen
of the selected machine open while the machine has a QEMU and "Екран" is the open section; an open
screen stays open on its machine, any other is closed. A display that comes for a machine nobody
waits for is dropped; an opening error is a dialog, and closing it tries again.

| What | How |
|---|---|
| Frames | the timer `FRAME_INTERVAL` (33 ms) runs while the screen is open: `Display::take_frame` becomes a `gdk::MemoryTexture` (`R8g8b8a8`) on the frame's own bytes. Before the first frame, `waiting-screen` |
| Drawing | `ScreenView` fills itself black and draws the texture with `append_scaled_texture`, linear: as large as fits with its proportions kept, centered (`screen::fit`) |
| Pointer | `gtk::EventControllerMotion` on the screen: a point over the frame goes to the guest as `MouseMove` in frame pixels (`ScreenView::to_guest`) and sets `Console::pointer_inside`; a point off the frame or leaving the screen clears it |
| Buttons | `gtk::EventControllerLegacy`: GDK buttons 1, 2, 3 are `LEFT`, `MIDDLE`, `RIGHT`, and reach the guest only while the pointer is over the frame |
| Wheel | `gtk::EventControllerScroll`, vertical and discrete: a step up (negative) is `WHEEL_UP`, down `WHEEL_DOWN`; one click per step, at least one per event, a press and a release |
| "Ctrl+Alt+Del" | `Console::ctrl_alt_del`: presses of `ControlLeft`, `AltLeft`, `Delete`, then releases in reverse order |

### Keyboard grab

The screen gets keys only after a press of the left button on it, which also goes to the guest.
The grab (`App::capture`) gives the screen the focus and calls `gdk::Toplevel::inhibit_system_shortcuts`
with the press: under X11 GDK grabs the keyboard, so the window manager's shortcuts (Alt+Tab,
Alt+F4) go to the guest too; under Wayland it asks the compositor through
`keyboard-shortcuts-inhibit`, and a compositor without it keeps its own shortcuts while every other
key still goes to the guest. Under XWayland the X11 grab holds the X server's keys only: the Wayland
compositor's shortcuts stay the compositor's. The hint under the screen is then
`screen-hint-captured`.

A key controller of the whole window, in the capture phase, takes every key while the keyboard is
grabbed and stops it there: no focus moves and no shortcut of the window fires. GDK's hardware key
code is the Linux input code plus 8 under X11 and Wayland alike (`screen::evdev`); the number QEMU
takes is `keymap::qnum_of_evdev` of it, and a key without a number is dropped with a `debug` line.

`App::release_keyboard` gives the keyboard back: on a press of the right Ctrl (its release is dropped
too, it never reaches the guest), when the window stops being the active one, on a change of section
or machine, and when the screen closes. It releases every key the guest holds
(`Console::release_keys`) and calls `restore_system_shortcuts`.

## Log

`Log` with `LOG_LINES` = 200 in a read-only monospace `gtk::TextView` in a scroll, under the button
`refresh`; `loading` until the answer, `log-empty` for an empty one. The log is read when the section
opens, on a change of machine and on every re-read of the list.

## Build and verification

`just build-gtk`, `just check-gtk` (clippy, `-W clippy::pedantic`), `just test-gtk` (the frame's fit
and the key code) and `just install-gtk`; [04-build-and-verify.md](04-build-and-verify.md) has the
recipes and the package. The window builds with GTK 4's development files, which Arch's `gtk4`
carries; it needs no libcosmic.

On the VM, with the packages installed and the machines of the general verification
([04-build-and-verify.md](04-build-and-verify.md)) made, run once in the user's Wayland session and
once on an X server of its own, as a desktop on X11 has: `Xvfb :5` with a window manager
(`openbox`), `DISPLAY=:5 GDK_BACKEND=x11 qvirt-gtk`, input through `xdotool` and pictures through
`import -window root`. `GDK_BACKEND=x11` in the WMDE session goes through XWayland, which there
gives the X11 window a pointer leave right after every enter, so its clicks are lost: no test of
X11 there.

1. `qvirt-gtk`: the list as in the WMDE window - `solo` at the top without a heading, then "Тест"
   with `alpine` and "Тест/Linux" with `spare`; the title follows the selection,
   `alpine [Працює] - QVirt`.
2. Actions on `alpine`: "Пауза" makes it `На паузі` and the first button "Продовжити"; "Зберегти
   стан" makes it `Стан збережено` and makes "Скинути збережений стан" available; "Запустити" on
   the strip or on the page brings it back where it was. On a stopped machine "Видалити" asks first, "Скасувати" keeps it.
3. "Екран" of a running machine: the guest's screen, scaled with its proportions kept; a click
   grabs the keyboard and the hint says so; typing reaches the guest in its own layout - `root` at
   the login, then `ech`, Tab and the guest's shell completes `echo`; the right Ctrl gives the
   keyboard back, and what is typed then does not reach the guest. Under X11, Alt+F4 with the
   keyboard grabbed leaves the window open, without the grab it closes it.
4. "Журнал": the unit's lines; "Оновити" reads them again; a machine without lines shows
   "Записів немає".
