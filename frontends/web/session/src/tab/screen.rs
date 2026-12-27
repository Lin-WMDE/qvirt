// SPDX-License-Identifier: GPL-3.0-only

//! What the page does round the screen of the selected machine: its lights, its menus, and the
//! room there is for it. The screen itself has a WebSocket of its own, see `crate::screen`.

use std::sync::Arc;
use std::time::Instant;

use qvirt_lib::MachineChanges;
use qvirt_lib::stats::DeviceActivity;
use qvirt_ui::lights::devices_after;
use qvirt_ui::screen_menu::{Fit, guest_size};

use super::{Answer, Tab, said};
use crate::screen::Room;
use crate::shared::Shared;

/// How large the screen of a machine may be in this page, for a guest that is to fit it.
pub(super) struct Place {
    shared: Arc<Shared>,
    /// The page among the others.
    page: u64,
    /// The machine whose screen the browser measured, and what came of it.
    measured: Option<Room>,
    /// What the screens were told.
    told: Option<Room>,
}

impl Place {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        Self { page: shared.screens.page(), shared, measured: None, told: None }
    }

    /// The screen of `uuid` has `<width>x<height>` pixels of the browser's; it says so when that
    /// changes and when somebody begins to use the screen.
    pub(super) fn measure(&mut self, uuid: &str, size: &str) {
        let size = size.split_once('x').and_then(|(width, height)| guest_size(width.parse().ok()?, height.parse().ok()?, 1.0));
        self.measured = size.map(|size| Room { uuid: uuid.to_owned(), size, used: Instant::now() });
    }

    fn tell(&mut self, wanted: Option<&String>) {
        let room = self.measured.clone().filter(|room| Some(&room.uuid) == wanted);
        if room != self.told {
            self.shared.screens.fit(self.page, room.clone());
            self.told = room;
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.shared.screens.fit(self.page, None);
    }
}

impl Tab {
    /// The room for the screen the page shows now, after anything that may have changed it.
    pub(super) fn follow_room(&mut self) {
        self.room.tell(self.model.lit().filter(|_| self.model.fit() == Fit::On));
    }

    pub(super) fn watches_lights(&self) -> bool {
        self.visible && self.model.lit().is_some()
    }

    pub(super) fn read_lights(&mut self) {
        let Some(uuid) = self.model.lit().cloned() else { return };
        // A slow answer is not asked for twice.
        if !self.questions.devices.asked && self.questions.devices.ask() {
            self.ask(|manager| async move {
                let devices = manager.device_activity(&uuid).await;
                Answer::Devices(uuid, said(devices))
            });
        }
    }

    pub(super) fn devices_read(&mut self, uuid: String, devices: Result<Vec<DeviceActivity>, String>) {
        self.questions.devices.answered();
        match devices {
            Ok(devices) => {
                let before = self.model.devices.take().filter(|(of, _)| *of == uuid).map(|(_, before)| before).unwrap_or_default();
                self.model.devices = Some((uuid, devices_after(&before, devices)));
            }
            // The machine may be stopping, so this is no message.
            Err(error) => tracing::debug!("no lights for {uuid}: {error}"),
        }
    }

    /// Plugs the cable of a network card, `<uuid>/<card>`, in or pulls it out: every card goes, as
    /// the page shows them, with that one's cable the other way.
    pub(super) fn turn_cable(&mut self, card: &str) {
        let Some(index) = self.device_of(card).filter(|_| !self.model.busy) else { return };
        let Some(mut networks) = self.model.facts().map(|facts| facts.networks.clone()) else { return };
        let Some(card) = networks.get_mut(index) else { return };
        card.link = !card.link;
        self.update_machine(MachineChanges { networks: Some(networks), ..MachineChanges::default() });
    }

    /// Has the screen of the machine follow the page and the windows that show it, or no longer.
    pub(super) fn turn_fit(&mut self, uuid: &str) {
        if self.model.selected.as_deref() != Some(uuid) || self.model.busy || self.model.fit() == Fit::Unsupported {
            return;
        }
        let fit = self.model.fit() == Fit::Off;
        self.update_machine(MachineChanges { fit_screen: Some(fit), ..MachineChanges::default() });
    }

    /// Presses the keys of the W3C codes `codes`, one after another with spaces between, together.
    pub(super) fn chord(&self, uuid: &str, codes: &str) {
        if self.model.lit().is_none_or(|lit| lit != uuid) || !self.shared.screens.chord(uuid, &codes.split(' ').collect::<Vec<_>>()) {
            tracing::debug!("nobody took the keys {codes:?}");
        }
    }
}
