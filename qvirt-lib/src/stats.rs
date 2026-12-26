// SPDX-License-Identifier: GPL-3.0-only

//! A running machine's load: the counters `MachineStats` returns, and what a front end draws
//! from two of them taken a moment apart.

use serde::{Deserialize, Serialize};
use zbus::Type;

/// One reading of a running machine, as `MachineStats` returns it: `(ttttt)`. Every counter
/// grows from the moment QEMU started; a smaller one than before means it started again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MachineStats {
    /// When it was taken: monotonic clock, microseconds.
    pub time_usec: u64,
    /// Processor time QEMU used, microseconds.
    pub cpu_usec: u64,
    /// Memory QEMU holds resident, bytes.
    pub memory_bytes: u64,
    /// Read by the guest's drives, bytes.
    pub disk_read_bytes: u64,
    /// Written by the guest's drives, bytes.
    pub disk_written_bytes: u64,
}

/// The names `DeviceActivity` gives a machine's devices.
pub mod device {
    /// The machine's disks together.
    pub const DISK: &str = "disk";
    /// The machine's CD drives together, the drivers drive apart.
    pub const CD: &str = "cd";
    /// The virtio-win drivers drive.
    pub const DRIVERS: &str = "drivers";
    /// The machine's network cards together.
    pub const NETWORK: &str = "network";
}

/// What one device of a running machine did since QEMU started, as `DeviceActivity` returns it:
/// `(stt)`. A front end tells activity by a count that moved between two readings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DeviceActivity {
    /// One of [`device`].
    pub device: String,
    /// Read requests of a drive. Of the network a mark that moves when a packet went either way; it
    /// counts nothing.
    pub reads: u64,
    /// Write requests of a drive; 0 for the network.
    pub writes: u64,
}

/// What a front end shows for the time between two readings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// Share of all the machine's processors, 0..=1.
    pub cpu: f32,
    /// Share of the memory the machine was given, 0..=1; QEMU's own overhead above it is cut.
    pub memory: f32,
    /// The memory held, no more than the machine was given: the same overhead is cut.
    pub memory_bytes: u64,
    pub disk_read_per_second: f64,
    pub disk_write_per_second: f64,
}

/// The load between `previous` and `current` of a machine with `cpus` processors and
/// `memory_mib` of memory; `None` when no time passed or a counter went back.
#[must_use]
// reason: shares and rates for drawing; microsecond counters fit an f64 exactly for years.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn load(previous: &MachineStats, current: &MachineStats, cpus: u32, memory_mib: u32) -> Option<Load> {
    let elapsed = current.time_usec.checked_sub(previous.time_usec)?;
    let cpu = current.cpu_usec.checked_sub(previous.cpu_usec)?;
    let read = current.disk_read_bytes.checked_sub(previous.disk_read_bytes)?;
    let written = current.disk_written_bytes.checked_sub(previous.disk_written_bytes)?;
    if elapsed == 0 {
        return None;
    }
    let seconds = elapsed as f64 / 1_000_000.0;
    let cpu_share = cpu as f64 / (elapsed as f64 * f64::from(cpus.max(1)));
    let given = u64::from(memory_mib.max(1)) * 1024 * 1024;
    let held = current.memory_bytes.min(given);
    Some(Load {
        cpu: cpu_share.clamp(0.0, 1.0) as f32,
        memory: (held as f64 / given as f64) as f32,
        memory_bytes: held,
        disk_read_per_second: read as f64 / seconds,
        disk_write_per_second: written as f64 / seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::{MachineStats, load};

    fn reading(time: u64, cpu: u64, memory: u64, read: u64, written: u64) -> MachineStats {
        MachineStats {
            time_usec: time,
            cpu_usec: cpu,
            memory_bytes: memory,
            disk_read_bytes: read,
            disk_written_bytes: written,
        }
    }

    #[test]
    fn processor_share_is_of_all_processors() {
        // One second, 1.5 s of processor time, two processors: three quarters busy.
        let a = reading(1_000_000, 0, 0, 0, 0);
        let b = reading(2_000_000, 1_500_000, 0, 0, 0);
        assert!((load(&a, &b, 2, 512).unwrap().cpu - 0.75).abs() < 1e-6);
    }

    #[test]
    fn no_more_is_used_than_the_machine_was_given() {
        let a = reading(0, 0, 0, 0, 0);
        let b = reading(1_000_000, 3_000_000, 2048 * 1024 * 1024, 0, 0);
        let load = load(&a, &b, 1, 1024).unwrap();
        assert!((load.cpu - 1.0).abs() < f32::EPSILON);
        assert!((load.memory - 1.0).abs() < f32::EPSILON);
        assert_eq!(load.memory_bytes, 1024 * 1024 * 1024);
        let b = reading(1_000_000, 0, 256 * 1024 * 1024, 0, 0);
        let load = super::load(&a, &b, 1, 1024).unwrap();
        assert!((load.memory - 0.25).abs() < f32::EPSILON);
        assert_eq!(load.memory_bytes, 256 * 1024 * 1024);
    }

    #[test]
    fn disk_rates_are_per_second() {
        let a = reading(0, 0, 0, 1000, 0);
        let b = reading(2_000_000, 0, 0, 5000, 2_000_000);
        let load = load(&a, &b, 1, 512).unwrap();
        assert!((load.disk_read_per_second - 2000.0).abs() < 1e-9);
        assert!((load.disk_write_per_second - 1_000_000.0).abs() < 1e-9);
    }

    #[test]
    fn no_time_or_a_restart_gives_nothing() {
        let a = reading(5, 100, 0, 10, 10);
        assert_eq!(load(&a, &a, 1, 512), None);
        let restarted = reading(10, 50, 0, 0, 0);
        assert_eq!(load(&a, &restarted, 1, 512), None);
    }
}
