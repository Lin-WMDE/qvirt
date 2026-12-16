# Maintainer: WMDE <https://wmde.fun>
#
# Builds our own Lin-WMDE/wmde-qvirt (branch wmde). No upstream: written here and never
# merged from anywhere.
#
# QVirt manages virtual machines on QEMU, without libvirt. One repository, two packages:
#   qvirt       the daemon qvirtd, which owns every machine, and the command line qvirt
#   wmde-qvirt  the window for WMDE on libcosmic, a client of the daemon
# Only the WMDE front end carries the wmde- prefix: the daemon, and the GTK, Qt and web
# front ends to come, are meant for other desktops too.
pkgbase=wmde-qvirt
pkgname=('qvirt' 'wmde-qvirt')
pkgver=0.1.0
pkgrel=1
arch=('x86_64')
url="https://wmde.fun"
license=('GPL-3.0-only')
makedepends=('rust' 'cargo' 'just' 'git' 'wayland' 'clang' 'lld' 'pkgconf')
source=("$pkgbase::git+https://github.com/Lin-WMDE/wmde-qvirt.git#branch=wmde")
sha256sums=('SKIP')

pkgver() {
  cd "$srcdir/$pkgbase"
  # WMDE version: <COSMIC major.minor>.<WMDE release>.<commits since the nearest tag>.g<short>.
  local desc
  desc=$(git describe --long --tags --abbrev=7 2>/dev/null || true)
  if [ -n "$desc" ]; then
    printf '1.12.1.%s.g%s' "$(printf '%s' "$desc" | sed -E 's/.*-([0-9]+)-g[0-9a-f]+$/\1/')" "$(git rev-parse --short=7 HEAD)"
  else
    printf '1.12.1.%s.g%s' "$(git rev-list --count HEAD)" "$(git rev-parse --short=7 HEAD)"
  fi
}

build() {
  cd "$srcdir/$pkgbase"
  # x86-64-v3 (AVX2/BMI2) baseline for the WMDE repo; runs on Haswell+ (and the VM).
  export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-cpu=x86-64-v3"
  # The build both qvirtd and the window carry (qvirt_lib::BUILD): a window tells a daemon of
  # another build by it.
  export QVIRT_BUILD="$pkgver"
  just build-release
}

check() {
  cd "$srcdir/$pkgbase"
  # Everything but the window: the QEMU command line, the firmware choice, the machine file,
  # groups and the order the list shows them in, the frame buffer, the key table, the command
  # line's arguments, and that the daemon and its clients agree on the bus name, the object path
  # and the interface.
  just test
}

package_qvirt() {
  pkgdesc="QVirt - virtual machines on QEMU: the daemon and the command line"
  # dbus and systemd: the session bus activates the daemon as a systemd user unit, and every
  # machine runs in a transient unit of the user's manager.
  # QEMU: x86_64 guests with a virtio-vga screen shown over the D-Bus display; edk2-ovmf is
  # the UEFI firmware, found through its descriptors in /usr/share/qemu/firmware.
  # qemu-ui-opengl: the dbus display module loads only next to it, and qemu-ui-dbus does not
  # pull it in; without it QEMU says "Display 'dbus' is not available".
  # swtpm: the TPM 2.0 of machines that have one, Windows 11 among them.
  # curl: downloads the virtio-win image for Windows machines.
  depends=('glibc' 'gcc-libs' 'dbus' 'systemd'
           'qemu-system-x86' 'qemu-img' 'qemu-ui-dbus' 'qemu-ui-opengl'
           'qemu-hw-display-virtio-vga' 'qemu-hw-display-virtio-gpu' 'edk2-ovmf' 'swtpm' 'curl')
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/qvirtd, /usr/bin/qvirt, the D-Bus activation file and the user unit
  just rootdir="$pkgdir" prefix=/usr install-qvirt
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}

package_wmde-qvirt() {
  pkgdesc="QVirt window for WMDE"
  # runtime: wayland client (libcosmic winit/wayland). Vulkan is reached through dlopen,
  # so makepkg cannot see it in ldd - the loader and a driver come from wmde-desktop.
  depends=("qvirt=$pkgver-$pkgrel" 'glibc' 'gcc-libs' 'wayland')
  optdepends=('wmde-icons-base: WMDE icon theme')
  cd "$srcdir/$pkgbase"
  # installs /usr/bin/wmde-qvirt, the desktop entry and its hicolor icon
  just rootdir="$pkgdir" prefix=/usr install-ice
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
