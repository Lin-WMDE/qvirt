// SPDX-License-Identifier: GPL-3.0-only

//! The compositor's own shortcuts, Alt+Tab, Alt with a click and Win among them: they are the
//! guest's while a screen has the keyboard, and the host's again after it.

use cosmic::app::Task;
use cosmic::iced::platform_specific::shell::wayland::commands::keyboard_shortcuts_inhibit::inhibit_shortcuts;

use crate::view::Target;

/// Where the shortcuts are, as far as the program knows: at one screen or at the host. Each
/// change says what to ask the compositor for, if for anything: `true` for them, `false` to have
/// them back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shortcuts {
    #[default]
    Host,
    /// Asked for, perhaps too early. The toolkit asks for the surface that has the keyboard focus,
    /// as it knows it then, and its answer does not name the surface: the keyboard is taken with
    /// the focus or by the click that brings it, and the request made at that may be another
    /// window's of the program or nobody's.
    Asked(Target),
    /// Asked for with the focus surely here, or taken back. One who takes the shortcuts from the
    /// guest, as a compositor lets its user, is not asked again until the keyboard is taken anew.
    Settled(Target),
}

impl Shortcuts {
    /// The shortcuts go with the keyboard, to the screen that has it now. A request drops the one
    /// before it: the program has one at a time.
    pub(crate) fn follow(&mut self, keyboard: Option<Target>) -> Option<bool> {
        let held = match *self {
            Self::Host => None,
            Self::Asked(screen) | Self::Settled(screen) => Some(screen),
        };
        (held != keyboard).then(|| {
            *self = keyboard.map_or(Self::Host, Self::Asked);
            keyboard.is_some()
        })
    }

    /// The window got the focus. Asked for before that, the shortcuts are of another surface or
    /// of none.
    pub(crate) fn focused(&mut self) -> Option<bool> {
        let (Self::Asked(screen) | Self::Settled(screen)) = *self else {
            return None;
        };
        *self = Self::Asked(screen);
        Some(true)
    }

    /// The window got a key, so it has the focus now: once more, whatever the answer was.
    pub(crate) fn key(&mut self) -> Option<bool> {
        let Self::Asked(screen) = *self else {
            return None;
        };
        *self = Self::Settled(screen);
        Some(true)
    }

    /// The compositor took the shortcuts back.
    pub(crate) fn taken_back(&mut self) {
        if let Self::Asked(screen) = *self {
            *self = Self::Settled(screen);
        }
    }
}

/// The request to the compositor. One that does not know it keeps its shortcuts, and the guest
/// gets every other key.
pub(crate) fn request<M: Send + 'static>(ask: Option<bool>) -> Task<M> {
    ask.map_or_else(Task::none, |ask| inhibit_shortcuts(ask).discard())
}

#[cfg(test)]
mod tests {
    use cosmic::iced::window;

    use super::Shortcuts;
    use crate::view::Target;

    const HERE: Option<Target> = Some(Target::Embedded);

    #[test]
    fn the_shortcuts_go_with_the_keyboard() {
        let mut shortcuts = Shortcuts::default();
        assert_eq!(shortcuts.follow(None), None);
        assert_eq!(shortcuts.follow(HERE), Some(true));
        assert_eq!(shortcuts.follow(HERE), None);
        assert_eq!(shortcuts.follow(None), Some(false));
        // The keys and the focus of a window without the keyboard.
        assert_eq!((shortcuts.key(), shortcuts.focused(), shortcuts.follow(None)), (None, None, None));
        assert_eq!(shortcuts.follow(HERE), Some(true));
    }

    #[test]
    fn the_shortcuts_go_from_one_screen_to_another() {
        let (one, other) = (Some(Target::Window(window::Id::unique())), Some(Target::Window(window::Id::unique())));
        let mut shortcuts = Shortcuts::default();
        shortcuts.follow(HERE);
        shortcuts.key();
        for screen in [one, other, HERE] {
            assert_eq!((shortcuts.follow(screen), shortcuts.follow(screen)), (Some(true), None));
            // The focus the toolkit knew at that may be the window's before.
            assert_eq!((shortcuts.key(), shortcuts.key()), (Some(true), None));
        }
        assert_eq!(shortcuts.follow(None), Some(false));
    }

    #[test]
    fn a_request_before_the_focus_is_made_again() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.follow(HERE);
        assert_eq!(shortcuts.focused(), Some(true));
        // Once more with the first key, and no more after it.
        assert_eq!((shortcuts.key(), shortcuts.key(), shortcuts.follow(HERE)), (Some(true), None, None));
        assert_eq!(shortcuts.follow(None), Some(false));
    }

    #[test]
    fn shortcuts_taken_back_are_left_alone() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.follow(HERE);
        shortcuts.taken_back();
        assert_eq!((shortcuts.key(), shortcuts.follow(HERE)), (None, None));
        // The next click on the screen after the keyboard was given back.
        assert_eq!((shortcuts.follow(None), shortcuts.follow(HERE)), (Some(false), Some(true)));
        // Told late, with the keyboard at the host already.
        shortcuts.follow(None);
        shortcuts.taken_back();
        assert_eq!(shortcuts, Shortcuts::Host);
    }
}
