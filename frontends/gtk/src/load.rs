// SPDX-License-Identifier: GPL-3.0-only

//! A line of the Overview's load, as in the WMDE window: the name, the graph and the value side
//! by side where the column has the room, and in a narrower one the name and the value over a
//! graph as wide as the column.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use qvirt_ui::{fl, units};

use crate::graph::Graph;

/// The name's and the value's columns in one line at least, as the WMDE window has them: they
/// hold the longest name and the longest disk rates in that desktop's font, Noto Sans of 12 px.
/// A larger font widens them to its own longest.
const NAME_WIDTH: i32 = 72;
const VALUE_WIDTH: i32 = 210;
/// The graph's width in one line at least: a column with less room takes the graph under the
/// words. In the WMDE desktop's font that is a column under 370.
const GRAPH_WIDTH: i32 = 56;
/// The rate that takes the most room, 99.9 MB/s: from 100 on the tenths are gone.
const LONGEST_RATE: f64 = 99.9 * 1024.0 * 1024.0;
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

    use super::{GRAPH_SPACING, GRAPH_WIDTH, NAME_WIDTH, SPACING, VALUE_WIDTH, WORDS_SPACING};
    use crate::graph::HEIGHT;

    pub struct Children {
        pub name: gtk::Label,
        pub graph: gtk::DrawingArea,
        /// The value beside the graph and the one over it, of which one is shown.
        pub beside: gtk::Label,
        pub over: gtk::Label,
        /// The longest disk rates, a line for each digit, never shown: as wide as they get in the
        /// current font, which GTK measures anew when the font changes.
        pub longest: gtk::Label,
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
                children.longest.unparent();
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
                return (minimum, minimum.max(self.one_line_width()), -1, -1);
            }
            // With no width given, the height at the narrowest, which is the larger one.
            let height = if for_size >= self.one_line_width() {
                self.line_height()
            } else {
                self.words_height() + GRAPH_SPACING + HEIGHT
            };
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let children = self.children();
            let one_line = width >= self.one_line_width();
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
            let children = self.children();
            minimum(&children.longest, gtk::Orientation::Horizontal, -1)
                .max(minimum(&children.beside, gtk::Orientation::Horizontal, -1))
                .max(VALUE_WIDTH)
        }

        /// The width from which on all three stand in one line.
        fn one_line_width(&self) -> i32 {
            self.name_width() + self.value_width() + 2 * SPACING + GRAPH_WIDTH
        }

        /// The height of the three side by side.
        fn line_height(&self) -> i32 {
            let children = self.children();
            minimum(&children.name, gtk::Orientation::Vertical, -1)
                .max(minimum(&children.beside, gtk::Orientation::Vertical, -1))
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
    /// `names` makes the names of the lines that stand together equally wide, so that their graphs
    /// start at one place and go under the words at one width.
    pub fn new(name: &str, graph: &Graph, names: &gtk::SizeGroup) -> Self {
        let line: Self = glib::Object::new();
        let value = || gtk::Label::builder().xalign(1.0).justify(gtk::Justification::Right).build();
        let longest = units::rate(LONGEST_RATE);
        let longest = fl!("disk-rates", read = longest.as_str(), write = longest.as_str());
        // In many fonts the digits differ in width, and the nine is not the widest.
        let longest: Vec<String> = (0..=9).map(|digit| longest.replace('9', &digit.to_string())).collect();
        let children = imp::Children {
            name: gtk::Label::builder().label(name).xalign(0.0).build(),
            graph: graph.area.clone(),
            beside: value(),
            over: value(),
            longest: gtk::Label::builder()
                .label(longest.join("\n"))
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        };
        names.add_widget(&children.name);
        children.name.set_parent(&line);
        children.graph.set_parent(&line);
        children.beside.set_parent(&line);
        children.over.set_parent(&line);
        children.longest.set_parent(&line);
        children.longest.set_child_visible(false);
        assert!(line.imp().children.set(children).is_ok(), "a new load line has no children yet");
        line
    }

    /// The value as it stands beside the graph and as it stands over it, in lines that never wrap.
    /// An empty line is as high as one with words.
    pub fn set_value(&self, beside: &str, over: &str) {
        let children = self.imp().children();
        children.beside.set_text(beside);
        children.over.set_text(over);
    }
}
