// SPDX-License-Identifier: GPL-3.0-only

//! A line of the Overview's load, as in the WMDE window: the name, the graph and the value side
//! by side where the column has the room, and in a narrower one the name and the value over a
//! graph as wide as the column.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::graph::Graph;

/// The width from which on all three stand in one line: it leaves the graph 56.
const ONE_LINE_WIDTH: i32 = 370;
/// The name's and the value's columns in one line. The longest disk rates are 205 wide in the
/// WMDE desktop's font, Noto Sans of 12 px.
const NAME_WIDTH: i32 = 72;
const VALUE_WIDTH: i32 = 210;
/// Between the three in one line.
const SPACING: i32 = 16;
/// Between the name and the value over the graph, at least.
const WORDS_SPACING: i32 = 8;
/// Between the words and the graph under them.
const GRAPH_SPACING: i32 = 4;

mod imp {
    use std::cell::OnceCell;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    use super::{GRAPH_SPACING, NAME_WIDTH, ONE_LINE_WIDTH, SPACING, VALUE_WIDTH, WORDS_SPACING};
    use crate::graph::HEIGHT;

    pub struct Children {
        pub name: gtk::Label,
        pub graph: gtk::DrawingArea,
        /// The value beside the graph, which wraps.
        pub beside: gtk::Label,
        /// The value over the graph, which does not. One of the two is shown.
        pub over: gtk::Label,
    }

    #[derive(Default)]
    pub struct LoadLine {
        pub children: OnceCell<Children>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LoadLine {
        const NAME: &'static str = "QVirtLoadLine";
        type Type = super::LoadLine;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for LoadLine {
        fn dispose(&self) {
            if let Some(children) = self.children.get() {
                children.name.unparent();
                children.graph.unparent();
                children.beside.unparent();
                children.over.unparent();
            }
        }
    }

    impl WidgetImpl for LoadLine {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                let children = self.children();
                let minimum = minimum(&children.name, orientation, -1) + WORDS_SPACING + minimum(&children.over, orientation, -1);
                return (minimum, minimum.max(ONE_LINE_WIDTH), -1, -1);
            }
            // With no width given, the height at the narrowest, which is the larger one.
            let height = if for_size >= ONE_LINE_WIDTH {
                self.line_height()
            } else {
                self.words_height() + GRAPH_SPACING + HEIGHT
            };
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let children = self.children();
            let one_line = width >= ONE_LINE_WIDTH;
            children.beside.set_child_visible(one_line);
            children.over.set_child_visible(!one_line);
            if one_line {
                let name_width = self.name_width();
                let value_width = self.value_width();
                let graph_width = width - name_width - value_width - 2 * SPACING;
                place(&children.name, (0, 0), (name_width, height));
                place(&children.graph, (name_width + SPACING, (height - HEIGHT) / 2), (graph_width, HEIGHT));
                place(&children.beside, (width - value_width, 0), (value_width, height));
            } else {
                let name_width = minimum(&children.name, gtk::Orientation::Horizontal, -1);
                let name_height = minimum(&children.name, gtk::Orientation::Vertical, -1);
                let value_width = minimum(&children.over, gtk::Orientation::Horizontal, -1);
                let value_height = minimum(&children.over, gtk::Orientation::Vertical, -1);
                place(&children.name, (0, 0), (name_width, name_height));
                place(&children.over, (width - value_width, 0), (value_width, value_height));
                place(&children.graph, (0, self.words_height() + GRAPH_SPACING), (width, HEIGHT));
            }
        }
    }

    impl LoadLine {
        pub fn children(&self) -> &Children {
            self.children.get().expect("a load line is made with its children")
        }

        fn name_width(&self) -> i32 {
            minimum(&self.children().name, gtk::Orientation::Horizontal, -1).max(NAME_WIDTH)
        }

        fn value_width(&self) -> i32 {
            minimum(&self.children().beside, gtk::Orientation::Horizontal, -1).max(VALUE_WIDTH)
        }

        /// The height of the three side by side.
        fn line_height(&self) -> i32 {
            let children = self.children();
            minimum(&children.name, gtk::Orientation::Vertical, -1)
                .max(minimum(&children.beside, gtk::Orientation::Vertical, self.value_width()))
                .max(HEIGHT)
        }

        /// The height of the name and the value over the graph.
        fn words_height(&self) -> i32 {
            let children = self.children();
            minimum(&children.name, gtk::Orientation::Vertical, -1).max(minimum(&children.over, gtk::Orientation::Vertical, -1))
        }
    }

    fn minimum(child: &impl IsA<gtk::Widget>, orientation: gtk::Orientation, for_size: i32) -> i32 {
        child.measure(orientation, for_size).0
    }

    fn place(child: &impl IsA<gtk::Widget>, at: (i32, i32), size: (i32, i32)) {
        // reason: widget sizes in logical pixels.
        #[allow(clippy::cast_precision_loss)]
        let at = graphene::Point::new(at.0 as f32, at.1 as f32);
        child.allocate(size.0, size.1, -1, Some(gsk::Transform::new().translate(&at)));
    }
}

glib::wrapper! {
    /// `name`, `graph` and the value of [`LoadLine::set_value`].
    pub struct LoadLine(ObjectSubclass<imp::LoadLine>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl LoadLine {
    pub fn new(name: &str, graph: &Graph) -> Self {
        let line: Self = glib::Object::new();
        let value = |wrap| gtk::Label::builder().xalign(1.0).justify(gtk::Justification::Right).wrap(wrap).build();
        let children = imp::Children {
            name: gtk::Label::builder().label(name).xalign(0.0).build(),
            graph: graph.area.clone(),
            beside: value(true),
            over: value(false),
        };
        children.name.set_parent(&line);
        children.graph.set_parent(&line);
        children.beside.set_parent(&line);
        children.over.set_parent(&line);
        assert!(line.imp().children.set(children).is_ok(), "a new load line has no children yet");
        line
    }

    /// The value as it stands beside the graph and as it stands over it, where none of its lines
    /// wraps. An empty line is as high as one with words.
    pub fn set_value(&self, beside: &str, over: &str) {
        let children = self.imp().children();
        children.beside.set_text(beside);
        children.over.set_text(over);
    }
}
