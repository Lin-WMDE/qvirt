// SPDX-License-Identifier: GPL-3.0-only

//! Machine groups. A group is a path of names joined by `/`, `Робота/Сервери`; the empty path is
//! the top level. The daemon stores it, front ends draw the tree from it, and both bring what a
//! person typed into one form with [`normalize`].

/// The longest name of one level of a group.
pub const MAX_SEGMENT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A control character somewhere in the path.
    Control,
    /// One level longer than [`MAX_SEGMENT`] characters.
    TooLong,
}

/// The path in its one form: each level trimmed, empty levels dropped. `" Робота / Сервери/"`
/// becomes `Робота/Сервери`, `"/"` and `""` the top level.
///
/// # Errors
///
/// A control character, or a level longer than [`MAX_SEGMENT`].
pub fn normalize(path: &str) -> Result<String, Error> {
    if path.chars().any(char::is_control) {
        return Err(Error::Control);
    }
    let segments: Vec<&str> = segments(path).collect();
    if segments.iter().any(|segment| segment.chars().count() > MAX_SEGMENT) {
        return Err(Error::TooLong);
    }
    Ok(segments.join("/"))
}

/// The levels of a path, outermost first, trimmed and without empty ones.
pub fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').map(str::trim).filter(|segment| !segment.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{Error, normalize, segments};

    #[test]
    fn paths_come_to_one_form() {
        assert_eq!(normalize(" Робота / Сервери/").as_deref(), Ok("Робота/Сервери"));
        assert_eq!(normalize("Тест").as_deref(), Ok("Тест"));
        assert_eq!(normalize("//a///b//").as_deref(), Ok("a/b"));
        assert_eq!(normalize("/").as_deref(), Ok(""));
        assert_eq!(normalize("").as_deref(), Ok(""));
    }

    #[test]
    fn bad_paths_are_refused() {
        assert_eq!(normalize("a\nb"), Err(Error::Control));
        assert_eq!(normalize(&"x".repeat(65)), Err(Error::TooLong));
        assert!(normalize(&format!("{}/b", "x".repeat(64))).is_ok());
    }

    #[test]
    fn levels() {
        assert_eq!(segments("a/ b /c").collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(segments("").count(), 0);
    }
}
