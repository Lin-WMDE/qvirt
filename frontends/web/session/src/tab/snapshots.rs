// SPDX-License-Identifier: GPL-3.0-only

//! The snapshots of the selected machine: reading them and doing what a question was answered
//! with.

use std::sync::Arc;

use qvirt_lib::snapshot::Snapshots;
use qvirt_ui::sections::Section;
use qvirt_ui::snapshots::Request;

use super::usb::Start;
use super::{Answer, Tab, said};

impl Tab {
    pub(super) fn read_snapshots(&mut self) {
        let Some(uuid) = self.model.selected.clone().filter(|_| self.model.section == Section::Snapshots) else { return };
        if self.questions.snapshots.ask() {
            self.ask(|manager| async move {
                let snapshots = manager.machine_snapshots(&uuid).await;
                Answer::Snapshots(uuid, said(snapshots))
            });
        }
    }

    pub(super) fn snapshots_read(&mut self, uuid: String, snapshots: Result<Snapshots, String>) {
        let again = self.questions.snapshots.answered();
        match snapshots {
            Ok(snapshots) => self.model.snapshots = Some((uuid, snapshots)),
            Err(error) => self.fail_unless_gone(uuid, error),
        }
        if again {
            self.read_snapshots();
        }
    }

    /// The buttons of the section and of its question.
    pub(super) fn snapshot(&mut self, act: &str, id: &str) {
        if act != "confirmed" {
            self.model.ask_snapshot(act, id);
            return;
        }
        let Some((uuid, request, memory)) = self.model.answer_question() else { return };
        let restores = matches!(request, Request::Restore { .. });
        let shared = Arc::clone(&self.shared);
        let (answers, page) = (self.answers.clone(), self.page.clone());
        self.ask(|manager| async move {
            // A machine that ran goes on from the snapshot, as from a start.
            let start = if memory { Some(Start::prepare(shared, &manager, &uuid, page, &answers).await) } else { None };
            let done = request.run(&manager, &uuid).await;
            if let Some(start) = start.filter(|_| done.is_ok()) {
                start.follow();
            }
            Answer::SnapshotDone { uuid, restores, done }
        });
    }

    pub(super) fn snapshot_done(&mut self, uuid: &str, restores: bool, done: Result<(), String>) {
        self.model.snapshot_progress = None;
        self.done = true;
        // What was being changed in the form was of the machine as it is no more; one that went
        // back and did not start is an error too.
        if restores && self.model.selected.as_deref() == Some(uuid) {
            self.model.form = None;
            self.applied = false;
        }
        if let Err(error) = done {
            self.fail(error);
        }
        self.read_machines();
    }
}
