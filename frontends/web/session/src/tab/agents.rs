// SPDX-License-Identifier: GPL-3.0-only

//! The keys of agents: the dialog's buttons, and the files behind it.

use std::io;
use std::sync::Arc;

use jiff::Timestamp;

use super::{Answer, Tab};
use crate::keys::{self, Listed};
use crate::model::Dialog;
use crate::{agents, agents_view};

impl Tab {
    pub(super) fn agents(&mut self, act: &str, id: &str) {
        match act {
            "agents" => {
                self.model.agents = Some(agents_view::Agents::default());
                self.read_keys();
            }
            "agents-close" => self.model.agents = None,
            "agents-done" => {
                if let Some(agents) = &mut self.model.agents {
                    agents.done();
                }
            }
            "agents-create" => self.create_key(),
            "agents-revoke" => {
                let name = self.model.agents.as_ref().and_then(|agents| agents.keys.iter().find(|listed| listed.id == id)).map(|listed| listed.key.name.clone());
                if let Some(name) = name {
                    self.model.dialog = Some(Dialog::Revoke { id: id.to_owned(), name });
                }
            }
            "agents-revoke-confirmed" => {
                self.model.dialog = None;
                let id = id.to_owned();
                self.spawn(async move {
                    match files(move || keys::revoke(&keys::directory(), &id)).await {
                        Ok(()) => Answer::Revoked,
                        Err(error) => Answer::Failed(error),
                    }
                });
            }
            _ => tracing::warn!("the page asked for {act:?}"),
        }
    }

    /// Reads the keys while the dialog shows them.
    pub(super) fn read_keys(&mut self) {
        if self.model.agents.is_some() && self.questions.keys.ask() {
            self.spawn(async { Answer::Keys(files(|| keys::list(&keys::directory())).await) });
        }
    }

    pub(super) fn keys_read(&mut self, keys: Result<Vec<Listed>, String>) {
        let again = self.questions.keys.answered();
        match keys {
            Ok(keys) => {
                if let Some(agents) = &mut self.model.agents {
                    agents.keys = keys;
                }
            }
            Err(error) => self.fail(error),
        }
        if again {
            self.read_keys();
        }
    }

    /// Makes the key the fields say, and has a process answer who comes with it.
    fn create_key(&mut self) {
        let Some(key) = self.model.agents.as_mut().and_then(|agents| agents.submit(Timestamp::now())) else { return };
        let shared = Arc::clone(&self.shared);
        let answers = self.answers.clone();
        self.ask(|manager| async move {
            let made = files(move || {
                let directory = keys::directory();
                let first = !keys::any(&directory);
                Ok((keys::make(&directory, &key)?, first))
            });
            let made = made.await;
            if let Ok((_, first)) = made {
                // The agent comes when nobody is signed in, too. The key is good all the same.
                let kept = shared.keep_machines().await;
                let started = agents::start(&manager, first).await.map_err(|error| shared.words().agents_failed(&qvirt_lib::describe(&error)));
                for error in [kept.err(), started.err()].into_iter().flatten() {
                    let _ = answers.send(Answer::Failed(error));
                }
            }
            Answer::KeyMade(made.map(|(secret, _)| secret))
        });
    }

    pub(super) fn key_made(&mut self, made: Result<String, String>) {
        let (secret, error) = match made {
            Ok(secret) => (Some(secret), None),
            Err(error) => (None, Some(error)),
        };
        if let Some(agents) = &mut self.model.agents {
            agents.made(secret);
        }
        if let Some(error) = error {
            self.fail(error);
        }
        self.read_keys();
    }
}

/// Does `work` with the files of the keys.
async fn files<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await.map_err(io::Error::other).and_then(|done| done);
    done.map_err(|error| format!("{}: {error}", keys::directory().display()))
}
