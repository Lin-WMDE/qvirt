// SPDX-License-Identifier: GPL-3.0-only

//! The files of the page, in the program: its scripts and style, noVNC, and the icons, which are
//! those the GTK window carries.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::{EmbeddedFile, RustEmbed};

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Files;

#[derive(RustEmbed)]
#[folder = "../../gtk/res/icons/"]
struct Icons;

/// The application's icon, among others that hicolor lacks.
#[derive(RustEmbed)]
#[folder = "../../../res/icons/hicolor/scalable/apps/"]
struct Logo;

/// A class for every symbolic icon, `i-<name>` without `-symbolic`: the page draws them in the
/// colour of its text, for which their shape goes into a mask.
static ICON_RULES: LazyLock<String> = LazyLock::new(|| {
    let mut names: Vec<_> = Icons::iter().filter_map(|file| file.strip_suffix("-symbolic.svg").map(str::to_owned)).collect();
    names.sort();
    names.iter().fold(String::new(), |mut css, name| {
        let _ = writeln!(css, ".i-{name} {{ mask-image: url(icon/{name}-symbolic.svg); }}");
        css
    })
});

/// An icon as a browser takes it: with the namespace of SVG, which toolkits do without and some of
/// the files lack.
fn picture(data: Cow<'static, [u8]>) -> Cow<'static, [u8]> {
    const SPACE: &str = "xmlns=\"http://www.w3.org/2000/svg\"";
    match std::str::from_utf8(&data) {
        Ok(text) if !text.contains(SPACE) => text.replacen("<svg", &format!("<svg {SPACE}"), 1).into_bytes().into(),
        _ => data,
    }
}

/// `GET /static/<path>`. A browser asks each time whether its copy is still the one, so an
/// update of the package needs no names of versions.
pub async fn file(Path(path): Path<String>, headers: HeaderMap) -> Response {
    if path == "icons.css" {
        return ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], ICON_RULES.as_str()).into_response();
    }
    let found = match path.strip_prefix("icon/") {
        // The icons' directory has a text about their origin as well.
        Some(icon) if icon != "README.md" => Icons::get(icon).or_else(|| Logo::get(icon)),
        Some(_) => None,
        None => Files::get(&path),
    };
    let Some(EmbeddedFile { data, metadata }) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = match path.rsplit_once('.').map(|(_, kind)| kind) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let hash = metadata.sha256_hash();
    let tag = hash[..16].iter().fold(String::from("\""), |mut tag, byte| {
        let _ = write!(tag, "{byte:02x}");
        tag
    }) + "\"";
    let answer = [(header::CONTENT_TYPE, kind.to_owned()), (header::CACHE_CONTROL, "no-cache".to_owned()), (header::ETAG, tag.clone())];
    if headers.get(header::IF_NONE_MATCH).is_some_and(|known| known.as_bytes() == tag.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, answer).into_response();
    }
    let data = if kind == "image/svg+xml" { picture(data) } else { data };
    (answer, data.into_owned()).into_response()
}

#[cfg(test)]
mod tests {
    use super::{Files, ICON_RULES, Icons, Logo, picture};

    #[test]
    fn the_page_has_its_files() {
        for name in ["app.js", "app.css", "screen.js", "novnc/core/rfb.js", "novnc/vendor/pako/lib/zlib/inflate.js", "novnc/LICENSE.txt"] {
            assert!(Files::get(name).is_some(), "{name}");
        }
        assert!(Icons::get("computer.svg").is_some() && Logo::get("fun.wmde.QVirt.svg").is_some());
        assert!(ICON_RULES.contains(".i-media-playback-start { mask-image: url(icon/media-playback-start-symbolic.svg); }"));
    }

    #[test]
    fn every_icon_is_one_a_browser_draws() {
        for name in Icons::iter().filter(|name| name != "README.md") {
            let data = picture(Icons::get(&name).expect("an icon").data);
            let text = std::str::from_utf8(&data).expect("text");
            assert_eq!(text.matches("xmlns=\"http://www.w3.org/2000/svg\"").count(), 1, "{name}");
        }
    }
}
