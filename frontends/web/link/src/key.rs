// SPDX-License-Identifier: GPL-3.0-only

//! The key of an agent, `qvirt_<number of the user>_<64 hexadecimal digits>`: whose machines it is
//! for and 256 bits nobody guesses. The number is for the server, which takes the agent to a
//! process of that user; whether there is such a key is that process's to say.

/// What every key begins with.
const PREFIX: &str = "qvirt_";
/// The length of its secret part, in hexadecimal digits.
const SECRET: usize = 64;

/// The key of the user `uid` with `secret` in it.
#[must_use]
pub fn of(uid: u32, secret: [u8; SECRET / 2]) -> String {
    use std::fmt::Write as _;
    let mut key = format!("{PREFIX}{uid}_");
    for byte in secret {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// The key in the header `Authorization` of a request and whose it is; `None` when what is there
/// is no key at all.
#[must_use]
pub fn read(authorization: &str) -> Option<(&str, u32)> {
    let (scheme, key) = authorization.split_once(' ')?;
    let key = key.trim();
    let (uid, secret) = key.strip_prefix(PREFIX)?.split_once('_')?;
    let whole = scheme.eq_ignore_ascii_case("Bearer") && secret.len() == SECRET && secret.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'));
    // One form of a number: another would be another key.
    let number: u32 = uid.parse().ok().filter(|number: &u32| number.to_string() == uid)?;
    whole.then_some((key, number))
}

#[cfg(test)]
mod tests {
    use super::{of, read};

    #[test]
    fn a_key_names_its_user() {
        let key = of(1000, [0xa5; 32]);
        assert_eq!(key.len(), "qvirt_1000_".len() + 64);
        assert_eq!(read(&format!("Bearer {key}")), Some((key.as_str(), 1000)));
        assert_eq!(read(&format!("bearer  {key} ")), Some((key.as_str(), 1000)));
        let digits = "a5".repeat(32);
        let wrong = [
            key.clone(),
            format!("Basic {key}"),
            format!("Bearer {key}0"),
            format!("Bearer {}", key.to_uppercase()),
            format!("Bearer qvirt_01000_{digits}"),
            format!("Bearer qvirt_+1000_{digits}"),
            format!("Bearer qvirt_4294967296_{digits}"),
            format!("Bearer qvirt__{digits}"),
            format!("Bearer qvirt_1000_../{}", &digits[3..]),
            "Bearer ".to_owned(),
            String::new(),
        ];
        for wrong in wrong {
            assert_eq!(read(&wrong), None, "{wrong}");
        }
    }
}
