// SPDX-License-Identifier: GPL-3.0-only

//! What `/proc` and QMP say about a running QEMU, for `MachineStats` and `DeviceActivity`.

use qvirt_lib::stats::{DeviceActivity, device};
use serde_json::Value;

use crate::qemu;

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

/// The requests the machine's drives served, from the answer to QMP `query-blockstats`: its
/// disks together, its CD drives together, its drivers drive, in this order. A disk is known by
/// its node name, which stays; a CD drive by its device id, as a changed medium gets a node name
/// of QEMU's choosing. The firmware's flash and anything else is left out.
pub fn drive_activity(blockstats: &Value) -> Vec<DeviceActivity> {
    let Some(devices) = blockstats.as_array() else {
        return Vec::new();
    };
    let which = |device: &Value| {
        let field = |key: &str| device.get(key).and_then(Value::as_str).unwrap_or_default();
        if qemu::is_disk_node(field("node-name")) {
            Some(device::DISK)
        } else if qemu::is_cd_id(field("qdev")) {
            Some(device::CD)
        } else if field("qdev") == qemu::DRIVERS {
            Some(device::DRIVERS)
        } else {
            None
        }
    };
    let mut drives: Vec<DeviceActivity> = Vec::new();
    for kind in [device::DISK, device::CD, device::DRIVERS] {
        let mut total: Option<DeviceActivity> = None;
        for device in devices.iter().filter(|device| which(device) == Some(kind)) {
            let stats = device.get("stats");
            let count = |key: &str| stats.and_then(|stats| stats.get(key)).and_then(Value::as_u64).unwrap_or(0);
            let sum = total.get_or_insert_with(|| DeviceActivity { device: kind.to_owned(), reads: 0, writes: 0 });
            sum.reads += count("rd_operations");
            sum.writes += count("wr_operations");
        }
        drives.extend(total);
    }
    drives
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

    use super::{cpu_ticks, disk_totals, drive_activity, resident_bytes};
    use qvirt_lib::stats::DeviceActivity;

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

    #[test]
    fn drives_are_told_apart_by_node_name_and_device_id() {
        let answer = json!([
            {"device": "", "qdev": "drivers", "node-name": "drivers-medium", "stats": {"rd_operations": 7, "wr_operations": 0}},
            {"device": "", "qdev": "/machine/system.flash0", "node-name": "fw-code", "stats": {"rd_operations": 90, "wr_operations": 0}},
            // A medium put in on the fly has a node name of QEMU's own.
            {"device": "", "qdev": "cdrom", "node-name": "#block512", "stats": {"rd_operations": 30, "wr_operations": 0}},
            {"device": "", "qdev": "/machine/peripheral-anon/device[1]/virtio-backend", "node-name": "disk", "stats": {"rd_operations": 1200, "wr_operations": 340}}
        ]);
        let activity = |device: &str, reads, writes| DeviceActivity { device: device.to_owned(), reads, writes };
        assert_eq!(
            drive_activity(&answer),
            vec![activity("disk", 1200, 340), activity("cd", 30, 0), activity("drivers", 7, 0)]
        );
        // Several disks and drives count together.
        let more = json!([
            {"device": "", "qdev": "cdrom1", "node-name": "cd1", "stats": {"rd_operations": 5, "wr_operations": 0}},
            {"device": "", "qdev": "/machine/peripheral-anon/device[3]/virtio-backend", "node-name": "disk2", "stats": {"rd_operations": 1, "wr_operations": 2}},
            {"device": "", "qdev": "cdrom", "node-name": "cd", "stats": {"rd_operations": 1, "wr_operations": 0}},
            {"device": "", "qdev": "x", "node-name": "disk-file", "stats": {"rd_operations": 9, "wr_operations": 9}},
            {"device": "", "qdev": "y", "node-name": "disk", "stats": {"rd_operations": 3, "wr_operations": 4}}
        ]);
        assert_eq!(drive_activity(&more), vec![activity("disk", 4, 6), activity("cd", 6, 0)]);
        // An empty CD drive has no node and still counts.
        let empty = json!([{"device": "", "qdev": "cdrom", "stats": {}}]);
        assert_eq!(drive_activity(&empty), vec![activity("cd", 0, 0)]);
        assert_eq!(drive_activity(&json!({})), Vec::new());
    }
}
