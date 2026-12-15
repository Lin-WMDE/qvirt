// SPDX-License-Identifier: GPL-3.0-only

//! The load of the selected machine, read from the daemon once a second while the Overview
//! shows it running. Leaving the Overview, selecting another machine or the machine stopping
//! starts the history over: a curve drawn across a gap would show load that was never measured.

use std::collections::VecDeque;
use std::time::Duration;

use qvirt_lib::MachineDetails;
use qvirt_lib::stats::{self, Load, MachineStats};

/// How often a reading is taken.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// How many loads the graphs show: a minute.
pub const HISTORY: usize = 60;

#[derive(Default)]
pub struct Monitor {
    /// The machine the readings are of; `None` while nothing is read.
    pub uuid: Option<String>,
    last: Option<MachineStats>,
    /// Oldest first.
    pub history: VecDeque<Load>,
    /// A reading is on its way: the next tick does not ask again.
    pub pending: bool,
    /// The last failure, so that one that repeats every second is logged once.
    error: Option<String>,
}

impl Monitor {
    /// Starts over for `uuid`.
    pub fn reset(&mut self, uuid: Option<String>) {
        *self = Self {
            uuid,
            ..Self::default()
        };
    }

    /// The load of the last second, if two readings are in.
    pub fn current(&self) -> Option<&Load> {
        self.history.back()
    }

    /// A reading came; `details` give the processors and memory the shares are of.
    pub fn push(&mut self, reading: MachineStats, details: Option<&MachineDetails>) {
        self.pending = false;
        self.error = None;
        let previous = self.last.replace(reading);
        let (Some(previous), Some(details)) = (previous, details) else {
            return;
        };
        // A restart sends the counters back: the reading only starts the next interval.
        let Some(load) = stats::load(&previous, &reading, details.cpus, details.memory_mib) else {
            return;
        };
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(load);
    }

    /// A reading failed. The machine may be stopping, so this is no error dialog.
    pub fn failed(&mut self, error: String) {
        self.pending = false;
        if self.error.as_ref() != Some(&error) {
            let uuid = self.uuid.as_deref().unwrap_or_default();
            tracing::warn!("no load for {uuid}: {error}");
            self.error = Some(error);
        }
    }
}
