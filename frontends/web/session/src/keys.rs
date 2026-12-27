// SPDX-License-Identifier: GPL-3.0-only

//! The keys of agents: a file each in `~/.qvirt/web-keys`, called by the SHA-256 of the key, which
//! is itself nowhere but with the agent. What a key may do is in its file, when it was last used
//! is the file's time, and a key whose file is gone is none.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;
use qvirt_web_link::key;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::settings;

const EXTENSION: &str = "toml";
/// How much later a use is written down than the last one.
const STEP: Duration = Duration::from_secs(60);
/// The longest name, in letters.
pub const NAME: usize = 64;

/// What a key is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// Whose it is, in the user's words.
    pub name: String,
    /// It works inside the guests too.
    pub guest: bool,
    /// It creates, changes and deletes machines too.
    pub manage: bool,
    /// The one group whose machines it sees; an empty name is those of none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// In UTC.
    pub created: Timestamp,
}

/// A key in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The name of its file, without the extension.
    pub id: String,
    pub key: Key,
    pub used: Option<Timestamp>,
}

/// `~/.qvirt/web-keys`
pub fn directory() -> PathBuf {
    settings::directory().join("web-keys")
}

fn id(secret: &str) -> String {
    let mut id = String::new();
    for byte in Sha256::digest(secret) {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'))
}

fn file(directory: &Path, id: &str) -> PathBuf {
    directory.join(id).with_extension(EXTENSION)
}

/// Makes a key of this user: it is returned once and written nowhere.
pub fn make(directory: &Path, key: &Key) -> io::Result<String> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let secret = key::of(rustix::process::getuid().as_raw(), random);
    let text = toml::to_string(key).map_err(io::Error::other)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    let path = file(directory, &id(&secret));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    // Nobody has used it yet.
    let written = file.write_all(text.as_bytes()).and_then(|()| file.set_modified(SystemTime::UNIX_EPOCH));
    if let Err(error) = written {
        // reason: half a key is none; the first error is the one to tell.
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(secret)
}

/// What the key `secret` may do, if there is such a one; it has been used now.
pub fn find(directory: &Path, secret: &str) -> io::Result<Option<Key>> {
    let path = file(directory, &id(secret));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let key = toml::from_str(&text).map_err(io::Error::other)?;
    // The key does without it.
    if let Err(error) = note(&path) {
        tracing::warn!("{}: {error}", path.display());
    }
    Ok(Some(key))
}

/// Writes down that the key was used now.
fn note(path: &Path) -> io::Result<()> {
    let file = std::fs::File::open(path)?;
    let now = SystemTime::now();
    if now.duration_since(file.metadata()?.modified()?).is_ok_and(|passed| passed < STEP) {
        return Ok(());
    }
    file.set_modified(now)
}

/// The keys there are, the newest first.
pub fn list(directory: &Path) -> io::Result<Vec<Listed>> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut keys = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()).filter(|id| is_id(id) && path.extension().is_some_and(|extension| extension == EXTENSION)) else { continue };
        match read(&path) {
            Ok((key, used)) => keys.push(Listed { id: id.to_owned(), key, used }),
            // It may be gone by now; and one that is no key opens nothing.
            Err(error) => tracing::debug!("{}: {error}", path.display()),
        }
    }
    keys.sort_by(|a, b| b.key.created.cmp(&a.key.created).then_with(|| a.id.cmp(&b.id)));
    Ok(keys)
}

fn read(path: &Path) -> io::Result<(Key, Option<Timestamp>)> {
    let key = toml::from_str(&std::fs::read_to_string(path)?).map_err(io::Error::other)?;
    let used = std::fs::metadata(path)?.modified()?;
    Ok((key, Timestamp::try_from(used).ok().filter(|used| *used > Timestamp::UNIX_EPOCH)))
}

/// Takes a key back: from now on it opens nothing.
pub fn revoke(directory: &Path, id: &str) -> io::Result<()> {
    if !is_id(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match std::fs::remove_file(file(directory, id)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether there may be a key, as the unit asks before it starts: anything in the directory
/// counts.
pub fn any(directory: &Path) -> bool {
    std::fs::read_dir(directory).is_ok_and(|mut entries| entries.next().is_some())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use jiff::Timestamp;
    use qvirt_web_link::key;

    use super::{Key, any, find, list, make, revoke};

    fn wanted(name: &str, created: i64) -> Key {
        Key { name: name.into(), guest: true, manage: false, group: Some(String::new()), created: Timestamp::from_second(created).expect("a moment") }
    }

    #[test]
    fn a_key_opens_what_it_was_made_for_until_it_is_taken_back() {
        let home = std::env::temp_dir().join(format!("qvirt-web-keys-{}", std::process::id()));
        let directory = home.join("web-keys");
        assert!(!any(&directory) && list(&directory).expect("read").is_empty());
        let (old, new) = (wanted("old", 1_000), wanted("new", 2_000));
        let secret = make(&directory, &old).expect("made");
        make(&directory, &new).expect("made");
        assert_eq!(key::read(&format!("Bearer {secret}")), Some((secret.as_str(), rustix::process::getuid().as_raw())));

        let keys = list(&directory).expect("read");
        assert_eq!(keys.iter().map(|listed| (&listed.key, listed.used)).collect::<Vec<_>>(), [(&new, None), (&old, None)]);
        // The key is not in its file, nor in the name of it.
        let path = directory.join(format!("{}.toml", keys[1].id));
        let digits = secret.rsplit('_').next().expect("a secret");
        assert!(!std::fs::read_to_string(&path).expect("read").contains(digits) && !keys[1].id.contains(digits));
        let mode = |path: &std::path::Path| std::fs::metadata(path).expect("there").permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(&directory)), (0o600, 0o700));

        assert_eq!(find(&directory, &secret).expect("read"), Some(old));
        assert_eq!(find(&directory, &secret.replace(digits, &"0".repeat(64))).expect("read"), None);
        let used = |keys: Vec<super::Listed>| keys.iter().map(|listed| listed.used.is_some()).collect::<Vec<_>>();
        assert_eq!(used(list(&directory).expect("read")), [false, true]);

        assert!(revoke(&directory, "../web").is_err());
        revoke(&directory, &keys[1].id).expect("taken back");
        revoke(&directory, &keys[1].id).expect("taken back already");
        assert_eq!(find(&directory, &secret).expect("read"), None);
        assert!(any(&directory));
        revoke(&directory, &keys[0].id).expect("taken back");
        assert!(!any(&directory));
        std::fs::remove_dir_all(home).expect("removed");
    }
}
