// SPDX-License-Identifier: GPL-3.0-only

//! The tools of `qvirt-mcp` for an agent that comes by HTTP: the sources of that program as they
//! are, so that an agent is given the same whichever way it comes. What it may do is its key's to
//! say, a [`Policy`] in place of the options.

// The options of that program are not read here; what it says of its functions is its own.
#[allow(dead_code, clippy::must_use_candidate)]
#[path = "../../../../qvirt-mcp/src/policy.rs"]
mod policy;
#[path = "../../../../qvirt-mcp/src/server.rs"]
mod server;
#[path = "../../../../qvirt-mcp/src/shape.rs"]
mod shape;

pub use policy::Policy;

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use qvirt_lib::ManagerProxy;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use server::Server;

/// The answer to one request of an agent that may do what `policy` says. Every request stands by
/// itself: the server keeps nothing of an agent between two, so that a key taken back is of no
/// use from the next one on. An answer that takes its time is an event stream, with a sign of
/// life every 15 seconds.
pub async fn answer(manager: ManagerProxy<'static>, policy: Policy, request: Request) -> Response {
    let server = Server::new(manager, policy);
    // A name of the host that leads elsewhere is of no use without a key.
    let config = StreamableHttpServerConfig::default().with_legacy_session_mode(false).disable_allowed_hosts();
    let service = StreamableHttpService::new(move || Ok(server.clone()), Arc::new(NeverSessionManager::default()), config);
    service.handle(request).await.map(Body::new)
}
