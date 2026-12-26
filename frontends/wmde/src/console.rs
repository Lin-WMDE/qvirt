// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen, embedded in the main window or in a window of its own: the guest's
//! frame scaled to fit, keys and the pointer sent to the guest.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use cosmic::iced::keyboard::key;
use cosmic::iced::mouse;
use cosmic::widget::image;

use qvirt_lib::display::{Display, Input, button};
use qvirt_lib::keymap::qnum;
use qvirt_ui::keys::Keys;
use qvirt_ui::screen_menu::guest_size;
use qvirt_ui::screen_size::Follow;

pub use qvirt_ui::lights::{Device, devices_after};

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
    /// The keys pressed and not yet released, the guest's and an open menu's.
    keys: Keys,
    /// The menu of the network's light is open.
    pub light_menu: bool,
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
    /// What was asked of the guest's screen for that area.
    pub follow: Follow,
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
            devices: Vec::new(),
            devices_pending: false,
            keys: Keys::default(),
            light_menu: false,
            cds: Vec::new(),
            networks: Vec::new(),
            fullscreen: false,
            fit: false,
            fit_supported: false,
            area: Cell::new((0.0, 0.0)),
            follow: Follow::default(),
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
        let Some(key) = guest_key(physical) else {
            return;
        };
        if pressed {
            if self.keys.press(key) {
                self.display.send(Input::KeyPress(key));
            }
        } else if self.keys.release(key) {
            self.display.send(Input::KeyRelease(key));
        }
    }

    /// The key about to come to [`Console::key`] is pressed while a menu of the screen is open:
    /// it is not the guest's.
    pub fn menu_key(&mut self, physical: key::Physical) {
        if let Some(key) = guest_key(physical) {
            self.keys.at_menu(key);
        }
    }

    /// Lets go of every key the guest holds: the keyboard is leaving it, and a key released
    /// elsewhere would stay down in the guest.
    pub fn release_keys(&mut self) {
        for key in self.keys.leave() {
            self.display.send(Input::KeyRelease(key));
        }
    }

    /// Asks the guest's screen to take the frame's area in the screen's own window, `scale` being
    /// the application's zoom, and back a size that shows a part of its picture alone
    /// ([`Follow`]). None in the main window, which the guest does not follow.
    pub fn fit(&mut self, scale: Option<f32>) {
        if !(self.fit && self.fit_supported) {
            return;
        }
        let (width, height) = self.area.get();
        let area = scale.and_then(|scale| guest_size(width, height, scale));
        if let Some((width, height, width_mm, height_mm)) = self.follow.next(area, self.display.screen(), Instant::now()) {
            tracing::debug!("the guest's screen of {} asked to take {width}x{height}", self.uuid);
            self.display.send(Input::ScreenSize(width, height, width_mm, height_mm));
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

/// The QEMU number of a key.
fn guest_key(physical: key::Physical) -> Option<u32> {
    let key::Physical::Code(code) = physical else {
        return None;
    };
    // iced names physical keys as winit does, by their W3C UI Events code.
    let key = qnum(&format!("{code:?}"));
    if key.is_none() {
        tracing::debug!("no QEMU key for {code:?}");
    }
    key
}
