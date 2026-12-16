// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen, embedded in the main window or in a window of its own: the guest's
//! frame scaled to fit, keys and the pointer sent to the guest.

use std::collections::HashSet;
use std::sync::Arc;

use cosmic::iced::keyboard::key;
use cosmic::iced::mouse;
use cosmic::widget::image;

use qvirt_lib::display::{Display, Input, button};
use qvirt_lib::keymap::qnum;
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

pub struct Console {
    pub uuid: String,
    pub name: String,
    pub display: Arc<Display>,
    /// The last frame drawn and its size in guest pixels.
    pub image: Option<(image::Handle, u32, u32)>,
    /// The frame before `image`, of the same size, drawn under it: see [`Console::layers`].
    previous: Option<image::Handle>,
    /// The pointer is over the guest's frame: buttons go to the guest only then.
    pub pointer_inside: bool,
    /// The machine's drives as the last `DriveActivity` found them.
    pub drives: Vec<Drive>,
    /// A `DriveActivity` for this screen is under way.
    pub drives_pending: bool,
    /// Keys the guest has seen pressed and not yet released.
    held: HashSet<u32>,
}

impl Console {
    pub fn new(uuid: String, name: String, display: Arc<Display>) -> Self {
        Self {
            uuid,
            name,
            display,
            image: None,
            previous: None,
            pointer_inside: false,
            drives: Vec::new(),
            drives_pending: false,
            held: HashSet::new(),
        }
    }

    /// Takes the frame from the display if it changed. The frame before stays under it, unless
    /// the guest's screen changed its size: then it would show round the new one's edges.
    pub fn refresh(&mut self) {
        if let Some(frame) = self.display.take_frame() {
            self.previous = self
                .image
                .take()
                .filter(|(_, width, height)| (*width, *height) == (frame.width, frame.height))
                .map(|(handle, _, _)| handle);
            self.image = Some((
                image::Handle::from_rgba(frame.width, frame.height, frame.rgba),
                frame.width,
                frame.height,
            ));
        }
    }

    /// The frames to draw one over the other, the one before first. iced puts a picture of more
    /// than 2 MiB on the GPU in the background and draws nothing in its place until then; a
    /// guest's frame is larger, and alone it would blink out at every change. Under it the frame
    /// before shows until the new one is there.
    pub fn layers(&self) -> Vec<image::Handle> {
        let Some((current, _, _)) = &self.image else {
            return Vec::new();
        };
        self.previous.iter().chain([current]).cloned().collect()
    }

    pub fn key(&mut self, physical: key::Physical, pressed: bool) {
        let key::Physical::Code(code) = physical else {
            return;
        };
        // iced names physical keys as winit does, by their W3C UI Events code.
        let Some(qnum) = qnum(&format!("{code:?}")) else {
            tracing::debug!("no QEMU key for {code:?}");
            return;
        };
        if pressed {
            self.held.insert(qnum);
            self.display.send(Input::KeyPress(qnum));
        } else {
            self.held.remove(&qnum);
            self.display.send(Input::KeyRelease(qnum));
        }
    }

    /// Lets go of every key the guest holds: the keyboard is leaving it, and a key released
    /// elsewhere would stay down in the guest.
    pub fn release_keys(&mut self) {
        for qnum in self.held.drain() {
            self.display.send(Input::KeyRelease(qnum));
        }
    }

    /// The three keys the host would take for itself.
    pub fn ctrl_alt_del(&self) {
        let keys: Vec<u32> = ["ControlLeft", "AltLeft", "Delete"]
            .into_iter()
            .filter_map(qnum)
            .collect();
        for key in &keys {
            self.display.send(Input::KeyPress(*key));
        }
        for key in keys.iter().rev() {
            self.display.send(Input::KeyRelease(*key));
        }
    }

    /// `x` and `y` in guest pixels.
    pub fn pointer(&self, x: f32, y: f32) {
        // reason: positions inside a frame of at most a few thousand pixels, never negative.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        self.display.send(Input::MouseMove(x.max(0.0) as u32, y.max(0.0) as u32));
    }

    pub fn button(&self, button: mouse::Button, pressed: bool) {
        if !self.pointer_inside {
            return;
        }
        let button = match button {
            mouse::Button::Left => button::LEFT,
            mouse::Button::Middle => button::MIDDLE,
            mouse::Button::Right => button::RIGHT,
            _ => return,
        };
        self.display.send(if pressed {
            Input::ButtonPress(button)
        } else {
            Input::ButtonRelease(button)
        });
    }

    /// One wheel click per line, at least one per event.
    pub fn scroll(&self, delta: mouse::ScrollDelta) {
        let (lines, step) = match delta {
            mouse::ScrollDelta::Lines { y, .. } => (y.abs().round().max(1.0), y),
            mouse::ScrollDelta::Pixels { y, .. } => (1.0, y),
        };
        if step == 0.0 {
            return;
        }
        let button = if step > 0.0 {
            button::WHEEL_UP
        } else {
            button::WHEEL_DOWN
        };
        // reason: a handful of lines per event.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        for _ in 0..lines as u32 {
            self.display.send(Input::ButtonPress(button));
            self.display.send(Input::ButtonRelease(button));
        }
    }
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
