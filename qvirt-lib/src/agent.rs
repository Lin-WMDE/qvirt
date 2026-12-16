// SPDX-License-Identifier: GPL-3.0-only

//! What a machine lets the guest agent do for it: the `[agent]` table of `machine.toml`. Both
//! are on unless switched off, and a machine with both on writes no table. Neither changes the
//! hardware, so either one changes while the machine runs.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentUse {
    /// The guest's clock is set to the host's by the agent after a saved state is restored and
    /// after a pause ends: the guest's clock stood still meanwhile.
    #[serde(skip_serializing_if = "is_on")]
    pub sync_time: bool,
    /// `Shutdown` asks the agent to power the guest off, and presses the ACPI power button only
    /// when it does not answer or refuses; off, `Shutdown` is the ACPI power button alone.
    #[serde(skip_serializing_if = "is_on")]
    pub shutdown: bool,
}

impl Default for AgentUse {
    fn default() -> Self {
        Self { sync_time: true, shutdown: true }
    }
}

impl AgentUse {
    /// Both on: the machine writes no `[agent]` table.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

// reason: serde's skip_serializing_if hands the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_on(on: &bool) -> bool {
    *on
}
