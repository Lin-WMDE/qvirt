// SPDX-License-Identifier: GPL-3.0-only

//! The Snapshots section: the machine's snapshots, the questions about taking one, going back to
//! one and deleting one, and the calls that do it. What the page and the questions say is
//! `qvirt_ui::snapshots`.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use qvirt_ui::snapshots::{Line, Page, Question, Request};
use qvirt_ui::{fl, names};

use super::message::{Kind, Open};
use super::rows::{self, Card};
use super::{App, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, Section, WARNING_CLASS, line_tool, margins};
use crate::daemon;

pub(super) struct SnapshotsPage {
    /// `loading` or `page`.
    pub(super) stack: gtk::Stack,
    /// Why no snapshot can be taken, or what is being done.
    status: gtk::Label,
    take: gtk::Button,
    unfinished: gtk::Label,
    /// The snapshots' card, or the word that there are none.
    list: gtk::Box,
    shown: RefCell<Option<Shown>>,
}

/// The snapshots the list was built for and the buttons of each, going back and deleting. Built
/// anew when a snapshot changes, so that a call under way takes neither the focus nor the scroll.
struct Shown {
    lines: Vec<Line>,
    buttons: Vec<(gtk::Button, gtk::Button)>,
}

/// The question that is up over the window, and its message.
pub(super) struct OpenQuestion {
    question: Question,
    message: Open,
    /// What is wrong with the name of a new snapshot, under its field.
    problem: gtk::Label,
}

impl SnapshotsPage {
    pub(super) fn new() -> Self {
        let status = words();
        status.set_hexpand(true);
        let take = gtk::Button::builder().label(fl!("snapshot-take")).valign(gtk::Align::Center).build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_S);
        top.append(&status);
        top.append(&take);
        let unfinished = words();
        unfinished.add_css_class(WARNING_CLASS);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        margins(&content, SPACE_M, SPACE_M);
        content.append(&top);
        content.append(&unfinished);
        content.append(&list);
        let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&content).build();
        let loading = gtk::Label::builder().label(fl!("loading")).xalign(0.0).valign(gtk::Align::Start).build();
        margins(&loading, SPACE_M, SPACE_M);
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&loading, Some("loading"));
        stack.add_named(&scroll, Some("page"));
        Self { stack, status, take, unfinished, list, shown: RefCell::new(None) }
    }
}

/// A line of words that wraps, a name or a file in it broken inside where it is longer.
pub(super) fn words() -> gtk::Label {
    let label = gtk::Label::builder().xalign(0.0).wrap(true).build();
    rows::break_anywhere(&label);
    label
}

impl App {
    pub(super) fn connect_snapshots(self: &Rc<Self>) {
        self.on_click(&self.snapshots_page.take, |app| {
            let question = app.model.borrow().snapshots.as_ref().map(Question::take);
            app.ask_snapshot(question);
        });
    }

    /// `SnapshotsChanged`: a snapshot of the machine `uuid` came or went.
    pub(super) fn snapshots_changed(self: &Rc<Self>, uuid: &str) {
        if self.section() == Section::Snapshots && self.model.borrow().selected.as_deref() == Some(uuid) {
            self.load_snapshots();
        }
    }

