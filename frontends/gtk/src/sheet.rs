// SPDX-License-Identifier: GPL-3.0-only

//! The body of a dialog of a set size, New and Import: as wide as set, and as high by nature
//! alone. GTK gives a window that is not resizable its natural size within the bounds of the
//! desktop, so on a low one the dialog ends at the panel and its fields scroll, where a minimum
//! would put its buttons under it.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, OnceCell};

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Default)]
    pub struct Sheet {
        pub child: OnceCell<gtk::Widget>,
        pub width: Cell<i32>,
        pub height: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "QVirtSheet";
        type Type = super::Sheet;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Sheet {
        fn dispose(&self) {
            if let Some(child) = self.child.get() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Sheet {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (minimum, _, _, _) = self.child().measure(orientation, for_size);
            if orientation == gtk::Orientation::Horizontal {
                let width = self.width.get().max(minimum);
                (width, width, -1, -1)
            } else {
                (minimum, self.height.get().max(minimum), -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.child().allocate(width, height, baseline, None);
        }
    }

    impl Sheet {
        fn child(&self) -> &gtk::Widget {
            self.child.get().expect("a sheet is made with its child")
        }
    }
}

glib::wrapper! {
    /// `child` at the size set, lower where the desktop is.
    pub struct Sheet(ObjectSubclass<imp::Sheet>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Sheet {
    pub fn new(child: &impl IsA<gtk::Widget>, size: (i32, i32)) -> Self {
        let sheet: Self = glib::Object::new();
        child.set_parent(&sheet);
        sheet.imp().child.set(child.clone().upcast()).expect("a new sheet has no child yet");
        sheet.set_size(size);
        sheet
    }

    pub fn set_size(&self, (width, height): (i32, i32)) {
        self.imp().width.set(width);
        self.imp().height.set(height);
        self.queue_resize();
    }
}
