// SPDX-License-Identifier: GPL-3.0-only

//! The load of the selected machine, read from the daemon once a second while the Overview
//! shows it running. Leaving the Overview, selecting another machine or the machine stopping
//! starts the history over: a curve drawn across a gap would show load that was never measured.

use std::time::Duration;

use cosmic::iced::widget::canvas;
use cosmic::wmde_graph::{Colors, Kind, Ring};
use qvirt_lib::MachineDetails;
use qvirt_lib::stats::{self, Load, MachineStats};

/// How often a reading is taken.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// How many loads a graph shows: a minute.
pub const HISTORY: usize = 60;
/// The graphs of the Overview, top to bottom.
pub const GRAPHS: [Kind; 3] = [Kind::Cpu, Kind::Memory, Kind::Disk];

pub struct Monitor {
    /// The machine the readings are of; `None` while nothing is read.
    pub uuid: Option<String>,
    last: Option<MachineStats>,
    /// The load of the last second.
    pub current: Option<Load>,
    /// The history per graph kind, as the graph widget takes it.
    pub rings: [Ring; Kind::COUNT],
    /// A drawing per entry of [`GRAPHS`], cleared by every new load.
    pub caches: [canvas::Cache; GRAPHS.len()],
    /// No overrides: the theme colours the graphs.
    pub colors: Colors,
    /// A reading is on its way: the next tick does not ask again.
    pub pending: bool,
    /// The last failure, so that one that repeats every second is logged once.
    error: Option<String>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            uuid: None,
            last: None,
            current: None,
            rings: std::array::from_fn(|i| Ring::new(Kind::ALL[i].bands().len(), HISTORY)),
            caches: std::array::from_fn(|_| canvas::Cache::new()),
            colors: Colors::default(),
            pending: false,
            error: None,
        }
    }
}

impl Monitor {
    /// Starts over for `uuid`.
    pub fn reset(&mut self, uuid: Option<String>) {
        *self = Self {
            uuid,
            ..Self::default()
        };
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
        // The processor is one share over the bands the graph stacks, memory the share in use;
        // the disk graph draws its two rates as lines against the busier of them.
        self.rings[Kind::Cpu.index()].push(&[load.cpu]);
        self.rings[Kind::Memory.index()].push(&[load.memory]);
        // reason: a rate for drawing; f32 holds any disk speed to well under a pixel.
        #[allow(clippy::cast_possible_truncation)]
        let disk = [load.disk_read_per_second as f32, load.disk_write_per_second as f32];
        self.rings[Kind::Disk.index()].push(&disk);
        self.caches.iter().for_each(canvas::Cache::clear);
        self.current = Some(load);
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
