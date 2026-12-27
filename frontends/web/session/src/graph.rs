// SPDX-License-Identifier: GPL-3.0-only

//! A graph of a machine's load, as the windows draw it, in SVG: the last minute from left to
//! right, a frame round it. The processor and memory are one curve, a share of 1.0, filled
//! underneath; the disk is its read speed as a filled line and its write speed as a dashed one,
//! both against the larger of them in view and never against less than 1 MiB/s. The page's
//! style has the colours.

use std::collections::VecDeque;
use std::fmt::Write as _;

use crate::html::Html;

/// How many loads a graph shows: a minute of one a second.
const HISTORY: usize = 60;
/// The drawing's own size; the page stretches it to its column.
const WIDTH: f64 = 236.0;
const HEIGHT: f64 = 32.0;
/// The disk graph's least top: below 1 MiB/s the traffic is background noise.
const DISK_FLOOR: f32 = 1024.0 * 1024.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The processor's share of the machine's processors.
    Cpu,
    /// The share of the machine's memory in use.
    Memory,
    /// The read and write speeds, bytes a second.
    Disk,
}

/// The loads one graph shows: a value each, and for the disk two.
#[derive(Default)]
pub struct Samples(VecDeque<[f32; 2]>);

impl Samples {
    pub fn push(&mut self, values: [f32; 2]) {
        self.0.push_back(values);
        while self.0.len() > HISTORY {
            self.0.pop_front();
        }
    }
}

/// What a value is multiplied by to be a share of the graph's height: 1 for a share, the
/// inverse of the largest speed in view, at least the floor, for the disk.
fn scale(kind: Kind, samples: &Samples) -> f32 {
    match kind {
        Kind::Cpu | Kind::Memory => 1.0,
        Kind::Disk => 1.0 / samples.0.iter().flatten().copied().fold(DISK_FLOOR, f32::max),
    }
}

/// The points of line `line`: the newest sample at the right edge, a sample a step of
/// `WIDTH / (HISTORY - 1)` from the next, so a graph only just begun fills in from the right;
/// heights in whole pixels, kept inside the graph.
fn points(kind: Kind, samples: &Samples, line: usize) -> Vec<(f64, f64)> {
    let scale = f64::from(scale(kind, samples));
    // reason: a minute of samples.
    #[allow(clippy::cast_precision_loss)]
    let x = |from_right: usize| WIDTH - from_right as f64 * WIDTH / (HISTORY - 1) as f64;
    let count = samples.0.len();
    let y = |value: f32| HEIGHT - (f64::from(value) * scale * HEIGHT).round().clamp(0.0, HEIGHT);
    samples.0.iter().enumerate().map(|(index, sample)| (x(count - 1 - index), y(sample[line]))).collect()
}

fn list(points: &[(f64, f64)]) -> String {
    points.iter().fold(String::new(), |mut text, (x, y)| {
        let _ = write!(text, "{}{x:.1},{y}", if text.is_empty() { "" } else { " " });
        text
    })
}

pub fn draw(html: &mut Html, kind: Kind, samples: &Samples) {
    let view = format!("0 0 {WIDTH} {HEIGHT}");
    html.tag("svg", &[("class", "graph"), ("viewBox", &view), ("preserveAspectRatio", "none"), ("aria-hidden", "true")], |html| {
        let mut shape = |name: &'static str, class: &str, points: &[(f64, f64)]| {
            html.tag(name, &[("class", class), ("points", &list(points))], |_| {});
        };
        let read = points(kind, samples, 0);
        if let [(first, _), .., (last, _)] = read[..] {
            // The first line is filled down to the bottom.
            let mut area = read.clone();
            area.extend([(last, HEIGHT), (first, HEIGHT)]);
            shape("polygon", "area", &area);
            shape("polyline", "line", &read);
            if kind == Kind::Disk {
                shape("polyline", "line dashed", &points(kind, samples, 1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{DISK_FLOOR, HEIGHT, HISTORY, Kind, Samples, WIDTH, draw, points, scale};
    use crate::html::Html;

    fn samples(values: &[[f32; 2]]) -> Samples {
        let mut samples = Samples::default();
        for value in values {
            samples.push(*value);
        }
        samples
    }

    #[test]
    fn the_disk_scales_to_its_largest_speed_and_never_below_a_mebibyte() {
        let quiet = samples(&[[1000.0, 0.0], [0.0, 2000.0]]);
        assert!((scale(Kind::Disk, &quiet) - 1.0 / DISK_FLOOR).abs() < f32::EPSILON);
        let busy = samples(&[[4.0 * DISK_FLOOR, 0.0], [0.0, 8.0 * DISK_FLOOR]]);
        assert!((scale(Kind::Disk, &busy) - 1.0 / (8.0 * DISK_FLOOR)).abs() < f32::EPSILON);
        assert!((scale(Kind::Cpu, &busy) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_newest_sample_is_at_the_right_edge_and_heights_stay_inside() {
        let line = points(Kind::Cpu, &samples(&[[0.5, 0.0], [2.0, 0.0]]), 0);
        assert_eq!(line[1], (WIDTH, 0.0));
        assert_eq!(line[0], (WIDTH - 4.0, HEIGHT / 2.0));
        let full = samples(&[[0.0, 0.0]; HISTORY + 5]);
        assert_eq!(points(Kind::Cpu, &full, 0).len(), HISTORY);
        assert!(points(Kind::Cpu, &full, 0)[0].0.abs() < 1e-9);
    }

    #[test]
    fn a_line_needs_two_samples_and_the_disk_draws_two_lines() {
        let drawn = |kind, values: &[[f32; 2]]| {
            let mut html = Html::default();
            draw(&mut html, kind, &samples(values));
            html.finish()
        };
        assert!(!drawn(Kind::Cpu, &[[0.5, 0.0]]).contains("points"));
        assert_eq!(drawn(Kind::Cpu, &[[0.5, 0.0]; 2]).matches("<polyline").count(), 1);
        assert_eq!(drawn(Kind::Disk, &[[0.5, 0.0]; 2]).matches("<polyline").count(), 2);
        assert!(drawn(Kind::Cpu, &[[0.5, 0.0]; 2]).contains("points=\"232.0,16 236.0,16\""));
    }
}
