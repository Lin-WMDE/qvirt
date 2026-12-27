// SPDX-License-Identifier: GPL-3.0-only

//! What the user chose for the page, `~/.qvirt/web.toml`, and whether their machines go on
//! running once they are signed out everywhere. That is systemd's to do (`loginctl
//! enable-linger`); it lets every user turn it on and off for themselves.

use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The colours of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Those the browser asks for, which follows its desktop.
    #[default]
    Browser,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Browser, Theme::Light, Theme::Dark];

    /// Its name in the page, `data-theme` of `app.css`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.id() == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The language of the page; the browser's until the user chooses one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub theme: Theme,
    /// Machines started from a browser go on running after the sign-out.
    pub keep_running: bool,
    /// The page turned lingering on, so it is the page that turns it off.
    pub lingering: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { language: None, theme: Theme::Browser, keep_running: true, lingering: false }
    }
}

/// `~/.qvirt`, the daemon's directory.
pub fn directory() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".qvirt")
}

/// `~/.qvirt/web.toml`
pub fn file() -> PathBuf {
    directory().join("web.toml")
}

impl Settings {
    /// The settings in the file `path`. One that cannot be read counts as none: it holds nothing
    /// that is dangerous to lose.
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|error| {
                tracing::warn!("{}: {error}", path.display());
                Self::default()
            }),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("{}: {error}", path.display());
                }
                Self::default()
            }
        }
    }

    /// Writes the file whole or not at all.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            // The daemon's directory, readable by its owner alone.
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        }
        let new = path.with_extension("toml.new");
        let text = toml::to_string(self).map_err(io::Error::other)?;
        let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        io::Write::write_all(&mut file, text.as_bytes())?;
        std::fs::rename(new, path)
    }
}

const LOGIND: &str = "org.freedesktop.login1";

/// Whether systemd keeps the user's services going without a session.
async fn lingers(manager: &zbus::Proxy<'_>, uid: u32) -> zbus::Result<bool> {
    let user: zbus::OwnedObjectPath = manager.call("GetUser", &(uid)).await?;
    zbus::Proxy::new(manager.connection(), LOGIND, user, "org.freedesktop.login1.User").await?.get_property("Linger").await
}

/// Turns lingering on or off for the user this program runs as; whether it was the other way.
pub async fn linger(on: bool) -> zbus::Result<bool> {
    let uid = rustix::process::getuid().as_raw();
    let connection = zbus::Connection::system().await?;
    let manager = zbus::Proxy::new(&connection, LOGIND, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").await?;
    if lingers(&manager, uid).await? == on {
        return Ok(false);
    }
    // Without asking for a password: there is nobody at this end to type one.
    manager.call::<_, _, ()>("SetUserLinger", &(uid, on, false)).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::{Settings, Theme};

    #[test]
    fn the_settings_come_back_as_they_were_saved() {
        let dir = std::env::temp_dir().join(format!("qvirt-web-settings-{}", std::process::id()));
        let path = dir.join(".qvirt").join("web.toml");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings { language: Some("uk".into()), theme: Theme::Dark, keep_running: false, lingering: true };
        settings.save(&path).expect("saved");
        assert_eq!(Settings::load(&path), settings);
        let mode = |path: &std::path::Path| std::fs::metadata(path).expect("there").permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(path.parent().expect("a directory"))), (0o600, 0o700));
        // One from before there was a theme.
        std::fs::write(&path, "language = \"uk\"").expect("written");
        assert_eq!(Settings::load(&path), Settings { language: Some("uk".into()), ..Settings::default() });
        std::fs::write(&path, "language = 5").expect("written");
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_dir_all(dir).expect("removed");
    }
}
