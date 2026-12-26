// SPDX-License-Identifier: GPL-3.0-only

//! The keys pressed while a menu of a guest's screen is open. The toolkit's menus know Escape
//! alone and say nothing of the rest, a context menu not even of Escape, so the event's status
//! does not tell which keys are not the guest's.

use cosmic::Element;
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use cosmic::iced::keyboard::{self, key};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector};

/// `menu`, a menu bar or a widget with a context menu, that sends `pressed` for every key pressed
/// while it is open. The message comes before the one a subscription makes of the same event: the
/// widgets' messages are handled before the event goes to the subscriptions' streams.
pub(crate) struct MenuKeys<'a, Message> {
    menu: Element<'a, Message>,
    may_be_open: bool,
    pressed: Box<dyn Fn(key::Physical) -> Message + 'a>,
}

impl<'a, Message> MenuKeys<'a, Message> {
    /// An open menu is seen by its overlay. `may_be_open` is false while an overlay is no menu:
    /// the tooltip of what has a closed context menu.
    pub(crate) fn new(
        menu: impl Into<Element<'a, Message>>,
        may_be_open: bool,
        pressed: impl Fn(key::Physical) -> Message + 'a,
    ) -> Self {
        Self { menu: menu.into(), may_be_open, pressed: Box::new(pressed) }
    }
}

/// The menu's own tree and layout are used as they are: this widget has neither.
impl<Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for MenuKeys<'_, Message> {
    fn size(&self) -> Size<Length> {
        self.menu.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.menu.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        self.menu.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.menu.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.menu.as_widget().children()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.menu.as_widget_mut().diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        self.menu.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &cosmic::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.menu.as_widget_mut().operate(tree, layout, renderer, operation);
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
        // Asked before the menu hears the key: Escape closes it.
        if let Event::Keyboard(keyboard::Event::KeyPressed { physical_key, .. }) = event
            && self.may_be_open
            && self.menu.as_widget_mut().overlay(tree, layout, renderer, viewport, Vector::ZERO).is_some()
        {
            shell.publish((self.pressed)(*physical_key));
        }
        self.menu
            .as_widget_mut()
            .update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        self.menu.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.menu.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &cosmic::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, cosmic::Renderer>> {
        self.menu.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<MenuKeys<'a, Message>> for Element<'a, Message> {
    fn from(keys: MenuKeys<'a, Message>) -> Self {
        Element::new(keys)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use cosmic::iced::core::renderer::Headless;
    use cosmic::iced::keyboard::{self, key};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::{Event, Font, Pixels, Point, Size, futures, mouse};
    use cosmic::widget::{self, menu};
    use cosmic::Element;

    use super::MenuKeys;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Message {
        Root,
        Item,
        Light(bool),
        Key(key::Physical),
    }

    impl menu::Action for Message {
        type Message = Self;

        fn message(&self) -> Self {
            *self
        }
    }

    /// A menu bar with a folder in its menu, and under it a light with a tooltip and a context
    /// menu, drawn by nothing.
    struct Screen {
        renderer: cosmic::Renderer,
        cache: Option<Cache>,
        cursor: Point,
        light_menu: bool,
    }

    const BAR: Point = Point::new(10.0, 10.0);
    const LIGHT: Point = Point::new(10.0, 210.0);
    const ASIDE: Point = Point::new(700.0, 500.0);

    impl Screen {
        fn new() -> Self {
            let renderer = <cosmic::Renderer as Headless>::new(Font::default(), Pixels(14.0), Some("tiny-skia"));
            Self {
                renderer: futures::executor::block_on(renderer).expect("the software renderer"),
                cache: Some(Cache::new()),
                cursor: ASIDE,
                light_menu: false,
            }
        }

        fn view(&self) -> Element<'static, Message> {
            let items = || {
                let folder = menu::Item::Folder("Folder", vec![menu::Item::Button("Inner", None, Message::Item)]);
                menu::items(&HashMap::new(), vec![menu::Item::Button("Item", None, Message::Item), folder])
            };
            let title = menu::root("Menu").on_press(Message::Root);
            let bar = menu::bar(vec![menu::Tree::with_children(Element::from(title), items())]);
            let light = widget::tooltip(
                widget::container(widget::text("Light")).width(40).height(40),
                widget::text("Name"),
                widget::tooltip::Position::Top,
            );
            let light = widget::context_menu(light, Some(items()))
                .on_open(Message::Light(true))
                .on_close(Message::Light(false));
            widget::column::with_children(vec![
                widget::container(MenuKeys::new(bar, true, Message::Key)).height(200).into(),
                MenuKeys::new(light, self.light_menu, Message::Key).into(),
            ])
            .into()
        }

        /// The messages of `event`, each handled as the window does.
        fn send(&mut self, event: Event) -> Vec<Message> {
            let mut messages = Vec::new();
            let cache = self.cache.take().expect("put back after every event");
            let mut ui = UserInterface::build(self.view(), Size::new(800.0, 600.0), cache, &mut self.renderer);
            let _ = ui.update(
                &[event],
                mouse::Cursor::Available(self.cursor),
                &mut self.renderer,
                &mut cosmic::iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.cache = Some(ui.into_cache());
            for message in &messages {
                if let Message::Light(open) = message {
                    self.light_menu = *open;
                }
            }
            messages
        }

        fn point(&mut self, at: Point) {
            self.cursor = at;
            self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }));
        }

        fn click(&mut self, button: mouse::Button) {
            self.send(Event::Mouse(mouse::Event::ButtonPressed(button)));
            self.send(Event::Mouse(mouse::Event::ButtonReleased(button)));
        }

        /// Whether `code` pressed now is a menu's.
        fn taken(&mut self, code: key::Code, named: key::Named) -> bool {
            let key = keyboard::Key::Named(named);
            let messages = self.send(Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: key::Physical::Code(code),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: None,
                repeat: false,
            }));
            messages.contains(&Message::Key(key::Physical::Code(code)))
        }

        fn enter(&mut self) -> bool {
            self.taken(key::Code::Enter, key::Named::Enter)
        }

        fn escape(&mut self) -> bool {
            self.taken(key::Code::Escape, key::Named::Escape)
        }
    }

    #[test]
    fn every_key_is_the_open_menu_s() {
        let mut screen = Screen::new();
        assert!(!screen.enter() && !screen.escape());
        screen.point(BAR);
        assert!(!screen.enter(), "over the bar, the menu closed");
        screen.click(mouse::Button::Left);
        assert!(screen.enter());
        assert!(screen.taken(key::Code::ArrowDown, key::Named::ArrowDown));
        assert!(screen.escape(), "the key that closes the menu");
        assert!(!screen.escape() && !screen.enter(), "the menu is closed");
    }

    #[test]
    fn a_light_s_tooltip_is_no_menu() {
        let mut screen = Screen::new();
        screen.point(LIGHT);
        assert!(!screen.enter() && !screen.escape(), "the tooltip alone");
        screen.click(mouse::Button::Right);
        assert!(screen.light_menu);
        assert!(screen.enter());
        assert!(screen.escape());
        assert!(!screen.light_menu);
        assert!(!screen.escape() && !screen.enter(), "the menu is closed");
        screen.click(mouse::Button::Right);
        screen.point(ASIDE);
        screen.click(mouse::Button::Left);
        assert!(!screen.enter(), "closed by a click elsewhere");
    }
}
