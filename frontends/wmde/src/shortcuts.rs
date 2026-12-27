// SPDX-License-Identifier: GPL-3.0-only

//! The compositor's own shortcuts, Alt+Tab, Alt with a click and Win among them: they are the
//! guest's while a screen has the keyboard, and the host's again after it.

use cosmic::app::Task;
use cosmic::iced::keyboard::key;
use cosmic::iced::platform_specific::shell::wayland::commands::keyboard_shortcuts_inhibit::inhibit_shortcuts;

use crate::view::Target;

/// Where the shortcuts are, as far as the program knows: at one screen or at the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Host,
    /// Asked for, perhaps too early, or put off. The toolkit asks for the surface that has the
    /// keyboard focus, as it knows it then, and its answer does not name the surface: the keyboard
    /// is taken with the focus or by the click that brings it, and the request made at that may be
    /// another window's of the program or nobody's.
    Asked(Target),
    /// Asked for with the focus surely here, or taken back. One who takes the shortcuts from the
    /// guest, as a compositor lets its user, is not asked again until the keyboard is taken anew.
    Settled(Target),
}

/// The shortcuts on their way to a screen and back. Each change says what to ask the compositor
/// for, if for anything: `true` for them, `false` to have them back.
///
/// They are not asked for while Alt or Win is down: Alt+Tab may give the focus to every window it
/// passes, and the round would end at the first screen's.
#[derive(Debug, Default)]
pub(crate) struct Shortcuts {
    at: At,
    /// Alt or Win is down. Not known from the focus to the modifiers the toolkit tells after it.
    held: Option<bool>,
}

impl Shortcuts {
    /// The shortcuts go with the keyboard, to the screen that has it now. A request drops the one
    /// before it: the program has one at a time.
    pub(crate) fn follow(&mut self, keyboard: Option<Target>) -> Option<bool> {
        let before = match self.at {
            At::Host => None,
            At::Asked(screen) | At::Settled(screen) => Some(screen),
        };
        if before == keyboard {
            return None;
        }
        self.at = keyboard.map_or(At::Host, At::Asked);
        if keyboard.is_some() && self.held == Some(false) {
            return Some(true);
        }
        before.map(|_| false)
    }

    /// A window got the focus. What was asked for before that is of another surface or of none.
    pub(crate) fn focused(&mut self) {
        self.held = None;
        if let At::Settled(screen) = self.at {
            self.at = At::Asked(screen);
        }
    }

    /// The modifiers changed; `held` tells of Alt and Win. The first word after the focus is what
    /// was down as it came, and a word that they are up is not always of their release: the
    /// toolkit gives it to a window that loses the focus too.
    pub(crate) fn modifiers(&mut self, held: bool) -> Option<bool> {
        let first = self.held.replace(held).is_none();
        (first && !held && matches!(self.at, At::Asked(_))).then_some(true)
    }

    /// The window got a key, so it has the focus now: once more, whatever the answer was. With Alt
    /// or Win down since before the focus it is the release of that one, heard before the change of
    /// the modifiers.
    pub(crate) fn key(&mut self, physical: key::Physical, pressed: bool) -> Option<bool> {
        let At::Asked(screen) = self.at else {
            return None;
        };
        if self.held == Some(true) && (pressed || !is_holder(physical)) {
            return None;
        }
        self.at = At::Settled(screen);
        Some(true)
    }

    /// The compositor took the shortcuts back.
    pub(crate) fn taken_back(&mut self) {
        if let At::Asked(screen) = self.at {
            self.at = At::Settled(screen);
        }
    }
}

/// Alt and Win, which the desktop's shortcuts are held by.
fn is_holder(physical: key::Physical) -> bool {
    use key::Code::{AltLeft, AltRight, SuperLeft, SuperRight};
    matches!(physical, key::Physical::Code(AltLeft | AltRight | SuperLeft | SuperRight))
}

/// The request to the compositor. One that does not know it keeps its shortcuts, and the guest
/// gets every other key.
pub(crate) fn request<M: Send + 'static>(ask: Option<bool>) -> Task<M> {
    ask.map_or_else(Task::none, |ask| inhibit_shortcuts(ask).discard())
}

#[cfg(test)]
mod tests {
    use cosmic::iced::keyboard::key::{Code, Physical};
    use cosmic::iced::window;

