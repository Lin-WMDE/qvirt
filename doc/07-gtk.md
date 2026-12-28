# The GTK window

`qvirt-gtk` is the QVirt window on GTK 4 for desktops other than WMDE: crate and directory
`frontends/gtk/`, binary `qvirt-gtk`, package `qvirt-gtk`. It is a client of the daemon like the
WMDE window and the command line, and takes from `qvirt-lib` what they take: the proxy, the API
types, the group order, the display client and the key tables.

- **The WMDE window's layout and features.** The list by groups, the strip of actions, the six
  sections "Огляд", "Екран", "Журнал", "Налаштування", "Обладнання", "Знімки", the screen window,
  the New dialog and the other dialogs are those of the WMDE window ([01-overview.md](01-overview.md),
  "Window"; [02-architecture.md](02-architecture.md), "The screen in the WMDE window"). What both
  windows say and decide is `qvirt-ui`'s: the strings, the names, sizes, the fields of the New
  dialog and of Settings and Hardware and their checks, the lights under a screen, the size asked
  of a guest's screen. This chapter says how GTK draws them, and where it differs because of the
  toolkit. A change to the window goes to both windows ([03-rules.md](03-rules.md)).
- **GTK 4 alone, without libadwaita.** The toolkit is gtk4-rs (`gtk4` 0.11 with the feature
  `v4_10`: GTK 4.10 or newer). The window follows the desktop's GTK 4 theme; under X11 its title
  bar is the window manager's, under Wayland GTK's own. A desktop whose theme is GTK 3 only, as
  MATE's are, shows it in GTK's default theme.
- **Native under X11 and Wayland.** GDK picks the backend of the session; `GDK_BACKEND=x11` or
  `GDK_BACKEND=wayland` forces one. Nothing in the window depends on the backend but the keyboard
  grab below.

| Identifier | Value |
|---|---|
| Application id | `fun.wmde.QVirt.Gtk` (`APP_ID` in `frontends/gtk/src/window.rs`): the GTK application's name on the session bus, the Wayland app id, the X11 window class (the program name is set to it) and the desktop entry's name. Not the WMDE window's `fun.wmde.QVirt`: an application holds its id on the bus, and both windows may be installed. A second `qvirt-gtk` brings the open window forward |
| Icon | `fun.wmde.QVirt` (`ICON`), of the package `qvirt` |
| Desktop entry | `frontends/gtk/res/fun.wmde.QVirt.Gtk.desktop`, installed to `/usr/share/applications/`. It is no WMDE application: no `WMDE;` in `Keywords` |
| A screen window | a program of its own on the task bar: the machine's icon. Under X11 the window's own icon (`_NET_WM_ICON`, `gtk::Window::set_icon_name`), the machine's or `computer`; under Wayland the app id `fun.wmde.QVirt.Machine.m<uuid>` (`qvirt_ui::desktop::machine_app_id`, set through `gdk4-wayland` once the window is mapped: GDK gives a toplevel the program's id as it shows it) and a hidden desktop entry by that id in `~/.local/share/applications` with the machine's name and its icon of the system theme, else `computer` (`qvirt_ui::desktop::write`, before the window opens, `Exec=qvirt-gtk`). The entries of machines no longer listed go after every reading of the list (`prune`); a renamed machine's window takes the new name in its title and its entry (`follow_window_names`) |
| Icons | its own, in the program: `frontends/gtk/res/icons`, one SVG per icon name, from the Qogir icon theme as the WMDE desktop carries it (GPL-3.0), and QVirt's own logos of `res/icons` (Alpine, Armbian, Tux) that no theme has (source and list in that folder's `README.md`). `build.rs` compiles them into a `GResource` under `/fun/wmde/QVirt/Gtk/icons/scalable/apps` as `qvirt-<name>`, which no theme has (in a directory of hicolor's, as X11's window icon is made only of an icon of a theme), and `icons::name` maps a name the window draws by to that. So the window looks the same on every theme and as the WMDE window, whose theme has those icons; GTK recolours the symbolic ones in the theme's text colour |
| Strings | `qvirt-ui/i18n/{en,uk}/qvirt_ui.ftl` through `qvirt_ui::fl!`; `frontends/gtk/i18n.toml` names those files and the domain `qvirt_ui`, so that the ids are checked when the macro expands here |

