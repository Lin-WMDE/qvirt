// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen, embedded in the main window or in a window of its own: the guest's
//! frame scaled to fit, keys and the pointer sent to the guest.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cosmic::iced::keyboard::key;
use cosmic::iced::mouse;
use cosmic::widget::image;

use qvirt_lib::display::{Display, Input, button};
use qvirt_lib::keymap::qnum;

pub use qvirt_ui::lights::{Device, devices_after};


/// How long the frame's area holds still before the guest is asked to take it.
const FIT_SETTLE: Duration = Duration::from_millis(500);

// reason: independent facts of the screen and of its window, none implying another.
#[allow(clippy::struct_excessive_bools)]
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
    /// The machine's devices as the last `DeviceActivity` found them.
    pub devices: Vec<Device>,
    /// A `DeviceActivity` for this screen is under way.
    pub devices_pending: bool,
    /// Keys the guest has seen pressed and not yet released.
    held: HashSet<u32>,
    /// The machine's CD drives, read for the menu of the screen's own window.
    pub cds: Vec<qvirt_lib::storage::CdInfo>,
    /// The machine's network cards, read for the menu's cables.
    pub networks: Vec<qvirt_lib::network::NetworkInfo>,
    /// The screen's own window is full screen.
    pub fullscreen: bool,
    /// The guest's screen follows the size of the screen's own window.
    pub fit: bool,
    /// The machine's video adapter takes a size (`qvirt_ui::screen_menu::fit_supported`).
    pub fit_supported: bool,
    /// The area the frame had when last laid out, in logical pixels.
    pub area: Cell<(f32, f32)>,
    /// The size last asked of the guest, and one waiting to settle since when.
    pub fit_sent: Option<GuestSize>,
    pub fit_pending: Option<(GuestSize, Instant)>,
}

/// A size for the guest's screen: pixels, then millimetres.
pub type GuestSize = (u32, u32, u16, u16);

impl Console {
    pub fn new(uuid: String, name: String, display: Arc<Display>) -> Self {
        Self {
            uuid,
            name,
            display,
            image: None,
            previous: None,
            pointer_inside: false,
            devices: Vec::new(),
            devices_pending: false,
            held: HashSet::new(),
            cds: Vec::new(),
            networks: Vec::new(),
            fullscreen: false,
            fit: false,
            fit_supported: false,
            area: Cell::new((0.0, 0.0)),
            fit_sent: None,
            fit_pending: None,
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

    /// Asks the guest's screen to take the frame's area once its size has held for `FIT_SETTLE`:
    /// a window being dragged would otherwise flood the guest with modes.
    pub fn fit(&mut self, scale: f32) {
        if !(self.fit && self.fit_supported) {
            return;
        }
        let (width, height) = self.area.get();
        let Some(wanted) = qvirt_ui::screen_menu::guest_size(width, height, scale) else {
            return;
        };
        if self.fit_sent == Some(wanted) {
            self.fit_pending = None;
            return;
        }
        match self.fit_pending {
            Some((pending, since)) if pending == wanted => {
                if since.elapsed() >= FIT_SETTLE {
                    let (width, height, width_mm, height_mm) = wanted;
                    self.display.send(Input::ScreenSize(width, height, width_mm, height_mm));
                    self.fit_sent = Some(wanted);
                    self.fit_pending = None;
                }
            }
            _ => self.fit_pending = Some((wanted, Instant::now())),
        }
    }

    /// The three keys the host would take for itself.
    pub fn ctrl_alt_del(&self) {
        self.chord(&["ControlLeft", "AltLeft", "Delete"]);
    }

    /// Presses the keys of W3C `codes` in order and lets them go in the reverse.
    pub fn chord(&self, codes: &[&str]) {
        let keys: Vec<u32> = codes.iter().copied().filter_map(qnum).collect();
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
