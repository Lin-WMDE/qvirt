// SPDX-License-Identifier: GPL-3.0-only

//! The interface text of every frontend, `i18n/<language>/qvirt_ui.ftl`, and [`fl!`], which a
//! frontend calls as `qvirt_ui::fl!`. The macro checks the message ids when it is expanded,
//! against the files `i18n.toml` names in the crate it is expanded in: a frontend keeps an
//! `i18n.toml` that names these files and the `qvirt_ui` domain.

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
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
    // Machine names will go into titles and messages; the bidi isolation marks Fluent wraps
    // them in would reach the window title and the panel as visible boxes.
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
    let localizer = DefaultLocalizer::new(&*LANGUAGE_LOADER, &Localizations);
    let requested_languages = i18n_embed::DesktopLanguageRequester::requested_languages();

    if let Err(error) = localizer.select(&requested_languages) {
        tracing::error!("Error while loading language for QVirt {}", error);
    }
}