| Module | Contents |
|---|---|
| `frontends/gtk/src/main.rs` | log (`qvirt_ui::log::init`, `warn` by default, as in the WMDE window), interface language, program name, the GTK application |
| `frontends/gtk/src/window.rs` | `App` and its `Model`: the main window, the list, the strip, the tabs, the Log section, the dialogs, the calls on a machine, the icon fallbacks (`machine_image`, `tool`, `line_tool`) |
| `frontends/gtk/src/fit.rs` | `Fit`: the strip with the names while they fit, as icons when not |
| `frontends/gtk/src/columns.rs` | `Columns`: the Overview's details at their natural width and the right column in what is left; `Room`: a child with a natural width it narrows from, and a height in proportion to its width |
| `frontends/gtk/src/load.rs` | `LoadLine`: a line of the Overview's load, the name, graph and value in one line or, in a narrow column, the graph under the other two |
| `frontends/gtk/src/window/overview.rs` | the Overview: details, lists, the ISO buttons, the screen in small, the load (`Monitor`), the guest agent (`Guest`), the drivers image, the file chooser |
| `frontends/gtk/src/sheet.rs` | `Sheet`: the body of New and Import, of a set size, lower on a low desktop |
| `frontends/gtk/src/window/screens.rs` | the screens: `Screen`, the embedded one and `ConsoleWindow`s, frames, the lights, the keyboard grab, a screen window's icon, app id and desktop entry |
| `frontends/gtk/src/window/screen_menu.rs` | a screen window's menu bar (`qvirt_ui::screen_menu`): the menus, their actions on the window's machine (Reset among them), its drives, hardware and cards read for them, a card's cable switched by sending every card with that one's `link` the other way (`turn_cable`); the menu of the cables on the network's light (`open_cables`); the switch of the guest's screen following the window, the machine's choice `fit_screen`, on unless the machine says otherwise, which goes to the daemon |
| `frontends/gtk/src/window/settings.rs` | the Settings section, the bar of changes both form sections share, the form's life: `follow_form`, `sync_form_pages`, Cancel and Apply |
| `frontends/gtk/src/window/hardware.rs` | the Hardware section: the device list, Add and Remove, the cards of each device; a bridged card's bridge from the daemon's `HostBridges`, read with every opening of the section (`load_bridges`), offered and settled through `qvirt_ui::bridges`, its help a `gtk::LinkButton` to `bridges::help_url` |
| `frontends/gtk/src/window/folders.rs` | shared folders: a folder's page in Hardware (`folder_cards`, `FolderPage`), how the folders stand under fields being edited (`follow_folder_states`), the message of a lost one (`folders_changed`, `close_folders_lost`) |
| `frontends/gtk/src/window/guest_folders.rs` | shared folders in a Windows guest: the card on a folder's page (`WindowsCard`) with WinFsp's notice, `GuestFolders` asked when `qvirt_ui::guest_folders::Watch` says so, `ConnectFolders` |
| `frontends/gtk/src/window/snapshots.rs` | the Snapshots section on `qvirt_ui::snapshots`: the page (`SnapshotsPage`), the questions over the window (`ask_snapshot`), the calls and what follows them (`change_snapshots`) |
| `frontends/gtk/src/window/usb.rs` | the USB devices of the host on `qvirt_ui::usb::Devices`: the reading for the machines shown (`read_usb`), the two cards of the page "USB" in Hardware (`UsbCards`, `sync_usb_cards`), `AttachUsb` and `DetachUsb` from there and from a screen window's menu (`choose_usb`, `change_usb`) |
| `frontends/gtk/src/window/form.rs` | the New dialog; the daemon's refusal over its buttons can be selected |
| `frontends/gtk/src/window/message.rs` | a message over the main window: the error, Delete's question, a lost shared folder, the outdated build's restart or close; with a control under its text (`message_with`), the questions about snapshots |
| `frontends/gtk/src/window/import.rs` | Import of a machine: the chooser of a `.vbox`, `.ova` or `.ovf` (`qvirt_ui::import::PATTERNS`), `InspectImport`, the dialog on `qvirt_ui::import::ImportForm` (the switch to use the disks as they are only for a `.vbox`, `can_link`; for an appliance the line under the fields is only what the copy takes), `ImportMachine`, and over the buttons while it runs a bar that follows `ImportProgress` (running until the first number, and with link; for an appliance it counts the check of the sums too) |
| `frontends/gtk/src/window/rows.rs` | the pieces of the forms: a titled card, a row, an entry, a switch, a dropdown, the hardware rows |
| `frontends/gtk/src/screen.rs` | the widget `ScreenView` that draws the frame, `fit`, `evdev`; `Console`, which also asks the guest for the size of the screen's window (`follow_area`); `Lights`, the row of the lights under a screen with the menu it opens |
| `frontends/gtk/src/graph.rs` | the load graph |
| `frontends/gtk/src/daemon.rs` | the bus runtime: `run`, `call`, `connect`, `changes` |
| `frontends/gtk/src/icons.rs`, `frontends/gtk/build.rs` | the window's own icons: the resource, the list of names `BUNDLED`, `icons::name` |

## How GTK draws it

