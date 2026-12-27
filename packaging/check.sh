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

for bin in qvirtd qvirt qvirt-mcp qvirt-gtk qvirt-web; do
    check sh -c "! ldd /usr/bin/$bin | grep -q 'not found'"
done
for bin in qvirt-usb qvirt-web-login qvirt-web-session; do
    check sh -c "! ldd /usr/lib/qvirt/$bin | grep -q 'not found'"
done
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
# QVirt in a browser: its user, the service enabled by the installation, and a PAM stack whose every
# include and module this system has.
check sh -c 'getent passwd qvirt-web'
check sh -c 'systemctl is-enabled qvirt-web.service | grep -qx enabled'
check test -f /usr/lib/systemd/user/qvirt-web-mcp.service
for name in $(sed -n -E 's/^@include +//p; s/^[a-z]+ +(include|substack) +//p' /etc/pam.d/qvirt-web | sort -u); do
    check test -f "/etc/pam.d/$name"
done
for name in $(grep -oE 'pam_[a-z0-9_]+\.so' /etc/pam.d/qvirt-web | sort -u); do
    check sh -c "ls /usr/lib64/security/$name /usr/lib/x86_64-linux-gnu/security/$name"
done
# The server answers, with the settings of the package, and sends whoever has not signed in to do so.
check sh -c '/usr/bin/qvirt-web serve & sleep 1
    curl -s -o /dev/null -w "%{http_code} %{redirect_url}" http://127.0.0.1:8420/ | grep -q "^303 .*/login"; got=$?
    kill $!; exit $got'
# QEMU starts a q35 machine with the D-Bus display and a virtio-vga card, then quits.
check sh -c 'printf "%s\n" "{\"execute\":\"qmp_capabilities\"}" "{\"execute\":\"quit\"}" \
    | timeout 30 qemu-system-x86_64 -machine q35 -accel tcg -nodefaults -S \
        -display dbus,p2p=yes -device virtio-vga -qmp stdio'

exit $fail
