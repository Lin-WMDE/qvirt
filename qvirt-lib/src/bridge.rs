// SPDX-License-Identifier: GPL-3.0-only

//! The host's bridges a card can join, so the machine sits in the host's own network as
//! VirtualBox's "Bridged Adapter" puts it. QEMU's `-netdev bridge` starts `qemu-bridge-helper`,
//! which runs as root (set user id, or with `cap_net_admin`), makes the card's tap device and
//! puts it on the bridge, if its ACL file, `/etc/qemu/bridge.conf`, allows the bridge: QVirt
//! needs no root of its own. The bridge itself is the host's to make, with the host's network
//! manager; a Wi-Fi card cannot be a bridge's port in station mode, so a bridge over Wi-Fi
//! carries nothing.
//!
//! What the daemon finds on the host is `qvirtd`'s; this is what the bus and the frontends share.

use std::path::Path;

use serde::{Deserialize, Serialize};
use zbus::zvariant::Type;

/// Where distributions put QEMU's helper: Arch and Debian, then Fedora and openSUSE.
pub const HELPERS: &[&str] = &[
    "/usr/lib/qemu/qemu-bridge-helper",
    "/usr/libexec/qemu-bridge-helper",
    "/usr/local/libexec/qemu-bridge-helper",
];

/// The helper's ACL file.
pub const ACL_FILE: &str = "/etc/qemu/bridge.conf";

/// How deep `include` may go: the helper has no limit, a loop would never end.
const INCLUDE_DEPTH: usize = 8;

/// The helper as QVirt finds it: `HostBridges`' `helper`.
pub mod helper {
    /// The helper is there and runs as root.
    pub const OK: &str = "ok";
    /// None of [`super::HELPERS`] is there: QEMU's helper is not installed.
    pub const MISSING: &str = "missing";
    /// The helper is there but neither set user id root nor given `cap_net_admin`.
    pub const NOT_ROOT: &str = "not-root";
}

/// A bridge of the host: `HostBridges`' `(sbbb)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct BridgeInfo {
    /// The bridge's device name, `br0`.
    pub name: String,
    /// The ACL file allows it; false too when the file could not be read (`acl_read`).
    pub allowed: bool,
    /// One of its ports is a Wi-Fi card: the guest will most likely get nothing through it.
    pub wireless: bool,
    /// It has a port at all: a bridge without one reaches the host alone.
    pub ports: bool,
}

/// What `HostBridges` answers: `(ssb a(sbbb))`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Bridges {
    /// [`helper`]'s state.
    pub helper: String,
    /// The helper's path; empty when it is missing.
    pub helper_path: String,
    /// The ACL file and every file it includes could be read; when not, the helper decides at
    /// the start and `allowed` is false.
    pub acl_read: bool,
    pub bridges: Vec<BridgeInfo>,
}

impl Bridges {
    /// The bridges a card may join: there and allowed, or all there are when the ACL file could
    /// not be read, which is left to the helper, as `Start` leaves it.
    pub fn usable(&self) -> impl Iterator<Item = &BridgeInfo> {
        self.bridges.iter().filter(|bridge| bridge.allowed || !self.acl_read)
    }
}

/// A rule of the ACL file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    Allow(String),
    AllowAll,
    Deny(String),
    DenyAll,
}

/// The rules of the ACL file at `path` and of the files it includes, in order, as the helper
/// reads them: `#` begins a comment, a line is a command and its argument - `allow NAME|all`,
/// `deny NAME|all`, `include FILE`. `read` reads a file.
///
/// # Errors
///
/// A file cannot be read, includes go deeper than [`INCLUDE_DEPTH`], or a line is one the
/// helper would refuse - then it refuses every bridge.
pub fn parse_acl(path: &Path, read: &mut dyn FnMut(&Path) -> std::io::Result<String>) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    parse_into(path, read, 0, &mut rules)?;
    Ok(rules)
}