| The WMDE window (libcosmic) | `qvirt-gtk` |
|---|---|
| the spacing scale of WMDE's standard: 4, 8, 12, 16, 24, 32 | the same steps in code, `SPACE_XXXS` (4) to `SPACE_L` (32) in `window.rs`: every margin and gap the window sets is one of them, as WMDE's view sets it. The shape of the widgets - heights, paddings, corners, fills of buttons, tabs, entries, switches, list rows, popovers - is the GTK theme's: the window has no CSS of its own for it but a tab's least width, below |
| `text::title3`, `text::title4` | the machine's name in the Overview and the device's in Hardware as Pango markup, bold at 200% and 167% of the body's size |
| `text::caption` | plain text of the body's size and colour, as WMDE's caption is (no `<small>`, no `dim-label`) |
| the header strip | a strip of flat buttons under the title bar, without margins, 8 apart, a button's icon 4 from its name; between groups a line 16 high. On WMDE's GTK theme the strip and the bars of changes stand on its layer one step up, `@wmde_component_bg_color` (`load_layer`), without a line; on another theme, which names no such colour, a line parts them from the page. A window too narrow for the names has every action as an icon with its name in a tooltip, as the WMDE window: the strip is two rows, with the names and of icons (whose clicks and availability are the named buttons'), and `fit::Fit` gives it the icons' minimum width and draws the named row while the width is at least that row's minimum, the icons otherwise. So no button gets cut however narrow the window, and the threshold follows the language, the font and the scale. The window's minimum width is the larger of its 900 and what its pages need, as the sections' stack is as wide as its widest page: on WMDE's theme in Ukrainian 900, at which the strip is icons |
| the sidebar entries of the list | a `gtk::ListBox` of style `navigation-sidebar`; an entry's content 8 from the row's top and bottom and 12 from its sides, its icon 24 and 12 from the name; a group's heading a bold row that selects nothing, 12 above the name, 4 under it, 8 at its sides. The Hardware section's device list is drawn the same. On WMDE's theme the selection fills the column from edge to edge without corners, as the stack's sidebars draw it: the theme (adw-gtk3 under it) sets a row 6 in from either side, and the window's rule for `SIDEBAR_CLASS` (`load_layer`) moves those 6 inside the row, around its content, which so stays where it was; on another theme the rows are the theme's own |
| the tab bar | a `gtk::StackSwitcher` over a `gtk::Stack` of the sections, its tabs at their own width right by the list's rule, without margins. Past the last tab an empty box (`TAB_LINE_CLASS`) runs on to the window's right edge; on WMDE's theme, which draws a 1 px line of `@wmde_accent_text_color` under every tab, the box carries the same line (`load_layer`), so the line goes on to the edge. On another theme the tabs are the theme's own and nothing is drawn past them. A tab is at least 52 wide inside its padding (`TAB_MIN_WIDTH`), as WMDE's theme has it, on every theme: GTK's own asks for 100, and six such tabs would not let the window be 900 wide |
| a settings card with its title | a bold title 8 over a `gtk::Frame` holding a `gtk::ListBox` of style `rich-list` with a line between the rows (`show-separators`); a row padded by the GTK theme, as every `rich-list` row, the name and its control at the right 12 apart (`rows::Card`) |
| `text_input`, `toggler`, `dropdown` | `gtk::Entry`, `gtk::Switch`, `gtk::DropDown`; the system list of the New dialog draws each template's icon through a list item factory |
| a `flex_row` of two columns | a `gtk::FlowBox` of at most two columns of 380 px |
| the Overview's two columns: the details `Shrink`, the screen and the load `Fill` up to 480 at the right, the screen at 16:9 | `columns::Columns`: the details at their natural width, the right column in what they leave, 480 at most and at the right edge, so that it narrows first; below its minimum the details give way and wrap. A value with a file's or a directory's name - a disk image the machine was given, a CD image, the firmware, a shared folder - is 40 characters wide at most, some 340 px, and breaks past them, inside a word too (`break_name`): a name of any length neither squeezes the screen nor widens the window. The screen is a `columns::Room` of 480 by nature at 16:9, which keeps that proportion narrower, and in a window too low for the screen and the load under it takes the height the load leaves, 16:9 in the middle of the column, as in the WMDE window. Each line of the load is a `load::LoadLine`: where the column leaves the graph 56 at least, the name (72), the graph and the value (210) stand side by side; in a narrower one the name and the value, the latter at the right edge, stand over a graph as wide as the column, the disk's read and write rates one under the other and neither wrapped. The 72 and the 210 hold the longest name and the longest disk rates in the WMDE desktop's font, Noto Sans of 12 px, so there the change is at a column of 370, as in the WMDE window; in a larger font, such as GNOME's Adwaita Sans 11, both columns are as wide as those are in it, and the change moves with them, also when the font or the text's scale changes under the open window. So the disk's rates never wrap, and its line keeps its height under any load. A machine that is off has empty values of the same height, so nothing moves at its start. So the Overview holds neither the window's width at its 480 nor its height at the screen's 270 |
| a popover (the icons, the Add menu) | a `gtk::Popover` of a `gtk::MenuButton`; the Add menu, wider than its button, opens over it from the button's left edge, so that it stays off the list of machines |
| the dialogs (`widget::dialog`) | a modal `gtk::Window` of 570 over the main one (`message.rs`), laid out as libcosmic's dialog in a window of its own: 24 around, the title at 167% bold (`title4`, as libcosmic's dialog title), the text 8 under it, a control 16 under the text where there is one, the buttons at the right 8 apart, the chosen action last and destructive (Delete) or suggested (the rest, the only button of an error too, as libcosmic's `widget::alert` has it). On WMDE's theme all over the buttons stands on `@dialog_bg_color` (`MESSAGE_CLASS`, `load_layer`), and the buttons in a band from edge to edge on the window's own colour, 16 above and below them; on another theme the message is of one colour, the buttons 32 under the text and 24 above the window's edge. Its title bar says what the main window's does, the machine and its state, and follows it while the message is open. A text higher than 300 (`TEXT_HEIGHT`) scrolls, the title, the control and the buttons staying; the scrollbar, which a shorter text does not have (`fit_text`), runs in the room at the right, and the scroll takes no focus. Escape and the window's close answer as the other button. In the outdated build's message that button is Close: it ends the program, the screen windows with it, and the machines run on. The focus, and so Enter, starts on the chosen action, before Delete on Cancel. One error at a time: a newer one takes the open message's text. Its lines, and the refusal over the import dialog's buttons, wrap at the window's width: they ask for one character (`max_width_chars`), as a wrapped label asks for its whole line and the window would grow to it. In place of `gtk::AlertDialog`, which lays its buttons across the bottom and takes no class for them |
| the portal's file chooser | `gtk::FileDialog`, which uses the portal where the desktop has one |
| a dialog preset window (New, Import) | a `gtk::Window` transient for the main one, not resizable, the dialog's size (New 520x500 and 560x760 by its mode, Import 620x680) inside the title bar the window manager draws. `sheet::Sheet`, the window's child, asks for that height by nature and not as a minimum, so that GTK keeps the window within the desktop's bounds: on a low one the fields scroll over the buttons, which stay at the bottom |
| a utility window (the screen) | a `gtk::ApplicationWindow` of 1024x800, at least 320x240, in a `gtk::WindowGroup` of its own: a modal message or dialog holds the main window alone, as one of the WMDE window does, and the guest goes on |
| the screen window's `menu::bar` | a `gtk::PopoverMenuBar` over a `gio::Menu`: an item is an action `screen.a<n>` of the window's action group, stateful for a check; a divider ends a section; an underscore of a label is doubled, as a menu model takes one for a mnemonic. Only when its menus change - with the list, a call under way, full screen, the fit switch, the drives and the USB devices read - another bar takes its place. Another model for the same bar may end the program: `gtk_popover_menu_bar_set_menu_model` (GTK 4.22 and 4.24) frees the items and keeps the pointer to the one under the mouse, which it reads as the mouse moves on. The bar and its menus are drawn by the GTK theme, as every other widget. "На весь екран" is checked after the window's own state (`fullscreened`), so it is right after the window manager leaves full screen too; the WMDE window keeps a flag of its own, as iced tells no such change |
| the guest's screen following the window | the screen view's logical size, as the WMDE window gives it (a guest at its own 100% would be small on the host's physical pixels), through `qvirt_ui::screen_menu::guest_size` at scale 1. `Console::follow_area` gives it to `qvirt_ui::screen_size::Follow` with the frames' tick and sends what that says; the screen put back into the main window gives none, and the same `Follow` still takes back a size that shows a part of a text console |
| `wmde_graph::Strip` | `graph::Graph`, drawn with cairo, below |
| the icons of the WMDE theme | the same icons, the window's own (`icons`); a name it carries none for, such as a machine's icon of another set, goes to the theme, and there no button is blank and no icon is GTK's missing image (`drawable`: the name, or for a symbolic name its full-colour form, as GTK falls back): a button without its icon shows its name, a machine's icon falls back to `computer`, a device's icon or a light stays empty (`theme_image`) |
| the accent colour of a busy light and of the graphs | on WMDE's theme `@wmde_accent_text_color` for a light and its accent, `@accent_bg_color`, for the graphs (`load_layer`); on another one the selection colour, which every GTK theme names, taken towards the text colour and made lighter (`ACCENT`): alone it is a ground for white text, and GTK's own dark theme has it nearly as dark as the window |
| `warning_text_color` of a shared folder's or a USB device's trouble | `@warning_color`, which every GTK theme names, by the class `WARNING_CLASS` (`load_style`) |
| `monotext` of a shared folder's commands | GTK's style class `monospace` |
| the link under WinFsp's notice | a link in a `gtk::Label`, which stands in line with the notice and wraps, as a `gtk::LinkButton` would not |
| a shared folder's alert, which waits under an error's | a message of its own over the main window, so with an error open there are two, the newer on top. A machine that loses another folder, or another machine that loses one, changes the open message's text; it closes by itself once the list says its machine has no QEMU (`close_folders_lost`) |

A page of the WMDE window is drawn anew with every message; a GTK page is built and then follows.
The Overview's lists are built anew with every change of the details, the agent's answer, the
drivers image or a call under way on the machine. Settings and Hardware are built anew when the
machine, its state or the call under way changes (`settings::Built`) or when new details of the
machine read otherwise than the pages do (`SettingsForm::reads_as`; what a disk takes on the host
counts as its words have it). The details come a moment after a section is opened and with every
change of the list, so those that read the same leave the pages alone: a row built anew under a
pressed button would lose the click. The Hardware device's cards are built anew after an edit that
changes which fields there are (a bus, a CD drive's image or drivers switch, a card's mode, bridge,
capture or forwards), once the control that made it is done. Typing moves the bars, the device
list, the line under the device's name and the boot order of Settings (`follow_drivers` does the
same for the drivers image, and the cards of a CD drive), and on a shared folder's page its state
and the card for the guest, whose commands carry the name being typed (`sync_folder_page`). The
folders' states follow the machine under edited fields too, and those alone
(`follow_folder_states`); the agent's answer sets the agent's line of Settings. A page built anew
keeps where its scroll was.

The card for a Windows guest is built once and then follows the answers of `GuestFolders`, and the
one for a Linux guest, which is asked too while its agent is silent, is built anew only when its
commands or who writes the folder change: an answer every five seconds takes neither the focus nor a
selected text. `Watch` is told which page is shown by every change of the section, the device, the
machine or its state (`watch_guest_folders`) and says when to ask. `ConnectFolders` answers in
minutes: it is no call under way, so nothing waits for it, on the page or elsewhere, and the daemon
goes on when the window is closed. What it returns is an answer for `Watch` too, so a slow guest is
not asked again first; its refusal is the error message, whatever the window shows then.

The cards of the host's USB devices stand under the controller's on the page "USB"
([01-overview.md](01-overview.md), "The page "USB""). They are built anew only when a line of theirs
changes, and the rest of the page never for them; the scroll stays where it was. The devices are
read for the selected machine and for those of the screen windows with every reading of the list, on
opening "Обладнання" or a screen window and on `UsbChanged`; an answer that comes after a later
reading's is dropped. `AttachUsb` answers once the guest has the device, a password window may stand
meanwhile: as `ConnectFolders`, it is no call under way and nothing waits for it, and its refusal is
the error message, unless the user closed the password window or turned the machine off under it (`qvirt_lib::is_by_user`).

An answer goes to what asked for it: Apply's to the form of its machine, a file chosen in Hardware
to the form it was chosen for, Create's and Import's to their own dialog. A machine is made
whether its dialog is still open or not; a refusal whose dialog was closed meanwhile is the error
message.

"Знімки" is drawn as the WMDE window's page ([01-overview.md](01-overview.md), "Знімки"), the list
as a card without a title. The list is built anew only when a snapshot comes, goes or changes its
line (`Shown`); a call under way changes the words over it and which buttons are gray, and nothing
else. A question is a message with a control under its text: the name of a new snapshot in a
`gtk::Entry`, which has the focus with the name selected, or a `gtk::CheckButton`. Its text, the
words under the field and its button follow the answer, the snapshots and the machine's state
(`sync_snapshot_question`). It closes by itself when another machine is selected. The calls answer
once the memory is written or read, which may take minutes: they are calls under way
(`set_busy`), so the actions on the machines wait and the rest of the window works on.

## Threads

zbus and the display client need a Tokio runtime, and GTK keeps the main thread. `daemon::RUNTIME`
is a Tokio runtime of two threads (`qvirt-bus`); `daemon::run` spawns a future on it, and the window
awaits the result on the GTK loop (`glib::spawn_future_local`). `daemon::call` is one call to the
daemon with its refusal through `describe`. `daemon::changes` subscribes on a connection of its own
to `StateChanged`, `MachinesChanged`, `DriversChanged`, `FoldersChanged`, `GuestFoldersChanged`,
`SnapshotsChanged`, `UsbChanged` and `ImportProgress` and gives one `Change` per signal through a
`tokio::sync::mpsc` channel: the window lists the machines again, reads the drivers image or the
shared folders of the machine that lost one, asks how the folders stand in the guest, reads the
snapshots of "Знімки" or the USB devices, or moves the import dialog's bar.

The window's state is `App` behind an `Rc` on the main thread. The widgets' closures hold it
weakly; the window's `close-request` handler holds it strongly, so it lives as long as the window,
and closing the window closes the screen and every screen window first, the keys the guest holds
released.

## Screen

`App::screen` is `Closed`, `Opening(uuid)`, `Embedded(Console)` or `Detached(key)`, the key of a
`ConsoleWindow` in `App::windows`. `App::sync_screen` follows the WMDE window's `sync_screen`: the
selected machine's screen is in its window if it has one; otherwise it is open while the machine
has a QEMU and "Екран" or "Огляд" is open, and stays open on its machine. An opening error of the
machine still awaited reads the list again first (`screen_error_after_list`), as in the WMDE
window: a machine killed while its `OpenDisplay` waits gets the error before its new state. If the
screen is still `Opening` after the list, the error is the message and the screen `Closed`, and
the message's closing tries again; if the machine stopped, or another was selected before or
meanwhile, it is a `warn` line in the journal alone, as is the error when the list cannot be read.

| What | How |
|---|---|
| Frames | one timer of 33 ms takes `Display::take_frame` of every open screen into a `gdk::MemoryTexture` (`R8g8b8a8`) on the frame's own bytes; the last one stays in `Console::texture`, so a screen that moves between the page and its window shows it at once. The Overview's screen in small draws the selected machine's |
| Lights | another timer of 250 ms asks `DeviceActivity` of every open screen with no question under way; `qvirt_ui::lights::devices_after` says which device was busy and `lights` gives the icons and the names, `Lights` draws them. A light that turns busy or idle keeps its widget and changes its colour alone (`BUSY_CLASS`), so that its tooltip opens over a light that blinks; the row is built anew when an icon or a name changes |
| Menu of the cables | the right button on the network's light opens `qvirt_ui::screen_menu::cables` as a `gtk::PopoverMenu` of the row at the pointer. The cards are the selected machine's under the embedded screen, read with every opening of "Екран" and every reading of the list, and the window's own (`WindowMenu`) under a screen window, which starts with the main window's. The menu takes the keyboard, so under the embedded screen the grab ends as it opens. Closed, it gives the focus back to what had it: GTK would leave it on "Ctrl+Alt+Del" beside the light. While it is open the lights have no tooltips: under X11 the light's would open over it. GTK gives a menu the height its scrollbar needs, more than one line of it; the menu has no scrollbar |
| Drawing | `ScreenView` fills itself black and draws the texture with `append_scaled_texture`, linear: as large as fits with its proportions kept, centered (`screen::fit`) |
| Pointer | `gtk::EventControllerMotion` on the screen: a point over the frame goes to the guest as `MouseMove` in frame pixels (`ScreenView::to_guest`) and sets `Console::pointer_inside`; a point off the frame or leaving the screen clears it |
| Buttons | `gtk::EventControllerLegacy`: GDK buttons 1, 2, 3 are `LEFT`, `MIDDLE`, `RIGHT`, and reach the guest only while the pointer is over the frame |
| Wheel | `gtk::EventControllerScroll`, vertical and discrete: a step up (negative) is `WHEEL_UP`, down `WHEEL_DOWN`; one click per step, at least one per event, a press and a release |
| Screen window | has the keyboard for its guest as long as it has the focus, unless the right Ctrl gave it back: "Keyboard grab" below |

### Keyboard grab

The embedded screen gets keys only after a press of the left button on it, which also goes to the
guest. The grab (`App::capture`) gives the screen the focus and calls
`gdk::Toplevel::inhibit_system_shortcuts` with the press: under X11 GDK grabs the keyboard, so the
window manager's shortcuts (Alt+Tab, Alt+F4) go to the guest too; under Wayland it asks the
compositor through `keyboard-shortcuts-inhibit`, and a compositor without it keeps its own
shortcuts while every other key still goes to the guest.

A key controller of the main window, in the capture phase, takes every key while the keyboard is
grabbed and stops it there: no focus moves and no shortcut of the window fires. Without the grab
F11 maximizes the main window or brings it back, as libcosmic's `on_fullscreen` does in the WMDE
window; in a screen window F11 is the guest's while the guest has the keyboard. GDK's hardware key
code is the Linux input code plus 8 under X11 and Wayland alike (`screen::evdev`); the number QEMU
takes is `keymap::qnum_of_evdev` of it, and a key without a number is dropped with a `debug` line.
The right Ctrl gives the keyboard back as in the WMDE window, and so do the window losing the
focus, a change of section or machine, the menu of the network's light opening, and the screen
closing (`App::release_keyboard`, which also calls `restore_system_shortcuts`).

A screen window has a grab of its own, `ConsoleWindow::keyboard`:

| `Keyboard` | When |
|---|---|
| `Away` | another window has the focus; as this one gets it, the keyboard is the guest's, without a click (`App::window_active`) |
| `Guest` | every key and the system's shortcuts are the guest's |
| `Host` | after the right Ctrl. The keys are GTK's: F10 and Tab reach the menus. A press of the left button on the screen, or a return from another window, gives the keyboard to the guest again |

- The line under the screen says who has it, in full screen too: `screen-hint-captured` or
  `screen-hint-click`, as under the embedded one, at the left of the lights
  (`ConsoleWindow::give_keyboard`, the only place that changes `keyboard`).
- A menu of the window takes the keyboard and changes nothing: once it closes, the keyboard is
  whose it was. Under X11 the menu's grab ends the window's for good, and GDK still counts the
  window's as held, so there `App::window_focus` gives it up and asks for it anew each time the
  keyboard comes to the window's own surface. GTK reports the focus of a window's menus as the window's
  (`is-active`), and the surface of the focus event tells them apart.
- The keyboard's leaving alone is no lost focus: a window manager takes it for as long as it moves
  the window by Alt and a drag. The window is `Away` once it is neither active nor marked with the
  focus by the window manager (`App::window_left`; not every one under X11 marks it). `wmde-comp`
  counts a full screen window active only while it has the focus, so there a visit to the Start menu
  is a return from another window.
- GDK wants an event with `inhibit_system_shortcuts` under X11, where it takes the time from it; the
  window has no click, so the event is the focus's own. It gives nothing before the window manager
  marks the window with the focus, so `App::take_shortcuts` is also called when that changes.
- Under Wayland the shortcuts are asked for once in a turn of the guest (`ConsoleWindow::shortcuts`):
  the user may take them back past the window, by Super+Escape in GNOME, and keeps them until the
  right Ctrl and a click or a return to the window.
- The shortcuts are not asked for while Alt or Super is held, but as it is let go
  (`App::take_shortcuts` runs at every release of a key): with WMDE's window switcher set to show
  nothing, each Tab of Alt+Tab gives the next window the focus, and the round would end at the first
  screen window. The guest hears neither the press of an Alt held as the focus came nor its
  release: `Console::key` drops a release without a press.
- Under X11 a window manager keeps Alt with a mouse button for itself whoever has the keyboard, under
  the embedded screen too: GTK has no grab of the pointer. The window stays where it is meanwhile,
  as the window manager gets no keyboard for the move.

## Load graph

`graph::Graph` is a `gtk::DrawingArea` of 32 px drawn with cairo after `wmde_graph` in one cell:
the last `HISTORY` (60) loads from left to right, the newest at the right edge, a sample a step of
the width over 59 from the next, so a graph only just begun fills in from the right; a frame of
1 px in the graph's colour round it. The processor and the memory are a curve of a share of 1.0,
filled underneath at 0.39 of the line's strength. The disk is its read speed as a filled line and
its write speed as a line dashed 4 and 3, against the larger speed in view and never against less
than 1 MiB/s. Heights are whole pixels, kept inside the graph.

## Build and verification

`just build-gtk`, `just check-gtk` (clippy, `-W clippy::pedantic`), `just test-gtk` (the frame's
fit, the key code, the graph's scale and points, the width of the Overview's screen in a low room,
that every icon it draws is its own) and `just install-gtk`;
[04-build-and-verify.md](04-build-and-verify.md) has the recipes and the package. The window builds
with GTK 4's development files, which Arch's `gtk4` carries (its Wayland part too, for the
crate `gdk4-wayland` of the same gtk4-rs), and `glib-compile-resources` of `glib2` for its icons;
it needs no libcosmic. What both
windows share is tested with the core (`qvirt-ui`).

On the VM the steps of the window in [04-build-and-verify.md](04-build-and-verify.md) hold for
`qvirt-gtk` in place of `wmde-qvirt`, with these additions. Run them once in the user's Wayland
session and once under X11: with `GDK_BACKEND=x11` in the same session, through XWayland, or on an
X server of its own as a desktop on X11 has - `Xvfb :5` with a window manager (`openbox`),
`DISPLAY=:5 GDK_BACKEND=x11 qvirt-gtk`, input through `xdotool` and pictures through
`import -window root`. A pointer driven by `ydotool` goes by relative steps: `mousemove -a` jumps
to a corner and back, and the window takes it for a leave and loses the click.

1. Keyboard grab: after the click on the screen, `root` at the login, then `ech`, Tab and the
   guest's shell completes `echo`; after the right Ctrl what is typed does not reach the guest.
   Under X11, Alt+F4 with the keyboard grabbed leaves the window open, without the grab it closes
   it.
2. Icons: on an icon theme other than WMDE's (Adwaita, MATE's `mate`) the strip, the device rows
   (Memory and Processors among them), the lights under a screen and the machines' icons show the
   same icons as the WMDE window, the symbolic ones in the theme's text colour.
