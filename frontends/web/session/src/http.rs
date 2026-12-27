// SPDX-License-Identifier: GPL-3.0-only

//! What the session answers the server: the page, its WebSocket and those of the screens, the
//! pictures of screens and the files a browser sends.
//! Who may ask is the server's to know; nobody else has a way here.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdStream;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, put};
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use tokio::net::UnixStream;

use crate::shared::Shared;
use crate::store::Store;
use crate::{screen, tab, view};

/// The largest message of a page: a command is some words.
const MESSAGE: usize = 64 * 1024;

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/m/{*place}", get(page))
        .route("/ws", get(socket))
        .route("/screen/{uuid}", get(screen))
        .route("/shot/{uuid}/{kind}", get(shot))
        .route("/image/{name}", put(|state, name, headers, body| file(Store::Images, state, name, headers, body)))
        .route("/import/{name}", put(|state, name, headers, body| file(Store::Imports, state, name, headers, body)))
        .route("/disk/{name}", put(|state, name, headers, body| file(Store::Disks, state, name, headers, body)))
        .with_state(shared)
}

/// Answers on one connection the server gave, to its end; a WebSocket on it lives on by itself.
pub async fn serve(connection: OwnedFd, router: Router) {
    let stream = StdStream::from(connection);
    let stream = match stream.set_nonblocking(true).and_then(|()| UnixStream::from_std(stream)) {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!("a connection of the server is no socket: {error}");
            return;
        }
    };
    let served = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), TowerToHyperService::new(router)).with_upgrades();
    if let Err(error) = served.await {
        tracing::debug!("a connection broke off: {error}");
    }
}

async fn page(State(shared): State<Arc<Shared>>) -> Html<String> {
    Html(view::frame(shared.language(), shared.theme(), shared.words()))
}

#[derive(Deserialize)]
struct Opened {
    /// The address of the page.
    at: String,
}

async fn socket(State(shared): State<Arc<Shared>>, Query(Opened { at }): Query<Opened>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    // The server let the page in by this header, so there is one.
    let origin = headers.get(header::ORIGIN).and_then(|origin| origin.to_str().ok()).unwrap_or_default().to_owned();
    upgrade.max_message_size(MESSAGE).on_upgrade(async move |socket| tab::run(shared, socket, &at, origin).await)
}

/// The screen of a machine to see and to use, by a WebSocket that speaks RFB.
async fn screen(State(shared): State<Arc<Shared>>, Path(uuid): Path<String>, upgrade: WebSocketUpgrade) -> Response {
    let Ok(daemon) = shared.daemon().await else { return StatusCode::NOT_FOUND.into_response() };
    match shared.screens.open(daemon, &uuid).await {
        Ok(screen) => upgrade.max_message_size(MESSAGE).on_upgrade(async move |socket| screen::show(screen, socket).await),
        Err(error) => {
            // The page asks again for as long as the machine runs.
            tracing::debug!("no screen of {uuid}: {error}");
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

/// The screen of a machine in PNG: `live` as it is now, `saved` as it was saved.
async fn shot(State(shared): State<Arc<Shared>>, Path((uuid, kind)): Path<(String, String)>) -> Response {
    let Ok(daemon) = shared.daemon().await else { return StatusCode::NOT_FOUND.into_response() };
    let picture = match kind.as_str() {
        "live" => daemon.manager.capture_screen(&uuid).await,
        "saved" => daemon.manager.machine_screenshot(&uuid).await,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match picture {
        Ok(png) if !png.is_empty() => ([(header::CONTENT_TYPE, "image/png")], png).into_response(),
        Ok(_) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::debug!("no picture of {uuid}: {}", qvirt_lib::describe(&error));
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

/// A file for `store`. The browser says how large it is, as it does of every file: the room for
/// it is taken before it comes.
async fn file(store: Store, State(shared): State<Arc<Shared>>, Path(name): Path<String>, headers: HeaderMap, body: Body) -> Response {
    let length = headers.get(header::CONTENT_LENGTH).and_then(|length| length.to_str().ok()).and_then(|length| length.parse().ok());
    let Some(length) = length else { return StatusCode::LENGTH_REQUIRED.into_response() };
    // By itself: when the browser goes away, how it ended is still to be written down.
    let taken = tokio::spawn(async move { shared.uploads.take(store, store.directory(), name, length, body, shared.words()).await });
    match taken.await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(error)) => (StatusCode::CONFLICT, error).into_response(),
        Err(error) => {
            tracing::error!("an upload broke: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
