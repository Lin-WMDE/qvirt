// SPDX-License-Identifier: GPL-3.0-only

//! Shared folders in a Windows guest: how they stand there (`GuestFolders`) and what
//! `ConnectFolders` leaves behind. Windows mounts no virtiofs by itself: the drivers and the
//! service program come with the guest tools of the virtio-win image, the file system layer they
//! need is `WinFsp`, which the daemon installs through the guest agent.

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::template::{self, Family};

/// The notice `WinFsp`'s licence asks for in every front end and in the documentation, beside
/// [`WINFSP_LINK`].
pub const WINFSP_NOTICE: &str = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos";
/// The repository of `WinFsp`.
pub const WINFSP_LINK: &str = "https://github.com/winfsp/winfsp";
/// The licence of `WinFsp`, as its repository names it.
pub const WINFSP_LICENSE: &str = "GPLv3";

/// How the machine's shared folders stand in its guest. On the bus it is the string of
/// [`GuestFoldersState::as_str`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestFoldersState {
    /// The machine does not run or is paused.
    Off,
    /// The guest agent does not answer: Windows is starting, or has no guest tools.
    Silent,
    /// The guest is not Windows: it mounts the folders itself, see [`crate::folder::mount_command`].
    Other,
    /// Windows with an agent and without the virtiofs service of the guest tools.
    NoTools,
    /// `ConnectFolders` is at work.
    Connecting,
    /// `ConnectFolders` has something to do: a folder without its drive, or the service of a
    /// folder the machine no longer has.
    Unconnected,
    /// Every folder is a drive.
    Connected,
    /// `WinFsp` asked for a restart of Windows; only `ConnectFolders` returns it.
    Restart,
}

impl GuestFoldersState {
    pub const ALL: &[Self] =
        &[Self::Off, Self::Silent, Self::Other, Self::NoTools, Self::Connecting, Self::Unconnected, Self::Connected, Self::Restart];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Silent => "silent",
            Self::Other => "other",
            Self::NoTools => "no-tools",
            Self::Connecting => "connecting",
            Self::Unconnected => "unconnected",
            Self::Connected => "connected",
            Self::Restart => "restart",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|state| state.as_str() == text)
    }

    /// `ConnectFolders` would do its work now.
    #[must_use]
    pub fn takes_connect(self) -> bool {
        matches!(self, Self::Unconnected | Self::Connected | Self::Restart)
    }
}

/// A shared folder in a Windows guest: `(ssb)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderDrive {
    /// The folder's name in the guest, [`crate::folder::Folder::tag`].
    pub tag: String,
    /// The drive the folder has, `Z:`; empty for one that never got any.
    pub drive: String,
    /// The drive is there now.
    pub connected: bool,
}

/// What `GuestFolders` and `ConnectFolders` return: `(sa(ssb))`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct GuestFolders {
    /// [`GuestFoldersState::as_str`]
    pub state: String,
    /// The machine's folders in their order; none unless the state is `unconnected`, `connected`
    /// or `restart`.
    pub drives: Vec<FolderDrive>,
}

impl GuestFolders {
    #[must_use]
    pub fn of(state: GuestFoldersState, drives: Vec<FolderDrive>) -> Self {
        Self { state: state.as_str().to_owned(), drives }
    }

    #[must_use]
    pub fn state(&self) -> Option<GuestFoldersState> {
        GuestFoldersState::parse(&self.state)
    }

    /// How the folder `tag` stands.
    #[must_use]
    pub fn drive(&self, tag: &str) -> Option<&FolderDrive> {
        self.drives.iter().find(|drive| drive.tag == tag)
    }
}

/// Whether the machine's guest is Windows: what the guest says, or else the template `os`.
#[must_use]
pub fn is_windows(os: &str, guest: Option<&GuestFolders>) -> bool {
    match guest.and_then(GuestFolders::state) {
        Some(GuestFoldersState::Other) => false,
        None | Some(GuestFoldersState::Off | GuestFoldersState::Silent) => template::find(os).is_some_and(|template| template.family == Family::Windows),
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Type;

    use super::{FolderDrive, GuestFolders, GuestFoldersState};

    #[test]
    fn a_guest_s_folders_cross_the_bus_as_documented() {
        assert_eq!(GuestFolders::SIGNATURE.to_string(), "(sa(ssb))");
        for state in GuestFoldersState::ALL {
            assert_eq!(GuestFoldersState::parse(state.as_str()), Some(*state));
        }
        assert_eq!(GuestFoldersState::parse("gone"), None);
        let docs = FolderDrive { tag: "docs".into(), drive: "Z:".into(), connected: true };
        let folders = GuestFolders::of(GuestFoldersState::Connected, vec![docs.clone()]);
        assert!(super::is_windows("windows11", None) && !super::is_windows("linux", None));
        assert!(super::is_windows("linux", Some(&folders)) && !super::is_windows("windows11", Some(&GuestFolders::of(GuestFoldersState::Other, Vec::new()))));
        assert_eq!((folders.state(), folders.drive("docs"), folders.drive("Docs")), (Some(GuestFoldersState::Connected), Some(&docs), None));
    }
}
