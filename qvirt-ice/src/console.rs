// SPDX-License-Identifier: GPL-3.0-only

//! The screen window of a running machine: the guest's frame scaled to fit, keys and the
//! pointer sent to the guest.

use std::sync::Arc;

use cosmic::iced::keyboard::key;
use cosmic::iced::mouse;
use cosmic::widget::image;

use qvirt_lib::display::{Display, Input, button};

pub struct Console {
    pub uuid: String,
    pub name: String,
    pub display: Arc<Display>,
    /// The last frame drawn and its size in guest pixels.
    pub image: Option<(image::Handle, u32, u32)>,
    /// The pointer is over the guest's frame: buttons go to the guest only then.
    pub pointer_inside: bool,
}

impl Console {
    pub fn new(uuid: String, name: String, display: Arc<Display>) -> Self {
        Self {
            uuid,
            name,
            display,
            image: None,
            pointer_inside: false,
        }
    }

    /// Takes the frame from the display if it changed.
    pub fn refresh(&mut self) {
        if let Some(frame) = self.display.take_frame() {
            self.image = Some((
                image::Handle::from_rgba(frame.width, frame.height, frame.rgba),
                frame.width,
                frame.height,
            ));
        }
    }

    pub fn key(&self, physical: key::Physical, pressed: bool) {
        let key::Physical::Code(code) = physical else {
            return;
        };
        // iced names physical keys as winit does, by their W3C UI Events code.
        let Some(qnum) = qvirt_lib::keymap::qnum(&format!("{code:?}")) else {
            tracing::debug!("no QEMU key for {code:?}");
            return;
        };
        self.display.send(if pressed {
            Input::KeyPress(qnum)
        } else {
            Input::KeyRelease(qnum)
        });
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
