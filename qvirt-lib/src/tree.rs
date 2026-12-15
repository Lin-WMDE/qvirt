// SPDX-License-Identifier: GPL-3.0-only

//! The machines as a tree of their groups, flattened into the rows a list draws: at every level
//! the groups first, then the machines, each by name. A collapsed group shows its own row and
//! nothing under it.

use std::collections::{BTreeMap, HashSet};
use std::hash::BuildHasher;

use crate::{MachineInfo, group};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Group {
        /// The whole path, the group's key.
        path: String,
        /// The last level of the path.
        name: String,
        depth: u16,
        collapsed: bool,
    },
    Machine {
        uuid: String,
        name: String,
        depth: u16,
    },
}

#[derive(Default)]
struct Node<'a> {
    groups: BTreeMap<&'a str, Node<'a>>,
    machines: Vec<&'a MachineInfo>,
}

/// The rows of `machines` (in the order the daemon lists them, by name) with the groups in
/// `collapsed` closed.
#[must_use]
pub fn rows<S: BuildHasher>(machines: &[MachineInfo], collapsed: &HashSet<String, S>) -> Vec<Row> {
    let mut root = Node::default();
    for machine in machines {
        let mut node = &mut root;
        for segment in group::segments(&machine.group) {
            node = node.groups.entry(segment).or_default();
        }
        node.machines.push(machine);
    }
    let mut rows = Vec::new();
    walk(&root, "", 0, collapsed, &mut rows);
    rows
}

fn walk<S: BuildHasher>(
    node: &Node,
    path: &str,
    depth: u16,
    collapsed: &HashSet<String, S>,
    rows: &mut Vec<Row>,
) {
    for (name, child) in &node.groups {
        let path = if path.is_empty() {
            (*name).to_owned()
        } else {
            format!("{path}/{name}")
        };
        let closed = collapsed.contains(&path);
        rows.push(Row::Group {
            path: path.clone(),
            name: (*name).to_owned(),
            depth,
            collapsed: closed,
        });
        if !closed {
            walk(child, &path, depth + 1, collapsed, rows);
        }
    }
    rows.extend(node.machines.iter().map(|machine| Row::Machine {
        uuid: machine.uuid.clone(),
        name: machine.name.clone(),
        depth,
    }));
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{Row, rows};
    use crate::MachineInfo;

    fn machine(name: &str, group: &str) -> MachineInfo {
        MachineInfo {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            state: "stopped".to_owned(),
            group: group.to_owned(),
        }
    }

    fn group(path: &str, name: &str, depth: u16, collapsed: bool) -> Row {
        Row::Group {
            path: path.to_owned(),
            name: name.to_owned(),
            depth,
            collapsed,
        }
    }

    fn row(name: &str, depth: u16) -> Row {
        Row::Machine {
            uuid: format!("uuid-{name}"),
            name: name.to_owned(),
            depth,
        }
    }

    fn machines() -> Vec<MachineInfo> {
        vec![
            machine("alpine", ""),
            machine("db", "Робота/Сервери"),
            machine("desk", "Робота"),
            machine("tmp", "Тест"),
            machine("web", "Робота/Сервери"),
        ]
    }

    #[test]
    fn groups_first_then_machines_at_every_level() {
        assert_eq!(
            rows(&machines(), &HashSet::new()),
            [
                group("Робота", "Робота", 0, false),
                group("Робота/Сервери", "Сервери", 1, false),
                row("db", 2),
                row("web", 2),
                row("desk", 1),
                group("Тест", "Тест", 0, false),
                row("tmp", 1),
                row("alpine", 0),
            ]
        );
    }

    #[test]
    fn a_collapsed_group_hides_everything_under_it() {
        let collapsed = HashSet::from(["Робота".to_owned()]);
        assert_eq!(
            rows(&machines(), &collapsed),
            [
                group("Робота", "Робота", 0, true),
                group("Тест", "Тест", 0, false),
                row("tmp", 1),
                row("alpine", 0),
            ]
        );
    }

    #[test]
    fn untidy_paths_land_in_the_same_group() {
        let machines = vec![machine("a", " Тест "), machine("b", "Тест/")];
        assert_eq!(
            rows(&machines, &HashSet::new()),
            [group("Тест", "Тест", 0, false), row("a", 1), row("b", 1)]
        );
    }
}
