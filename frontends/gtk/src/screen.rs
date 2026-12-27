// SPDX-License-Identifier: GPL-3.0-only

//! A machine's screen: the widget that draws the guest's frame scaled to fit, and the console
//! that takes the frames from the display and sends it keys, the pointer and the size its window
//! has for the guest.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use qvirt_lib::display::{Display, Input, button};
use qvirt_lib::keymap;
use qvirt_ui::lights::{Device, Light};
use qvirt_ui::screen_menu::guest_size;
use qvirt_ui::screen_size::Follow;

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

/// A machine's open display and what the guest holds of the keyboard and the pointer.
// reason: independent facts of the screen and of its machine, none implying another.
#[allow(clippy::struct_excessive_bools)]
pub struct Console {
    pub uuid: String,
    /// The machine's name, the title of its screen's own window.
    pub name: String,
    display: Arc<Display>,
    /// The last frame, drawn again wherever the screen moves.
    pub texture: Option<gdk::Texture>,
    /// The pointer is over the guest's frame: buttons and the wheel go to the guest only then.
    pub pointer_inside: bool,
    /// The machine's devices as the last `DeviceActivity` found them.
    pub devices: Vec<Device>,
    /// A `DeviceActivity` for this screen is under way.
    pub devices_pending: bool,
    /// Keys the guest has seen pressed and not yet released.
    held: HashSet<u32>,
    /// The guest's screen follows the size of the screen's own window: the machine's choice
    /// (`fit_screen`).
    pub fit: bool,
    /// The machine's video adapter takes a size (`screen_menu::fit_supported`).
    pub fit_supported: bool,
    /// What was asked of the guest's screen for that window. With the console, and not with the
    /// window: a screen put back into the main one is still asked back to a size it is whole at.
    pub follow: Follow,
}

impl Console {
    pub fn new(uuid: String, name: String, display: Arc<Display>) -> Self {
        Self {
            uuid,
            name,
            display,
            texture: None,
            pointer_inside: false,
            devices: Vec::new(),
            devices_pending: false,
            held: HashSet::new(),
            fit: false,
            fit_supported: false,
            follow: Follow::default(),
        }
    }

