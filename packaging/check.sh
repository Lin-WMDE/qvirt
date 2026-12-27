#!/bin/sh
# Runs in a fresh container of the distribution: installs the built packages, which pull QEMU
# and the rest from the distribution's repositories, then checks that every binary finds its
# libraries and that QEMU starts with the parts QVirt needs.
#   check.sh <rpm|deb>      (packages in /pkgs)
set -eu

case $1 in
rpm) dnf -y -q install /pkgs/*.rpm ;;
deb)
    apt-get -qq update
    DEBIAN_FRONTEND=noninteractive apt-get -y -qq install /pkgs/*.deb >/dev/null
    ;;
*) echo "check.sh: rpm or deb, not $1" >&2; exit 1 ;;
esac

fail=0
check() {
    if "$@" >/dev/null 2>&1; then echo "ok    $*"; else echo "FAIL  $*"; fail=1; fi
}

for bin in qvirtd qvirt qvirt-mcp qvirt-gtk; do
    check sh -c "! ldd /usr/bin/$bin | grep -q 'not found'"
done
check sh -c "! ldd /usr/lib/qvirt/qvirt-usb | grep -q 'not found'"
qvirt --version
check sh -c 'qemu-system-x86_64 -display help | grep -qx dbus'
check sh -c 'qemu-system-x86_64 -device help | grep -q "\"virtio-vga\""'
check sh -c 'qemu-system-x86_64 -device help | grep -q "\"virtio-gpu-pci\""'
check qemu-img --version
check swtpm --version
# Shared folders: the device, virtiofsd where the daemon looks for it and with the options the
# daemon gives it, and what maps the user's id without root.
check sh -c 'qemu-system-x86_64 -device help | grep -q "\"vhost-user-fs-pci\""'
virtiofsd=$(ls /usr/lib/virtiofsd /usr/libexec/virtiofsd /usr/lib/qemu/virtiofsd 2>/dev/null | head -n1)
echo "virtiofsd: ${virtiofsd:-none} $("${virtiofsd:-false}" --version 2>/dev/null | head -n1)"
for option in uid-map translate-uid migration-mode migration-confirm-paths migration-verify-handles migration-on-error; do
    check sh -c "'$virtiofsd' --help | grep -q -- '--$option'"
done
check sh -c 'command -v newuidmap'
check sh -c 'ls /usr/share/qemu/firmware/*.json'
# USB devices of the host: QEMU's device, the helper's unit, polkit and its action.
check sh -c 'qemu-system-x86_64 -device help | grep -q "\"usb-host\""'
check test -f /usr/lib/systemd/system/qvirt-usb.service
check test -f /usr/share/polkit-1/actions/fun.wmde.QVirt.policy
check sh -c 'command -v pkaction'
# The group that gives them without a password: there, with nobody in it.
check sh -c 'getent group qvirt-usb | grep -q ":$"'
check test -f /usr/share/polkit-1/rules.d/fun.wmde.QVirt.rules
# QEMU starts a q35 machine with the D-Bus display and a virtio-vga card, then quits.
check sh -c 'printf "%s\n" "{\"execute\":\"qmp_capabilities\"}" "{\"execute\":\"quit\"}" \
    | timeout 30 qemu-system-x86_64 -machine q35 -accel tcg -nodefaults -S \
        -display dbus,p2p=yes -device virtio-vga -qmp stdio'

exit $fail