3. Strip: narrowed to the window's minimum width, no button of the strip is cut by the right edge:
   the strip is icons, "Видалити" too, each with its name in a tooltip on hover and doing what the
   named button does; widened, the names are back.
4. Tabs: on WMDE's theme the first tab stands right by the list's rule, the tabs as wide as
   before, and the line under them runs on to the window's right edge without a seam. On that theme
   and on GTK's own the window narrows to 900x480 with all six tabs in it, at 200% too.
5. Sidebars: on WMDE's theme the selected machine is filled from the window's left edge to the
   list's rule without corners, and the selected device in "Обладнання" across its column; the
   icons and names stand where they did before.
6. Low desktop: at 1920x1080 and 200% the window, maximized and not, stands over the panel whole.
   "Огляд" shows the load's three graphs under a smaller screen, "Екран" its bottom line with
   "Ctrl+Alt+Del" and "Відкріпити"; "Журнал", "Налаштування" and "Обладнання" scroll. "Нова машина"
   in both its modes and "Імпорт" stand over the panel with their buttons, and scroll to the last
   field; at 100% they are of their own size.
7. Load: with a running machine at the window's minimum width the values in "Огляд" stand over
   graphs as wide as the column, "читання" and "запис" one under the other, none of them wrapped;
   widened, each value stands beside its graph, in one line whatever the rates. The machine
   stopped, the graphs stay where they were. The same in a larger font: Adwaita Sans 11,
   Cantarell 11.
