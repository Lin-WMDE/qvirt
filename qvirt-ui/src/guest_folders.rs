// SPDX-License-Identifier: GPL-3.0-only

//! What a window knows of the shared folders in the Windows guest of the machine whose folder's
//! page it shows, and when it is to ask the daemon again. The window calls the daemon and keeps
//! the clock; this tells it when.

use std::time::Duration;

use qvirt_lib::windows::{GuestFolders, GuestFoldersState};

/// How long after an answer the guest is asked again: no signal says that Windows has started, that
/// a drive came by itself, or that the daemon died while it connected the folders. A slow guest
/// answers for seconds, so the time runs from the answer.
pub const INTERVAL: Duration = Duration::from_secs(5);

/// What to do after an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Call `GuestFolders` now: something changed while the answer was on its way.
    Ask,
    /// Give this number to [`Watch::again`] in [`INTERVAL`].
    Wait(u32),
    /// The answer holds until a signal or another page.
    Nothing,
}

/// The answers of `GuestFolders` for one machine. The methods that return `true` want it called now
/// for [`Watch::machine`], and what it returned given to [`Watch::answered`].
#[derive(Debug, Default)]
pub struct Watch {
    machine: Option<String>,
    answer: Option<Result<GuestFolders, String>>,
    /// A question is on its way.
    pending: bool,
    /// Something changed since that question.
    stale: bool,
    /// The number of the last question: a wait begun before it is over.
    turn: u32,
}

impl Watch {
    /// The page of a folder of this machine is on the screen, and whether the machine runs; `None`
    /// for any other page. To be called whenever that may have changed.
    #[must_use]
    pub fn show(&mut self, machine: Option<(&str, bool)>) -> bool {
        let running = machine.and_then(|(uuid, running)| running.then_some(uuid));
        if running.is_some() && self.machine.as_deref() == running {
            return false;
        }
        self.machine = running.map(str::to_owned);
        self.answer = machine.is_some_and(|(_, running)| !running).then(|| Ok(GuestFolders::of(GuestFoldersState::Off, Vec::new())));
        self.pending = false;
        running.is_some() && self.ask()
    }

    /// The machine to ask about; none while nothing is to be asked.
    #[must_use]
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// `GuestFoldersChanged` of a machine, or a `ConnectFolders` refused.
    #[must_use]
    pub fn changed(&mut self, uuid: &str) -> bool {
        self.machine.as_deref() == Some(uuid) && self.ask()
    }

    /// The answer about `uuid`, or the daemon's error in words; what `ConnectFolders` returned is one
    /// too.
    #[must_use]
    pub fn answered(&mut self, uuid: &str, answer: Result<GuestFolders, String>) -> Next {
        if self.machine.as_deref() != Some(uuid) {
            return Next::Nothing;
        }
        // A connected guest and one that is not Windows stay so. Connecting ends with a signal, but not
        // when the daemon dies at it; it answers that without the guest.
        let holds = answer
            .as_ref()
            .is_ok_and(|guest| matches!(guest.state(), Some(GuestFoldersState::Connected | GuestFoldersState::Other)));
        self.answer = Some(answer);
        self.pending = false;
        if self.stale && self.ask() {
            Next::Ask
        } else if holds {
            Next::Nothing
        } else {
            Next::Wait(self.turn)
        }
    }

    /// The wait `turn` is over.
    #[must_use]
    pub fn again(&mut self, turn: u32) -> bool {
        self.machine.is_some() && turn == self.turn && !self.pending && self.ask()
    }

    /// The button was pressed: until the daemon says how it stands, the folders are being connected.
    pub fn connecting(&mut self) {
        self.answer = Some(Ok(GuestFolders::of(GuestFoldersState::Connecting, Vec::new())));
    }

    /// For [`crate::text::windows_folder`].
    #[must_use]
    pub fn answer(&self) -> Option<&Result<GuestFolders, String>> {
        self.answer.as_ref()
    }

    /// The guest is Windows, by its answer or else by the template `os`: the page has the panel
    /// `group-folder-windows`, not the commands for Linux.
    #[must_use]
    pub fn is_windows(&self, os: &str) -> bool {
        qvirt_lib::windows::is_windows(os, self.answer.as_ref().and_then(|answer| answer.as_ref().ok()))
    }

    /// Whether a question may go now; under another one it is kept for its answer.
    fn ask(&mut self) -> bool {
        self.stale = self.pending;
        if self.pending {
            return false;
        }
        self.pending = true;
        self.turn = self.turn.wrapping_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::windows::{GuestFolders, GuestFoldersState};

    use super::{Next, Watch};

    fn says(state: GuestFoldersState) -> GuestFolders {
        GuestFolders::of(state, Vec::new())
    }

    #[test]
    fn a_page_asks_until_the_folders_are_drives() {
        let mut watch = Watch::default();
        assert!(!watch.show(None));
        // A machine that does not run is not asked.
        assert!(!watch.show(Some(("a", false))));
        assert_eq!(watch.answer().unwrap().as_ref().unwrap().state(), Some(GuestFoldersState::Off));
        // It starts: one question at a time, the next one some time after the answer.
        assert!(watch.show(Some(("a", true))) && watch.answer().is_none() && watch.machine() == Some("a"));
        assert!(!watch.show(Some(("a", true))));
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::Silent))), Next::Wait(1));
        assert!(watch.again(1) && !watch.again(1));
        assert_eq!(watch.answered("a", Err("no answer".into())), Next::Wait(2));
        // A question for another reason ends the wait begun before it.
        assert!(watch.changed("a") && watch.answered("a", Ok(says(GuestFoldersState::Unconnected))) == Next::Wait(3));
        assert!(!watch.again(2) && watch.again(3));
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::Connected))), Next::Nothing);
        // It asks a connected guest once more only when the daemon says so.
        assert!(!watch.changed("b") && watch.changed("a"));
    }

    #[test]
    fn a_change_under_a_question_asks_again() {
        let mut watch = Watch::default();
        assert!(watch.show(Some(("a", true))) && !watch.changed("a"));
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::Unconnected))), Next::Ask);
        // The signal of the end may never come: the daemon may die.
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::Connecting))), Next::Wait(2));
        // The answer about a machine whose page has gone is nobody's.
        assert!(watch.changed("a") && watch.show(Some(("b", true))));
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::Connected))), Next::Nothing);
        assert!(watch.answer().is_none() && !watch.show(None) && watch.machine().is_none());
        // The page is back before the old question was answered.
        assert!(watch.show(Some(("b", true))));
    }

    #[test]
    fn the_guest_is_believed_before_the_template() {
        let mut watch = Watch::default();
        assert!(watch.is_windows("windows11") && !watch.is_windows("linux"));
        assert!(watch.show(Some(("a", true))));
        assert_eq!(watch.answered("a", Ok(says(GuestFoldersState::NoTools))), Next::Wait(1));
        assert!(watch.is_windows("linux"));
        watch.connecting();
        assert!(watch.is_windows("linux") && !crate::text::windows_folder(watch.answer(), "docs").connect);
    }
}
