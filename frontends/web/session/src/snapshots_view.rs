// SPDX-License-Identifier: GPL-3.0-only

//! The snapshots of a machine: what is being done or stands in the way over the list of them,
//! and the question before anything is done.

use qvirt_lib::MachineInfo;
use qvirt_ui::fl;
use qvirt_ui::snapshots::Question;

use crate::form_view::{WIDE, input, row};
use crate::html::Html;
use crate::model::Model;
use crate::view::symbol;

/// The section; `false` while there is nothing to show yet.
pub fn section(html: &mut Html, model: &Model, machine: &MachineInfo) -> bool {
    let Some(page) = model.snapshots_page() else { return false };
    let progress = model.snapshot_progress();
    let button = |html: &mut Html, act: &str, id: &str, on: bool, name: &str| {
        let mut attributes = vec![("data-act", act), ("data-arg", id)];
        attributes.extend((!on || model.busy).then_some(("disabled", "")));
        html.words("button", &attributes, name);
    };
    html.tag("div", &[("class", "sheet"), ("id", &format!("snapshots-{}", machine.uuid))], |html| {
        html.tag("div", &[("class", "above")], |html| {
            html.words("p", &[("class", "about"), ("role", "status")], progress.or(page.obstacle.as_deref()).unwrap_or_default());
            button(html, "snapshot-take", "", page.can_take(), &fl!("snapshot-take"));
        });
        if let Some(unfinished) = &page.unfinished {
            html.words("p", &[("class", "warning")], unfinished);
        }
        if page.lines.is_empty() {
            html.words("p", &[("class", "quiet")], &fl!("snapshots-empty"));
            return;
        }
        html.tag("div", &[("class", "rows")], |html| {
            for line in &page.lines {
                html.tag("div", &[("class", "row"), ("id", &format!("snapshot-{}", line.id))], |html| {
                    html.tag("span", &[("class", "about")], |html| {
                        html.words("span", &[], &line.name);
                        html.words("span", &[("class", "quiet")], &line.text);
                    });
                    button(html, "snapshot-restore", &line.id, true, &fl!("snapshot-restore"));
                    let name = fl!("delete");
                    let label = format!("{name}: {}", line.name);
                    let mut attributes = vec![("class", "flat"), ("data-act", "snapshot-delete"), ("data-arg", line.id.as_str()), ("title", name.as_str()), ("aria-label", label.as_str())];
                    attributes.extend((!line.deletable || model.busy).then_some(("disabled", "")));
                    html.tag("button", &attributes, |html| symbol(html, "edit-delete"));
                });
            }
        });
    });
    true
}

pub fn question(html: &mut Html, model: &Model, question: &Question) {
    let snapshots = model.snapshots();
    html.tag("dialog", &[("class", "form question"), ("aria-labelledby", "dialog-title"), ("data-close", "close")], |html| {
        html.words("h1", &[("id", "dialog-title")], &question.title());
        if let Some(body) = question.body(model.selected().and_then(MachineInfo::state)) {
            html.words("p", &[], &body);
        }
        match question {
            Question::Take { name } => html.tag("div", &[("class", "rows")], |html| {
                let label = fl!("field-name");
                row(html, "label", "snapshot/name", &label, None, |html| input(html, "snapshot/name", &label, name, "", WIDE));
            }),
            Question::Restore { first: Some(first), .. } => html.tag("div", &[("class", "rows")], |html| {
                row(html, "label", "snapshot/first", &fl!("snapshot-restore-first"), None, |html| {
                    let mut attributes = vec![("type", "checkbox"), ("role", "switch"), ("data-edit", "snapshot/first")];
                    attributes.extend(first.then_some(("checked", "")));
                    html.void("input", &attributes);
                });
            }),
            _ => html,
        };
        if let Some(problem) = snapshots.and_then(|snapshots| question.problem(snapshots)) {
            html.words("p", &[("class", "wrong")], &problem);
        }
        html.tag("div", &[("class", "buttons")], |html| {
            html.words("button", &[("data-act", "close")], &fl!("cancel"));
            let class = if matches!(question, Question::Delete { .. }) { "destructive" } else { "suggested" };
            let mut attributes = vec![("class", class), ("data-act", "snapshot-confirmed")];
            attributes.extend((model.busy || snapshots.and_then(|snapshots| question.request(snapshots)).is_none()).then_some(("disabled", "")));
            html.words("button", &attributes, &question.confirm());
        });
    });
}

#[cfg(test)]
mod tests {
    use crate::html::Html;
    use crate::model::{Dialog, Model};
    use crate::snapshots::tests::with_snapshots;

    fn section(model: &Model) -> String {
        let mut html = Html::default();
        assert!(super::section(&mut html, model, model.selected().expect("a machine")));
        html.finish()
    }

    fn question(model: &Model) -> String {
        let Some(Dialog::Snapshot(question)) = &model.dialog else { panic!("no question") };
        let mut html = Html::default();
        super::question(&mut html, model, question);
        html.finish()
    }

    #[test]
    fn the_newest_is_first_and_nothing_goes_twice() {
        let mut model = with_snapshots();
        let html = section(&model);
        assert!(html.find("snapshot-2").expect("the second") < html.find("snapshot-1").expect("the first") && !html.contains("<second>"), "{html}");
        assert!(!html.contains("disabled"), "{html}");
        model.ask_snapshot("delete", "1");
        model.answer_question();
        // The new one, two to go back to and two to delete.
        assert_eq!(section(&model).matches(" disabled").count(), 5);
        model.busy = false;
        model.snapshot_progress = None;
        let (_, facts) = model.facts.as_mut().expect("the facts");
        facts.storage.disks[0].format = "raw".into();
        model.snapshots.as_mut().expect("snapshots").1.going = "1".into();
        let html = section(&model);
        // No new one and no deletion of the one gone back to; why for both.
        assert!(html.matches(" disabled").count() == 2 && html.contains("raw") && html.contains("class=\"warning\""), "{html}");
        model.snapshots = None;
        assert!(!super::section(&mut Html::default(), &model, model.selected().expect("a machine")));
    }

    #[test]
    fn a_name_that_will_not_do_says_why() {
        let mut model = with_snapshots();
        model.ask_snapshot("take", "");
        assert!(!question(&model).contains("disabled"));
        model.edit_question("name", "first");
        let html = question(&model);
        assert!(html.contains("class=\"wrong\"") && html.contains("data-act=\"snapshot-confirmed\" disabled"), "{html}");
        model.ask_snapshot("restore", "2");
        let html = question(&model);
        assert!(html.contains("data-edit=\"snapshot/first\" checked") && !html.contains("<second>"), "{html}");
    }
}
