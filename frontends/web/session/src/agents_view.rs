// SPDX-License-Identifier: GPL-3.0-only

//! The dialog with the keys of agents: the ones there are, the fields of a new one, and, once,
//! the new key itself with what a client needs to know.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use qvirt_lib::{MachineInfo, group};
use qvirt_ui::fl;
use qvirt_web_link::AGENTS_PATH;
use qvirt_web_text::Text;

use crate::form_view::{WIDE, input, row, select};
use crate::html::Html;
use crate::keys::{Key, Listed, NAME};
use crate::model::Model;

/// The field of the machines a key is for: all of them, those of no group, or, after this, those
/// of a group.
const ALL: &str = "all";
const UNGROUPED: &str = "none";
const GROUP: &str = "in/";

/// The dialog while it is open.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Agents {
    pub keys: Vec<Listed>,
    name: String,
    guest: bool,
    manage: bool,
    /// As in [`Key::group`].
    group: Option<String>,
    /// The key made just now.
    made: Option<String>,
    /// It is being made.
    busy: bool,
}

impl Agents {
    pub fn edit(&mut self, field: &str, value: &str) -> bool {
        match field {
            "name" => value.clone_into(&mut self.name),
            "guest" => self.guest = value == "on",
            "manage" => self.manage = value == "on",
            "group" => match value.strip_prefix(GROUP) {
                Some(name) => self.group = Some(name.to_owned()),
                None if value == ALL => self.group = None,
                None if value == UNGROUPED => self.group = Some(String::new()),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// The key the fields say, made at `now`; `None` when it has no name to know it by.
    fn wanted(&self, now: Timestamp) -> Option<Key> {
        let name = self.name.trim();
        let good = !self.busy && !name.is_empty() && name.chars().count() <= NAME && !name.contains(char::is_control);
        good.then(|| Key { name: name.to_owned(), guest: self.guest, manage: self.manage, group: self.group.clone(), created: now })
    }

    /// The key to make; until it is made there is not another.
    pub fn submit(&mut self, now: Timestamp) -> Option<Key> {
        let key = self.wanted(now)?;
        self.busy = true;
        Some(key)
    }

    /// The key is made, or not: then the fields stay as they are.
    pub fn made(&mut self, secret: Option<String>) {
        self.busy = false;
        if secret.is_some() {
            *self = Self { keys: std::mem::take(&mut self.keys), made: secret, ..Self::default() };
        }
    }

    /// Back to the list: the key is not shown again.
    pub fn done(&mut self) {
        self.made = None;
    }
}

/// A client's settings, as most of them take them.
fn config(origin: &str, secret: &str) -> String {
    let word = |word: String| serde_json::Value::String(word).to_string();
    format!(
        "{{\n  \"mcpServers\": {{\n    \"qvirt\": {{\n      \"type\": \"http\",\n      \"url\": {},\n      \"headers\": {{ \"Authorization\": {} }}\n    }}\n  }}\n}}",
        word(format!("{origin}{AGENTS_PATH}")),
        word(format!("Bearer {secret}"))
    )
}

fn date(moment: Timestamp) -> String {
    let moment = moment.to_zoned_datetime(TimeZone::system());
    let part = |format: &str| moment.strftime(format).to_string();
    fl!("date-time", day = part("%d"), month = part("%m"), year = part("%Y"), time = part("%H:%M"))
}

/// The machines and what may be done with them, in words.
fn rights(key: &Key, page: &Text) -> String {
    let mut rights = vec![match key.group.as_deref() {
        None => page.agent_all(),
        Some("") => fl!("no-group"),
        Some(name) => page.agent_group(name),
    }];
    // In the middle of a line the names of the fields begin small.
    let small = |name: String| name.char_indices().map(|(at, letter)| if at == 0 { letter.to_lowercase().to_string() } else { letter.to_string() }).collect();
    rights.extend(key.guest.then(|| small(page.agent_guest())));
    rights.extend(key.manage.then(|| small(page.agent_manage())));
    rights.join(", ")
}

pub fn dialog(html: &mut Html, model: &Model, page: &Text) {
    let Some(agents) = &model.agents else { return };
    html.tag("dialog", &[("class", "form"), ("aria-labelledby", "agents-title"), ("data-close", "agents-close")], |html| {
        html.words("h1", &[("id", "agents-title")], &page.agents());
        if let Some(secret) = &agents.made {
            made(html, model, page, secret);
            return;
        }
        html.words("p", &[("class", "quiet")], &page.agents_hint());
        html.tag("div", &[("class", "fields")], |html| {
            if agents.keys.is_empty() {
                html.words("p", &[], &page.agents_none());
            } else {
                html.tag("div", &[("class", "rows")], |html| {
                    for listed in &agents.keys {
                        line(html, listed, page);
                    }
                });
            }
            html.words("h2", &[], &page.agent_new());
            html.tag("div", &[("class", "rows")], |html| fields(html, model.machines.as_deref().unwrap_or_default(), agents, page));
        });
        html.tag("div", &[("class", "buttons")], |html| {
            html.words("button", &[("data-act", "agents-close")], &fl!("close"));
            let mut attributes = vec![("class", "suggested"), ("data-act", "agents-create")];
            attributes.extend(agents.wanted(Timestamp::UNIX_EPOCH).is_none().then_some(("disabled", "")));
            html.words("button", &attributes, &page.agent_create());
        });
    });
}

fn line(html: &mut Html, Listed { id, key, used }: &Listed, page: &Text) {
    html.tag("div", &[("class", "row"), ("id", &format!("key-{id}"))], |html| {
        html.tag("span", &[("class", "about")], |html| {
            html.words("span", &[], &key.name);
            html.words("span", &[("class", "quiet")], &rights(key, page));
            let used = used.map_or_else(|| page.agent_unused(), |used| page.agent_used(&date(used)));
            html.words("span", &[("class", "quiet")], &format!("{}, {used}", page.agent_created(&date(key.created))));
        });
        let name = page.agent_revoke();
        html.words("button", &[("data-act", "agents-revoke"), ("data-arg", id), ("aria-label", &format!("{name}: {}", key.name))], &name);
    });
}

fn fields(html: &mut Html, machines: &[MachineInfo], agents: &Agents, page: &Text) {
    let label = fl!("field-name");
    row(html, "label", "agent/name", &label, None, |html| input(html, "agent/name", &label, &agents.name, "", WIDE));
    let mut groups: Vec<&str> = group::arrange(machines).into_iter().map(|(name, _)| name).collect();
    // One that is gone meanwhile is still the one that was chosen.
    if let Some(chosen) = agents.group.as_deref().filter(|chosen| !groups.contains(chosen)) {
        groups.push(chosen);
    }
    if groups.iter().any(|name| !name.is_empty()) {
        let mut options = vec![(ALL.to_owned(), page.agent_all())];
        options.extend(groups.iter().map(|name| if name.is_empty() { (UNGROUPED.to_owned(), fl!("no-group")) } else { (format!("{GROUP}{name}"), (*name).to_owned()) }));
        let chosen = agents.group.as_deref().map_or(Some(0), |chosen| groups.iter().position(|name| *name == chosen).map(|place| place + 1));
        let label = page.agent_machines();
        row(html, "label", "agent/group", &label, None, |html| select(html, "agent/group", &label, &options, chosen));
    }
    // As `agents::stores` has it.
    let manage = if agents.group.is_some() { page.agent_manage_group_hint() } else { page.agent_manage_hint() };
    for (field, name, more, on) in [("agent/guest", page.agent_guest(), page.agent_guest_hint(), agents.guest), ("agent/manage", page.agent_manage(), manage, agents.manage)] {
        row(html, "label", field, &name, Some(&more), |html| {
            let mut attributes = vec![("type", "checkbox"), ("role", "switch"), ("data-edit", field)];
            attributes.extend(on.then_some(("checked", "")));
            html.void("input", &attributes);
        });
    }
}

/// The key made just now, and the settings with it: `data-copy` names what a button copies.
fn made(html: &mut Html, model: &Model, page: &Text, secret: &str) {
    html.words("p", &[], &page.agent_once());
    html.tag("div", &[("class", "fields")], |html| {
        for (id, title, text) in [("agent-key", page.agent_key(), secret.to_owned()), ("agent-config", page.agent_config(), config(&model.origin, secret))] {
            html.tag("div", &[("class", "copied")], |html| {
                html.words("h2", &[], &title);
                html.words("button", &[("data-copy", id), ("data-done", &page.copied())], &fl!("copy"));
            });
            html.words("pre", &[("id", id), ("class", "copy")], &text);
        }
    });
    html.tag("div", &[("class", "buttons")], |html| {
        html.words("button", &[("class", "suggested"), ("data-act", "agents-done")], &page.done());
    });
}

/// The question before a key is taken back.
pub fn revoke(html: &mut Html, page: &Text, id: &str, name: &str) {
    html.tag("dialog", &[("aria-labelledby", "dialog-title"), ("data-close", "close")], |html| {
        html.words("h1", &[("id", "dialog-title")], &page.agent_revoke_title(name));
        html.words("p", &[], &page.agent_revoke_body());
        html.tag("div", &[("class", "buttons")], |html| {
            html.words("button", &[("data-act", "close")], &fl!("cancel"));
            html.words("button", &[("class", "destructive"), ("data-act", "agents-revoke-confirmed"), ("data-arg", id)], &page.agent_revoke());
        });
    });
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use qvirt_lib::State;
    use qvirt_web_text::Text;

    use super::{Agents, config};
    use crate::html::Html;
    use crate::keys::{Key, Listed};
    use crate::model::Model;
    use crate::model::tests::{machine, model};

    fn drawn(model: &Model) -> String {
        let mut html = Html::default();
        super::dialog(&mut html, model, &Text::new("en"));
        html.finish()
    }

    #[test]
    fn a_key_is_what_the_fields_say() {
        let mut agents = Agents::default();
        assert_eq!(agents.submit(Timestamp::UNIX_EPOCH), None);
        for (field, value) in [("name", " desk "), ("guest", "on"), ("manage", "on"), ("manage", "off"), ("group", "in/none")] {
            assert!(agents.edit(field, value), "{field}");
        }
        assert!(!agents.edit("group", "nothing") && !agents.edit("made", "x"));
        let key = agents.submit(Timestamp::UNIX_EPOCH).expect("a key");
        assert_eq!(key, Key { name: "desk".into(), guest: true, manage: false, group: Some("none".into()), created: Timestamp::UNIX_EPOCH });
        // A second click makes no second key; one that failed may be tried again.
        assert_eq!(agents.submit(Timestamp::UNIX_EPOCH), None);
        agents.made(None);
        assert!(agents.edit("group", "none"));
        assert_eq!(agents.submit(Timestamp::UNIX_EPOCH).expect("a key").group, Some(String::new()));
        assert!(agents.edit("name", &"x".repeat(65)));
        agents.made(None);
        assert_eq!(agents.submit(Timestamp::UNIX_EPOCH), None);
    }

    #[test]
    fn a_new_key_is_shown_once_with_the_settings_for_it() {
        let mut model = model("/");
        assert_eq!(drawn(&model), "");
        model.origin = "https://vm.example".into();
        model.set_machines(vec![machine("web", State::Running, "<Servers>"), machine("desk", State::Stopped, "")]);
        let key = Key { name: "<b>".into(), guest: true, manage: false, group: Some("<Servers>".into()), created: Timestamp::UNIX_EPOCH };
        let agents = Agents { keys: vec![Listed { id: "0a".into(), key, used: None }], ..Agents::default() };
        model.agents = Some(agents);
        let html = drawn(&model);
        assert!(html.contains("data-arg=\"0a\"") && html.contains("&gt;, work inside the guests<") && html.contains("never used") && !html.contains("<b>") && !html.contains("<Servers>"), "{html}");
        assert!(html.contains("value=\"in/&lt;Servers&gt;\"") && html.contains("value=\"none\"") && html.contains("disabled"), "{html}");
        assert!(html.contains("only those the page shows"), "{html}");
        for group in ["<Servers>", ""] {
            model.agents.as_mut().expect("open").group = Some(group.into());
            assert!(drawn(&model).contains("only the images"), "{group}");
        }

        model.agents.as_mut().expect("open").made(Some("qvirt_1000_5".into()));
        let html = drawn(&model);
        assert!(html.contains("https://vm.example/mcp") && html.contains("Bearer qvirt_1000_5") && !html.contains("data-arg=\"0a\""), "{html}");
        model.agents.as_mut().expect("open").done();
        let html = drawn(&model);
        assert!(!html.contains("qvirt_1000_5") && html.contains("data-arg=\"0a\""), "{html}");
        let config: serde_json::Value = serde_json::from_str(&config("http://a", "\"")).expect("JSON");
        assert_eq!(config["mcpServers"]["qvirt"]["headers"]["Authorization"], "Bearer \"");
    }
}
