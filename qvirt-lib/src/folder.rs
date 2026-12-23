// SPDX-License-Identifier: GPL-3.0-only

//! A machine's shared folders: the `[[folder]]` tables of `machine.toml`, directories of the
//! host the guest mounts over virtiofs by their tags; the checks every front end and the daemon
//! make, the way a Linux guest mounts one and what `MachineFolders` returns.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::hardware::{Board, Hardware};

/// The most shared folders a machine has: each takes a PCI slot, and with the most disks and
/// network cards there are slots for these.
pub const MAX_FOLDERS: usize = 8;
/// The room virtiofs has for a tag, in bytes.
pub const MAX_TAG: usize = 36;
/// The tag of a folder whose name gives none.
const DEFAULT_TAG: &str = "share";

/// A shared folder: an entry of `[[folder]]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// The directory of the host, an absolute path.
    pub path: PathBuf,
    /// The name the guest mounts it by, see [`valid_tag`].
    pub tag: String,
    /// The guest reads the folder and cannot write it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

/// How a shared folder stands. On the bus it is the string of [`FolderState::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderState {
    /// The machine has no QEMU, and the directory is there for the next start.
    Ready,
    /// The machine has no QEMU, and the directory is not on the host or closed to the user: the
    /// machine does not start.
    Missing,
    /// The guest has the folder, once it mounts it.
    Shared,
    /// The program that served the folder is gone: what touches the folder in the guest hangs.
    /// Only turning the machine off and starting it again brings the folder back.
    Lost,
}

impl FolderState {
    pub const ALL: &[Self] = &[Self::Ready, Self::Missing, Self::Shared, Self::Lost];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Missing => "missing",
            Self::Shared => "shared",
            Self::Lost => "lost",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|state| state.as_str() == text)
    }
}

/// One shared folder on the bus: `(ssbs)`. `UpdateMachine`'s `folders` takes the folders as they
/// are to be; `state` is not read there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderInfo {
    /// The directory's absolute path.
    pub path: String,
    pub tag: String,
    pub read_only: bool,
    /// [`FolderState::as_str`]
    pub state: String,
}

impl FolderInfo {
    #[must_use]
    pub fn of(folder: &Folder, state: FolderState) -> Self {
        Self {
            path: folder.path.to_string_lossy().into_owned(),
            tag: folder.tag.clone(),
            read_only: folder.read_only,
            state: state.as_str().to_owned(),
        }
    }

    /// The folder as `machine.toml` keeps it; [`check`] says whether a machine can have it.
    #[must_use]
    pub fn to_folder(&self) -> Folder {
        Folder { path: PathBuf::from(&self.path), tag: self.tag.clone(), read_only: self.read_only }
    }

    #[must_use]
    pub fn state(&self) -> Option<FolderState> {
        FolderState::parse(&self.state)
    }
}

