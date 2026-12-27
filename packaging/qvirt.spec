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

%install
cp -a %{qv_stage}/qvirt/. %{buildroot}/
cp -a %{qv_stage}/qvirt-gtk/. %{buildroot}/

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
