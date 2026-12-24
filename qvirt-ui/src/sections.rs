// SPDX-License-Identifier: GPL-3.0-only

//! The sections of a machine, the tabs over its content, and which side of a window and a daemon
//! of different builds is behind.

use crate::fl;

/// The sections of a machine, the tabs over the content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Overview,
    Screen,
    Log,
    Settings,
    /// The machine's devices, one at a time.
    Hardware,
    Snapshots,
}

impl Section {
    /// Left to right.
    pub const ALL: [Section; 6] =
        [Section::Overview, Section::Screen, Section::Log, Section::Settings, Section::Hardware, Section::Snapshots];

    #[must_use]
    pub fn name(self) -> String {
        match self {
            Section::Overview => fl!("section-overview"),
            Section::Screen => fl!("section-screen"),
            Section::Log => fl!("section-log"),
            Section::Settings => fl!("section-settings"),
            Section::Hardware => fl!("section-hardware"),
            Section::Snapshots => fl!("section-snapshots"),
        }
    }
}

/// Which side of a window and a daemon of different builds is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outdated {
    /// An update replaced this window's program on disk.
    Window,
    /// The daemon still runs a program an update replaced.
    Daemon,
}

impl Outdated {
    /// This window when its own program was replaced on disk, else the daemon.
    #[must_use]
    pub fn side() -> Self {
        let replaced = std::fs::read_link("/proc/self/exe").is_ok_and(|path| path.to_string_lossy().ends_with(" (deleted)"));
        if replaced { Self::Window } else { Self::Daemon }
    }
}
