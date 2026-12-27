# Maintainer: WMDE <https://wmde.fun>
#
# Builds QVirt, Lin-WMDE/qvirt (branch master), for the WMDE package repository.
#
# QVirt manages virtual machines on QEMU, without libvirt. One repository, four packages:
#   qvirt       the daemon qvirtd, which owns every machine, its helper qvirt-usb, a system
#               service, the command line qvirt and the MCP server qvirt-mcp for AI assistants
#   wmde-qvirt  the window for WMDE on libcosmic, a client of the daemon
#   qvirt-gtk   the window on GTK 4 for other desktops, under X11 or Wayland, a client of the
#               daemon too
#   qvirt-web   the web interface: a server for the accounts of the computer, and MCP over HTTP
#               for their AI assistants
# Only the WMDE front end carries the wmde- prefix: the daemon, the command line, the GTK window
# and the server are meant for any desktop, the last one for none too.
#
# The WMDE window builds only in the WMDE stack: against WMDE's local libcosmic, whose path
# comes in QVIRT_LIBCOSMIC_PATH (build-packages.sh sets it; see the justfile). The core needs
# nothing of WMDE, the GTK window GTK 4 alone, the server PAM.
pkgbase=wmde-qvirt
pkgname=('qvirt' 'wmde-qvirt' 'qvirt-gtk' 'qvirt-web')
pkgver=0.1.0
pkgrel=1
arch=('x86_64')
url="https://github.com/Lin-WMDE/qvirt"
license=('GPL-3.0-only')
makedepends=('rust' 'cargo' 'just' 'git' 'wayland' 'clang' 'lld' 'pkgconf' 'gtk4' 'pam')
source=("$pkgbase::git+https://github.com/Lin-WMDE/qvirt.git#branch=master")
sha256sums=('SKIP')

pkgver() {
  cd "$srcdir/$pkgbase"
  # QVirt's own version: <major.minor>.<release>.<commits since the tag
  # pre-<major.minor.release>>.g<short>. The prefix moves with the root Cargo.toml's version.
  # --match: a release is tagged with its version alone, and counted from that tag the next
  # build would be older than the release.
  local desc
  desc=$(git describe --long --tags --match 'pre-*' --abbrev=7 2>/dev/null || true)
  if [ -n "$desc" ]; then
    printf '0.1.0.%s.g%s' "$(printf '%s' "$desc" | sed -E 's/.*-([0-9]+)-g[0-9a-f]+$/\1/')" "$(git rev-parse --short=7 HEAD)"
  else
    printf '0.1.0.%s.g%s' "$(git rev-list --count HEAD)" "$(git rev-parse --short=7 HEAD)"
  fi
}

# just with the processor level $1 for what it compiles. The level is named even where it is the
# plain one: RUSTFLAGS may come with another, and of two the last one counts.
_just() {
  local level=$1
  shift
  RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-cpu=$level" just "$@"
}

build() {
  cd "$srcdir/$pkgbase"
  # The build the daemon and the windows carry (qvirt_lib::BUILD): a window tells a daemon of
  # another build by it.
  export QVIRT_BUILD="$pkgver"
  # The core, the GTK window and the server are for any desktop and run on any x86_64 processor.
  # The WMDE window, against QVIRT_LIBCOSMIC_PATH, has the level of WMDE, which needs AVX2 and BMI2.
  _just x86-64 build-core --release
  _just x86-64 build-gtk --release
  _just x86-64 build-web --release
  _just x86-64-v3 build-window --release
}

check() {
  cd "$srcdir/$pkgbase"
  # Everything but the windows: the QEMU command line, the firmware choice, the machine file,
  # groups and the order the list shows them in, the frame buffer, the key table, the command
  # line's arguments, the MCP server's tools and limits, that the daemon and its clients agree
  # on the bus name, the object path and the interface, and what the graphical frontends share
  # (qvirt-ui): the settings form, the hardware rows, sizes and the drive lights. Of QVirt in a
  # browser: who is let in, what the server lets through, the page. At the core's level, and in
  # the debug profile: what build() made for the packages stays as it is.
  _just x86-64 test
  _just x86-64 test-web
}

