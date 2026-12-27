// SPDX-License-Identifier: GPL-3.0-only

//! The compositor's own shortcuts, Alt+Tab, Alt with a click and Win among them: they are the
//! guest's while the embedded screen has the keyboard, and the host's again after it.

use cosmic::app::Task;
use cosmic::iced::platform_specific::shell::wayland::commands::keyboard_shortcuts_inhibit::inhibit_shortcuts;

/// Where the shortcuts are, as far as the window knows. Each change says what to ask the
/// compositor for, if for anything: `true` for them, `false` to have them back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shortcuts {
    #[default]
    Host,
    /// Asked for, perhaps too early. The toolkit asks for the surface that has the keyboard focus,
    /// as it knows it then, and its answer does not name the surface: the click that takes the
    /// keyboard may be the one that gives the window the focus, and the request made at it is
    /// another window's of the program or nobody's.
    Asked,
    /// Asked for with the focus surely here, or taken back. One who takes the shortcuts from the
    /// guest, as a compositor lets its user, is not asked again until the keyboard is taken anew.
    Settled,
}

impl Shortcuts {
    /// The shortcuts go with the keyboard: `captured` tells whether the guest has it.
    pub(crate) fn follow(&mut self, captured: bool) -> Option<bool> {
        let (next, ask) = match (*self, captured) {
            (Self::Host, true) => (Self::Asked, true),
            (Self::Asked | Self::Settled, false) => (Self::Host, false),
            _ => return None,
        };
        *self = next;
        Some(ask)
    }

    /// The window got the focus. Asked for before that, the shortcuts are of another surface or
    /// of none.
    pub(crate) fn focused(&mut self) -> Option<bool> {
        (*self != Self::Host).then(|| {
            *self = Self::Asked;
            true
        })
    }

    /// The window got a key, so it has the focus now: once more, whatever the answer was.
    pub(crate) fn key(&mut self) -> Option<bool> {
        (*self == Self::Asked).then(|| {
            *self = Self::Settled;
            true
        })
    }

    /// The compositor took the shortcuts back.
    pub(crate) fn taken_back(&mut self) {
        if *self == Self::Asked {
            *self = Self::Settled;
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
    use super::Shortcuts;

    #[test]
    fn the_shortcuts_go_with_the_keyboard() {
        let mut shortcuts = Shortcuts::default();
        assert_eq!(shortcuts.follow(false), None);
        assert_eq!(shortcuts.follow(true), Some(true));
        assert_eq!(shortcuts.follow(true), None);
        assert_eq!(shortcuts.follow(false), Some(false));
        // The keys and the focus of a window without the grab.
        assert_eq!((shortcuts.key(), shortcuts.focused(), shortcuts.follow(false)), (None, None, None));
        assert_eq!(shortcuts.follow(true), Some(true));
    }

    #[test]
    fn a_request_before_the_focus_is_made_again() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.follow(true);
        assert_eq!(shortcuts.focused(), Some(true));
        // Once more with the first key, and no more after it.
        assert_eq!((shortcuts.key(), shortcuts.key(), shortcuts.follow(true)), (Some(true), None, None));
        assert_eq!(shortcuts.follow(false), Some(false));
    }

    #[test]
    fn shortcuts_taken_back_are_left_alone() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.follow(true);
        shortcuts.taken_back();
        assert_eq!((shortcuts.key(), shortcuts.follow(true)), (None, None));
        // The next click on the screen after the keyboard was given back.
        assert_eq!((shortcuts.follow(false), shortcuts.follow(true)), (Some(false), Some(true)));
        // Told late, with the keyboard at the host already.
        shortcuts.follow(false);
        shortcuts.taken_back();
        assert_eq!(shortcuts, Shortcuts::Host);
    }
}
