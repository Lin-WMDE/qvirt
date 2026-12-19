//! A box of a fixed aspect ratio: as wide as it is given, and as high as the ratio makes it,
//! within the height it is given. The Overview's screen keeps 16:9 in it while its column
//! narrows with the window.

use cosmic::Element;
use cosmic::iced::advanced::widget::{Operation, Tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector};

pub(crate) struct Ratio<'a, Message> {
    content: Element<'a, Message>,
    /// Width over height.
    ratio: f32,
}

impl<'a, Message> Ratio<'a, Message> {
    pub(crate) fn new(content: impl Into<Element<'a, Message>>, ratio: f32) -> Self {
        Self { content: content.into(), ratio }
    }
}

impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for Ratio<'_, Message> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        let max = limits.max();
        let height = (max.width / self.ratio).min(max.height);
        let size = Size::new(height * self.ratio, height);
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &layout::Limits::new(size, size));
        layout::Node::with_children(size, vec![node])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], content(layout), renderer, operation);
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            content(layout),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], content(layout), cursor, viewport, renderer)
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
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, content(layout), cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(&mut tree.children[0], content(layout), renderer, viewport, translation)
    }
}

/// The content laid out in the box, at the box's offset.
fn content(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("the box lays out its content")
        .with_virtual_offset(layout.virtual_offset())
}

impl<'a, Message: 'a> From<Ratio<'a, Message>> for Element<'a, Message> {
    fn from(ratio: Ratio<'a, Message>) -> Self {
        Element::new(ratio)
    }
}