package_qvirt() {
  pkgdesc="QVirt - virtual machines on QEMU: the daemon, the command line and the MCP server"
  # dbus and systemd: the session bus activates the daemon as a systemd user unit, and every
  # machine runs in a transient unit of the user's manager.
  # QEMU: x86_64 guests with a virtio-vga screen shown over the D-Bus display; edk2-ovmf is
  # the UEFI firmware, found through its descriptors in /usr/share/qemu/firmware.
  # qemu-ui-opengl: the dbus display module loads only next to it, and qemu-ui-dbus does not
  # pull it in; without it QEMU says "Display 'dbus' is not available".
  # swtpm: the TPM 2.0 of machines that have one, Windows 11 among them.
  # virtiofsd: serves a machine's shared folders to its guest.
  # curl: downloads the virtio-win image for Windows machines.
  # ARM machines (aarch64, QEMU's virt machine): the aarch64 emulator, the edk2 build for it, and
  # the virtio GPU on PCI for their screen, a module of its own. The aarch64 emulator runs the
  # Raspberry Pi boards too.
  # xz: unpacks the system images (.img.xz) a machine's first disk is made of.
  # polkit, qemu-hw-usb-host: a USB device of the host in a machine. qvirt-usb asks polkit, and
  # QEMU's device for it is a module of its own.
  depends=('glibc' 'gcc-libs' 'dbus' 'systemd'
           'qemu-system-x86' 'qemu-img' 'qemu-ui-dbus' 'qemu-ui-opengl'
           'qemu-hw-display-virtio-vga' 'qemu-hw-display-virtio-gpu' 'edk2-ovmf' 'swtpm' 'virtiofsd'
           'curl' 'xz' 'polkit' 'qemu-hw-usb-host'
           'qemu-system-aarch64' 'edk2-aarch64' 'qemu-hw-display-virtio-gpu-pci')
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/qvirtd, /usr/bin/qvirt, /usr/bin/qvirt-mcp, the D-Bus activation file, the
  # user unit, /usr/lib/qvirt/qvirt-usb with its system unit, bus and polkit files and its group,
  # which systemd's hook makes, and the application icon, which every window of QVirt wears
  just rootdir="$pkgdir" prefix=/usr install-qvirt
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}

package_wmde-qvirt() {
  pkgdesc="QVirt window for WMDE"
  # runtime: wayland client (libcosmic winit/wayland). Vulkan is reached through dlopen,
  # so makepkg cannot see it in ldd - the loader and a driver come from wmde-desktop.
  # noto-fonts: the toolkit embeds no fonts, the interface is drawn with Noto Sans.
  depends=("qvirt=$pkgver-$pkgrel" 'glibc' 'gcc-libs' 'noto-fonts' 'wayland')
  optdepends=('wmde-icons-base: WMDE icon theme')
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/wmde-qvirt and the desktop entry; its icon comes with qvirt
  just rootdir="$pkgdir" prefix=/usr install-ice
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}

package_qvirt-gtk() {
  pkgdesc="QVirt window on GTK 4, for desktops other than WMDE"
  # runtime: GTK 4, under X11 or Wayland; it draws the guest's screen itself, through GTK.
  depends=("qvirt=$pkgver-$pkgrel" 'glibc' 'gcc-libs' 'glib2' 'gtk4')
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/qvirt-gtk and the desktop entry; its icon comes with qvirt
  just rootdir="$pkgdir" prefix=/usr install-gtk
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}

package_qvirt-web() {
  pkgdesc="Web interface of QVirt, and MCP over HTTP for AI assistants"
  # pam: the accounts of the computer sign in with their passwords. systemd: the server is a system
  # service, a sign-in a session of logind, and the user's daemon runs in the user's manager.
  depends=("qvirt=$pkgver-$pkgrel" 'glibc' 'gcc-libs' 'pam' 'systemd')
  backup=('etc/pam.d/qvirt-web' 'etc/qvirt/web.toml')
  # enables and starts the server
  install=qvirt-web.install
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/qvirt-web with its system unit, user and preset, qvirt-web-login and
  # qvirt-web-session in /usr/lib/qvirt with theirs, the PAM stack and the settings
  just rootdir="$pkgdir" prefix=/usr pam=arch install-web
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