fn parse_into(
    path: &Path,
    read: &mut dyn FnMut(&Path) -> std::io::Result<String>,
    depth: usize,
    rules: &mut Vec<Rule>,
) -> Result<(), String> {
    if depth > INCLUDE_DEPTH {
        return Err(format!("{} includes files deeper than {INCLUDE_DEPTH}", path.display()));
    }
    let text = read(path).map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
    for line in text.lines() {
        // As the helper reads it: a line that begins with '#' is a comment, a '#' after a rule is
        // part of its argument.
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (command, argument) = line.split_once(char::is_whitespace).map_or((line, ""), |(command, argument)| (command, argument.trim()));
        if argument.is_empty() {
            return Err(format!("{}: '{line}' has no argument", path.display()));
        }
        match (command, argument) {
            ("allow", "all") => rules.push(Rule::AllowAll),
            ("allow", name) => rules.push(Rule::Allow(name.to_owned())),
            ("deny", "all") => rules.push(Rule::DenyAll),
            ("deny", name) => rules.push(Rule::Deny(name.to_owned())),
            ("include", file) => parse_into(Path::new(file), read, depth + 1, rules)?,
            _ => return Err(format!("{}: '{line}' is no rule the helper knows", path.display())),
        }
    }
    Ok(())
}

/// The helper lets a card join `bridge`: some rule allows it and none denies it, whatever their
/// order - a deny always wins.
#[must_use]
pub fn allowed(rules: &[Rule], bridge: &str) -> bool {
    let allow = rules.iter().any(|rule| matches!(rule, Rule::AllowAll) || matches!(rule, Rule::Allow(name) if name == bridge));
    let deny = rules.iter().any(|rule| matches!(rule, Rule::DenyAll) || matches!(rule, Rule::Deny(name) if name == bridge));
    allow && !deny
}

/// A bridge's name as Linux takes a device's: 1 to 15 bytes, no `/`, no blank, not `.` or `..`.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name != "."
        && name != ".."
        && name.chars().all(|character| character.is_ascii_graphic() && character != '/' && character != ':')
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Rule, allowed, parse_acl, valid_name};

    #[test]
    fn the_acl_reads_as_the_helper_reads_it() {
        let mut read = |path: &Path| match path.to_str() {
            Some("/etc/qemu/bridge.conf") => Ok("  # the LAN\nallow br0\n\n  allow virbr0\ninclude /etc/qemu/user.conf\nallow br2 # no comment\n".to_owned()),
            Some("/etc/qemu/user.conf") => Ok("deny virbr0\nallow\tbr1\n".to_owned()),
            Some("/etc/qemu/loop.conf") => Ok("include /etc/qemu/loop.conf\n".to_owned()),
            Some("/etc/qemu/bad.conf") => Ok("permit br0\n".to_owned()),
            _ => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        };
        let rules = parse_acl(Path::new("/etc/qemu/bridge.conf"), &mut read).unwrap();
        assert_eq!(rules.len(), 5);
        assert_eq!(rules[3], Rule::Allow("br1".into()));
        // A '#' after a rule is no comment: the helper allows a bridge named "br2 # no comment".
        assert_eq!(rules[4], Rule::Allow("br2 # no comment".into()));
        // A deny wins whatever comes first; no rule is no.
        assert!(allowed(&rules, "br0") && allowed(&rules, "br1"));
        assert!(!allowed(&rules, "virbr0") && !allowed(&rules, "br2") && !allowed(&rules, "br3"));
        assert!(allowed(&[Rule::AllowAll], "any") && !allowed(&[Rule::AllowAll, Rule::DenyAll], "any"));
        assert!(!allowed(&[Rule::AllowAll, Rule::Deny("br0".into())], "br0"));

        assert!(parse_acl(Path::new("/etc/qemu/loop.conf"), &mut read).unwrap_err().contains("deeper"));
        assert!(parse_acl(Path::new("/etc/qemu/bad.conf"), &mut read).unwrap_err().contains("no rule"));
        assert!(parse_acl(Path::new("/etc/qemu/softer.conf"), &mut read).unwrap_err().contains("cannot be read"));

        assert!(valid_name("br0") && valid_name("virbr0") && valid_name("br-lan.10"));
        assert!(!valid_name("") && !valid_name("bridge-of-the-lan") && !valid_name("br 0") && !valid_name("..") && !valid_name("a/b"));
    }
}
