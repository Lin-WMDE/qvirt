// SPDX-License-Identifier: GPL-3.0-only

//! The lights of a machine's drives under its screen: which drive served a request between the
//! last two readings of `DriveActivity`.

use qvirt_lib::stats::DriveActivity;

/// A drive of the machine and whether it served a request between the last two readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// One of `qvirt_lib::stats::drive`.
    pub name: String,
    pub reads: u64,
    pub writes: u64,
    pub busy: bool,
}

/// The drives after a new reading: a drive is busy when its counts moved since `before`. A drive
/// not read before, as on the first reading, is not busy: nothing says what it did.
#[must_use]
pub fn drives_after(before: &[Drive], readings: Vec<DriveActivity>) -> Vec<Drive> {
    readings
        .into_iter()
        .map(|reading| {
            let busy = before
                .iter()
                .find(|drive| drive.name == reading.drive)
                .is_some_and(|drive| (drive.reads, drive.writes) != (reading.reads, reading.writes));
            Drive {
                name: reading.drive,
                reads: reading.reads,
                writes: reading.writes,
                busy,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use qvirt_lib::stats::DriveActivity;

    use super::drives_after;

    fn reading(drive: &str, reads: u64, writes: u64) -> DriveActivity {
        DriveActivity {
            drive: drive.to_owned(),
            reads,
            writes,
        }
    }

    #[test]
    fn a_drive_is_busy_when_its_counts_moved() {
        let first = drives_after(&[], vec![reading("disk", 10, 5), reading("cd", 3, 0)]);
        assert!(first.iter().all(|drive| !drive.busy));
        let second = drives_after(&first, vec![reading("disk", 10, 6), reading("cd", 3, 0)]);
        assert_eq!(second.iter().map(|drive| drive.busy).collect::<Vec<_>>(), [true, false]);
        // A drive that came after the reading before is not busy yet.
        let third = drives_after(&second, vec![reading("disk", 10, 6), reading("cd", 3, 0), reading("drivers", 1, 0)]);
        assert_eq!(third.iter().map(|drive| drive.busy).collect::<Vec<_>>(), [false, false, false]);
    }
}