    use super::Shortcuts;
    use crate::view::Target;

    const HERE: Option<Target> = Some(Target::Embedded);
    const LETTER: Physical = Physical::Code(Code::KeyA);
    const ALT: Physical = Physical::Code(Code::AltLeft);

    /// The shortcuts of a program whose window has the focus, with nothing held.
    fn in_focus() -> Shortcuts {
        let mut shortcuts = Shortcuts::default();
        shortcuts.focused();
        assert_eq!(shortcuts.modifiers(false), None);
        shortcuts
    }

    #[test]
    fn the_shortcuts_go_with_the_keyboard() {
        let mut shortcuts = in_focus();
        assert_eq!(shortcuts.follow(None), None);
        assert_eq!(shortcuts.follow(HERE), Some(true));
        assert_eq!(shortcuts.follow(HERE), None);
        assert_eq!(shortcuts.follow(None), Some(false));
        // The keys and the modifiers of a window without the keyboard.
        assert_eq!((shortcuts.key(LETTER, true), shortcuts.modifiers(false), shortcuts.follow(None)), (None, None, None));
        assert_eq!(shortcuts.follow(HERE), Some(true));
    }

    #[test]
    fn the_shortcuts_go_from_one_screen_to_another() {
        let (one, other) = (Some(Target::Window(window::Id::unique())), Some(Target::Window(window::Id::unique())));
        let mut shortcuts = in_focus();
        shortcuts.follow(HERE);
        shortcuts.key(LETTER, true);
        for screen in [one, other, HERE] {
            assert_eq!((shortcuts.follow(screen), shortcuts.follow(screen)), (Some(true), None));
            assert_eq!((shortcuts.key(LETTER, true), shortcuts.key(LETTER, false)), (Some(true), None));
        }
        assert_eq!(shortcuts.follow(None), Some(false));
    }

    #[test]
    fn a_request_before_the_focus_is_made_again() {
        let mut shortcuts = in_focus();
        shortcuts.follow(HERE);
        shortcuts.focused();
        assert_eq!((shortcuts.follow(HERE), shortcuts.modifiers(false)), (None, Some(true)));
        assert_eq!((shortcuts.key(LETTER, true), shortcuts.key(LETTER, false)), (Some(true), None));
        // Without a word of the modifiers the first key is enough.
        shortcuts.focused();
        assert_eq!(shortcuts.key(LETTER, true), Some(true));
    }

    #[test]
    fn alt_tab_passes_a_screen_by() {
        let (one, other) = (Some(Target::Window(window::Id::unique())), Some(Target::Window(window::Id::unique())));
        let mut shortcuts = in_focus();
        for screen in [one, other] {
            shortcuts.focused();
            assert_eq!((shortcuts.follow(screen), shortcuts.modifiers(true)), (None, None));
            assert_eq!((shortcuts.key(LETTER, true), shortcuts.key(LETTER, false)), (None, None));
            // The window loses the focus with Alt still down.
            assert_eq!((shortcuts.modifiers(false), shortcuts.follow(None)), (None, Some(false)));
        }
        // Alt let go of in the window: asked for without another key.
        shortcuts.focused();
        assert_eq!((shortcuts.follow(one), shortcuts.modifiers(true)), (None, None));
        assert_eq!((shortcuts.key(ALT, false), shortcuts.modifiers(false)), (Some(true), None));
        // Pressed by the guest's user it changes nothing.
        assert_eq!((shortcuts.key(ALT, true), shortcuts.modifiers(true), shortcuts.follow(one)), (None, None, None));
    }

    #[test]
    fn shortcuts_taken_back_are_left_alone() {
        let mut shortcuts = in_focus();
        shortcuts.follow(HERE);
        shortcuts.taken_back();
        assert_eq!((shortcuts.key(LETTER, true), shortcuts.follow(HERE)), (None, None));
        // The next click on the screen after the keyboard was given back.
        assert_eq!((shortcuts.follow(None), shortcuts.follow(HERE)), (Some(false), Some(true)));
        // Told late, with the keyboard at the host already.
        shortcuts.follow(None);
        shortcuts.taken_back();
        assert_eq!((shortcuts.key(LETTER, true), shortcuts.follow(None)), (None, None));
    }
}
