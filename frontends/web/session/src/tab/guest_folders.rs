// SPDX-License-Identifier: GPL-3.0-only

//! How the shared folders stand in the Windows guest of the machine whose folder's page is open:
//! `qvirt_ui::guest_folders` says when to ask, this asks.

use qvirt_lib::State;
use qvirt_lib::windows::GuestFolders;
use qvirt_ui::guest_folders::{INTERVAL, Next};
use qvirt_ui::sections::Section;
use qvirt_ui::settings::Device;
use qvirt_ui::text;

use super::{Answer, Tab, said};

impl Tab {
    /// Whether a folder's page is in front of somebody and its machine runs, after anything that
    /// may have changed it.
    pub(super) fn follow_guest_folders(&mut self) {
        let shown = self.visible && self.model.section == Section::Hardware && matches!(self.model.device(), Device::Folder(_));
        let machine = self.model.selected().filter(|_| shown).map(|machine| (machine.uuid.clone(), machine.state() == Some(State::Running)));
        if self.model.guest_folders.show(machine.as_ref().map(|(uuid, running)| (uuid.as_str(), *running))) {
            self.ask_guest_folders();
        }
    }

    /// The folders of the machine `uuid` began to be connected, or ended.
    pub(super) fn guest_folders_changed(&mut self, uuid: &str) {
        if self.model.guest_folders.changed(uuid) {
            self.ask_guest_folders();
        }
    }

    /// The time after an answer is over.
    pub(super) fn guest_folders_again(&mut self, turn: u32) {
        if self.model.guest_folders.again(turn) {
            self.ask_guest_folders();
        }
    }

    fn ask_guest_folders(&self) {
        let Some(uuid) = self.model.guest_folders.machine().map(str::to_owned) else { return };
        self.ask(|manager| async move {
            let guest = said(manager.guest_folders(&uuid).await);
            Answer::GuestFolders(uuid, guest)
        });
    }

    pub(super) fn guest_folders_read(&mut self, uuid: &str, guest: Result<GuestFolders, String>) {
        match self.model.guest_folders.answered(uuid, guest) {
            Next::Ask => self.ask_guest_folders(),
            Next::Wait(turn) => self.spawn(async move {
                tokio::time::sleep(INTERVAL).await;
                Answer::AskGuestFolders(turn)
            }),
            Next::Nothing => {}
        }
    }

    /// The button that has Windows connect the folders as drives. It takes minutes, and the daemon
    /// goes on with it when the page is gone.
    pub(super) fn connect_folders(&mut self) {
        let watch = &mut self.model.guest_folders;
        let Some(uuid) = watch.machine().map(str::to_owned).filter(|_| text::windows_folder(watch.answer(), "").connect) else { return };
        watch.connecting();
        self.ask(|manager| async move {
            let connected = said(manager.connect_folders(&uuid).await);
            Answer::FoldersConnected(uuid, connected)
        });
    }

    pub(super) fn folders_connected(&mut self, uuid: &str, connected: Result<GuestFolders, String>) {
        match connected {
            Ok(guest) => self.guest_folders_read(uuid, Ok(guest)),
            // No signal says that it was refused.
            Err(error) => {
                self.guest_folders_changed(uuid);
                self.fail(error);
            }
        }
    }
}
