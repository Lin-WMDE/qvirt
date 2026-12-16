// SPDX-License-Identifier: GPL-3.0-only

//! A graph of a machine's load as the WMDE window draws it with libcosmic's `wmde_graph`, in one
//! cell: the last minute from left to right in the theme's selection colour, a frame of the same
//! colour round it. The processor and memory are one curve, a share of 1.0, filled underneath;
//! the disk is its read speed as a filled line and its write speed as a dashed one, both against
//! the larger of them in view and never against less than 1 MiB/s.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gtk::cairo;
use gtk::prelude::*;

/// How many loads a graph shows: a minute of one a second.
pub const HISTORY: usize = 60;
/// The graph's height.
pub const HEIGHT: i32 = 32;
/// The CSS class that gives a graph its colour.
pub const CLASS: &str = "qvirt-graph";
/// The disk graph's least top: below 1 MiB/s the traffic is background noise.
const DISK_FLOOR: f32 = 1024.0 * 1024.0;
/// How strong the fill under a line is against the line.
const FILL_ALPHA: f64 = 0.39;
/// The dashes of the disk's write line.
const DASH: [f64; 2] = [4.0, 3.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The processor's share of the machine's processors.
    Cpu,
    /// The share of the machine's memory in use.
    Memory,
    /// The read and write speeds, bytes a second.
    Disk,
}

impl Kind {
    /// How many lines the graph draws.
    fn lines(self) -> usize {
        match self {
            Kind::Cpu | Kind::Memory => 1,
            Kind::Disk => 2,
        }
    }
}

/// What a value is multiplied by to be a share of the graph's height: 1 for a share, the
/// inverse of the largest speed in view, at least the floor, for the disk.
fn scale(kind: Kind, samples: &VecDeque<[f32; 2]>) -> f32 {
    match kind {
        Kind::Cpu | Kind::Memory => 1.0,
        Kind::Disk => {
            let peak = samples.iter().flat_map(|sample| sample.iter().copied()).fold(DISK_FLOOR, f32::max);
            1.0 / peak
        }
    }
}

/// The points of line `line` in a graph of `width` x `height`: the newest sample at the right
/// edge, a sample a step of `width / (HISTORY - 1)` from the next, so a graph only just begun
/// fills in from the right; heights in whole pixels, kept inside the graph.
fn points(kind: Kind, samples: &VecDeque<[f32; 2]>, line: usize, width: f64, height: f64) -> Vec<(f64, f64)> {
    let scale = f64::from(scale(kind, samples));
    // reason: a minute of samples.
    #[allow(clippy::cast_precision_loss)]
    let step = width / (HISTORY - 1) as f64;
    let count = samples.len();
    samples
        .iter()
        .enumerate()
        .map(|(i, sample)| {
            // reason: as above.
            #[allow(clippy::cast_precision_loss)]
            let x = width - (count - 1 - i) as f64 * step;
            let y = height - (f64::from(sample[line]) * scale * height).round().clamp(0.0, height);
            (x, y)
        })
        .collect()
}

/// One graph: a drawing area as wide as its row leaves it and `HEIGHT` high.
#[derive(Clone)]
pub struct Graph {
    pub area: gtk::DrawingArea,
    samples: Rc<RefCell<VecDeque<[f32; 2]>>>,
}

impl Graph {
    pub fn new(kind: Kind) -> Self {
        let area = gtk::DrawingArea::builder()
            .hexpand(true)
            .content_height(HEIGHT)
            .css_classes([CLASS])
            .build();
        let samples: Rc<RefCell<VecDeque<[f32; 2]>>> = Rc::default();
        let drawn = Rc::clone(&samples);
        area.set_draw_func(move |area, cr, width, height| {
            draw(cr, &area.color(), kind, &drawn.borrow(), f64::from(width), f64::from(height));
        });
        Self { area, samples }
    }

    /// A new load: `values[0]`, and for the disk `values[1]` too.
    pub fn push(&self, values: [f32; 2]) {
        let mut samples = self.samples.borrow_mut();
        samples.push_back(values);
        while samples.len() > HISTORY {
            samples.pop_front();
        }
        drop(samples);
        self.area.queue_draw();
    }

    /// Starts over, empty.
    pub fn clear(&self) {
        self.samples.borrow_mut().clear();
        self.area.queue_draw();
    }
}

fn draw(cr: &cairo::Context, color: &gtk::gdk::RGBA, kind: Kind, samples: &VecDeque<[f32; 2]>, width: f64, height: f64) {
    let (red, green, blue) = (f64::from(color.red()), f64::from(color.green()), f64::from(color.blue()));
    cr.set_line_width(1.0);
    if samples.len() > 1 {
        for line in 0..kind.lines() {
            let points = points(kind, samples, line, width, height);
            if line == 0 {
                // The first line is filled down to the bottom, in the same colour muted.
                cr.move_to(points[0].0, height);
                for (x, y) in &points {
                    cr.line_to(*x, *y);
                }
                cr.line_to(width, height);
                cr.close_path();
                cr.set_source_rgba(red, green, blue, FILL_ALPHA);
                // reason: a failed fill leaves the graph empty for one frame, nothing more.
                let _ = cr.fill();
                cr.set_dash(&[], 0.0);
            } else {
                cr.set_dash(&DASH, 0.0);
            }
            cr.move_to(points[0].0, points[0].1);
            for (x, y) in points.iter().skip(1) {
                cr.line_to(*x, *y);
            }
            cr.set_source_rgba(red, green, blue, 1.0);
            // reason: as above.
            let _ = cr.stroke();
        }
    }
    // The frame, half a pixel in so that a 1 px line lands on whole pixels.
    cr.set_dash(&[], 0.0);
    cr.rectangle(0.5, 0.5, width - 1.0, height - 1.0);
    cr.set_source_rgba(red, green, blue, 1.0);
    // reason: as above.
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::{DISK_FLOOR, HISTORY, Kind, points, scale};

    #[test]
    fn the_disk_scales_to_its_largest_speed_and_never_below_a_mebibyte() {
        let quiet: VecDeque<[f32; 2]> = [[1000.0, 0.0], [0.0, 2000.0]].into_iter().collect();
        assert!((scale(Kind::Disk, &quiet) - 1.0 / DISK_FLOOR).abs() < f32::EPSILON);
        let busy: VecDeque<[f32; 2]> = [[4.0 * DISK_FLOOR, 0.0], [0.0, 8.0 * DISK_FLOOR]].into_iter().collect();
        assert!((scale(Kind::Disk, &busy) - 1.0 / (8.0 * DISK_FLOOR)).abs() < f32::EPSILON);
        assert!((scale(Kind::Cpu, &busy) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_newest_sample_is_at_the_right_edge_and_heights_stay_inside() {
        let samples: VecDeque<[f32; 2]> = [[0.5, 0.0], [2.0, 0.0]].into_iter().collect();
        let line = points(Kind::Cpu, &samples, 0, 59.0, 32.0);
        assert_eq!(line.len(), 2);
        // A step of one pixel: the graph is HISTORY - 1 steps wide.
        assert_eq!(line[1], (59.0, 0.0));
        assert_eq!(line[0], (58.0, 16.0));
        assert_eq!(HISTORY, 60);
    }
}