    pub(super) fn load_snapshots(self: &Rc<Self>) {
        let (Some(manager), Some(uuid)) = ({
            let model = self.model.borrow();
            (model.manager.clone(), model.selected.clone())
        }) else {
            return;
        };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let snapshots = daemon::call(&manager, move |manager| async move { manager.machine_snapshots(&asked).await }).await;
            match snapshots {
                Ok(snapshots) => {
                    if app.model.borrow().selected.as_ref() == Some(&uuid) {
                        app.model.borrow_mut().snapshots = Some(snapshots);
                        app.sync_snapshots();
                    }
                }
                Err(error) => app.error_after_list(uuid, error),
            }
        });
    }

    /// The page of the selected machine's snapshots, once they and the machine's details came.
    fn snapshots_shown(&self) -> Option<Page> {
        let model = self.model.borrow();
        let uuid = model.selected.as_ref()?;
        let (_, details) = model.details.as_ref().filter(|(of, _)| of == uuid)?;
        Some(Page::of(model.snapshots.as_ref()?, &names::details_hardware(details), &model.storage.as_ref()?.disks))
    }

    /// The page and the question over it as the snapshots, the machine and the call under way are.
    pub(super) fn sync_snapshots(self: &Rc<Self>) {
        let shown = self.snapshots_shown();
        let page = &self.snapshots_page;
        page.stack.set_visible_child_name(if shown.is_some() { "page" } else { "loading" });
        if let Some(shown) = shown {
            let (idle, progress) = {
                let model = self.model.borrow();
                let progress = model.snapshot_progress.as_ref().filter(|(of, _)| Some(of) == model.selected.as_ref());
                (!model.busy, progress.map(|(_, text)| text.clone()))
            };
            page.take.set_sensitive(idle && shown.can_take());
            page.status.set_text(&progress.or(shown.obstacle).unwrap_or_default());
            page.unfinished.set_visible(shown.unfinished.is_some());
            page.unfinished.set_text(&shown.unfinished.unwrap_or_default());
            if page.shown.borrow().as_ref().is_none_or(|built| built.lines != shown.lines) {
                self.rebuild_snapshots(shown.lines);
            }
            if let Some(built) = page.shown.borrow().as_ref() {
                for (line, (restore, delete)) in built.lines.iter().zip(&built.buttons) {
                    restore.set_sensitive(idle);
                    delete.set_sensitive(idle && line.deletable);
                }
            }
        }
        self.sync_snapshot_question();
    }

    /// The list anew: a row per snapshot, its name, the line under it and its buttons.
    fn rebuild_snapshots(self: &Rc<Self>, lines: Vec<Line>) {
        let page = &self.snapshots_page;
        while let Some(child) = page.list.first_child() {
            page.list.remove(&child);
        }
        let mut buttons = Vec::with_capacity(lines.len());
        if lines.is_empty() {
            page.list.append(&gtk::Label::builder().label(fl!("snapshots-empty")).xalign(0.0).wrap(true).build());
        } else {
            let card = Card::new(None);
            for line in &lines {
                let (row, restore, delete) = snapshot_row(line);
                card.add_widget(&row);
                let id = line.id.clone();
                self.on_click(&restore, move |app| {
                    let can_take = app.snapshots_shown().is_some_and(|page| page.can_take());
                    let question = app.model.borrow().snapshots.as_ref().and_then(|snapshots| Question::restore(snapshots, &id, can_take));
                    app.ask_snapshot(question);
                });
                let id = line.id.clone();
                self.on_click(&delete, move |app| {
                    let question = app.model.borrow().snapshots.as_ref().and_then(|snapshots| Question::delete(snapshots, &id));
                    app.ask_snapshot(question);
                });
                buttons.push((restore, delete));
            }
            page.list.append(&card.root);
        }
        *page.shown.borrow_mut() = Some(Shown { lines, buttons });
    }

    /// Asks `question` over the window: the name of a new snapshot, whether to take one before
    /// going back, or whether to delete one.
    fn ask_snapshot(self: &Rc<Self>, question: Option<Question>) {
        let Some(question) = question.filter(|_| self.model.borrow().dialogs.snapshot.is_none()) else {
            return;
        };
        let problem = words();
        let mut field = None;
        let control: Option<gtk::Widget> = match &question {
            Question::Take { name } => {
                let entry = gtk::Entry::builder().text(name).build();
                entry.connect_changed({
                    let typed = self.handler(|app, typed: String| {
                        app.edit_snapshot_question(|question| {
                            if let Question::Take { name } = question {
                                *name = typed;
                            }
                        });
                    });
                    move |entry| typed(entry.text().to_string())
                });
                let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
                lines.append(&entry);
                lines.append(&problem);
                field = Some(entry);
                Some(lines.upcast())
            }
            Question::Restore { first: Some(on), .. } => {
                let check = gtk::CheckButton::builder().label(fl!("snapshot-restore-first")).active(*on).build();
                check.connect_active_notify({
                    let toggled = self.handler(|app, on: bool| {
                        app.edit_snapshot_question(|question| {
                            if let Question::Restore { first, .. } = question {
                                *first = Some(on);
                            }
                        });
                    });
                    move |check| toggled(check.is_active())
                });
                Some(check.upcast())
            }
            Question::Restore { .. } | Question::Delete { .. } => None,
        };
        let kind = if matches!(question, Question::Delete { .. }) { Kind::Destructive } else { Kind::Suggested };
        let app = Rc::clone(self);
        let message = self.message_with(
            &question.title(),
            "",
            control.as_ref(),
            (&question.confirm(), kind),
            Some(&fl!("cancel")),
            move |confirmed| {
                let open = app.model.borrow_mut().dialogs.snapshot.take();
                if let Some(open) = open.filter(|_| confirmed) {
                    app.change_snapshots(&open.question);
                }
            },
        );
        if let Some(entry) = field {
            // Enter in the field is the button, gray for a name that will not do.
            let primary = message.primary.clone();
            entry.connect_activate(move |_| {
                if primary.is_sensitive() {
                    primary.emit_clicked();
                }
            });
            entry.grab_focus();
            entry.select_region(0, -1);
        }
        self.model.borrow_mut().dialogs.snapshot = Some(OpenQuestion { question, message, problem });
        self.sync_snapshot_question();
    }

    /// An answer in the open question; its words and its button follow it.
    fn edit_snapshot_question(&self, edit: impl FnOnce(&mut Question)) {
        if let Some(open) = self.model.borrow_mut().dialogs.snapshot.as_mut() {
            edit(&mut open.question);
        }
        self.sync_snapshot_question();
    }

    /// The open question's words, and its button while the answer will do.
    fn sync_snapshot_question(&self) {
        let model = self.model.borrow();
        let Some(open) = &model.dialogs.snapshot else { return };
        let snapshots = model.snapshots.as_ref();
        open.message.set_body(&open.question.body(model.selected_state()).unwrap_or_default());
        let problem = snapshots.and_then(|snapshots| open.question.problem(snapshots));
        open.problem.set_visible(problem.is_some());
        open.problem.set_text(&problem.unwrap_or_default());
        open.message.primary.set_sensitive(snapshots.is_some_and(|snapshots| open.question.request(snapshots).is_some()));
    }

    /// Another machine is selected: a question about the one before is over.
    pub(super) fn close_snapshot_question(&self) {
        let window = self.model.borrow().dialogs.snapshot.as_ref().map(|open| open.message.window.clone());
        if let Some(window) = window {
            window.close();
        }
    }

    /// Has the daemon do what `question` was answered with; the actions on the machines wait for
    /// it, minutes where the guest's memory is written.
    fn change_snapshots(self: &Rc<Self>, question: &Question) {
        let (request, uuid, manager, progress) = {
            let model = self.model.borrow();
            let request = model.snapshots.as_ref().and_then(|snapshots| question.request(snapshots));
            let (Some(request), Some(uuid), Some(manager)) = (request, model.selected.clone(), model.manager.clone()) else {
                return;
            };
            let progress = request.progress(model.selected_state());
            (request, uuid, manager, progress)
        };
        self.model.borrow_mut().snapshot_progress = Some((uuid.clone(), progress));
        self.set_busy(true);
        let restores = matches!(request, Request::Restore { .. });
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = uuid.clone();
            let done = daemon::run(async move { request.run(&manager, &asked).await }).await;
            app.model.borrow_mut().snapshot_progress = None;
            app.set_busy(false);
            if let Err(error) = done {
                app.show_error(error);
            }
            // What was being changed in the form was of the machine as it is no more; one that
            // went back and did not start is an error too.
            let ours = app.model.borrow().settings.as_ref().is_some_and(|settings| settings.uuid == uuid);
            if restores && ours {
                app.model.borrow_mut().settings = None;
                app.model.borrow_mut().built = None;
                app.sync_form_pages();
                app.load_section();
            }
        });
    }
}

/// A snapshot's row: its name with the line under it, and its buttons at the right.
fn snapshot_row(line: &Line) -> (gtk::Box, gtk::Button, gtk::Button) {
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 2);
    lines.set_hexpand(true);
    lines.set_valign(gtk::Align::Center);
    for text in [&line.name, &line.text] {
        let label = words();
        label.set_text(text);
        lines.append(&label);
    }
    let restore = gtk::Button::builder().label(fl!("snapshot-restore")).valign(gtk::Align::Center).build();
    let delete = line_tool("edit-delete-symbolic", &fl!("delete"));
    delete.set_valign(gtk::Align::Center);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
    buttons.append(&restore);
    buttons.append(&delete);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
    row.append(&lines);
    row.append(&buttons);
    (row, restore, delete)
}
