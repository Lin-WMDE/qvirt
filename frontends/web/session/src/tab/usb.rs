// SPDX-License-Identifier: GPL-3.0-only

//! The USB devices of the host for the selected machine: giving them, taking them away, and the
//! password that giving one may take, see `crate::polkit`.

use std::sync::Arc;

use qvirt_lib::usb::{LinkState, MachineDevice};
use qvirt_lib::{ManagerProxy, State, describe, is_by_user};
use qvirt_ui::sections::Section;
use qvirt_ui::usb::{Devices, Request};
use tokio::sync::broadcast;
use tokio::sync::mpsc::UnboundedSender;

use super::{Answer, Tab, said};
use crate::daemon::Change;
use crate::model::Dialog;
use crate::password::{Said, Secret};
use crate::password_view::WHO;
use crate::polkit::{Asking, unavailable};
use crate::shared::Shared;

/// What a machine may need of its page when it gets a QEMU, for those who start one.
pub(super) struct Start {
    shared: Arc<Shared>,
    manager: ManagerProxy<'static>,
    uuid: String,
    page: UnboundedSender<Said>,
    asking: Option<Asking>,
}

impl Start {
    /// Has the machine go on after the sign-out and the page asked for the passwords of its
    /// devices. What of it fails goes to `answers`: the machine starts all the same.
    pub(super) async fn prepare(shared: Arc<Shared>, manager: &ManagerProxy<'static>, uuid: &str, page: UnboundedSender<Said>, answers: &UnboundedSender<Answer>) -> Self {
        let fail = |error: String| {
            // The page may be closed by now.
            let _ = answers.send(Answer::Failed(error));
        };
        if let Err(error) = shared.keep_machines().await {
            fail(error);
        }
        // Without a device plugged in nobody is asked. A machine that goes back to a snapshot may
        // have one now: it gets that anew, as after a start.
        let mut asking = None;
        if stands(manager, uuid, &[LinkState::Ready, LinkState::Connected, LinkState::Failed]).await {
            match shared.passwords.begin(manager, uuid, &page).await {
                Ok(begun) => asking = Some(begun),
                Err(error) => fail(unavailable(&error, shared.words())),
            }
        }
        Self { shared, manager: manager.clone(), uuid: uuid.to_owned(), page, asking }
    }

    /// The machine runs. The daemon connects its devices after it has said so: the page can be
    /// asked until each of them is in the guest or is not.
    pub(super) fn follow(self) {
        if self.asking.is_some() {
            tokio::spawn(self.settled());
        }
    }

    /// Returns when no device is on its way any more, the machine stopped, or there is nobody left
    /// to ask: the page is closed, or the daemon is another one.
    async fn settled(self) {
        let Ok(daemon) = self.shared.daemon().await else { return };
        let mut changes = daemon.changes();
        while self.waits().await {
            loop {
                let change = tokio::select! {
                    () = self.page.closed() => return,
                    change = changes.recv() => change,
                };
                match change {
                    Ok(Change::Usb | Change::Machines) | Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Ok(Change::Daemon) | Err(broadcast::error::RecvError::Closed) => return,
                    Ok(_) => {}
                }
            }
        }
    }

    async fn waits(&self) -> bool {
        let machines = self.manager.list_machines().await;
        let runs = machines.is_ok_and(|machines| machines.iter().any(|machine| machine.uuid == self.uuid && machine.state().is_some_and(State::alive)));
        // One that is stopped has its devices ready for good.
        runs && stands(&self.manager, &self.uuid, &[LinkState::Ready, LinkState::Connecting]).await
    }
}

/// Whether a device of the machine is in one of `states`.
async fn stands(manager: &ManagerProxy<'static>, uuid: &str, states: &[LinkState]) -> bool {
    match manager.machine_usb(uuid).await {
        Ok(devices) => devices.iter().filter_map(MachineDevice::state).any(|state| states.contains(&state)),
        Err(error) => {
            tracing::warn!("the USB devices of {uuid} are not known: {error}");
            false
        }
    }
}

async fn read_devices(manager: &ManagerProxy<'static>, uuid: &str) -> zbus::Result<Box<Devices>> {
    let (host, machine) = (manager.host_usb().await?, manager.machine_usb(uuid).await?);
    Ok(Box::new(Devices::new(host, machine, &manager.machine_details(uuid).await?)))
}

