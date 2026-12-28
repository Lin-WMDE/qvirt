// SPDX-License-Identifier: GPL-3.0-only

//! The dialog that asks for an administrator's password. The browser sends what is in its field
//! with the button and empties it: the field is not one of `data-edit`, which send every letter.

use qvirt_ui::fl;
use qvirt_web_text::Text;

use crate::form_view::{WIDE, places, row, select, words};
use crate::html::Html;
use crate::model::Model;
use crate::password::Shown;

/// The field of whose password it is.
pub const WHO: &str = "who";

/// What the browser is told the field is for. Chromium offers to save what was typed in a password
/// field with `off` or `new-password`, and this is an administrator's; for a code that is good once
/// it does not. Where the browser does not know the word, as Firefox, `app.js` keeps the field
/// read-only until somebody turns to it.
const PURPOSE: &str = "one-time-code";

pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    let Some(shown) = &model.password else { return };
    // The next question has a field of its own, with nothing of this one in it.
    let (dialog, field) = (format!("password-{}", shown.number), format!("secret-{}", shown.number));
    let attributes = [("id", dialog.as_str()), ("class", "form question"), ("aria-labelledby", "password-title"), ("aria-describedby", "password-body"), ("data-close", "password-close")];
    html.tag("dialog", &attributes, |html| {
        html.words("h1", &[("id", "password-title")], &page.password_title());
        html.words("p", &[("id", "password-body")], &shown.message);
        html.tag("div", &[("class", "rows")], |html| {
            person(html, shown, &page.password_who(&model.account.host));
            let asked = asked(shown, page);
            row(html, "label", "password/secret", &asked, None, |html| {
                let kind = if shown.hidden { "password" } else { "text" };
                html.void("input", &[("type", kind), ("class", WIDE), ("id", &field), ("aria-label", &asked), ("aria-describedby", "password-said"), ("autocomplete", PURPOSE), ("spellcheck", "false")]);
            });
        });
        html.tag("div", &[("id", "password-said"), ("role", "status")], |html| {
            if let Some(left) = shown.left {
                html.words("p", &[("class", "wrong")], &page.password_wrong(left));
            }
            for note in &shown.notes {
                html.words("p", &[], note);
            }
            if shown.busy {
                html.words("p", &[("class", "quiet")], &page.password_checking());
            }
        });
        html.tag("div", &[("class", "buttons")], |html| {
            html.words("button", &[("data-act", "password-close")], &fl!("cancel"));
            let number = shown.number.to_string();
            let mut attributes = vec![("class", "suggested"), ("data-act", "password-give"), ("data-arg", number.as_str()), ("data-secret", field.as_str())];
            attributes.extend(shown.busy.then_some(("disabled", "")));
            html.words("button", &attributes, &fl!("usb-connect"));
        });
    });
}

/// Whose password it is: a choice when there are several.
fn person(html: &mut Html, shown: &Shown, name: &str) {
    let field = format!("password/{WHO}");
    if shown.people.len() > 1 && shown.chooses() {
        row(html, "label", &field, name, None, |html| select(html, &field, name, &places(shown.people.iter().cloned()), Some(shown.chosen)));
    } else {
        words(html, &field, name, shown.people.get(shown.chosen).map_or("", String::as_str));
    }
}

/// What the field is for: a password in the page's words, anything else in PAM's.
fn asked(shown: &Shown, page: &Text) -> String {
    match shown.prompt.as_deref().map(|prompt| prompt.trim_end_matches([':', ' '])) {
        None | Some("" | "Password") => page.password(),
        Some(prompt) => prompt.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use qvirt_web_text::Text;

    use crate::model::tests::model;
    use crate::password::Shown;
    use crate::view::regions;

    fn asking() -> Shown {
        Shown {
            number: 4,
            message: "Give <b>Stick</b> to a machine".into(),
            people: vec!["olha".into(), "petro".into()],
            chosen: 1,
            prompt: None,
            hidden: true,
            notes: Vec::new(),
            left: None,
            busy: false,
        }
    }

    fn dialog(shown: Shown) -> String {
        let mut model = model("/");
        model.password = Some(shown);
        regions(&model, &Text::new("en")).into_iter().find(|(id, _)| *id == "password").expect("the dialog").1
    }

    #[test]
    fn it_says_what_for_and_asks_one_of_the_administrators() {
        let html = dialog(asking());
        assert!(html.contains("Give &lt;b&gt;Stick&lt;/b&gt; to a machine") && html.contains("Administrator on server"), "{html}");
        assert!(html.contains("<option value=\"1\" selected>petro<") && html.contains("data-act=\"password-give\" data-arg=\"4\" data-secret=\"secret-4\">"), "{html}");
        // The field goes with the button alone.
        let field = html.split("<input").nth(1).and_then(|rest| rest.split('>').next()).expect("the field");
        assert!(field.contains("type=\"password\"") && field.contains("id=\"secret-4\"") && !field.contains("data-edit") && !field.contains(" value"), "{field}");
        // Nor is it for the browser to save.
        assert!(field.contains(" autocomplete=\"one-time-code\""), "{field}");
        let html = dialog(Shown { people: vec!["petro".into()], chosen: 0, ..asking() });
        assert!(!html.contains("<select") && html.contains(">petro<"), "{html}");
    }

    #[test]
    fn it_says_how_the_last_answer_went() {
        let html = dialog(Shown { left: Some(2), notes: vec!["The account is <locked>".into()], ..asking() });
        assert!(html.contains("Attempts left: 2") && html.contains("&lt;locked&gt;") && html.contains("<select"), "{html}");
        // While one is checked there is nothing to press and nobody else to choose.
        let html = dialog(Shown { busy: true, ..asking() });
        assert!(html.contains("data-secret=\"secret-4\" disabled>") && !html.contains("<select"), "{html}");
        // What PAM asks besides is asked in its words, seen or not as it says.
        let html = dialog(Shown { prompt: Some("One-time <code>:".into()), hidden: false, ..asking() });
        assert!(html.contains(">One-time &lt;code&gt;<") && html.contains("<input type=\"text\"") && !html.contains("<select"), "{html}");
    }
}
