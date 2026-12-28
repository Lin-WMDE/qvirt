// SPDX-License-Identifier: GPL-3.0-only

//! What every page of the session has together: the daemon, the user's settings and the account.

use qvirt_web_text::Text;
use tokio::sync::{Notify, OnceCell, watch};

use crate::daemon::Daemon;
use crate::model::Account;
use crate::polkit::Passwords;
use crate::screen::Screens;
use crate::settings::{self, Settings, Theme, linger};
use crate::upload::Uploads;

pub struct Shared {
    daemon: OnceCell<Daemon>,
    settings: watch::Sender<Settings>,
    /// The images browsers are sending.
    pub uploads: Uploads,
    /// The screens of machines the pages show.
    pub screens: Screens,
    /// The pages' questions for an administrator's password.
    pub passwords: Passwords,
    language: &'static str,
    words: Text,
    /// A session of the desktop, which has a sign-out of its own.
    desktop: bool,
    user: String,
    host: String,
    restart: Notify,
}

impl Shared {
    pub fn new(settings: Settings, language: &'static str, desktop: bool) -> Self {
        Self {
            daemon: OnceCell::new(),
            settings: watch::Sender::new(settings),
            uploads: Uploads::default(),
            screens: Screens::default(),
            passwords: Passwords::new(crate::locale(language)),
            language,
            words: Text::new(language),
            desktop,
            user: std::env::var("USER").unwrap_or_default(),
            host: std::fs::read_to_string("/proc/sys/kernel/hostname").map(|name| name.trim().to_owned()).unwrap_or_default(),
            restart: Notify::new(),
        }
    }

    /// The daemon, connected to when the first page asks.
    pub async fn daemon(&self) -> zbus::Result<&Daemon> {
        self.daemon.get_or_try_init(Daemon::connect).await
    }

    pub fn words(&self) -> &Text {
        &self.words
    }

    pub fn language(&self) -> &'static str {
        self.language
    }

    pub fn theme(&self) -> Theme {
        self.settings.borrow().theme
    }

    /// The settings, for a page to follow.
    pub fn settings(&self) -> watch::Receiver<Settings> {
        self.settings.subscribe()
    }

    pub fn account(&self) -> Account {
        let keep_running = (!self.desktop).then(|| self.settings.borrow().keep_running);
        Account { user: self.user.clone(), host: self.host.clone(), language: self.language, theme: self.theme(), keep_running }
    }

    /// Changes the settings, here and in their file.
    pub fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.settings.borrow().clone();
        change(&mut settings);
        let path = settings::file();
        settings.save(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        self.settings.send_replace(settings);
        Ok(())
    }

    /// Lets the machines go on after the sign-out, unless the user does not want that.
    pub async fn keep_machines(&self) -> Result<(), String> {
        if self.desktop || !self.settings.borrow().keep_running {
            return Ok(());
        }
        match linger(true).await {
            Ok(true) => self.change(|settings| settings.lingering = true),
            Ok(false) => Ok(()),
            Err(error) => Err(self.words.keep_running_failed(&qvirt_lib::describe(&error))),
        }
    }

    /// Lets the machines end with the sign-out again, when it was the page that kept them: one
    /// who has lingering for another reason keeps it.
    pub async fn release_machines(&self) -> Result<(), String> {
        if self.settings.borrow().lingering {
            linger(false).await.map_err(|error| qvirt_lib::describe(&error))?;
            self.change(|settings| settings.lingering = false)?;
        }
        Ok(())
    }

    /// Has the program start itself anew.
    pub fn restart(&self) {
        self.restart.notify_one();
    }

    pub async fn restarted(&self) {
        self.restart.notified().await;
    }
}
