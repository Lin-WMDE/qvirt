// SPDX-License-Identifier: GPL-3.0-only

//! The window's own icons, res/icons with one SVG per icon name, go into a `GResource` under
//! `qvirt-<name>`, which no theme has, so that the window draws them alike on every theme. Their
//! names go into `icons.rs`, which the window maps the names it draws by with.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

const ICONS: &str = "res/icons";
/// Where the icons are in the resource; `src/icons.rs` gives it to the icon theme.
const PREFIX: &str = "/fun/wmde/QVirt/Gtk/icons";

fn main() {
    println!("cargo::rerun-if-changed={ICONS}");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo gives OUT_DIR"));
    let mut names: Vec<String> = fs::read_dir(ICONS)
        .expect("res/icons is there")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "svg" {
                return None;
            }
            path.file_stem()?.to_str().map(str::to_owned)
        })
        .collect();
    names.sort();

    let mut manifest = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gresources>\n  <gresource prefix=\"{PREFIX}\">\n");
    for name in &names {
        // In a directory of hicolor's, as GTK takes an icon of the resource for one of that
        // theme's: X11's window icon (`_NET_WM_ICON`) is made only of an icon with sizes.
        writeln!(manifest, "    <file alias=\"scalable/apps/qvirt-{name}.svg\">{name}.svg</file>").expect("a String takes it");
    }
    manifest.push_str("  </gresource>\n</gresources>\n");
    let manifest_path = out.join("icons.gresource.xml");
    fs::write(&manifest_path, manifest).expect("OUT_DIR takes the manifest");
    let status = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(ICONS)
        .arg("--target")
        .arg(out.join("icons.gresource"))
        .arg(&manifest_path)
        .status()
        .expect("glib-compile-resources, of glib2, runs");
    assert!(status.success(), "glib-compile-resources failed on {ICONS}");

    let list: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
    let code = format!(
        "/// Where the icons are in the resource.\npub const RESOURCE: &str = {PREFIX:?};\n/// The icon names the window carries an icon of its own for.\npub const BUNDLED: &[&str] = &[{}];\n",
        list.join(", ")
    );
    fs::write(out.join("icons.rs"), code).expect("OUT_DIR takes the list");
}
