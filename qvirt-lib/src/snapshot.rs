// SPDX-License-Identifier: GPL-3.0-only

//! A machine's snapshots: what `MachineSnapshots` returns and which machine can have one taken.
//! A snapshot is the machine as it was: its disks, its UEFI variables, its TPM, its settings and,
//! unless it was turned off, its memory. Each names the one it was taken after, its parent.

use serde::{Deserialize, Serialize};
use zbus::Type;

use crate::folder::FolderInfo;
use crate::hardware::{Board, Hardware};
use crate::network::NetworkInfo;
use crate::storage::{Format, Storage};

/// One snapshot on the bus: `(sssxt)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SnapshotInfo {
    pub id: String,
    /// What the user called it; no two of one machine have the same name.
    pub name: String,
    /// The id of the snapshot the machine was at when this one was taken; empty for none.
    pub parent: String,
    /// When it was taken, in seconds since the Unix epoch.
    pub created: i64,
    /// What the guest's memory in it takes on the host; 0 for a machine that was turned off.
    pub memory_bytes: u64,
}

/// What `MachineSnapshots` returns: `(ssa(sssxt))`, the snapshots in the order they were taken.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Snapshots {
    /// The id of the snapshot the machine's present state goes on from: the last one taken or gone
    /// back to; empty for none.
    pub current: String,
    /// The id of the snapshot a going back to which did not finish; empty for none. Until it is
    /// done again, to this one or to another, the machine does not start.
    pub going: String,
    pub list: Vec<SnapshotInfo>,
}

impl Snapshots {
    /// The snapshot called `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&SnapshotInfo> {
        self.list.iter().find(|snapshot| snapshot.name == name)
    }

    /// The snapshot with the id `id`.
    #[must_use]
    pub fn with_id(&self, id: &str) -> Option<&SnapshotInfo> {
        self.list.iter().find(|snapshot| snapshot.id == id)
    }
}

/// What `SnapshotSettings` returns, `(a(sssa(ssqq)sqssbbsys)a(ssbs)(a(sssbttby)a(sby)))`:
/// what the machine opens to its guest and to the network once it goes back to the snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SnapshotSettings {
    /// The cards, as `MachineNetworks` returns the present ones.
    pub networks: Vec<NetworkInfo>,
    /// The shared folders, as `MachineFolders` does for a machine without QEMU: `ready` or
    /// `missing`.
    pub folders: Vec<FolderInfo>,
    /// The disks and the CD drives, as `MachineStorage` returns the present ones, but for
    /// `size` and `used`, which are 0: no image is opened.
    pub storage: Storage,
}

/// Why a machine cannot have a snapshot taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// A board: its SD card is a raw image, and its state cannot be saved.
    Board,
    /// The guest writes the disk of this index, and its image is of a format without snapshots.
    Disk(usize),
}

/// What keeps a machine with this hardware and these `disks`, each its format and whether it is
/// read-only, from having a snapshot taken; `None` when nothing does. Only qcow2 has snapshots; a
/// disk the guest does not write needs none.
pub fn obstacle(hardware: &Hardware, disks: impl IntoIterator<Item = (Format, bool)>) -> Option<Obstacle> {
    if hardware.board != Board::Generic {
        return Some(Obstacle::Board);
    }
    disks.into_iter().position(|(format, read_only)| !read_only && format != Format::Qcow2).map(Obstacle::Disk)
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::Type;

    use super::{Obstacle, SnapshotInfo, SnapshotSettings, Snapshots, obstacle};
    use crate::hardware::{Board, Hardware};
    use crate::storage::Format;

    #[test]
    fn snapshots_cross_the_bus_as_documented() {
        assert_eq!(Snapshots::SIGNATURE.to_string(), "(ssa(sssxt))");
        assert_eq!(SnapshotSettings::SIGNATURE.to_string(), "(a(sssa(ssqq)sqssbbsys)a(ssbs)(a(sssbttby)a(sby)))");
    }

    #[test]
    fn a_snapshot_is_found_by_its_name_and_its_id() {
        let snapshot = |id: &str, name: &str| SnapshotInfo { id: id.into(), name: name.into(), ..SnapshotInfo::default() };
        let snapshots = Snapshots { list: vec![snapshot("1", "clean"), snapshot("2", "1")], ..Snapshots::default() };
        assert_eq!(snapshots.named("1").map(|found| found.id.as_str()), Some("2"));
        assert_eq!(snapshots.with_id("1").map(|found| found.name.as_str()), Some("clean"));
        assert_eq!(snapshots.named("Clean"), None);
    }

    #[test]
    fn a_disk_the_guest_writes_is_qcow2() {
        let hardware = Hardware::default();
        assert_eq!(obstacle(&hardware, []), None);
        assert_eq!(obstacle(&hardware, [(Format::Qcow2, false), (Format::Raw, true)]), None);
        assert_eq!(obstacle(&hardware, [(Format::Qcow2, false), (Format::Vdi, true), (Format::Raw, false)]), Some(Obstacle::Disk(2)));
        let board = Hardware { board: Board::Raspi4b, ..hardware };
        assert_eq!(obstacle(&board, [(Format::Qcow2, false)]), Some(Obstacle::Board));
    }
}