impl Tab {
    /// For the page of the USB controller and the menu over the screen.
    pub(super) fn read_usb(&mut self) {
        let Some(uuid) = self.model.selected.clone().filter(|_| matches!(self.model.section, Section::Hardware | Section::Screen)) else { return };
        if self.questions.usb.ask() {
            self.ask(|manager| async move {
                let devices = read_devices(&manager, &uuid).await;
                Answer::Usb(uuid, said(devices))
            });
        }
    }

    pub(super) fn usb_read(&mut self, uuid: String, devices: Result<Box<Devices>, String>) {
        let again = self.questions.usb.answered();
        self.model.usb = match devices {
            Ok(devices) => Some((uuid, *devices)),
            // The machine may be gone, or `qvirt-usb` not there: the page does without them.
            Err(error) => {
                tracing::warn!("no USB devices for {uuid}: {error}");
                None
            }
        };
        if again {
            self.read_usb();
        }
    }

    /// Does what a button of the page or a line of the menu asks, `<uuid>/<port>` to give a device
    /// and `<uuid>/<port>/<id>` to take it away. The other buttons do not wait for it.
    pub(super) fn change_usb(&mut self, act: &str, arg: &str) {
        let mut parts = arg.splitn(3, '/').map(str::to_owned);
        let (Some(uuid), Some(port)) = (parts.next(), parts.next()) else { return };
        let request = match (act, parts.next()) {
            ("usb-attach", None) => Request::Attach { port },
            ("usb-detach", Some(id)) => Request::Detach { port, id },
            _ => {
                tracing::warn!("the page asked for {act:?} of {arg:?}");
                return;
            }
        };
        // Of the machine the page shows, as the person saw it.
        let Some(machine) = self.model.selected().filter(|machine| machine.uuid == uuid) else { return };
        let alive = machine.state().is_some_and(State::alive);
        let (shared, page) = (Arc::clone(&self.shared), self.page.clone());
        self.ask(|manager| async move {
            let done = match request {
                Request::Attach { port } => {
                    // A machine that does not run is given it for later, which takes no password.
                    let asking = if alive { shared.passwords.begin(&manager, &uuid, &page).await.map(Some) } else { Ok(None) };
                    match asking {
                        // The daemon may be waiting for a password asked on the desktop. A page
                        // that is closed meanwhile asks nobody any more, and another one can.
                        Ok(_asking) => tokio::select! {
                            done = manager.attach_usb(&uuid, &port) => done,
                            () = page.closed() => return Answer::Fine,
                        },
                        Err(error) => return Answer::Failed(unavailable(&error, shared.words())),
                    }
                }
                Request::Detach { port, id } => manager.detach_usb(&uuid, &port, &id).await,
            };
            match done {
                // Whoever closed the question knows it.
                Err(error) if !is_by_user(&error) => Answer::Failed(describe(&error)),
                _ => Answer::Fine,
            }
        });
    }

    /// What the question for a password says.
    pub(super) fn said(&mut self, said: Said) {
        match said {
            Said::Asked(shown, replies) => (self.model.password, self.replies) = (Some(shown), Some(replies)),
            // Of a question the page has closed it may still be on its way.
            Said::Changed(shown) => {
                if let Some(before) = self.model.password.as_mut().filter(|before| before.number == shown.number) {
                    *before = shown;
                }
            }
            Said::Over => self.close_password(),
            Said::Refused(notes) => {
                self.close_password();
                let words = std::iter::once(self.shared.words().password_refused()).chain(notes);
                self.model.dialog = Some(Dialog::Error(words.collect::<Vec<_>>().join("\n\n")));
            }
            Said::Failed(error) => {
                self.close_password();
                self.fail(self.shared.words().password_unavailable(&error));
            }
        }
    }

    /// The question ends when it finds that nobody can answer.
    pub(super) fn close_password(&mut self) {
        (self.model.password, self.replies) = (None, None);
    }

    /// Sends the question `number` what was typed; one asked meanwhile does not get it.
    pub(super) fn give_password(&mut self, number: &str, secret: Secret) {
        let Some(shown) = self.model.password.as_mut().filter(|shown| shown.number.to_string() == number) else { return };
        let Some(reply) = shown.answer(secret) else { return };
        if self.replies.as_ref().is_none_or(|replies| replies.send(reply).is_err()) {
            self.close_password();
        }
    }

    /// Chooses whose password it is.
    pub(super) fn edit_password(&mut self, field: &str, value: &str) -> bool {
        let Some(shown) = self.model.password.as_mut().filter(|shown| field == WHO && shown.chooses()) else { return false };
        let place = value.parse().ok().filter(|place| *place < shown.people.len());
        place.map(|place| shown.chosen = place).is_some()
    }
}
