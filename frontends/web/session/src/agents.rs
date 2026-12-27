// SPDX-License-Identifier: GPL-3.0-only

//! The process that answers the agents of a user (`--agents`), a unit of the user's own systemd:
//! an agent comes when nobody is signed in, so its machines are not the page's to show it. The
//! server hands over the connections, as it does to a page, and knows no key; whether there is
//! such a one and what it may do is looked up here for every request. With the last key the
//! process ends.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::{io, thread};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use qvirt_lib::ManagerProxy;
use qvirt_web_link::{AGENTS, AGENTS_PATH, key};
use qvirt_web_mcp::Policy;
use tokio::sync::OnceCell;
use tokio::time::interval;

use crate::keys::{self, Key};
use crate::store::{self, Store};

/// The unit that runs it.
const UNIT: &str = "qvirt-web-mcp.service";
/// How long it waits for the server, at first and at most.
const WAIT: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(60);
/// How often it looks whether there are keys still.
const LOOK: Duration = Duration::from_secs(5);

/// Answers the agents until there is no key any more. When the server is gone, `Ok(true)`: the
/// next one may come with another program.
pub fn run() -> io::Result<bool> {
    if !connect() {
        return Ok(false);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let again = runtime.block_on(async {
        let gone = async {
            let mut look = interval(LOOK);
            while keys::any(&keys::directory()) {
                look.tick().await;
            }
        };
        tokio::select! {
            () = crate::serve(router(Arc::default())) => true,
            () = gone => false,
        }
    });
    runtime.shutdown_background();
    if again {
        // A server that takes the process and lets go of it at once is not asked all the time.
        thread::sleep(WAIT);
    }
    Ok(again)
}

/// Offers the process to the server, which may not be there yet; `false` when there is no key
/// to do it for.
fn connect() -> bool {
    let mut pause = WAIT;
    loop {
        if !keys::any(&keys::directory()) {
            return false;
        }
        match crate::offer(AGENTS) {
            Ok(()) => return true,
            Err(error) if pause == WAIT => tracing::warn!("agents get no answer: {error}"),
            Err(error) => tracing::debug!("{error}"),
        }
        thread::sleep(pause);
        pause = (pause * 2).min(LONGEST);
    }
}

/// Has the unit run for a key that was made just now. For the `first` one it starts anew: it may
/// be ending for want of a key. For another it goes on with what it does.
pub async fn start(manager: &ManagerProxy<'_>, first: bool) -> zbus::Result<()> {
    let connection = manager.inner().connection();
    let systemd = zbus::Proxy::new(connection, "org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager").await?;
    let method = if first { "RestartUnit" } else { "StartUnit" };
    systemd.call::<_, _, zbus::OwnedObjectPath>(method, &(UNIT, "replace")).await.map(drop)
}

/// The daemon, connected to when the first agent asks.
type Manager = Arc<OnceCell<ManagerProxy<'static>>>;

fn router(manager: Manager) -> Router {
    Router::new().route(AGENTS_PATH, any(answer)).with_state(manager)
}

async fn answer(State(manager): State<Manager>, request: Request) -> Response {
    let policy = match lookup(request.headers()).await {
        Ok(Some(key)) => policy(key),
        Ok(None) => return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")]).into_response(),
        Err(error) => return failed("the key was not read", &error),
    };
    let policy = match policy {
        Ok(policy) => policy,
        Err(error) => return failed("the directories of the page are not there", &error),
    };
    let connect = || async { ManagerProxy::new(&zbus::Connection::session().await?).await };
    match manager.get_or_try_init(connect).await {
        Ok(manager) => qvirt_web_mcp::answer(manager.clone(), policy, request).await,
        Err(error) => failed("no session bus", &error),
    }
}

/// An error of this computer: the log says which, the agent only that there is one.
fn failed(what: &str, error: &dyn std::fmt::Display) -> Response {
    tracing::error!("an agent got no answer: {what}: {error}");
    (StatusCode::INTERNAL_SERVER_ERROR, format!("{what}; the log of {UNIT} says why")).into_response()
}

/// The key a request came with.
async fn lookup(headers: &HeaderMap) -> io::Result<Option<Key>> {
    let Some((secret, _)) = headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(key::read) else { return Ok(None) };
    let secret = secret.to_owned();
    tokio::task::spawn_blocking(move || keys::find(&keys::directory(), &secret)).await?
}

/// Whose files an agent with `key` may give a machine: those the page has. With a key for one group
/// the images alone: of the rest nobody knows which machines they are for, and a guest that is given
/// a disk of another group's reads it.
fn stores(key: &Key) -> &'static [Store] {
    match key {
        Key { manage: false, .. } => &[],
        Key { group: Some(_), .. } => &[Store::Images],
        Key { group: None, .. } => &Store::ALL,
    }
}

/// What an agent with `key` may do.
fn policy(key: Key) -> io::Result<Policy> {
    let allow_dirs = stores(&key)
        .iter()
        .map(|store| {
            let directory = store.directory();
            store::make(&directory)?;
            directory.canonicalize()
        })
        .collect::<io::Result<Vec<PathBuf>>>()?;
    Ok(Policy { guest: key.guest, manage: key.manage, group: key.group, allow_dirs })
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::stores;
    use crate::keys::Key;
    use crate::store::Store;

    #[test]
    fn a_key_for_a_group_reaches_no_disk_of_another() {
        let key = |manage, group: Option<&str>| Key { name: "x".into(), guest: true, manage, group: group.map(str::to_owned), created: Timestamp::UNIX_EPOCH };
        assert_eq!(stores(&key(true, None)), Store::ALL);
        assert_eq!((stores(&key(true, Some("Work"))), stores(&key(true, Some("")))), (&[Store::Images][..], &[Store::Images][..]));
        assert!(stores(&key(false, None)).is_empty() && stores(&key(false, Some("Work"))).is_empty());
    }
}
