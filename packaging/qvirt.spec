# QVirt for Fedora, packed from binaries build.sh has built and staged: qv_version and
# qv_stage come from rpmbuild's --define.
%global debug_package %{nil}

Name:           qvirt
Version:        %{qv_version}
Release:        1%{?dist}
Summary:        Virtual machines on QEMU: the daemon, the command line and the MCP server
License:        GPL-3.0-only
URL:            https://github.com/Lin-WMDE/qvirt
ExclusiveArch:  x86_64

# The session bus starts the daemon as a systemd user unit; every machine runs in a transient
# unit of the user's manager. QEMU shows the screen over its D-Bus display, which loads only
# beside the OpenGL module; the UEFI firmware is found through its descriptors in
# /usr/share/qemu/firmware; swtpm is the TPM 2.0; virtiofsd serves the shared folders, in a user
# namespace newuidmap sets up; curl fetches the virtio-win image; xz unpacks .img.xz system
# images. qvirt-usb, a system service, asks polkit before it gives a USB device of the host, and
# QEMU takes it with its module usb-host.
Requires:       dbus
Requires:       systemd
Requires:       qemu-system-x86-core
Requires:       qemu-img
Requires:       qemu-ui-dbus
Requires:       qemu-ui-opengl
Requires:       qemu-device-display-virtio-vga
Requires:       qemu-device-display-virtio-gpu
Requires:       qemu-device-display-virtio-gpu-pci
Requires:       edk2-ovmf
Requires:       swtpm
Requires:       virtiofsd
Requires:       /usr/bin/newuidmap
Requires:       curl
Requires:       xz
Requires:       polkit
Requires:       qemu-device-usb-host
# ARM machines and the Raspberry Pi boards
Recommends:     qemu-system-aarch64-core
Recommends:     edk2-aarch64

%description
QVirt manages virtual machines on QEMU without libvirt. The session bus starts the daemon
qvirtd; qvirt is its command line, qvirt-mcp its MCP server for AI assistants.

%package gtk
Summary:        QVirt window on GTK 4
Requires:       %{name} = %{version}-%{release}
Requires:       gtk4

%description gtk
The window of QVirt on GTK 4, under X11 or Wayland: lists the machines, shows their screens
and edits their settings.

%package web
Summary:        Web interface of QVirt, and MCP over HTTP for AI assistants
Requires:       %{name} = %{version}-%{release}
# The accounts of the computer sign in; who does gets a session of logind.
Requires:       pam
Requires:       systemd-pam
%{?systemd_requires}

%description web
A server at port 8420 for the accounts of the computer, each with their own machines: lists them,
shows their screens, edits their settings and makes new ones.

%install
cp -a %{qv_stage}/qvirt/. %{buildroot}/
cp -a %{qv_stage}/qvirt-gtk/. %{buildroot}/
cp -a %{qv_stage}/qvirt-web/. %{buildroot}/

%post web
# The package's preset enables the server; it works as soon as it is installed.
%systemd_post qvirt-web.service
if [ $1 -eq 1 ] && [ -d /run/systemd/system ] && systemctl is-enabled --quiet qvirt-web.service; then
    systemctl daemon-reload || :
    systemctl start qvirt-web.service || :
fi

%preun web
%systemd_preun qvirt-web.service qvirt-web-login.socket
%systemd_user_preun qvirt-web-mcp.service qvirt-web-session.service

%postun web
# The three programs are of one build, so the server that runs makes way for the new one.
%systemd_postun_with_restart qvirt-web.service qvirt-web-login.socket

%files
/usr/bin/qvirtd
/usr/bin/qvirt
/usr/bin/qvirt-mcp
/usr/share/dbus-1/services/fun.wmde.QVirtd.service
/usr/lib/systemd/user/qvirtd.service
%dir /usr/lib/qvirt
/usr/lib/qvirt/qvirt-usb
/usr/lib/systemd/system/qvirt-usb.service
/usr/share/dbus-1/system-services/fun.wmde.QVirtUsb.service
/usr/share/dbus-1/system.d/fun.wmde.QVirtUsb.conf
/usr/share/polkit-1/actions/fun.wmde.QVirt.policy
/usr/share/polkit-1/rules.d/fun.wmde.QVirt.rules
/usr/lib/sysusers.d/qvirt-usb.conf
/usr/share/icons/hicolor/scalable/apps/*.svg
%license /usr/share/licenses/qvirt/LICENSE

%files gtk
/usr/bin/qvirt-gtk
/usr/share/applications/fun.wmde.QVirt.Gtk.desktop
%license /usr/share/licenses/qvirt-gtk/LICENSE

%files web
/usr/bin/qvirt-web
/usr/lib/qvirt/qvirt-web-login
/usr/lib/qvirt/qvirt-web-session
/usr/lib/systemd/system/qvirt-web.service
/usr/lib/systemd/system/qvirt-web-login.socket
/usr/lib/systemd/system/qvirt-web-login@.service
/usr/lib/systemd/system-preset/80-qvirt-web.preset
/usr/lib/systemd/user/qvirt-web-session.service
/usr/lib/systemd/user/qvirt-web-mcp.service
/usr/lib/systemd/user/default.target.wants/qvirt-web-mcp.service
/usr/lib/sysusers.d/qvirt-web.conf
%config(noreplace) /etc/pam.d/qvirt-web
%dir /etc/qvirt
%config(noreplace) /etc/qvirt/web.toml
%license /usr/share/licenses/qvirt-web/LICENSE
