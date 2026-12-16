// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen: the widget that draws the guest's frame scaled to fit, and the console
//! that takes the frames from the display and sends it keys and the pointer.

use std::collections::HashSet;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use qvirt_lib::display::{Display, Input, button};
use qvirt_lib::keymap;
use qvirt_lib::stats::{DriveActivity, drive};

use crate::fl;

/// The Linux input code of the right Ctrl, `KEY_RIGHTCTRL`: it gives the keyboard back to the
/// window and never reaches the guest.
pub const RIGHT_CTRL: u32 = 97;

/// GDK's hardware key code is the Linux input code plus 8, under X11 and Wayland alike.
const EVDEV_OFFSET: u32 = 8;

/// The Linux input code of a GDK hardware key code; `None` for a code below the offset.
pub fn evdev(keycode: u32) -> Option<u32> {
    keycode.checked_sub(EVDEV_OFFSET)
}

/// Where a frame of `frame_width` x `frame_height` lies in a place of `width` x `height`: as
/// large as fits with its proportions kept, centered. `None` for an empty frame or place.
pub fn fit(width: f32, height: f32, frame_width: u32, frame_height: u32) -> Option<(f32, f32, f32)> {
    if width <= 0.0 || height <= 0.0 || frame_width == 0 || frame_height == 0 {
        return None;
    }
    // reason: screens of a few thousand pixels, far inside f32's exact integers.
    #[allow(clippy::cast_precision_loss)]
    let (frame_width, frame_height) = (frame_width as f32, frame_height as f32);
    let scale = (width / frame_width).min(height / frame_height);
    let left = (width - frame_width * scale) / 2.0;
    let top = (height - frame_height * scale) / 2.0;
    Some((left, top, scale))
}

mod imp {
    use std::cell::RefCell;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    #[derive(Default)]
    pub struct ScreenView {
        pub texture: RefCell<Option<gdk::Texture>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScreenView {
        const NAME: &'static str = "QVirtScreenView";
        type Type = super::ScreenView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ScreenView {
        fn constructed(&self) {
            self.parent_constructed();
            let view = self.obj();
            view.set_focusable(true);
            view.set_hexpand(true);
            view.set_vexpand(true);
        }
    }

    impl WidgetImpl for ScreenView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let view = self.obj();
            // reason: widget sizes in logical pixels.
            #[allow(clippy::cast_precision_loss)]
            let (width, height) = (view.width() as f32, view.height() as f32);
            snapshot.append_color(&gdk::RGBA::BLACK, &graphene::Rect::new(0.0, 0.0, width, height));
            let texture = self.texture.borrow();
            let Some(texture) = texture.as_ref() else {
                return;
            };
            let (frame_width, frame_height) = (texture.width().unsigned_abs(), texture.height().unsigned_abs());
            if let Some((left, top, scale)) = super::fit(width, height, frame_width, frame_height) {
                // reason: as in `fit`.
                #[allow(clippy::cast_precision_loss)]
                let rect = graphene::Rect::new(left, top, frame_width as f32 * scale, frame_height as f32 * scale);
                snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Linear, &rect);
            }
        }
    }
}

