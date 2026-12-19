//! Two layouts of one strip, the wide one while it fits: the strip under the title has its
//! buttons named when the window is wide enough and bare icons, their names in tooltips, when it
//! is not, so that no button runs past the window's edge.

use std::cell::Cell;

use cosmic::Element;
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector};

/// `wide` where it fits in the width given, `narrow` where it does not. Both are rows of the full
/// width; the wide one fits while its own width, every child at its natural width and its Fill
/// children at none, is no more than the width given.
pub(crate) struct Fit<'a, Message> {
    rows: [Element<'a, Message>; 2],
}

impl<'a, Message> Fit<'a, Message> {
    pub(crate) fn new(wide: impl Into<Element<'a, Message>>, narrow: impl Into<Element<'a, Message>>) -> Self {
        Self { rows: [wide.into(), narrow.into()] }
    }
}

/// Which of the two rows the last layout took: 0 the wide one, 1 the narrow one.
struct Chosen(Cell<usize>);

impl<Message> Fit<'_, Message> {
    fn chosen(tree: &Tree) -> usize {
        tree.state.downcast_ref::<Chosen>().0.get()
    }
}

impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for Fit<'_, Message> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Chosen>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Chosen(Cell::new(0)))
    }

    fn children(&self) -> Vec<Tree> {
        self.rows.iter().map(Tree::new).collect()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.rows);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        // A row short of room squeezes its last children rather than letting them run past its
        // end, so the wide row is first measured shrunk and without an end: each child at its
        // natural width, a Fill one at none.
        let natural = layout::Limits::with_compression(
            Size::ZERO,
            Size::new(f32::INFINITY, limits.max().height),
            Size::new(true, false),
        );
        let wanted = self.rows[0].as_widget_mut().layout(&mut tree.children[0], renderer, &natural).size().width;
        let index = usize::from(wanted > limits.max().width + 0.5);
        let node = self.rows[index].as_widget_mut().layout(&mut tree.children[index], renderer, limits);
        tree.state.downcast_ref::<Chosen>().0.set(index);
        layout::Node::with_children(node.size(), vec![node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        let index = Self::chosen(tree);
        let row = row(layout);
        self.rows[index].as_widget_mut().operate(&mut tree.children[index], row, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let index = Self::chosen(tree);
        let row = row(layout);
        self.rows[index]
            .as_widget_mut()
            .update(&mut tree.children[index], event, row, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        let index = Self::chosen(tree);
        let row = row(layout);
        self.rows[index].as_widget().mouse_interaction(&tree.children[index], row, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut cosmic::Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let index = Self::chosen(tree);
        let row = row(layout);
        self.rows[index].as_widget().draw(&tree.children[index], renderer, theme, style, row, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        let index = Self::chosen(tree);
        let row = row(layout);
        self.rows[index]
            .as_widget_mut()
            .overlay(&mut tree.children[index], row, renderer, viewport, translation)
    }
}

/// The row laid out under the strip's own node, at the strip's offset.
fn row(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("the strip lays out one row")
        .with_virtual_offset(layout.virtual_offset())
}

impl<'a, Message: 'a> From<Fit<'a, Message>> for Element<'a, Message> {
    fn from(fit: Fit<'a, Message>) -> Self {
        Element::new(fit)
    }
}