8. Shared folders: the step of [04-build-and-verify.md](04-build-and-verify.md) for the guest and
   the daemon, and in the window: "Додати пристрій", "Спільна папка" and a directory make a device
   with its page; while its name is typed, the commands follow, the focus stays in the field, and
   for a name that is none the card "Підключення в гості Linux" goes. "Копіювати" gives the
   command to another window. A running and a saved machine have the fields as words. With the
   folder's unit killed the message comes, for a machine that is not selected and over a screen
   window too, whose menus and guest work on with the message open; "Огляд" and the folder's page
   say "втрачена" also while another field of the form is edited, and what is typed stays; the
   machine powered off, the message goes. A folder with a path of 130 characters breaks in "Огляд"
   and leaves the screen its width, and on its page the name of the row stays in one line.
   With a Windows guest the page has the card "Диск у гості Windows" in place of the one for Linux:
   off, it says to start the machine and "Підключити у Windows" is gray; while Windows starts, the
   card follows by itself, to "Не підключена" and the button. Pressed, it says that the folders are
   being connected, and the window works on: another section, another machine, the screen; with the
   window closed and opened anew the page still says so. At the end every folder's page names its
   drive, and pressed again changes nothing. A refusal is the error message in full, and the page
   goes back to how the folders stand. The folders being connected by `qvirt folders NAME --connect`
   and `qvirtd` killed meanwhile (`systemctl --user kill -s KILL qvirtd`), the page leaves "Папки
   підключаються" by itself.
   With a running Linux guest that has no `qemu-guest-agent`, a command selected on the folder's page
   is still selected 15 seconds later, and the focus put on "Копіювати" is still there: GTK hides its
   frame after a few seconds, but Tab goes on from it.
