// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen window as a program of its own on the panel. The window opens with an app
//! id of the machine's, `machine_app_id`, and a desktop entry by that id, hidden from menus,
//! names the machine and its icon: a panel or dock that finds a window's icon by its app id, as
//! WMDE's, GNOME's and KDE's do, shows the machine's icon on a button of its own, as VirtualBox
//! does. A frontend writes the entry before it opens the window and removes the entries of
//! machines that are gone.

use std::io;
use std::path::{Path, PathBuf};

/// What every machine's app id begins with.
const PREFIX: &str = "fun.wmde.QVirt.Machine.m";

/// The app id of the screen window of the machine `uuid`: an element of an app id may not begin
/// with a digit, which a uuid may, so the uuid follows an `m`, without its hyphens.
#[must_use]
pub fn machine_app_id(uuid: &str) -> String {
    format!("{PREFIX}{}", uuid.replace('-', ""))
}

/// Where desktop entries of the user go: `$XDG_DATA_HOME/applications`, else
/// `~/.local/share/applications`.
#[must_use]
pub fn applications_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))?;
    Some(data.join("applications"))
}

/// The desktop entry of the machine `uuid` named `name` wearing the theme's icon `icon`; `exec`
/// is the frontend, which a button pinned from the window starts.
#[must_use]
pub fn entry(uuid: &str, name: &str, icon: &str, exec: &str) -> String {
    let app_id = machine_app_id(uuid);
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nIcon={}\nExec={}\nNoDisplay=true\nStartupWMClass={app_id}\n",
        escape(name),
        escape(icon),
        escape(exec)
    )
}

/// A value of a desktop entry: the escapes the specification gives for a string.
fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\t' => escaped.push_str("\\t"),
            '\r' => escaped.push_str("\\r"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Writes the machine's entry into `dir`, unless it is there as it is; through a file of its own
/// renamed over, so a panel reading it never sees half of one.
///
/// # Errors
///
/// The directory cannot be made or the file written.
pub fn write(dir: &Path, uuid: &str, name: &str, icon: &str, exec: &str) -> io::Result<()> {
    let text = entry(uuid, name, icon, exec);
    let path = dir.join(format!("{}.desktop", machine_app_id(uuid)));
    if std::fs::read_to_string(&path).is_ok_and(|was| was == text) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension("desktop.part");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, &path)
}

/// Removes from `dir` the entries of machines whose uuids `known` does not hold: machines deleted,
/// by this frontend or anything else. Returns how many went.
///
/// # Errors
///
/// The directory cannot be read; a file that cannot be removed is left and logged.
pub fn prune(dir: &Path, known: &[&str]) -> io::Result<usize> {
    let ids: Vec<String> = known.iter().map(|uuid| machine_app_id(uuid)).collect();
    let mut removed = 0;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    for file in entries.flatten() {
        let name = file.file_name();
        let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".desktop")) else {
            continue;
        };
        if !id.starts_with(PREFIX) || ids.iter().any(|known| known == id) {
            continue;
        }
        match std::fs::remove_file(file.path()) {
            Ok(()) => removed += 1,
            Err(error) => tracing::warn!("{} not removed: {error}", file.path().display()),
        }
    }
    Ok(removed)
}

/// Removes the machine's entry from `dir`, if there is one.
///
/// # Errors
///
/// The file is there and cannot be removed.
pub fn remove(dir: &Path, uuid: &str) -> io::Result<()> {
    match std::fs::remove_file(dir.join(format!("{}.desktop", machine_app_id(uuid)))) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{entry, machine_app_id, prune, remove, write};

    const UUID: &str = "0b5c3f2e-8d1a-4e7b-9c6d-2a1f3e4d5c6b";

    #[test]
    fn a_machine_s_window_is_a_program_of_its_own() {
        assert_eq!(machine_app_id(UUID), "fun.wmde.QVirt.Machine.m0b5c3f2e8d1a4e7b9c6d2a1f3e4d5c6b");
        let text = entry(UUID, "Win\\10\nnew", "distributor-logo-windows", "wmde-qvirt");
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"), "{text}");
        assert!(text.contains("\nName=Win\\\\10\\nnew\n"), "{text}");
        assert!(text.contains("\nIcon=distributor-logo-windows\nExec=wmde-qvirt\nNoDisplay=true\n"), "{text}");
        assert!(text.ends_with("StartupWMClass=fun.wmde.QVirt.Machine.m0b5c3f2e8d1a4e7b9c6d2a1f3e4d5c6b\n"), "{text}");

        // Written, rewritten with the new icon, pruned with the machine gone; others' files stay.
        let dir = std::env::temp_dir().join(format!("qvirt-ui-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(format!("{}.desktop", machine_app_id(UUID)));
        write(&dir, UUID, "Win 10", "computer", "wmde-qvirt").unwrap();
        write(&dir, UUID, "Win 10", "distributor-logo-windows", "wmde-qvirt").unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("Icon=distributor-logo-windows\n"));
        std::fs::write(dir.join("org.example.Other.desktop"), "").unwrap();
        assert_eq!(prune(&dir, &[UUID]).unwrap(), 0);
        assert_eq!(prune(&dir, &[]).unwrap(), 1);
        assert!(!path.exists() && dir.join("org.example.Other.desktop").exists());
        remove(&dir, UUID).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(prune(&dir, &[]).unwrap(), 0);
    }
}
