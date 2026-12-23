// SPDX-License-Identifier: GPL-3.0-only

//! The Overview's layout, as in the WMDE window: the details and the right column side by side,
//! the details at their natural width and the right column - the screen and the load - in what
//! is left, so that it is the one to narrow first; and the sizes inside the right column, which
//! narrows down from its natural width rather than holding it as a minimum. In a low window the
//! screen gives way too: it takes the height the load leaves it.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, OnceCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    #[derive(Default)]
    pub struct Columns {
        /// The details and the right column.
        pub children: OnceCell<[gtk::Widget; 2]>,
        pub spacing: Cell<i32>,
        /// The right column's width at most.
        pub right_width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Columns {
        const NAME: &'static str = "QVirtColumns";
        type Type = super::Columns;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Columns {
        fn dispose(&self) {
            for child in self.children.get().into_iter().flatten() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Columns {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let [left, right] = self.children();
            let spacing = self.spacing.get();
            if orientation == gtk::Orientation::Horizontal {
                let (left_minimum, left_natural, _, _) = left.measure(orientation, -1);
                let (right_minimum, _, _, _) = right.measure(orientation, -1);
                let right_natural = self.right_width.get().max(right_minimum);
                (left_minimum + spacing + right_minimum, left_natural + spacing + right_natural, -1, -1)
            } else {
                let (left_width, right_width) = if for_size < 0 {
                    (-1, -1)
                } else {
                    self.split(for_size)
                };
                let (left_minimum, left_natural, _, _) = left.measure(orientation, left_width);
                let (right_minimum, right_natural, _, _) = right.measure(orientation, right_width);
                (left_minimum.max(right_minimum), left_natural.max(right_natural), -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let [left, right] = self.children();
            let (left_width, right_width) = self.split(width);
            left.allocate(left_width, height, -1, None);
            // reason: widget sizes in logical pixels.
            #[allow(clippy::cast_precision_loss)]
            let at = graphene::Point::new((left_width + self.spacing.get()) as f32, 0.0);
            right.allocate(right_width, height, -1, Some(gsk::Transform::new().translate(&at)));
        }
    }

    impl Columns {
        fn children(&self) -> &[gtk::Widget; 2] {
            self.children.get().expect("columns are made with their children")
        }

        /// The details' width and the right column's in `width`: the right column takes what
        /// the details leave at their natural width, up to its own width at most; below its
        /// minimum the details give way.
        fn split(&self, width: i32) -> (i32, i32) {
            let [left, right] = self.children();
            let (_, left_natural, _, _) = left.measure(gtk::Orientation::Horizontal, -1);
            let (right_minimum, _, _, _) = right.measure(gtk::Orientation::Horizontal, -1);
            let room = (width - self.spacing.get()).max(0);
            let right_width = (room - left_natural)
                .clamp(right_minimum, self.right_width.get().max(right_minimum))
                .min(room);
            (room - right_width, right_width)
        }
    }

    #[derive(Default)]
    pub struct Room {
        pub child: OnceCell<gtk::Widget>,
        /// The natural width, which the child narrows from down to its minimum.
        pub width: Cell<i32>,
        /// The height at `width`, whose proportion the child keeps at any width and in a lower
        /// room; 0 for the child's own height.
        pub height: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Room {
        const NAME: &'static str = "QVirtRoom";
        type Type = super::Room;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Room {
        fn dispose(&self) {
            if let Some(child) = self.child.get() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Room {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let child = self.child();
            let (child_minimum, child_natural, _, _) = child.measure(orientation, for_size);
            let (width, height) = (self.width.get(), self.height.get());
            if orientation == gtk::Orientation::Horizontal {
                (child_minimum, width.max(child_minimum), -1, -1)
            } else if height > 0 {
                let at = if for_size < 0 { width } else { for_size.min(width) };
                (child_minimum, (at * height / width).max(child_minimum), -1, -1)
            } else {
                (child_minimum, child_natural, -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let child = self.child();
            if self.height.get() == 0 {
                child.allocate(width, height, baseline, None);
                return;
            }
            // In the middle, where the room is lower than its width asks.
            let (child_minimum, _, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
            let child_width = super::kept_width((width, height), (self.width.get(), self.height.get())).max(child_minimum).min(width);
            // reason: widget sizes in logical pixels.
            #[allow(clippy::cast_precision_loss)]
            let at = graphene::Point::new(((width - child_width) / 2) as f32, 0.0);
            child.allocate(child_width, height, -1, Some(gsk::Transform::new().translate(&at)));
        }
    }

    impl Room {
        fn child(&self) -> &gtk::Widget {
            self.child.get().expect("a room is made with its child")
        }
    }
}

glib::wrapper! {
    /// `left` at its natural width and `right` in what is left, `spacing` apart.
    pub struct Columns(ObjectSubclass<imp::Columns>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Columns {
    /// `right` is `right_width` wide at most and narrows first.
    pub fn new(left: &impl IsA<gtk::Widget>, right: &impl IsA<gtk::Widget>, spacing: i32, right_width: i32) -> Self {
        let columns: Self = glib::Object::new();
        let children = [left.clone().upcast::<gtk::Widget>(), right.clone().upcast()];
        for child in &children {
            child.set_parent(&columns);
        }
        let imp = columns.imp();
        imp.children.set(children).expect("new columns have no children yet");
        imp.spacing.set(spacing);
        imp.right_width.set(right_width);
        columns
    }
}

glib::wrapper! {
    /// `child` `width` wide by nature and down to its own minimum, and with a `height`, as high
    /// as `height` is to `width` at any width, and as wide in a lower room, in its middle.
    pub struct Room(ObjectSubclass<imp::Room>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// The width of what keeps the proportion of `size` in a room of `room`: the room's own, or
/// less where the room is lower than that width asks.
fn kept_width(room: (i32, i32), size: (i32, i32)) -> i32 {
    if room.1 >= room.0 * size.1 / size.0 {
        room.0
    } else {
        room.1 * size.0 / size.1
    }
}

impl Room {
    /// `height` 0 leaves the height to the child.
    pub fn new(child: &impl IsA<gtk::Widget>, width: i32, height: i32) -> Self {
        let room: Self = glib::Object::new();
        child.set_parent(&room);
        let imp = room.imp();
        imp.child.set(child.clone().upcast()).expect("a new room has no child yet");
        imp.width.set(width);
        imp.height.set(height);
        room
    }
}

#[cfg(test)]
mod tests {
    use super::kept_width;

    #[test]
    fn a_screen_narrows_only_in_a_room_too_low_for_its_width() {
        let size = (480, 270);
        assert_eq!(kept_width((480, 270), size), 480);
        // 325 wide asks for 182.8, given in whole pixels.
        assert_eq!(kept_width((325, 182), size), 325);
        assert_eq!(kept_width((480, 180), size), 320);
    }
}
