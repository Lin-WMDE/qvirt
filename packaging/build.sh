#!/usr/bin/env bash
# Runs inside a builder container: unpacks QVirt's source, builds the core, the GTK window
# and QVirt in a browser, runs the tests of the first and the last, stages the packages qvirt,
# qvirt-gtk and qvirt-web through the justfile's install recipes and packs them as rpm or deb.
#   build.sh <rpm|deb> <source tar> <output dir>     (VERSION and NOCHECK come from the env)
set -euo pipefail

kind=$1 src=$2 out=$3
: "${VERSION:?VERSION is not set}"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar -xf "$src" -C "$work"
cd "$work/qvirt"

case $kind in
rpm) pam=fedora ;;
deb) pam=debian ;;
*)
    echo "build.sh: rpm or deb, not $kind" >&2
    exit 1
    ;;
esac

# The daemon and the window carry the build and tell a daemon of another build by it.
export QVIRT_BUILD="$VERSION"
just build-core --release
just build-gtk --release
just build-web --release
if [ -z "${NOCHECK:-}" ]; then
    just test
    just test-web
fi

stage=$work/stage
just rootdir="$stage/qvirt" prefix=/usr install-qvirt
just rootdir="$stage/qvirt-gtk" prefix=/usr install-gtk
just rootdir="$stage/qvirt-web" prefix=/usr pam=$pam install-web
strip --strip-unneeded "$stage"/qvirt/usr/bin/* "$stage"/qvirt/usr/lib/qvirt/* "$stage"/qvirt-gtk/usr/bin/* \
    "$stage"/qvirt-web/usr/bin/* "$stage"/qvirt-web/usr/lib/qvirt/*

mkdir -p "$out"

case $kind in
rpm)
    for p in qvirt qvirt-gtk qvirt-web; do
        install -Dm0644 LICENSE "$stage/$p/usr/share/licenses/$p/LICENSE"
    done
    rpmbuild -bb --quiet \
        --define "_topdir $work/rpm" \
        --define "qv_version $VERSION" \
        --define "qv_stage $stage" \
        /pkg/qvirt.spec
    cp "$work"/rpm/RPMS/*/*.rpm "$out"/
    ;;
deb)
    # dpkg-shlibdeps wants a debian/control beside it; this one only names the source.
    mkdir -p "$work/shl/debian"
    printf 'Source: qvirt\n\nPackage: qvirt\nArchitecture: any\n' > "$work/shl/debian/control"

    # deb <name> <depends> <recommends> <summary> <description>
    deb() {
        local name=$1 depends=$2 recommends=$3 summary=$4 description=$5
        local root=$stage/$name shlibs size bin script
        local -a elves=()
        install -Dm0644 LICENSE "$root/usr/share/doc/$name/copyright"
        for bin in "$root"/usr/bin/* "$root"/usr/lib/qvirt/*; do
            [ ! -f "$bin" ] || elves+=("-e$bin")
        done
        # its warning that the binaries are not under debian/ is expected here
        shlibs=$(cd "$work/shl" && dpkg-shlibdeps -O "${elves[@]}" 2>/dev/null \
            | sed -n 's/^shlibs:Depends=//p')
        size=$(du -sk "$root" | cut -f1)
        mkdir -p "$root/DEBIAN"
        {
            echo "Package: $name"
            echo "Version: $VERSION-1"
            echo "Architecture: amd64"
            echo "Maintainer: WMDE <https://wmde.fun>"
            echo "Installed-Size: $size"
            echo "Depends: ${shlibs:+$shlibs, }$depends"
            [ -z "$recommends" ] || echo "Recommends: $recommends"
            echo "Section: admin"
            echo "Priority: optional"
            echo "Homepage: https://github.com/Lin-WMDE/qvirt"
            echo "Description: $summary"
            echo " $description"
        } > "$root/DEBIAN/control"
        # rpm makes the groups of sysusers.d itself, dpkg does not.
        if [ -d "$root/usr/lib/sysusers.d" ]; then
            printf '#!/bin/sh\nset -e\n[ "$1" != configure ] || systemd-sysusers %s\n' \
                "$(cd "$root/usr/lib/sysusers.d" && echo *.conf)" > "$root/DEBIAN/postinst"
            chmod 0755 "$root/DEBIAN/postinst"
        fi
        # A package with a service has scripts of its own.
        for script in preinst postinst prerm postrm; do
            [ ! -f "/pkg/deb/$name.$script" ] || install -m0755 "/pkg/deb/$name.$script" "$root/DEBIAN/$script"
        done
        # What an administrator changes there stays over an upgrade.
        [ ! -d "$root/etc" ] || (cd "$root" && find etc -type f | sed 's,^,/,') > "$root/DEBIAN/conffiles"
        dpkg-deb --root-owner-group -Zxz --build "$root" "$out/${name}_${VERSION}-1_amd64.deb" >/dev/null
    }

    # qemu-system-modules-opengl carries QEMU's ui-dbus module, the D-Bus display QVirt shows
    # the screen through; the virtio display devices are in qemu-system-common. uidmap has
    # newuidmap, with which virtiofsd runs without root. polkitd is asked by qvirt-usb before a
    # USB device of the host goes to a machine; QEMU's module usb-host is in qemu-system-common.
    deb qvirt \
        "dbus, systemd, qemu-system-x86, qemu-system-modules-opengl, qemu-utils, ovmf, swtpm, virtiofsd, uidmap, curl, xz-utils, polkitd" \
        "qemu-system-arm, qemu-efi-aarch64" \
        "virtual machines on QEMU: the daemon, the command line and the MCP server" \
        "QVirt manages virtual machines on QEMU without libvirt. The session bus starts the daemon qvirtd; qvirt is its command line, qvirt-mcp its MCP server for AI assistants."
    deb qvirt-gtk \
        "qvirt (= $VERSION-1)" \
        "" \
        "QVirt window on GTK 4" \
        "The window of QVirt on GTK 4, under X11 or Wayland: lists the machines, shows their screens and edits their settings."
    # Who signs in gets a session of logind, libpam-systemd, and in it the session bus that starts
    # qvirtd, dbus-user-session.
    deb qvirt-web \
        "qvirt (= $VERSION-1), systemd, libpam-runtime, libpam-systemd, dbus-user-session" \
        "" \
        "Web interface of QVirt, and MCP over HTTP for AI assistants" \
        "A server at port 8420 for the accounts of the computer, each with their own machines: lists them, shows their screens, edits their settings and makes new ones."
    ;;
esac

ls -l "$out"
