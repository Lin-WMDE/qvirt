// SPDX-License-Identifier: GPL-3.0-only

//! The snapshots of the selected machine: what the page shows of them and the question over it,
//! both `qvirt_ui::snapshots`. The answers have the fields `snapshot/name` and `snapshot/first`.

use qvirt_lib::snapshot::Snapshots;
use qvirt_ui::names;
use qvirt_ui::snapshots::{Page, Question, Request};

use crate::model::{Dialog, Model};

impl Model {
    /// The selected machine's snapshots, once they are there.
    pub fn snapshots(&self) -> Option<&Snapshots> {
        self.snapshots.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, snapshots)| snapshots)
    }

    pub fn snapshots_page(&self) -> Option<Page> {
        let facts = self.facts()?;
        Some(Page::of(self.snapshots()?, &names::details_hardware(&facts.details), &facts.storage.disks))
    }

    /// What is being done to the selected machine's snapshots, in words.
    pub fn snapshot_progress(&self) -> Option<&str> {
        self.snapshot_progress.as_ref().filter(|(of, _)| Some(of) == self.selected.as_ref()).map(|(_, words)| words.as_str())
    }

    /// Asks before `act`, `take`, `restore` or `delete`, is done with the snapshot `id`.
    pub fn ask_snapshot(&mut self, act: &str, id: &str) {
        let Some((page, snapshots)) = self.snapshots_page().zip(self.snapshots()).filter(|_| !self.busy) else { return };
        let question = match act {
            "take" => page.can_take().then(|| Question::take(snapshots)),
            "restore" => Question::restore(snapshots, id, page.can_take()),
            "delete" => page.lines.iter().any(|line| line.id == id && line.deletable).then(|| Question::delete(snapshots, id)).flatten(),
            _ => None,
        };
        if let Some(question) = question {
            self.dialog = Some(Dialog::Snapshot(question));
        }
    }

    /// Puts what the browser sent into the open question; whether it was taken.
    pub fn edit_question(&mut self, field: &str, value: &str) -> bool {
        match (field, self.dialog.as_mut()) {
            ("name", Some(Dialog::Snapshot(Question::Take { name }))) => value.clone_into(name),
            ("first", Some(Dialog::Snapshot(Question::Restore { first: Some(first), .. }))) => *first = value == "on",
            _ => return false,
        }
        true
    }

    /// What the daemon is to do to which machine on yes, and whether that brings back a guest's
    /// memory; the actions wait for it. `None`, and the question stays, while its answer will
    /// not do.
    pub fn answer_question(&mut self) -> Option<(String, Request, bool)> {
        let Some(Dialog::Snapshot(question)) = &self.dialog else { return None };
        let request = question.request(self.snapshots()?).filter(|_| !self.busy)?;
        let memory = matches!(question, Question::Restore { memory: true, .. });
        let machine = self.selected()?;
        let (uuid, words) = (machine.uuid.clone(), request.progress(machine.state()));
        self.snapshot_progress = Some((uuid.clone(), words));
        self.dialog = None;
        self.busy = true;
        Some((uuid, request, memory))
    }
}

#[cfg(test)]
pub mod tests {
    use qvirt_lib::State;
    use qvirt_lib::snapshot::{SnapshotInfo, Snapshots};
    use qvirt_ui::sections::Section;
    use qvirt_ui::snapshots::{Question, Request};

    use crate::form::tests::formed;
    use crate::model::{Dialog, Model};

    /// Two snapshots of the machine: `first`, taken while it was off, and `second`, with memory.
    pub fn with_snapshots() -> Model {
        let mut model = formed(State::Stopped);
        let snapshot = |id: &str, name: &str, memory_bytes| SnapshotInfo { id: id.into(), name: name.into(), created: 1_798_000_000, memory_bytes, ..SnapshotInfo::default() };
        let snapshots = Snapshots { current: "2".into(), going: String::new(), list: vec![snapshot("1", "first", 0), snapshot("2", "<second>", 1 << 30)] };
        model.section = Section::Snapshots;
        model.snapshots = Some((model.selected.clone().expect("a machine"), snapshots));
        model
    }

    #[test]
    fn a_question_is_answered_once_and_the_machine_is_busy_then() {
        let mut model = with_snapshots();
        assert!(model.answer_question().is_none());
        model.ask_snapshot("take", "");
        // A name another one has will not do, and the question stays.
        assert!(model.edit_question("name", "first") && !model.edit_question("first", "on"));
        assert!(model.answer_question().is_none() && model.dialog.is_some());
        model.edit_question("name", " third ");
        let (uuid, request, memory) = model.answer_question().expect("an answer");
        assert_eq!((Some(&uuid), request, memory), (model.selected.as_ref(), Request::Take { name: "third".into() }, false));
        assert!(model.busy && model.dialog.is_none() && model.snapshot_progress().is_some());
        model.ask_snapshot("delete", "1");
        assert_eq!(model.dialog, None);
    }

    #[test]
    fn going_back_takes_a_snapshot_first_unless_the_switch_is_off() {
        let mut model = with_snapshots();
        model.ask_snapshot("restore", "gone");
        assert_eq!(model.dialog, None);
        model.ask_snapshot("restore", "2");
        assert!(matches!(&model.dialog, Some(Dialog::Snapshot(Question::Restore { first: Some(true), .. }))));
        model.edit_question("first", "off");
        let (_, request, memory) = model.answer_question().expect("an answer");
        assert_eq!((request, memory), (Request::Restore { id: "2".into(), first: None }, true));
    }
}
