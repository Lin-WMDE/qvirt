// SPDX-License-Identifier: GPL-3.0-only

//! Whose a key pressed at a guest's screen is: the guest's, or an open menu's.

use std::collections::HashSet;

/// The keys pressed at a screen and not yet released, by their QEMU numbers. A key belongs from
/// its press to its release to the one that was typed at when it went down: the guest gets no
/// release without a press, and is left with no key held down.
#[derive(Debug, Default)]
pub struct Keys {
    guest: HashSet<u32>,
    menu: HashSet<u32>,
}

impl Keys {
    /// `key` goes down, or repeats, while a menu is open. One the guest already holds stays the
    /// guest's.
    pub fn at_menu(&mut self, key: u32) {
        if !self.guest.contains(&key) {
            self.menu.insert(key);
        }
    }

    /// `key` goes down, or repeats: whether the guest is to get it. For a key pressed while a menu
    /// is open [`Keys::at_menu`] comes first; what it repeats once it has closed the menu is not
    /// the guest's either.
    pub fn press(&mut self, key: u32) -> bool {
        if self.menu.contains(&key) {
            return false;
        }
        self.guest.insert(key);
        true
    }

    /// `key` comes up: whether the guest is to get it.
    pub fn release(&mut self, key: u32) -> bool {
        self.menu.remove(&key);
        self.guest.remove(&key)
    }

    /// The keyboard leaves the screen: the keys the guest is to let go of, for what is released
    /// elsewhere is not heard here.
    pub fn leave(&mut self) -> Vec<u32> {
        self.menu.clear();
        self.guest.drain().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;

    const ESCAPE: u32 = 1;
    const ENTER: u32 = 28;

    #[test]
    fn a_key_pressed_at_a_menu_never_reaches_the_guest() {
        let mut keys = Keys::default();
        keys.at_menu(ESCAPE);
        assert!(!keys.press(ESCAPE));
        // The menu is closed by now, the key still down and repeating.
        assert!(!keys.press(ESCAPE));
        assert!(!keys.release(ESCAPE));
        // Pressed anew with no menu it is the guest's.
        assert!(keys.press(ESCAPE));
        assert!(keys.release(ESCAPE));
    }

    #[test]
    fn a_key_the_guest_holds_comes_up_under_a_menu() {
        let mut keys = Keys::default();
        assert!(keys.press(ENTER));
        keys.at_menu(ENTER);
        assert!(keys.press(ENTER));
        assert!(keys.release(ENTER));
        keys.at_menu(ENTER);
        assert!(!keys.press(ENTER));
    }

    #[test]
    fn a_keyboard_that_leaves_lets_go_of_the_guest_s_keys_alone() {
        let mut keys = Keys::default();
        assert!(keys.press(ENTER));
        keys.at_menu(ESCAPE);
        assert_eq!(keys.leave(), [ENTER]);
        assert_eq!(keys.leave(), Vec::<u32>::new());
        assert!(!keys.release(ENTER));
        assert!(keys.press(ESCAPE));
    }
}
