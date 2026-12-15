appid := 'fun.wmde.QVirt'

rootdir := ''
prefix := '/usr'
cargo-target-dir := env('CARGO_TARGET_DIR', 'target')

base-dir := absolute_path(clean(rootdir / prefix))
bin-dir := base-dir / 'bin'
data-dir := base-dir / 'share'
lib-dir := base-dir / 'lib'

# Default recipe which runs `just build-release`
[private]
default: build-release

# Compiles with debug profile. The window and the daemon with its command line are built in
# two runs: cargo unifies the features of everything one run builds, and the daemon's must not
# change the toolkit's graph, which is the one wmde-archiver already has in the shared cache.
build-debug *args:
    cargo build -p wmde-qvirt {{args}}
    cargo build -p qvirtd -p qvirt {{args}}

# Compiles with release profile
build-release *args: (build-debug '--release' args)

# Runs `cargo clean`
clean:
    cargo clean

# Runs a clippy check
check *args:
    cargo clippy --workspace --all-features {{args}} -- -W clippy::pedantic

# Runs the test suite of the daemon, the command line and the library. The window's tests
# (the Settings form) need a debug build of the whole toolkit: `just test-window`.
test *args:
    cargo test -p qvirt-lib -p qvirtd -p qvirt {{args}}

# The window's tests.
test-window *args:
    cargo test -p wmde-qvirt {{args}}

# Installs the daemon, the command line, D-Bus activation and the user unit: package qvirt
install-qvirt:
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirtd' }} {{ bin-dir / 'qvirtd' }}
    install -Dm0755 {{ cargo-target-dir / 'release' / 'qvirt' }} {{ bin-dir / 'qvirt' }}
    install -Dm0644 res/fun.wmde.QVirtd.service {{ data-dir / 'dbus-1' / 'services' / 'fun.wmde.QVirtd.service' }}
    install -Dm0644 res/qvirtd.service {{ lib-dir / 'systemd' / 'user' / 'qvirtd.service' }}

# Installs the window, its desktop entry and icon: package wmde-qvirt
install-ice:
    install -Dm0755 {{ cargo-target-dir / 'release' / 'wmde-qvirt' }} {{ bin-dir / 'wmde-qvirt' }}
    install -Dm0644 res/{{appid}}.desktop {{ data-dir / 'applications' / appid + '.desktop' }}
    install -Dm0644 res/icons/hicolor/scalable/apps/{{appid}}.svg {{ data-dir / 'icons' / 'hicolor' / 'scalable' / 'apps' / appid + '.svg' }}