9. Snapshots: the page's part of the snapshots step of
   [04-build-and-verify.md](04-build-and-verify.md), and in this window: "Створити знімок" opens with
   the name selected; typed over it, a taken name has words under the field and a gray "Створити",
   and Enter does nothing; a free one goes with Enter. In the question about going back the text says
   that the present state will be lost only while the checkbox is off. While a running machine's
   memory is written, the page says so, its buttons and the strip's actions are gray, and "Огляд" and
   the other sections open. With the name in "Налаштування" edited and not applied, going back leaves
   the fields as the machine has them, a refused one too. With a question open, the machine deleted
   by `qvirt delete` takes the question with it. A name of 64 letters without a space breaks in the
   list and in the question's title, neither of which gets wider.
10. Outdated build: with a daemon of another build "QVirt оновлено" opens over the window. "Закрити",
    Escape and the message's own close each end the program, with a screen in a window of its own
    too (no `qvirt-gtk` process is left), and a running machine runs on; "Перезапустити" opens the
    window anew.
11. Long file names: with an attached disk image and a CD image whose names have 90 letters without
    a space, "Огляд" at 900x480 stays 900 wide, both names break in their lines, the CD drive's two
    buttons stand after its name, and the screen and the load keep their column; the window widened
    and narrowed back is 900 again. A value of up to some 340 px stands in one line.
