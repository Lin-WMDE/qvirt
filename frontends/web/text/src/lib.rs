// SPDX-License-Identifier: GPL-3.0-only

//! What the page says that no window does: the sign-in, the account, the connection. All else is
//! `qvirt-ui`'s, one text for every frontend. The server asks for the language of each browser,
//! so the text is a value and not one of the program, as `qvirt_ui::localize` has it.

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::unic_langid::LanguageIdentifier;
use i18n_embed::LanguageLoader;
use i18n_embed_fl::fl;
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

/// The languages of the page and their own names, English first: what there is when a browser
/// asks for none of them.
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("uk", "Українська")];

/// The language of the page for a browser that sent `accept`, its `Accept-Language`.
#[must_use]
pub fn language(accept: &str) -> &'static str {
    let mut wanted: Vec<(&str, f32)> = accept
        .split(',')
        .map(|part| {
            let mut fields = part.split(';').map(str::trim);
            let name = fields.next().unwrap_or_default();
            let weight = fields.find_map(|field| field.strip_prefix("q=")).and_then(|weight| weight.parse().ok());
            (name.split('-').next().unwrap_or_default(), weight.unwrap_or(1.0))
        })
        .collect();
    // Stable: of equal ones the first counts, as browsers list them.
    wanted.sort_by(|a, b| b.1.total_cmp(&a.1));
    wanted.iter().find_map(|(name, _)| known(name)).unwrap_or(LANGUAGES[0].0)
}

/// `name` when it is a language of the page.
#[must_use]
pub fn known(name: &str) -> Option<&'static str> {
    LANGUAGES.iter().map(|(id, _)| *id).find(|id| id.eq_ignore_ascii_case(name))
}

/// `text` as HTML shows it, in an element and in a quoted attribute alike.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut html = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(letter),
        }
    }
    html
}

/// The text in one language.
pub struct Text(FluentLanguageLoader);

impl Text {
    /// # Panics
    ///
    /// The program was built without its own strings.
    #[must_use]
    pub fn new(language: &str) -> Self {
        let loader = fluent_language_loader!();
        let language: LanguageIdentifier = known(language).unwrap_or(LANGUAGES[0].0).parse().expect("a language of the list");
        loader.load_languages(&Localizations, &[language]).expect("the page's strings");
        loader.set_use_isolating(false);
        Self(loader)
    }

    #[must_use]
    pub fn sign_in(&self) -> String {
        fl!(self.0, "sign-in")
    }

    #[must_use]
    pub fn sign_in_hint(&self, host: &str) -> String {
        fl!(self.0, "sign-in-hint", host = host)
    }

    #[must_use]
    pub fn user(&self) -> String {
        fl!(self.0, "user")
    }

    #[must_use]
    pub fn password(&self) -> String {
        fl!(self.0, "password")
    }

    #[must_use]
    pub fn outdated_page(&self) -> String {
        fl!(self.0, "outdated-page")
    }

    #[must_use]
    pub fn outdated_daemon(&self) -> String {
        fl!(self.0, "outdated-daemon")
    }

    #[must_use]
    pub fn wrong(&self) -> String {
        fl!(self.0, "wrong")
    }

    #[must_use]
    pub fn later(&self, minutes: u32) -> String {
        fl!(self.0, "later", minutes = minutes)
    }

    #[must_use]
    pub fn not_allowed(&self) -> String {
        fl!(self.0, "not-allowed")
    }

    #[must_use]
    pub fn expired(&self) -> String {
        fl!(self.0, "expired")
    }

    #[must_use]
    pub fn failed(&self) -> String {
        fl!(self.0, "failed")
    }

    #[must_use]
    pub fn busy(&self) -> String {
        fl!(self.0, "busy")
    }

    #[must_use]
    pub fn sign_out(&self) -> String {
        fl!(self.0, "sign-out")
    }

    #[must_use]
    pub fn account(&self) -> String {
        fl!(self.0, "account")
    }

    #[must_use]
    pub fn language(&self) -> String {
        fl!(self.0, "language")
    }

    #[must_use]
    pub fn theme(&self) -> String {
        fl!(self.0, "theme")
    }

    #[must_use]
    pub fn theme_browser(&self) -> String {
        fl!(self.0, "theme-browser")
    }

    #[must_use]
    pub fn theme_light(&self) -> String {
        fl!(self.0, "theme-light")
    }

    #[must_use]
    pub fn theme_dark(&self) -> String {
        fl!(self.0, "theme-dark")
    }

    #[must_use]
    pub fn agents(&self) -> String {
        fl!(self.0, "agents")
    }

    #[must_use]
    pub fn agents_hint(&self) -> String {
        fl!(self.0, "agents-hint")
    }