    /// Asks the guest's screen to take `area`, the logical size of the view in the screen's own
    /// window, once it holds still, and back a size that shows a part of its picture alone
    /// ([`Follow`]); with the frames' tick. None in the main window, which the guest does not
    /// follow.
    pub fn follow_area(&mut self, area: Option<(i32, i32)>) {
        if !(self.fit && self.fit_supported) {
            return;
        }
        // The guest takes the area's logical size, as from the WMDE window: a guest at its own
        // 100% would be drawn small on the host's physical pixels.
        // reason: a widget's size, a few thousand at most.
        #[allow(clippy::cast_precision_loss)]
        let area = area.and_then(|(width, height)| guest_size(width as f32, height as f32, 1.0));
        if let Some((width, height, width_mm, height_mm)) = self.follow.next(area, self.display.screen(), Instant::now()) {
            tracing::debug!("the guest's screen of {} asked to take {width}x{height}", self.uuid);
            self.send(Input::ScreenSize(width, height, width_mm, height_mm));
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
    /// applies its layout. A release without a press is not the guest's: the key was pressed
    /// before the keyboard came to it.
    pub fn key(&mut self, evdev: u32, pressed: bool) {
        let Some(qnum) = keymap::qnum_of_evdev(evdev) else {
            tracing::debug!("no QEMU key for input code {evdev}");
            return;
        };
        if pressed {
            self.held.insert(qnum);
            self.display.send(Input::KeyPress(qnum));
        } else if self.held.remove(&qnum) {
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
        self.chord(&["ControlLeft", "AltLeft", "Delete"]);
    }

    /// Presses the keys of W3C `codes` in order and lets them go in the reverse.
    pub fn chord(&self, codes: &[&str]) {
        let keys: Vec<u32> = codes.iter().copied().filter_map(keymap::qnum).collect();
        for key in &keys {
            self.display.send(Input::KeyPress(*key));
        }
        for key in keys.iter().rev() {
            self.display.send(Input::KeyRelease(*key));
        }
    }

    /// Sends `input` to the guest's display.
    pub fn send(&self, input: Input) {
        self.display.send(input);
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

/// The CSS class of a light whose device is busy; the window's style sheet colours it.
pub const BUSY_CLASS: &str = "qvirt-light-busy";

/// The lights of a machine's devices, [`qvirt_ui::lights::lights`]: a light's icon is in the
/// accent colour while the device is busy, in the text colour when idle; its name in a tooltip.
/// And the menu a light opens.
#[derive(Clone)]
pub struct Lights {
    pub widget: gtk::Box,
    shown: Rc<RefCell<Vec<(Light, gtk::Image)>>>,
    menu: gtk::PopoverMenu,
    /// What had the focus when the menu opened.
    focus: Rc<RefCell<Option<gtk::Widget>>>,
}

impl Default for Lights {
    fn default() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, crate::window::SPACE_XXS);
        let menu = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);
        // GTK scrolls a long menu, and gives a short one the height a scrollbar would need.
        if let Some(scroll) = menu.child().and_downcast::<gtk::ScrolledWindow>() {
            scroll.set_vscrollbar_policy(gtk::PolicyType::Never);
        }
        // Of the row and not of a light, which goes when the lights are built anew.
        menu.set_parent(&widget);
        // GTK would leave the focus on the button beside the lights, Ctrl+Alt+Del.
        let focus: Rc<RefCell<Option<gtk::Widget>>> = Rc::default();
        let shown: Rc<RefCell<Vec<(Light, gtk::Image)>>> = Rc::default();
        let (before, lights) = (Rc::clone(&focus), Rc::clone(&shown));
        menu.connect_closed(move |menu| {
            for (_, image) in lights.borrow().iter() {
                image.set_has_tooltip(true);
            }
            if let Some(root) = menu.root() {
                root.set_focus(before.take().as_ref());
            }
        });
        Self { widget, shown, menu, focus }
    }
}

impl Lights {
    /// Lights that only turned busy or idle stay where they are: built anew four times a second,
    /// a light would never show its tooltip.
    pub fn show(&self, lights: Vec<Light>) {
        let mut shown = self.shown.borrow_mut();
        let same = shown.len() == lights.len() && shown.iter().zip(&lights).all(|((was, _), light)| (was.icon, &was.name) == (light.icon, &light.name));
        if !same {
            for (_, image) in shown.drain(..) {
                self.widget.remove(&image);
            }
            for light in &lights {
                let image = crate::window::theme_image(light.icon, 16);
                image.set_tooltip_text(Some(&light.name));
                self.widget.append(&image);
                shown.push((light.clone(), image));
            }
        }
        for ((was, image), light) in shown.iter_mut().zip(lights) {
            if light.busy {
                image.add_css_class(BUSY_CLASS);
            } else {
                image.remove_css_class(BUSY_CLASS);
            }
            *was = light;
        }
    }

    /// The light at this point of the row opens the menu of the cables.
    pub fn cables_at(&self, x: f64, y: f64) -> bool {
        let Some(under) = self.widget.pick(x, y, gtk::PickFlags::DEFAULT) else { return false };
        self.shown.borrow().iter().any(|(light, image)| light.cables && *image == under)
    }

    /// Opens `model` at this point of the row; its actions are in the group `name`.
    pub fn open_menu(&self, name: &str, group: &gio::SimpleActionGroup, model: &gio::Menu, x: f64, y: f64) {
        self.focus.replace(self.widget.root().and_then(|root| root.focus()));
        // Under X11 the tooltip of the light still opens, over the menu.
        for (_, image) in self.shown.borrow().iter() {
            image.set_has_tooltip(false);
        }
        self.widget.insert_action_group(name, Some(group));
        self.menu.set_menu_model(Some(model));
        // reason: a point of a row some hundred pixels wide.
        #[allow(clippy::cast_possible_truncation)]
        self.menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        self.menu.popup();
    }
}

#[cfg(test)]
mod tests {
    use super::{evdev, fit};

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
