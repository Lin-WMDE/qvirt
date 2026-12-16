// SPDX-License-Identifier: GPL-3.0-only

//! Sizes and rates as the WMDE stack prints them (libcosmic's `cosmic::units`), so that every
//! frontend prints the same: powers of 1024 labelled B, KB, MB, GB, TB (Б, КБ, МБ, ГБ, ТБ in
//! Ukrainian), as the Windows file manager does. Bytes are whole, values below 100 get one
//! decimal, larger ones are whole again, and the unit steps up once the rounded value would
//! reach 1000: "1000 KB" and "100.0 MB" never appear. The decimal sign is the numeric locale's
//! (`LC_ALL`, then `LC_NUMERIC`, then `LANG`): a comma for Ukrainian. The numbers stay below
//! 1000, so no digit grouping is needed, and no ICU.

use std::sync::LazyLock;

use crate::fl;

/// The largest unit, terabytes.
const LAST_UNIT: usize = 4;

/// The languages whose decimal sign is a comma (CLDR), by their code in a POSIX locale name.
const COMMA_LANGUAGES: &[&str] = &[
    "az", "be", "bg", "bs", "ca", "cs", "da", "de", "el", "es", "et", "eu", "fi", "fr", "gl", "hr", "hu", "hy", "id",
    "is", "it", "ka", "kk", "ky", "lt", "lv", "mk", "nb", "nl", "nn", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sq",
    "sr", "sv", "tr", "uk", "uz", "vi",
];

/// The numeric locale's decimal sign, read once.
static DECIMAL_COMMA: LazyLock<bool> = LazyLock::new(|| {
    ["LC_ALL", "LC_NUMERIC", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .is_some_and(|locale| comma_locale(&locale))
});

/// `uk_UA.UTF-8` writes decimals with a comma, `en_US.UTF-8`, `C` and `POSIX` with a point.
fn comma_locale(locale: &str) -> bool {
    let language = locale.split(['_', '.', '@', '-']).next().unwrap_or_default();
    COMMA_LANGUAGES.contains(&language)
}

/// `bytes` as a size, e.g. "2,5 МБ".
#[must_use]
pub fn size(bytes: u64) -> String {
    let scaled = scale(bytes);
    let value = number(scaled, *DECIMAL_COMMA);
    match scaled.unit {
        0 => fl!("size-b", value = value),
        1 => fl!("size-kb", value = value),
        2 => fl!("size-mb", value = value),
        3 => fl!("size-gb", value = value),
        _ => fl!("size-tb", value = value),
    }
}

/// A transfer rate, e.g. "2,5 МБ/с". Negative and non-finite rates read as zero.
#[must_use]
pub fn rate(bytes_per_second: f64) -> String {
    let bytes = if bytes_per_second.is_finite() && bytes_per_second > 0.0 {
        // reason: a rate is far below what u64 holds; the cast saturates anyway.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bytes = bytes_per_second.round() as u64;
        bytes
    } else {
        0
    };
    fl!("size-rate", size = size(bytes))
}

/// A size reduced to what gets printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scaled {
    /// The printed digits: tenths when `tenths` is set, whole units otherwise.
    digits: u64,
    /// 0 for bytes, 1 for KB and so on up to [`LAST_UNIT`].
    unit: usize,
    tenths: bool,
}

// reason: sizes are far below 2^52 bytes' worth of precision loss that matters to one decimal,
// and the rounded values are small and positive.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn scale(bytes: u64) -> Scaled {
    if bytes < 1000 {
        return Scaled { digits: bytes, unit: 0, tenths: false };
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 1;
    loop {
        // Rounded exactly the way it will be printed, so the thresholds hold after rounding.
        if value < 99.95 {
            return Scaled { digits: (value * 10.0).round() as u64, unit, tenths: true };
        }
        let whole = value.round();
        if whole < 1000.0 || unit == LAST_UNIT {
            return Scaled { digits: whole as u64, unit, tenths: false };
        }
        value /= 1024.0;
        unit += 1;
    }
}

fn number(scaled: Scaled, comma: bool) -> String {
    if !scaled.tenths {
        return scaled.digits.to_string();
    }
    let sign = if comma { ',' } else { '.' };
    format!("{}{sign}{}", scaled.digits / 10, scaled.digits % 10)
}

#[cfg(test)]
mod tests {
    use super::{Scaled, comma_locale, number, scale};

    fn printed(bytes: u64, comma: bool) -> (String, usize) {
        let scaled = scale(bytes);
        (number(scaled, comma), scaled.unit)
    }

    #[test]
    fn sizes_scale_as_the_stack_prints_them() {
        assert_eq!(printed(0, false), ("0".into(), 0));
        assert_eq!(printed(999, false), ("999".into(), 0));
        // 1000 bytes is no "1000 B": the next unit, in tenths.
        assert_eq!(printed(1000, false), ("1.0".into(), 1));
        assert_eq!(printed(2560, true), ("2,5".into(), 1));
        assert_eq!(printed(100 * 1024, false), ("100".into(), 1));
        // 999.5 KB would round to 1000 KB: it is 1.0 MB.
        assert_eq!(printed(1_023_488, false), ("1.0".into(), 2));
        assert_eq!(printed(2 << 30, false), ("2.0".into(), 3));
        assert_eq!(printed(8 << 30, true), ("8,0".into(), 3));
        assert_eq!(printed(u64::MAX, false).1, 4);
        assert_eq!(scale(1536), Scaled { digits: 15, unit: 1, tenths: true });
    }

    #[test]
    fn the_numeric_locale_names_the_decimal_sign() {
        assert!(comma_locale("uk_UA.UTF-8"));
        assert!(comma_locale("de_DE@euro"));
        assert!(!comma_locale("en_US.UTF-8"));
        assert!(!comma_locale("C"));
        assert!(!comma_locale("POSIX"));
    }
}
