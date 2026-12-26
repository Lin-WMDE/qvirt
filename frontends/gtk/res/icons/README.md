# The window's icons

Every icon qvirt-gtk draws, one SVG per icon name, so that the window looks the same on every
icon theme. `build.rs` puts them into the program as a GResource under `qvirt-<name>`, which no
theme has; GTK recolours the symbolic ones in the theme's text colour.

## Source and license

Most icons are from the [Qogir icon theme](https://github.com/vinceliuice/Qogir-icon-theme) by
Vince Liuice, as the WMDE desktop's base icon theme carries them (the same icons the WMDE
window of QVirt shows), unchanged but for two. Qogir is licensed under the GNU General Public
License version 3 (GPL-3.0), as QVirt is; its own sources are arc-icon-theme, faba-icon-theme and
the Tela icon theme.

GTK 4.22 (Ubuntu 26.04) draws nothing of a symbolic icon that a `translate` of the whole drawing
brings from far away. `network-wired-symbolic` and `system-shutdown-symbolic` have a `viewBox` with
that shift instead; they look as they did.

An alias of the theme is copied as the icon it stands for: `windows` is the theme's
`wine.svg`, for one, as a theme that has it shows it.

The logos no theme has - `distributor-logo-alpine`, `distributor-logo-armbian` and `tux` - are
QVirt's own from `res/icons/hicolor/scalable/apps` of the repository, unchanged; their sources
and licenses (public domain for the Alpine and Armbian logos, CC0 1.0 for Tux) are in
`res/icons/README.md`. A theme's `distributor-logo` is the host's logo, which no machine wears.

| Icon name | File in the theme |
|---|---|
| `applications-development` | `scalable/apps/jockey.svg` |
| `applications-games` | `scalable/apps/applications-games.svg` |
| `applications-graphics` | `scalable/apps/gnome-paint.svg` |
| `applications-internet` | `scalable/apps/applications-internet.svg` |
| `applications-multimedia` | `scalable/apps/multimedia-volume-control.svg` |
| `applications-office` | `scalable/apps/applications-office.svg` |
| `applications-science` | `scalable/apps/applications-science.svg` |
| `applications-utilities` | `scalable/apps/applications-utilities.svg` |
| `computer` | `scalable/devices/computer.svg` |
| `computer-chip-symbolic` | `symbolic/devices/computer-chip-symbolic.svg` |
| `distributor-logo-alpine` | QVirt's `res/icons/hicolor/scalable/apps/distributor-logo-alpine.svg` |
| `distributor-logo-archlinux` | `scalable/apps/distributor-logo-archlinux.svg` |
| `distributor-logo-armbian` | QVirt's `res/icons/hicolor/scalable/apps/distributor-logo-armbian.svg` |
| `distributor-logo-centos` | `scalable/apps/distributor-logo-centos.svg` |
| `distributor-logo-debian` | `scalable/apps/distributor-logo-debian.svg` |
| `distributor-logo-elementary` | `scalable/apps/distributor-logo-elementary.svg` |
| `distributor-logo-endeavouros` | `scalable/apps/distributor-logo-endeavouros.svg` |
| `distributor-logo-fedora` | `scalable/apps/distributor-logo-fedora.svg` |
| `distributor-logo-gentoo` | `scalable/apps/distributor-logo-gentoo.svg` |
| `distributor-logo-kali` | `scalable/apps/distributor-logo-kali.svg` |
| `distributor-logo-linux-mint` | `scalable/apps/distributor-logo-linux-mint.svg` |
| `distributor-logo-manjaro` | `scalable/apps/distributor-logo-manjaro.svg` |
| `distributor-logo-nixos` | `scalable/apps/distributor-logo-nixos.svg` |
| `distributor-logo-opensuse` | `scalable/apps/distributor-logo-opensuse.svg` |
| `distributor-logo-pop-os` | `scalable/apps/distributor-logo-pop-os.svg` |
| `distributor-logo-raspbian` | `scalable/apps/distributor-logo-raspbian.svg` |
| `distributor-logo-rhel` | `scalable/apps/distributor-logo-rhel.svg` |
| `distributor-logo-ubuntu` | `scalable/apps/distributor-logo-ubuntu.svg` |
| `distributor-logo-void` | `scalable/apps/distributor-logo-void.svg` |
| `document-import-symbolic` | `symbolic/actions/document-import-symbolic.svg` |
| `document-save-symbolic` | `symbolic/actions/document-save-symbolic.svg` |
| `drive-harddisk` | `scalable/devices/drive-harddisk.svg` |
| `drive-harddisk-symbolic` | `symbolic/devices/drive-harddisk-system-symbolic.svg` |
| `drive-removable-media-usb-symbolic` | `symbolic/devices/drive-removable-media-usb-symbolic.svg` |
| `edit-clear-symbolic` | `symbolic/actions/edit-clear-symbolic.svg` |
| `edit-copy-symbolic` | `symbolic/actions/edit-copy-symbolic.svg` |
| `edit-delete-symbolic` | `symbolic/actions/edit-delete-symbolic.svg` |
| `folder-publicshare-symbolic` | `symbolic/places/folder-publicshare-symbolic.svg` |
| `folder-remote` | `scalable/places/default-network.svg` |
| `go-down-symbolic` | `symbolic/actions/go-down-symbolic.svg` |
| `go-up-symbolic` | `symbolic/actions/go-up-symbolic.svg` |
| `list-add-symbolic` | `symbolic/actions/list-add-symbolic.svg` |
| `mail-client` | `scalable/apps/internet-mail.svg` |
| `media-eject-symbolic` | `symbolic/actions/media-eject-symbolic.svg` |
| `media-memory-symbolic` | `symbolic/devices/media-memory-symbolic.svg` |
| `media-optical-symbolic` | `symbolic/devices/media-optical-symbolic.svg` |
| `media-playback-pause-symbolic` | `symbolic/actions/media-playback-pause-symbolic.svg` |
| `media-playback-start-symbolic` | `symbolic/actions/media-playback-start-symbolic.svg` |
| `network-server` | `scalable/places/network-server.svg` |
| `network-wired-disconnected-symbolic` | `symbolic/status/network-wired-disconnected-symbolic.svg` |
| `network-wired-symbolic` | `symbolic/devices/network-wired-symbolic.svg` |
| `network-workgroup` | `scalable/apps/network-workgroup.svg` |
| `printer` | `scalable/apps/printer.svg` |
| `process-stop-symbolic` | `symbolic/actions/process-stop-symbolic.svg` |
| `security-high-symbolic` | `symbolic/status/security-high-symbolic.svg` |
| `security-medium` | `scalable/apps/passwordsafe.svg` |
| `system-shutdown-symbolic` | `symbolic/actions/system-shutdown-symbolic.svg` |
| `tux` | QVirt's `res/icons/hicolor/scalable/apps/tux.svg` |
| `utilities-system-monitor` | `scalable/apps/utilities-system-monitor.svg` |
| `utilities-terminal` | `scalable/apps/utilities-terminal.svg` |
| `video-display-symbolic` | `symbolic/devices/video-display-symbolic.svg` |
| `windows` | `scalable/apps/wine.svg` |

## Adding an icon

Copy the theme's SVG here under the icon name the window draws by, and name it in the test
in `src/icons.rs` if the code gives the name by hand. Prefer `symbolic/` for a symbolic name
and `scalable/` for a full-colour one. Look at a symbolic one in GTK 4.22 too.