12. Messages: on WMDE's theme the error, "Видалити", the questions about snapshots, a lost shared
    folder and "QVirt оновлено" look as in the WMDE window: the buttons in a band of the
    window's own colour at the bottom, 16 above and below them, and the selected machine with its
    state in the title bar, which changes when the machine is turned off with the message open;
    without a machine it is "QVirt". On the light theme too. On another theme the message is of one
    colour, without a band. An error longer than some 17 lines (one that names a path of 2000
    letters) scrolls by the wheel and the scrollbar under its title, as wide as any other message,
    with "Гаразд" over the panel at 1920x1080 and 200% too: Enter presses it at once, Escape closes
    the message, and the text is selected with the mouse. In a question about a snapshot Tab goes
    from the checkbox to the buttons and round again.
13. USB devices: the step of [04-build-and-verify.md](04-build-and-verify.md) for the guest and the
    daemon, and in this window: "Пристрої", "USB" opens beside its menu, and an input device's
    line a menu of its own beside that, with "Хост лишиться без нього" gray over "Підключити до машини".
    While the password window stands, another section, another machine and the screen work, the page
    "USB" says that the device is being connected and every "Підключити" is gray; the password window
    closed without a password brings no message, and the device is offered again. With another
    controller chosen on the page and not applied, and the page scrolled down, a stick plugged in and
    pulled out comes and goes in "Вставлені в хост", and the scroll and the choice stay.
