// SPDX-License-Identifier: GPL-3.0-only

//! What a person reads for a state and a template, as the WMDE window words them.

use qvirt_lib::State;
use qvirt_lib::hardware::{Arch, Board};
use qvirt_lib::template::{Family, Template};

use crate::fl;

/// The name of a state as the window shows it; a state this window does not know yet is
/// `unknown`.
pub fn state(state: Option<State>) -> String {
    match state {
        Some(State::Running) => fl!("state-running"),
        Some(State::Paused) => fl!("state-paused"),
        Some(State::Saved) => fl!("state-saved"),
        Some(State::Stopped) => fl!("state-stopped"),
        None => fl!("unknown"),
    }
}

/// A template's name: the system's own, or what the generic ones stand for, and the edition's
/// bits when it is a 32-bit one, or the processor when it is an ARM one.
pub fn template(template: &Template) -> String {
    let name = match (template.name, template.family) {
        (Some(name), _) => name.to_owned(),
        (None, Family::Linux) => fl!("os-other-linux"),
        (None, Family::Windows | Family::Other | Family::Board) => fl!("os-other"),
    };
    if template.bits32 {
        fl!("os-32-bit", name = name)
    } else if template.hardware.arch == Arch::Aarch64 && template.hardware.board == Board::Generic {
        fl!("os-arm64", name = name)
    } else {
        name
    }
}

/// The line under a machine's name in the list: its state and its system, or the state alone
/// for a machine made before templates.
pub fn summary(machine: &qvirt_lib::MachineInfo) -> String {
    let state = state(machine.state());
    match qvirt_lib::template::find(&machine.os) {
        Some(found) => fl!("machine-summary", state = state, os = template(found)),
        None => state,
    }
}
