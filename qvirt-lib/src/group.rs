// SPDX-License-Identifier: GPL-3.0-only

//! Machine groups: one level, a group is a name and nothing more; the empty name is no group.
//! The daemon stores it, front ends list the machines by it ([`arrange`]), and both bring what
//! a person typed into one form with [`normalize`].

use crate::MachineInfo;

/// The longest group name.
pub const MAX_LENGTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A control character in the name.
    Control,
    /// Longer than [`MAX_LENGTH`] characters.
    TooLong,
}

/// The name in its one form: trimmed. A blank name is no group.
///
/// # Errors
///
/// A control character, or a name longer than [`MAX_LENGTH`].
pub fn normalize(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.chars().any(char::is_control) {
        return Err(Error::Control);
    }
    if name.chars().count() > MAX_LENGTH {
        return Err(Error::TooLong);
    }
    Ok(name.to_owned())
}

/// The machines as a list shows them: those without a group first, then each group by name;
/// inside a group the machines keep the order they came in (the daemon's, by name). The first
/// group's name is empty when there are machines without a group.
#[must_use]
pub fn arrange(machines: &[MachineInfo]) -> Vec<(&str, Vec<&MachineInfo>)> {
    let mut groups: Vec<(&str, Vec<&MachineInfo>)> = Vec::new();
    for machine in machines {
        let name = machine.group.trim();
        match groups.iter_mut().find(|(group, _)| *group == name) {
            Some((_, members)) => members.push(machine),
            None => groups.push((name, vec![machine])),
        }
    }
    // The empty name sorts first, which puts the machines without a group on top.
    groups.sort_by(|a, b| a.0.cmp(b.0));
    groups
}

#[cfg(test)]
mod tests {
    use super::{Error, arrange, normalize};
    use crate::MachineInfo;

    #[test]
    fn names_are_trimmed() {
        assert_eq!(normalize("  Робота ").as_deref(), Ok("Робота"));
        assert_eq!(normalize("a/b").as_deref(), Ok("a/b"));
        assert_eq!(normalize("   ").as_deref(), Ok(""));
    }

    #[test]
    fn bad_names_are_refused() {
        assert_eq!(normalize("a\nb"), Err(Error::Control));
        assert_eq!(normalize(&"x".repeat(65)), Err(Error::TooLong));
        assert!(normalize(&"x".repeat(64)).is_ok());
    }

    fn machine(name: &str, group: &str) -> MachineInfo {
        MachineInfo {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            state: "stopped".to_owned(),
            group: group.to_owned(),
            os: String::new(),
            icon: String::new(),
        }
    }

    fn names<'a>(groups: &[(&'a str, Vec<&'a MachineInfo>)]) -> Vec<(&'a str, Vec<&'a str>)> {
        groups
            .iter()
            .map(|(group, members)| (*group, members.iter().map(|m| m.name.as_str()).collect()))
            .collect()
    }

    #[test]
    fn machines_without_a_group_come_first_then_groups_by_name() {
        let machines = vec![
            machine("alpine", ""),
            machine("db", "Сервери"),
            machine("desk", "Робота"),
            machine("tmp", "Lab"),
            machine("web", "Сервери"),
        ];
        assert_eq!(
            names(&arrange(&machines)),
            [
                ("", vec!["alpine"]),
                ("Lab", vec!["tmp"]),
                ("Робота", vec!["desk"]),
                ("Сервери", vec!["db", "web"]),
            ]
        );
    }

    #[test]
    fn no_empty_first_group_when_every_machine_has_one() {
        let machines = vec![machine("db", "Сервери"), machine("web", " Сервери ")];
        assert_eq!(names(&arrange(&machines)), [("Сервери", vec!["db", "web"])]);
    }
}
