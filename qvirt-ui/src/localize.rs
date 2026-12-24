// SPDX-License-Identifier: GPL-3.0-only

//! The interface text of every frontend, `i18n/<language>/qvirt_ui.ftl`, and [`fl!`], which a
//! frontend calls as `qvirt_ui::fl!`. The macro checks the message ids when it is expanded,
//! against the files `i18n.toml` names in the crate it is expanded in: a frontend keeps an
//! `i18n.toml` that names these files and the `qvirt_ui` domain.

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::unic_langid::LanguageIdentifier;
use i18n_embed::{DefaultLocalizer, LanguageLoader, Localizer};
use rust_embed::RustEmbed;
use std::sync::LazyLock;

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

pub static LANGUAGE_LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader: FluentLanguageLoader = fluent_language_loader!();

    loader
        .load_fallback_language(&Localizations)
        .expect("Error while loading fallback language");
    loader.set_use_isolating(false);

    loader
});

/// A string of the interface in the language [`localize`] chose.
#[macro_export]
macro_rules! fl {
    ($message_id:literal) => {{
        $crate::i18n_embed_fl::fl!($crate::localize::LANGUAGE_LOADER, $message_id)
    }};

    ($message_id:literal, $($args:expr),*) => {{
        $crate::i18n_embed_fl::fl!($crate::localize::LANGUAGE_LOADER, $message_id, $($args), *)
    }};
}

/// Chooses the language of the interface by the desktop's, English when there is none of it.
pub fn localize() {
    choose(&LANGUAGE_LOADER, &i18n_embed::DesktopLanguageRequester::requested_languages());
}

fn choose(loader: &FluentLanguageLoader, languages: &[LanguageIdentifier]) {
    if let Err(error) = DefaultLocalizer::new(loader, &Localizations).select(languages) {
        tracing::error!("Error while loading language for QVirt {}", error);
    }
    // Machine names go into titles and messages; the bidi isolation marks Fluent wraps them in
    // would reach the window title and the panel as visible boxes, and the name a snapshot is
    // offered as invisible letters nobody can type. A language just loaded has them on.
    loader.set_use_isolating(false);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use i18n_embed::LanguageLoader;
    use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};

    use super::Localizations;

    #[test]
    fn a_chosen_language_adds_no_invisible_letters() {
        for language in ["en", "uk"] {
            let loader: FluentLanguageLoader = fluent_language_loader!();
            super::choose(&loader, &[language.parse().expect("a language")]);
            assert_eq!(loader.current_language().language.as_str(), language);
            let name = loader.get_args("snapshot-name", HashMap::from([("number", "1")]));
            assert!(name.ends_with(" 1"), "{language}: {name:?}");
        }
    }

    #[test]
    fn a_number_stays_with_its_unit() {
        for language in ["en", "uk"] {
            let loader: FluentLanguageLoader = fluent_language_loader!();
            loader
                .load_languages(&Localizations, &[language.parse().expect("a language")])
                .expect("the language's strings");
            loader.set_use_isolating(false);
            let size = |id| loader.get_args(id, HashMap::from([("value", "99.9")]));
            for id in ["size-b", "size-kb", "size-mb", "size-gb", "size-tb"] {
                let size = size(id);
                assert!(size.starts_with("99.9\u{a0}"), "{language}: {size:?}");
            }
            let rate = loader.get_args("size-rate", HashMap::from([("size", size("size-mb"))]));
            let read = loader.get_args("disk-read", HashMap::from([("read", rate.clone())]));
            let write = loader.get_args("disk-write", HashMap::from([("write", rate.clone())]));
            assert!(!read.contains(' ') && !write.contains(' '), "{language}: {read:?}, {write:?}");
            let rates = loader.get_args("disk-rates", HashMap::from([("read", rate.clone()), ("write", rate)]));
            assert_eq!(rates, format!("{read}, {write}"), "{language}");
        }
    }
}
