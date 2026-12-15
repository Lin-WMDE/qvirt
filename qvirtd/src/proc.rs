// SPDX-License-Identifier: GPL-3.0-only

//! What `/proc` and QMP say about a running QEMU, for `MachineStats`.

use serde_json::Value;

/// Processor time from the text of `/proc/<pid>/stat`, in clock ticks: `utime + stime`.
///
/// The process name is in parentheses and may hold spaces and parentheses itself, so the
/// fields are counted after the last `)`: the first there is the state, field 3 of proc(5),
/// which puts `utime` (14) and `stime` (15) at 11 and 12.
pub fn cpu_ticks(stat: &str) -> Option<u64> {
    let (_, after) = stat.rsplit_once(')')?;
    let mut fields = after.split_whitespace().skip(11);
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

/// Resident memory from the text of `/proc/<pid>/status`, in bytes: the `VmRSS` line.
pub fn resident_bytes(status: &str) -> Option<u64> {
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib * 1024)
}

/// Bytes read and written over every drive in the answer to QMP `query-blockstats`.
pub fn disk_totals(blockstats: &Value) -> (u64, u64) {
    let Some(devices) = blockstats.as_array() else {
        return (0, 0);
    };
    let total = |key: &str| {
        devices
            .iter()
            .filter_map(|device| device.get("stats")?.get(key)?.as_u64())
            .sum()
    };
    (total("rd_bytes"), total("wr_bytes"))
}

/// The monotonic clock in microseconds.
pub fn monotonic_usec() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    // reason: the monotonic clock is never negative.
    #[allow(clippy::cast_sign_loss)]
    let usec = now.tv_sec as u64 * 1_000_000 + now.tv_nsec as u64 / 1000;
    usec
}

/// Clock ticks to microseconds.
pub fn ticks_to_usec(ticks: u64) -> u64 {
    ticks * 1_000_000 / rustix::param::clock_ticks_per_second().max(1)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{cpu_ticks, disk_totals, resident_bytes};

    #[test]
    fn processor_time_is_counted_after_the_name() {
        let stat = "4242 (qemu-system-x86) S 1 4242 4242 0 -1 4194560 12345 0 12 0 150 50 0 0 20 0 6 0 1234 1 2";
        assert_eq!(cpu_ticks(stat), Some(200));
        // A name with spaces and parentheses does not shift the fields.
        let odd = "7 (a (b) c) R 1 7 7 0 -1 0 0 0 0 0 30 12 0 0 20 0 1 0 5 1 2";
        assert_eq!(cpu_ticks(odd), Some(42));
        assert_eq!(cpu_ticks("7 (x) R 1"), None);
    }

    #[test]
    fn resident_memory_is_read_in_kib() {
        let status = "Name:\tqemu-system-x86\nVmPeak:\t  999 kB\nVmRSS:\t  389120 kB\nThreads:\t6\n";
        assert_eq!(resident_bytes(status), Some(389_120 * 1024));
        assert_eq!(resident_bytes("Name:\tx\n"), None);
    }

    #[test]
    fn disk_totals_sum_every_drive() {
        let answer = json!([
            {"device": "", "qdev": "disk", "stats": {"rd_bytes": 1000, "wr_bytes": 200}},
            {"device": "", "qdev": "cd", "stats": {"rd_bytes": 5000, "wr_bytes": 0}},
            {"device": "", "qdev": "pflash"}
        ]);
        assert_eq!(disk_totals(&answer), (6000, 200));
        assert_eq!(disk_totals(&json!({})), (0, 0));
    }
}