/// Whether a folder can have the tag: letters and digits of any script, `-`, `_` and `.`, a letter
/// or a digit first, [`MAX_TAG`] bytes at most. So it goes into the guest's `mount` and
/// `/etc/fstab` as it is.
#[must_use]
pub fn valid_tag(tag: &str) -> bool {
    tag.len() <= MAX_TAG
        && tag.starts_with(char::is_alphanumeric)
        && tag.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A tag for a folder called `name` that is none of `taken`: the name with `-` for what a tag
/// has not, cut to the room there is, with a number when it is taken.
#[must_use]
pub fn free_tag(name: &str, taken: &[String]) -> String {
    let mut tag = String::new();
    for c in name.chars() {
        let c = if c.is_alphanumeric() || matches!(c, '_' | '.') { c } else { '-' };
        // A letter or a digit first, and one dash for a run of them.
        let skipped = !c.is_alphanumeric() && (tag.is_empty() || (c == '-' && tag.ends_with('-')));
        if !skipped && tag.len() + c.len_utf8() <= MAX_TAG {
            tag.push(c);
        }
    }
    let tag = match tag.trim_end_matches(['-', '.']) {
        "" => DEFAULT_TAG,
        tag => tag,
    };
    let free = |tag: &String| !taken.contains(tag);
    // Of one more number than there are taken tags, one is free.
    std::iter::once(tag.to_owned())
        .chain((2..taken.len() + 3).map(|number| {
            let end = format!("-{number}");
            let mut start = tag;
            while start.len() + end.len() > MAX_TAG {
                start = &start[..start.char_indices().next_back().map_or(0, |(at, _)| at)];
            }
            format!("{start}{end}")
        }))
        .find(free)
        .unwrap_or_default()
}

/// Checks a machine's shared folders with its hardware: their count, their paths and their tags.
/// Whether the directories are there is the daemon's to see.
///
/// # Errors
///
/// What is wrong, in words for the daemon's refusal.
pub fn check(hardware: &Hardware, folders: &[Folder]) -> Result<(), String> {
    if folders.is_empty() {
        return Ok(());
    }
    if !possible(hardware) {
        return Err("a board has no PCI, which a shared folder needs".into());
    }
    if folders.len() > MAX_FOLDERS {
        return Err(format!("a machine has at most {MAX_FOLDERS} shared folders"));
    }
    for (index, folder) in folders.iter().enumerate() {
        if !folder.path.is_absolute() {
            return Err(format!("shared folder {}: {} is not an absolute path", index + 1, folder.path.display()));
        }
        if !valid_tag(&folder.tag) {
            return Err(format!(
                "shared folder {}: '{}' is no name for one: it takes letters, digits, '-', '_' and '.', a letter or a digit first, {MAX_TAG} bytes at most",
                index + 1,
                folder.tag
            ));
        }
        if folders[..index].iter().any(|other| other.tag == folder.tag) {
            return Err(format!("two shared folders are named {}", folder.tag));
        }
    }
    Ok(())
}

/// Whether a machine of this hardware takes shared folders: a board does not.
#[must_use]
pub fn possible(hardware: &Hardware) -> bool {
    hardware.board == Board::Generic
}

/// Where [`mount_command`] and [`fstab_line`] put the folder in a Linux guest.
#[must_use]
pub fn mount_point(tag: &str) -> String {
    format!("/mnt/{tag}")
}

/// The command that mounts the folder in a Linux guest until it is shut down.
#[must_use]
pub fn mount_command(tag: &str) -> String {
    let point = mount_point(tag);
    format!("sudo mkdir -p {point} && sudo mount -t virtiofs {tag} {point}")
}

/// The line of a Linux guest's `/etc/fstab` that mounts the folder at every start. `nofail`: a
/// folder taken off the machine does not keep the guest from starting.
#[must_use]
pub fn fstab_line(tag: &str) -> String {
    format!("{tag} {} virtiofs defaults,nofail 0 0", mount_point(tag))
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Type;

    use super::{Folder, FolderInfo, FolderState, MAX_FOLDERS, MAX_TAG, check, free_tag, fstab_line, mount_command, valid_tag};
    use crate::hardware::{Board, Hardware};

    fn folder(path: &str, tag: &str) -> Folder {
        Folder { path: path.into(), tag: tag.into(), read_only: false }
    }

    #[test]
    fn a_folder_crosses_the_bus_as_documented() {
        assert_eq!(FolderInfo::SIGNATURE.to_string(), "(ssbs)");
        for state in FolderState::ALL {
            assert_eq!(FolderState::parse(state.as_str()), Some(*state));
        }
        assert_eq!(FolderState::parse("gone"), None);
        let docs = Folder { read_only: true, ..folder("/home/u/Docs", "docs") };
        let info = FolderInfo::of(&docs, FolderState::Lost);
        assert_eq!((info.to_folder(), info.state()), (docs, Some(FolderState::Lost)));
    }

    #[test]
    fn a_tag_goes_into_a_command_as_it_is() {
        for good in ["docs", "Документи", "памʼять", "a", "2026_old.v1-b", &"x".repeat(MAX_TAG)] {
            assert!(valid_tag(good), "{good}");
        }
        for bad in ["", "my docs", "-o", ".hidden", "a,b", "a;b", "$HOME", "a/b", "a\n", &"x".repeat(MAX_TAG + 1), &"д".repeat(19)] {
            assert!(!valid_tag(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_folder_s_name_makes_a_free_tag() {
        let taken = |tags: &[&str]| tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
        assert_eq!(free_tag("My  Documents (old)", &[]), "My-Documents-old");
        assert_eq!(free_tag(".config", &[]), "config");
        assert_eq!(free_tag("/", &[]), "share");
        assert_eq!(free_tag("docs", &taken(&["docs", "docs-2"])), "docs-3");
        // Cut between letters, not within one.
        let long = free_tag(&"д".repeat(40), &[]);
        assert_eq!((long.len(), long.chars().count()), (36, 18));
        let second = free_tag(&"д".repeat(40), std::slice::from_ref(&long));
        assert_eq!(second, format!("{}-2", "д".repeat(17)));
        for name in ["My  Documents (old)", ".config", "/", "", "---", "a.", "Фото 2026"] {
            assert!(valid_tag(&free_tag(name, &[])), "{name:?}");
        }
    }

    #[test]
    fn a_machine_s_folders_are_checked() {
        let pc = Hardware::default();
        assert_eq!(check(&pc, &[folder("/a", "a"), folder("/a", "b")]), Ok(()));
        assert!(check(&pc, &[folder("/a", "a"), folder("/b", "a")]).unwrap_err().contains("named a"));
        assert!(check(&pc, &[folder("a", "a")]).is_err());
        assert!(check(&pc, &[folder("/a", "a b")]).is_err());
        let many: Vec<Folder> = (0..=MAX_FOLDERS).map(|index| folder("/a", &format!("a{index}"))).collect();
        assert!(check(&pc, &many).is_err());
        assert_eq!(check(&pc, &many[1..]), Ok(()));
        // A board takes none, and having none is no fault of it.
        let board = Board::Raspi4b.hardware();
        assert_eq!(check(&board, &[]), Ok(()));
        assert!(check(&board, &[folder("/a", "a")]).unwrap_err().contains("PCI"));
    }

    #[test]
    fn a_linux_guest_mounts_it_by_its_tag() {
        assert_eq!(mount_command("docs"), "sudo mkdir -p /mnt/docs && sudo mount -t virtiofs docs /mnt/docs");
        assert_eq!(fstab_line("docs"), "docs /mnt/docs virtiofs defaults,nofail 0 0");
    }
}