    #[must_use]
    pub fn agents_none(&self) -> String {
        fl!(self.0, "agents-none")
    }

    #[must_use]
    pub fn agents_failed(&self, error: &str) -> String {
        fl!(self.0, "agents-failed", error = error)
    }

    #[must_use]
    pub fn agent_new(&self) -> String {
        fl!(self.0, "agent-new")
    }

    #[must_use]
    pub fn agent_machines(&self) -> String {
        fl!(self.0, "agent-machines")
    }

    #[must_use]
    pub fn agent_all(&self) -> String {
        fl!(self.0, "agent-all")
    }

    #[must_use]
    pub fn agent_group(&self, group: &str) -> String {
        fl!(self.0, "agent-group", group = group)
    }

    #[must_use]
    pub fn agent_guest(&self) -> String {
        fl!(self.0, "agent-guest")
    }

    #[must_use]
    pub fn agent_guest_hint(&self) -> String {
        fl!(self.0, "agent-guest-hint")
    }

    #[must_use]
    pub fn agent_manage(&self) -> String {
        fl!(self.0, "agent-manage")
    }

    #[must_use]
    pub fn agent_manage_hint(&self) -> String {
        fl!(self.0, "agent-manage-hint")
    }

    #[must_use]
    pub fn agent_manage_group_hint(&self) -> String {
        fl!(self.0, "agent-manage-group-hint")
    }

    #[must_use]
    pub fn agent_create(&self) -> String {
        fl!(self.0, "agent-create")
    }

    #[must_use]
    pub fn agent_created(&self, date: &str) -> String {
        fl!(self.0, "agent-created", date = date)
    }

    #[must_use]
    pub fn agent_used(&self, date: &str) -> String {
        fl!(self.0, "agent-used", date = date)
    }

    #[must_use]
    pub fn agent_unused(&self) -> String {
        fl!(self.0, "agent-unused")
    }

    #[must_use]
    pub fn agent_revoke(&self) -> String {
        fl!(self.0, "agent-revoke")
    }

    #[must_use]
    pub fn agent_revoke_title(&self, name: &str) -> String {
        fl!(self.0, "agent-revoke-title", name = name)
    }

    #[must_use]
    pub fn agent_revoke_body(&self) -> String {
        fl!(self.0, "agent-revoke-body")
    }

    #[must_use]
    pub fn agent_once(&self) -> String {
        fl!(self.0, "agent-once")
    }

    #[must_use]
    pub fn agent_key(&self) -> String {
        fl!(self.0, "agent-key")
    }

    #[must_use]
    pub fn agent_config(&self) -> String {
        fl!(self.0, "agent-config")
    }

    #[must_use]
    pub fn copied(&self) -> String {
        fl!(self.0, "copied")
    }

    #[must_use]
    pub fn done(&self) -> String {
        fl!(self.0, "done")
    }

    #[must_use]
    pub fn images_from(&self, directory: &str, host: &str) -> String {
        fl!(self.0, "images-from", directory = directory, host = host)
    }

    #[must_use]
    pub fn images(&self) -> String {
        fl!(self.0, "images")
    }

    #[must_use]
    pub fn images_none(&self) -> String {
        fl!(self.0, "images-none")
    }

    #[must_use]
    pub fn images_free(&self, size: &str) -> String {
        fl!(self.0, "images-free", size = size)
    }

    #[must_use]
    pub fn image_upload(&self) -> String {
        fl!(self.0, "image-upload")
    }

    #[must_use]
    pub fn image_progress(&self, done: &str, total: &str) -> String {
        fl!(self.0, "image-progress", done = done, total = total)
    }

    #[must_use]
    pub fn image_exists(&self) -> String {
        fl!(self.0, "image-exists")
    }

    #[must_use]
    pub fn image_name(&self) -> String {
        fl!(self.0, "image-name")
    }

    #[must_use]
    pub fn image_space(&self) -> String {
        fl!(self.0, "image-space")
    }

    #[must_use]
    pub fn image_broken(&self) -> String {
        fl!(self.0, "image-broken")
    }

    #[must_use]
    pub fn image_lost(&self, name: &str) -> String {
        fl!(self.0, "image-lost", name = name)
    }

    #[must_use]
    pub fn image_delete(&self, host: &str) -> String {
        fl!(self.0, "image-delete", host = host)
    }

    #[must_use]
    pub fn image_used(&self, machines: &str) -> String {
        fl!(self.0, "image-used", machines = machines)
    }

    #[must_use]
    pub fn imports_from(&self, directory: &str, host: &str) -> String {
        fl!(self.0, "imports-from", directory = directory, host = host)
    }