14. The network's light: under the embedded screen and in a screen window the light blinks while the
    guest loads something, and the pointer held over it shows "Мережа". The right button on it opens
    "Кабель мережі" with a check, as high as its one line, and the guest gets nothing of the click;
    chosen, it puts the crossed icon there with "Мережа: відʼєднано" in the tooltip, and the same line
    of "Пристрої" loses its check; chosen again, both are back. With two cards the menu has two
    lines, and one cable in is the plain icon. On a drive's light the right button opens nothing.
    A light that is on stands out on GTK's own theme and on WMDE's, light and dark. With the
    keyboard grabbed by the embedded screen the menu ends the grab; Escape closes it, and Enter
    pressed then does not press "Ctrl+Alt+Del".
15. New details under the pointer: with a stopped machine, "Огляд", then "Обладнання" and at once a
    click on a device opens its page, twenty times of twenty, and so does a click while
    `qvirt set` changes another machine. `qvirt set NAME --memory 768` changes the memory's line in
    the open page, `qvirt move NAME GROUP` the group in "Налаштування".
16. New machine, besides the step of [04-build-and-verify.md](04-build-and-verify.md): the refusal of
    a taken name can be selected with the mouse. With "Raspberry Pi 4" chosen after it and no image
    the words about the image stand over the refusal, in both modes. The dialog keeps its size,
    with a refusal of several lines (an image that reads another file, in a deep directory) too.
17. The menu bar of a screen window changes under the pointer: "Вигляд" opened by a click, the arrows
    to "Підгонка розміру екрана", Enter, and the pointer, left on the bar meanwhile, moves on; twenty
    times. The same with "Кабель мережі" and "Пауза", and with `qvirt pause` and `qvirt resume` typed
    elsewhere while the pointer is on the bar or a menu is open. The window lives, and its output has
    no `Gtk-CRITICAL`. `GLIBC_TUNABLES=glibc.malloc.perturb=165:glibc.malloc.tcache_count=0` before
    the program makes a use of freed memory fail at once.
18. A line of a nested menu of that bar, under Wayland and under X11: Ctrl+Alt+F5 and "Вибрати
    образ", by Enter and by the mouse, one after another in one window. No menu is left open after
    the line, and the next key is the guest's.
    Then "Пристрої" and "USB" with a stick and a mouse or a tablet plugged in: the pointer onto the
    folder of the mouse, down to the stick, a click, Escape in the password window. Then that folder
    entered and left by the arrows. After each every menu of the window opens.
19. Keyboard of a screen window, under Wayland and under X11. Detached, it gives the guest what is
    typed without a click, and Alt+Tab, Alt+F4, the Super key and, under Wayland, Alt with a drag
    over the screen: the window stands. After the right Ctrl, which does not reach the guest, nothing
    typed does; Alt+Tab goes to another window, Alt with a drag moves this one, and the keyboard is
    still the host's. A click on the screen, or Alt+Tab away and back, and it is the guest's again.
    A menu opened and closed leaves the keyboard where it was, both before and after the right Ctrl.
    In full screen and after the dialog of "Вибрати образ" the same. A key held in the guest while
    the right Ctrl is pressed, a menu opened or the window closed does not repeat there. The window
    closed, Alt+Tab is the host's. The line under the screen names the right one each time. With the
    look of WMDE's window switcher set to "Без вікна", Alt held and Tab pressed several times goes
    round every window, two screen windows among them; Alt let go in a screen window, the very next
    Alt+Tab is the guest's.
