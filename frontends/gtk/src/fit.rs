// SPDX-License-Identifier: GPL-3.0-only

//! Two layouts of one strip, the wide one while it fits, as in the WMDE window: the strip under
//! the title has its buttons named when the window is wide enough and bare icons, their names in
//! tooltips, when it is not, so that no button gets cut however narrow the window. The threshold
//! is the wide row's own minimum width, so it follows the language, the font and the scale.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, OnceCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{accessible, glib};

    #[derive(Default)]
    pub struct Fit {
        /// The wide row and the narrow one.
        pub rows: OnceCell<[gtk::Widget; 2]>,
        /// Which row the last allocation took: 0 the wide one, 1 the narrow one; `None` before
        /// the first.
        pub chosen: Cell<Option<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fit {
        const NAME: &'static str = "QVirtFit";
        type Type = super::Fit;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Fit {
        fn dispose(&self) {
            for row in self.rows.get().into_iter().flatten() {
                row.unparent();
            }
        }
    }

    impl WidgetImpl for Fit {
        /// As narrow as the narrow row, as wide by nature as the wide one; as high as the
        /// higher of them.
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let [wide, narrow] = self.rows();
            let (wide_minimum, wide_natural, _, _) = wide.measure(orientation, -1);
            let (narrow_minimum, narrow_natural, _, _) = narrow.measure(orientation, -1);
            if orientation == gtk::Orientation::Horizontal {
                (narrow_minimum, wide_natural.max(narrow_minimum), -1, -1)
            } else {
                (wide_minimum.max(narrow_minimum), wide_natural.max(narrow_natural), -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let rows = self.rows();
            let (wide_minimum, _, _, _) = rows[0].measure(gtk::Orientation::Horizontal, -1);
            let chosen = usize::from(width < wide_minimum);
            if self.chosen.replace(Some(chosen)) != Some(chosen) {
                // The other row is neither drawn nor allocated nor read out, as a stack's
                // hidden page.
                for (index, row) in rows.iter().enumerate() {
                    row.set_child_visible(index == chosen);
                    row.update_state(&[accessible::State::Hidden(index != chosen)]);
                }
            }
            rows[chosen].allocate(width, height, baseline, None);
        }
    }

    impl Fit {
        fn rows(&self) -> &[gtk::Widget; 2] {
            self.rows.get().expect("a strip is made with its rows")
        }
    }
}

glib::wrapper! {
    /// `wide` while the width given is at least its minimum, `narrow` when it is not.
    pub struct Fit(ObjectSubclass<imp::Fit>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Fit {
    pub fn new(wide: &impl IsA<gtk::Widget>, narrow: &impl IsA<gtk::Widget>) -> Self {
        let fit: Self = glib::Object::new();
        let rows = [wide.clone().upcast::<gtk::Widget>(), narrow.clone().upcast()];
        for row in &rows {
            row.set_parent(&fit);
        }
        fit.imp().rows.set(rows).expect("a new strip has no rows yet");
        fit
    }
}