glib::wrapper! {
    /// Draws the guest's frame on black, as large as fits with its proportions kept.
    pub struct ScreenView(ObjectSubclass<imp::ScreenView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ScreenView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ScreenView {
    pub fn set_texture(&self, texture: Option<gdk::Texture>) {
        self.imp().texture.replace(texture);
        self.queue_draw();
    }

    /// The point of the guest's frame under the widget's point `x`, `y`; `None` off the frame.
    pub fn to_guest(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let texture = self.imp().texture.borrow();
        let texture = texture.as_ref()?;
        let (frame_width, frame_height) = (texture.width().unsigned_abs(), texture.height().unsigned_abs());
        // reason: as in `imp::ScreenView::snapshot`.
        #[allow(clippy::cast_precision_loss)]
        let (left, top, scale) = fit(self.width() as f32, self.height() as f32, frame_width, frame_height)?;
        let guest_x = (x - f64::from(left)) / f64::from(scale);
        let guest_y = (y - f64::from(top)) / f64::from(scale);
        let inside = (0.0..f64::from(frame_width)).contains(&guest_x) && (0.0..f64::from(frame_height)).contains(&guest_y);
        inside.then_some((guest_x, guest_y))
    }
}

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

/// A machine's open display and what the guest holds of the keyboard and the pointer.
pub struct Console {
    pub uuid: String,
    /// The machine's name, the title of its screen's own window.
    pub name: String,
    display: Arc<Display>,
    /// The last frame, drawn again wherever the screen moves.
    pub texture: Option<gdk::Texture>,
    /// The pointer is over the guest's frame: buttons and the wheel go to the guest only then.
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
            texture: None,
            pointer_inside: false,
            drives: Vec::new(),
            drives_pending: false,
            held: HashSet::new(),
        }
    }

    /// Takes the frame from the display into `texture`; true when it changed.
    pub fn refresh(&mut self) -> bool {
        let Some(texture) = self.take_texture() else {
            return false;
        };
        self.texture = Some(texture);
        true
    }

    fn take_texture(&self) -> Option<gdk::Texture> {
        let frame = self.display.take_frame()?;
        let bytes = glib::Bytes::from_owned(frame.rgba);
        // reason: guest screens are a few thousand pixels wide and high.
        #[allow(clippy::cast_possible_wrap)]
        let texture = gdk::MemoryTexture::new(
            frame.width as i32,
            frame.height as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            frame.width as usize * 4,
        );
        Some(texture.upcast())
    }

    /// A key by its Linux input code, as the guest's own keyboard would send it: the guest
    /// applies its layout.
    pub fn key(&mut self, evdev: u32, pressed: bool) {
        let Some(qnum) = keymap::qnum_of_evdev(evdev) else {
            tracing::debug!("no QEMU key for input code {evdev}");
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
            .filter_map(keymap::qnum)
            .collect();
        for key in &keys {
            self.display.send(Input::KeyPress(*key));
        }
        for key in keys.iter().rev() {
            self.display.send(Input::KeyRelease(*key));
        }
    }

    /// `x` and `y` in guest pixels.
    pub fn pointer(&self, x: f64, y: f64) {
        // reason: positions inside a frame of at most a few thousand pixels, never negative.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        self.display.send(Input::MouseMove(x.max(0.0) as u32, y.max(0.0) as u32));
    }

    /// A GDK button, 1 to 3, pressed or released; others are not the guest's.
    pub fn button(&self, gdk_button: u32, pressed: bool) {
        if !self.pointer_inside {
            return;
        }
        let button = match gdk_button {
            gdk::BUTTON_PRIMARY => button::LEFT,
            gdk::BUTTON_MIDDLE => button::MIDDLE,
            gdk::BUTTON_SECONDARY => button::RIGHT,
            _ => return,
        };
        self.display.send(if pressed {
            Input::ButtonPress(button)
        } else {
            Input::ButtonRelease(button)
        });
    }

    /// A wheel turn of `steps` clicks, up when negative as GDK counts: one click at least.
    pub fn scroll(&self, steps: f64) {
        if !self.pointer_inside || steps == 0.0 {
            return;
        }
        let button = if steps < 0.0 { button::WHEEL_UP } else { button::WHEEL_DOWN };
        // reason: a handful of clicks per event.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let clicks = steps.abs().round().max(1.0) as u32;
        for _ in 0..clicks {
            self.display.send(Input::ButtonPress(button));
            self.display.send(Input::ButtonRelease(button));
        }
    }
}

/// The CSS class of a light whose drive is busy; the window's style sheet colours it.
pub const BUSY_CLASS: &str = "qvirt-drive-busy";

/// A light for each drive of a machine, in the order the daemon gives them: its icon in the
/// theme's selection colour while it serves requests, in the text colour when idle; its name in
/// a tooltip.
#[derive(Clone)]
pub struct DriveLights {
    pub widget: gtk::Box,
}

impl Default for DriveLights {
    fn default() -> Self {
        Self {
            widget: gtk::Box::new(gtk::Orientation::Horizontal, 4),
        }
    }
}

impl DriveLights {
    pub fn show(&self, drives: &[Drive]) {
        while let Some(child) = self.widget.first_child() {
            self.widget.remove(&child);
        }
        for drive in drives {
            let (icon, name) = match drive.name.as_str() {
                drive::DISK => ("drive-harddisk-symbolic", fl!("drive-disk")),
                drive::CD => ("media-optical-symbolic", fl!("drive-cd")),
                drive::DRIVERS => ("media-optical-symbolic", fl!("drive-drivers")),
                other => ("drive-harddisk-symbolic", other.to_owned()),
            };
            let light = gtk::Image::builder().icon_name(icon).pixel_size(16).tooltip_text(name).build();
            if drive.busy {
                light.add_css_class(BUSY_CLASS);
            }
            self.widget.append(&light);
        }
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::stats::DriveActivity;

    use super::{drives_after, evdev, fit};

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

    #[test]
    fn a_frame_fits_by_its_narrower_side_and_is_centered() {
        // A 4:3 frame in a wide place: full height, bars left and right.
        let (left, top, scale) = fit(1600.0, 600.0, 800, 600).unwrap();
        assert!((scale - 1.0).abs() < f32::EPSILON);
        assert!((left - 400.0).abs() < f32::EPSILON);
        assert!(top.abs() < f32::EPSILON);
        // Larger than the place: scaled down, bars top and bottom.
        let (left, top, scale) = fit(960.0, 1000.0, 1920, 1080).unwrap();
        assert!((scale - 0.5).abs() < f32::EPSILON);
        assert!(left.abs() < f32::EPSILON);
        assert!((top - 230.0).abs() < f32::EPSILON);
    }

    #[test]
    fn nothing_fits_an_empty_place_or_frame() {
        assert!(fit(0.0, 600.0, 800, 600).is_none());
        assert!(fit(800.0, 600.0, 0, 600).is_none());
    }

    #[test]
    fn a_hardware_key_code_is_the_input_code_plus_eight() {
        assert_eq!(evdev(38), Some(30));
        assert_eq!(evdev(105), Some(super::RIGHT_CTRL));
        assert_eq!(evdev(3), None);
    }
}
