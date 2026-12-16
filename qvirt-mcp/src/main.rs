// SPDX-License-Identifier: GPL-3.0-only

//! qvirt-mcp, QVirt's MCP server. An MCP client - an AI assistant - starts it and talks to it
//! over stdin and stdout; to the daemon it is one more client on the session bus, as `qvirt`
//! and the windows are. The daemon does not tell one caller from another, so what an assistant
//! may do is the set of tools the options give it ([`policy`]).

mod policy;
mod server;
mod shape;

use std::process::ExitCode;

use rmcp::ServiceExt;

fn main() -> ExitCode {
    let policy = match policy::parse(std::env::args().skip(1).collect()) {
        Ok(policy::Command::Serve(policy)) => policy,
        Ok(policy::Command::Help) => {
            println!("{}", policy::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(policy::Command::Version) => {
            println!("qvirt-mcp {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("qvirt-mcp: {error}\n{}", policy::USAGE);
            return ExitCode::from(2);
        }
    };
    // stdout carries the protocol; the log goes to stderr, which an MCP client keeps as the
    // server's log. Warnings by default, RUST_LOG overrides.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_ansi(false)
        .init();
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("qvirt-mcp: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(serve(policy)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qvirt-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Serves one MCP session on stdin and stdout, until the client ends it.
async fn serve(policy: policy::Policy) -> Result<(), String> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|error| format!("cannot reach the session bus: {error}"))?;
    let manager = qvirt_lib::ManagerProxy::new(&connection)
        .await
        .map_err(|error| qvirt_lib::describe(&error))?;
    let running = server::Server::new(manager, policy)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|error| format!("no MCP session: {error}"))?;
    running
        .waiting()
        .await
        .map_err(|error| format!("the MCP session failed: {error}"))?;
    Ok(())
}
