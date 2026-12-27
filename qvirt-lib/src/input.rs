// SPDX-License-Identifier: GPL-3.0-only

//! The mouse and the keyboard the daemon works a running machine with: the names of the mouse
//! buttons, how long a drag takes and what is held down ([`HeldInput`]). Keys are named as
//! [`crate::keymap::key`] takes them.

use std::fmt;

use serde::{Deserialize, Serialize};
use zbus::Type;

/// The mouse buttons, as `Click`, `Drag`, `Hold` and `Release` take them.
pub const BUTTONS: [&str; 3] = ["left", "middle", "right"];

/// How long the pointer of a drag is on its way unless there is a reason for another time, in
/// milliseconds: programs take it for a drag, and a person waits for it once.
pub const DRAG_MS: u32 = 500;

/// What `Hold` keeps down on a machine's keyboard and mouse: `(asas)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct HeldInput {
    /// The keys by their W3C code (`AltLeft`), in the order they went down.
    pub keys: Vec<String>,
    /// The mouse buttons, those of [`BUTTONS`].
    pub buttons: Vec<String>,
}

impl HeldInput {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons.is_empty()
    }
}

/// `AltLeft, left button`; nothing when nothing is held.
impl fmt::Display for HeldInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys = self.keys.iter().map(String::clone);
        let buttons = self.buttons.iter().map(|button| format!("{button} button"));
        f.write_str(&keys.chain(buttons).collect::<Vec<_>>().join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::HeldInput;

    #[test]
    fn what_is_held_reads_as_a_list() {
        let held = |keys: &[&str], buttons: &[&str]| HeldInput {
            keys: keys.iter().map(|&key| key.to_owned()).collect(),
            buttons: buttons.iter().map(|&button| button.to_owned()).collect(),
        };
        assert_eq!(held(&["ArrowLeft", "AltLeft"], &["left"]).to_string(), "ArrowLeft, AltLeft, left button");
        assert_eq!(held(&[], &["middle", "right"]).to_string(), "middle button, right button");
        assert!(held(&[], &[]).is_empty() && held(&[], &[]).to_string().is_empty());
        assert!(!held(&["AltLeft"], &[]).is_empty() && !held(&[], &["left"]).is_empty());
    }
}
