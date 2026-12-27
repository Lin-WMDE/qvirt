appid := 'fun.wmde.QVirt'

rootdir := ''
prefix := '/usr'
cargo-target-dir := env('CARGO_TARGET_DIR', 'target')

# The window for WMDE is a workspace of its own, frontends/wmde. It builds against a local
# checkout of WMDE's libcosmic, QVIRT_LIBCOSMIC_PATH (the WMDE stack's build-packages.sh sets
# it): the fork's git branch takes the settings daemon's bindings by paths beside it, which a
# git checkout lacks. The core (library, daemon, command line) builds without it.
libcosmic-path := env('QVIRT_LIBCOSMIC_PATH', '')
window-manifest := 'frontends/wmde/Cargo.toml'
window-target-dir := env('CARGO_TARGET_DIR', 'frontends/wmde/target')
libcosmic-patch := window-target-dir / 'libcosmic-patch.toml'

# The GTK window is a workspace of its own too, frontends/gtk; it needs GTK 4, not libcosmic.
gtk-appid := 'fun.wmde.QVirt.Gtk'
gtk-manifest := 'frontends/gtk/Cargo.toml'
gtk-target-dir := env('CARGO_TARGET_DIR', 'frontends/gtk/target')

# QVirt in a browser is a workspace of its own as well, frontends/web; it needs PAM's library.
web-manifest := 'frontends/web/Cargo.toml'
web-target-dir := env('CARGO_TARGET_DIR', 'frontends/web/target')
# Whose PAM stacks the sign-in includes, a file of frontends/web/res/pam: arch, fedora or debian.
pam := 'arch'

base-dir := absolute_path(clean(rootdir / prefix))
bin-dir := base-dir / 'bin'
data-dir := base-dir / 'share'
lib-dir := base-dir / 'lib'

# Default recipe which runs `just build-release`
[private]
default: build-release

# Compiles with debug profile: the core, then the windows and the page
build-debug *args: (build-core args) (build-window args) (build-gtk args) (build-web args)

# Compiles the daemon, its helper for USB devices, the command line and the MCP server
build-core *args:
    cargo build -p qvirtd -p qvirt-usb -p qvirt -p qvirt-mcp {{args}}

# Compiles the window against QVIRT_LIBCOSMIC_PATH
build-window *args: patch-libcosmic
    cargo build --manifest-path {{window-manifest}} --config {{libcosmic-patch}} {{args}}

# Compiles the GTK window
build-gtk *args:
    cargo build --manifest-path {{gtk-manifest}} {{args}}

# Compiles QVirt in a browser: the server, the sign-in and the page
build-web *args:
    cargo build --manifest-path {{web-manifest}} {{args}}

# Compiles with release profile
build-release *args: (build-debug '--release' args)

# Runs `cargo clean` in every workspace
clean:
    cargo clean
    cargo clean --manifest-path {{window-manifest}}
    cargo clean --manifest-path {{gtk-manifest}}
    cargo clean --manifest-path {{web-manifest}}

# Runs a clippy check of the core
check *args:
    cargo clippy --workspace --all-targets {{args}} -- -W clippy::pedantic

# Runs a clippy check of the window
check-window *args: patch-libcosmic
    cargo clippy --manifest-path {{window-manifest}} --config {{libcosmic-patch}} --all-targets {{args}} -- -W clippy::pedantic

# Runs a clippy check of the GTK window
check-gtk *args:
    cargo clippy --manifest-path {{gtk-manifest}} --all-targets {{args}} -- -W clippy::pedantic

# Runs a clippy check of QVirt in a browser
check-web *args:
    cargo clippy --manifest-path {{web-manifest}} --workspace --all-targets {{args}} -- -W clippy::pedantic

# Runs the test suite of the daemon, its USB helper, the command line, the MCP server, the library and what the
# graphical frontends share (qvirt-ui: the Settings form, the hardware rows, sizes). The WMDE
# window's own tests need a debug build of the whole toolkit: `just test-window`.
test *args:
    cargo test -p qvirt-lib -p qvirtd -p qvirt-usb -p qvirt -p qvirt-mcp -p qvirt-ui {{args}}

# The window's tests.
test-window *args: patch-libcosmic
    cargo test --manifest-path {{window-manifest}} --config {{libcosmic-patch}} {{args}}

# The GTK window's tests: the screen's fit and key codes.
test-gtk *args:
    cargo test --manifest-path {{gtk-manifest}} {{args}}

# The tests of QVirt in a browser: the sign-in, what the server lets through, the page.
test-web *args:
    cargo test --manifest-path {{web-manifest}} --workspace {{args}}

# Writes the cargo configuration that takes libcosmic and iced from QVIRT_LIBCOSMIC_PATH in
# place of the git branch the window's manifest names: every crate of that source, or part of
# the graph would come from git.
[private]
patch-libcosmic:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -z '{{libcosmic-path}}' ]; then
        echo 'the window builds against a local libcosmic: set QVIRT_LIBCOSMIC_PATH' >&2
        exit 1
    fi
    root=$(realpath '{{libcosmic-path}}')
    mkdir -p "$(dirname '{{libcosmic-patch}}')"
    {
        echo '[patch."https://github.com/Lin-WMDE/libcosmic"]'
        echo "libcosmic = { path = \"$root\" }"
        for crate in cosmic-config cosmic-config-derive cosmic-theme iced; do
            echo "$crate = { path = \"$root/$crate\" }"
        done
        for part in accessibility core debug futures graphics program renderer runtime tiny_skia wgpu widget winit; do
            echo "iced_$part = { path = \"$root/iced/$part\" }"
        done
    } > '{{libcosmic-patch}}'

