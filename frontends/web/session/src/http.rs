// SPDX-License-Identifier: GPL-3.0-only

//! What the session answers the server: the page, its WebSocket and the pictures of screens.
//! Who may ask is the server's to know; nobody else has a way here.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdStream;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use tokio::net::UnixStream;

use crate::shared::Shared;
use crate::{tab, view};

/// The largest message of a page: a command is some words.
const MESSAGE: usize = 64 * 1024;

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/m/{*place}", get(page))
        .route("/ws", get(socket))
        .route("/shot/{uuid}/{kind}", get(shot))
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

async fn socket(State(shared): State<Arc<Shared>>, Query(Opened { at }): Query<Opened>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.max_message_size(MESSAGE).on_upgrade(async move |socket| tab::run(shared, socket, &at).await)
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