    #[must_use]
    pub fn import_file(&self) -> String {
        fl!(self.0, "import-file")
    }

    #[must_use]
    pub fn import_none(&self) -> String {
        fl!(self.0, "import-none")
    }

    #[must_use]
    pub fn import_kind(&self) -> String {
        fl!(self.0, "import-kind")
    }

    #[must_use]
    pub fn disks_from(&self, directory: &str, host: &str) -> String {
        fl!(self.0, "disks-from", directory = directory, host = host)
    }

    #[must_use]
    pub fn disks_none(&self) -> String {
        fl!(self.0, "disks-none")
    }

    #[must_use]
    pub fn disk_busy(&self, name: &str) -> String {
        fl!(self.0, "disk-busy", name = name)
    }

    #[must_use]
    pub fn disk_used(&self, machines: &str) -> String {
        fl!(self.0, "disk-used", machines = machines)
    }

    #[must_use]
    pub fn folders_from(&self, directory: &str, host: &str) -> String {
        fl!(self.0, "folders-from", directory = directory, host = host)
    }

    #[must_use]
    pub fn folders_none(&self) -> String {
        fl!(self.0, "folders-none")
    }

    #[must_use]
    pub fn folder_kept(&self) -> String {
        fl!(self.0, "folder-kept")
    }

    #[must_use]
    pub fn password_title(&self) -> String {
        fl!(self.0, "password-title")
    }

    #[must_use]
    pub fn password_who(&self, host: &str) -> String {
        fl!(self.0, "password-who", host = host)
    }

    #[must_use]
    pub fn password_wrong(&self, left: u32) -> String {
        fl!(self.0, "password-wrong", left = left)
    }

    #[must_use]
    pub fn password_checking(&self) -> String {
        fl!(self.0, "password-checking")
    }

    #[must_use]
    pub fn password_refused(&self) -> String {
        fl!(self.0, "password-refused")
    }

    #[must_use]
    pub fn password_unavailable(&self, error: &str) -> String {
        fl!(self.0, "password-unavailable", error = error)
    }

    #[must_use]
    pub fn password_elsewhere(&self) -> String {
        fl!(self.0, "password-elsewhere")
    }

    #[must_use]
    pub fn usb_ports(&self, host: &str) -> String {
        fl!(self.0, "usb-ports", host = host)
    }

    #[must_use]
    pub fn keep_running(&self) -> String {
        fl!(self.0, "keep-running")
    }

    #[must_use]
    pub fn keep_running_failed(&self, error: &str) -> String {
        fl!(self.0, "keep-running-failed", error = error)
    }

    #[must_use]
    pub fn machine_gone(&self) -> String {
        fl!(self.0, "machine-gone")
    }

    #[must_use]
    pub fn import_outside(&self, file: &str) -> String {
        fl!(self.0, "import-outside", file = file)
    }

    #[must_use]
    pub fn screen_large(&self) -> String {
        fl!(self.0, "screen-large")
    }

    #[must_use]
    pub fn screen_lost(&self) -> String {
        fl!(self.0, "screen-lost")
    }

    #[must_use]
    pub fn no_connection(&self) -> String {
        fl!(self.0, "no-connection")
    }

    #[must_use]
    pub fn no_script(&self) -> String {
        fl!(self.0, "no-script")
    }
}

#[cfg(test)]
mod tests {
    use super::{Localizations, Text, escape, language};

    #[test]
    fn a_browser_gets_the_language_it_prefers() {
        assert_eq!(language("uk-UA,uk;q=0.9,en-US;q=0.8,en;q=0.7"), "uk");
        assert_eq!(language("de,en;q=0.5,uk;q=0.8"), "uk");
        assert_eq!(language("en-US,uk;q=0.9"), "en");
        assert_eq!(language("de-DE"), "en");
        assert_eq!(language(""), "en");
    }

    #[test]
    fn words_stay_words_in_html() {
        assert_eq!(escape("<b title=\"a\" id='b'>&"), "&lt;b title=&quot;a&quot; id=&#39;b&#39;&gt;&amp;");
    }

    #[test]
    fn both_languages_say_the_same_things() {
        let ids = |language: &str| -> Vec<String> {
            let file = Localizations::get(&format!("{language}/qvirt_web.ftl")).expect("the language's file");
            let text = String::from_utf8(file.data.into_owned()).expect("text");
            text.lines().filter_map(|line| line.split_once(" = ")).map(|(id, _)| id.to_owned()).collect()
        };
        assert_eq!(ids("en"), ids("uk"));
        assert_eq!(Text::new("uk").sign_in_hint("vm"), "З вашим обліковим записом на vm");
        assert_eq!(Text::new("de").sign_in(), "Sign in");
    }
}