# Installs the daemon, the command line, the MCP server, D-Bus activation, the user unit, the
# helper for USB devices with its system unit, its place on the system bus and its polkit action,
# the application icon, which every window of QVirt wears, and the machine icons no icon theme
# has (res/icons/README.md): package qvirt
install-qvirt:
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirtd' }} {{ bin-dir / 'qvirtd' }}
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirt' }} {{ bin-dir / 'qvirt' }}
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirt-mcp' }} {{ bin-dir / 'qvirt-mcp' }}
    install -Dm0644 res/fun.wmde.QVirtd.service {{ data-dir / 'dbus-1' / 'services' / 'fun.wmde.QVirtd.service' }}
    install -Dm0644 res/qvirtd.service {{ lib-dir / 'systemd' / 'user' / 'qvirtd.service' }}
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirt-usb' }} {{ lib-dir / 'qvirt' / 'qvirt-usb' }}
    install -Dm0644 res/qvirt-usb.service {{ lib-dir / 'systemd' / 'system' / 'qvirt-usb.service' }}
    install -Dm0644 res/fun.wmde.QVirtUsb.service {{ data-dir / 'dbus-1' / 'system-services' / 'fun.wmde.QVirtUsb.service' }}
    install -Dm0644 res/fun.wmde.QVirtUsb.conf {{ data-dir / 'dbus-1' / 'system.d' / 'fun.wmde.QVirtUsb.conf' }}
    install -Dm0644 res/fun.wmde.QVirt.policy {{ data-dir / 'polkit-1' / 'actions' / 'fun.wmde.QVirt.policy' }}
    install -Dm0644 res/fun.wmde.QVirt.rules {{ data-dir / 'polkit-1' / 'rules.d' / 'fun.wmde.QVirt.rules' }}
    install -Dm0644 res/qvirt-usb.sysusers {{ lib-dir / 'sysusers.d' / 'qvirt-usb.conf' }}
    for icon in res/icons/hicolor/scalable/apps/*.svg; do install -Dm0644 "$icon" {{ data-dir / 'icons' / 'hicolor' / 'scalable' / 'apps' }}/"$(basename "$icon")"; done

# Installs the window and its desktop entry: package wmde-qvirt
install-ice:
    install -Dm0755 {{ window-target-dir / 'release' / 'wmde-qvirt' }} {{ bin-dir / 'wmde-qvirt' }}
    install -Dm0644 res/{{appid}}.desktop {{ data-dir / 'applications' / appid + '.desktop' }}

# Installs the GTK window and its desktop entry: package qvirt-gtk
install-gtk:
    install -Dm0755 {{ gtk-target-dir / 'release' / 'qvirt-gtk' }} {{ bin-dir / 'qvirt-gtk' }}
    install -Dm0644 frontends/gtk/res/{{gtk-appid}}.desktop {{ data-dir / 'applications' / gtk-appid + '.desktop' }}

# Installs QVirt in a browser: the server with its system unit, user and preset, the sign-in with its
# socket and the PAM stack of `pam`, the page's program with its user units, and the settings:
# package qvirt-web
install-web:
    install -Dm0755 {{ web-target-dir / 'release' / 'qvirt-web' }} {{ bin-dir / 'qvirt-web' }}
    install -Dm0755 {{ web-target-dir / 'release' / 'qvirt-web-login' }} {{ lib-dir / 'qvirt' / 'qvirt-web-login' }}
    install -Dm0755 {{ web-target-dir / 'release' / 'qvirt-web-session' }} {{ lib-dir / 'qvirt' / 'qvirt-web-session' }}
    install -Dm0644 frontends/web/res/qvirt-web.service {{ lib-dir / 'systemd' / 'system' / 'qvirt-web.service' }}
    install -Dm0644 frontends/web/res/qvirt-web-login.socket {{ lib-dir / 'systemd' / 'system' / 'qvirt-web-login.socket' }}
    install -Dm0644 frontends/web/res/qvirt-web-login@.service {{ lib-dir / 'systemd' / 'system' / 'qvirt-web-login@.service' }}
    install -Dm0644 frontends/web/res/qvirt-web-session.service {{ lib-dir / 'systemd' / 'user' / 'qvirt-web-session.service' }}
    install -Dm0644 frontends/web/res/qvirt-web-mcp.service {{ lib-dir / 'systemd' / 'user' / 'qvirt-web-mcp.service' }}
    install -dm0755 {{ lib-dir / 'systemd' / 'user' / 'default.target.wants' }}
    ln -sf ../qvirt-web-mcp.service {{ lib-dir / 'systemd' / 'user' / 'default.target.wants' / 'qvirt-web-mcp.service' }}
    install -Dm0644 frontends/web/res/qvirt-web.sysusers {{ lib-dir / 'sysusers.d' / 'qvirt-web.conf' }}
    install -Dm0644 frontends/web/res/qvirt-web.preset {{ lib-dir / 'systemd' / 'system-preset' / '80-qvirt-web.preset' }}
    install -Dm0644 frontends/web/res/pam/{{pam}} {{ absolute_path(clean(rootdir / '/etc')) / 'pam.d' / 'qvirt-web' }}
    install -Dm0644 frontends/web/res/web.toml {{ absolute_path(clean(rootdir / '/etc')) / 'qvirt' / 'web.toml' }}
