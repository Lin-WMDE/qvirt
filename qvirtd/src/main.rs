// SPDX-License-Identifier: GPL-3.0-only

//! qvirtd, the QVirt daemon. It owns every virtual machine of the user: creates and deletes
//! them, starts QEMU, holds the single QMP connection each machine accepts and hands front
//! ends the way to a machine's screen.
//!
//! It is started on demand: the bus activates `qvirtd.service` (a systemd user unit) when a
//! front end first calls `fun.wmde.QVirtd`.

mod appliance;
mod bridge;
mod drivers;
mod firmware;
mod folders;
mod guard;
mod hub;
mod input;
mod machine;
mod manager;
mod proc;
mod qemu;
mod qga;
mod qmp;
mod raspi;
mod snapshots;
mod traffic;
mod unit;
mod usb;
mod windows;
mod winfsp;

use std::process::ExitCode;

use qvirt_lib::{BUS_NAME, OBJECT_PATH};
use tokio::signal::unix::{SignalKind, signal};
use zbus::fdo::RequestNameFlags;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // The journal is the daemon's log: info by default (RUST_LOG overrides), no colours, and no
    // timestamps of its own next to the journal's.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_ansi(false)
        .without_time()
        .init();

    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve() -> Result<(), String> {
    let dirs = machine::Dirs::from_env()?;
    // The machines go on without it; a disk or a state readable by others is only logged.
    if let Err(error) = dirs.prepare() {
        tracing::warn!("{error}");
    }
    let conn = zbus::connection::Builder::session()
        .build()
        .await
        .map_err(|error| format!("cannot reach the session bus: {error}"))?;
    let manager = manager::Manager::new(conn.clone(), dirs);
    manager.reattach().await;
    manager.watch_usb();
    let mut ended = signal(SignalKind::terminate()).map_err(|error| format!("cannot wait for SIGTERM: {error}"))?;
    // The object first, the name after it: a caller the name was activated for finds the object.
    conn.object_server()
        .at(OBJECT_PATH, manager.clone())
        .await
        .map_err(|error| format!("cannot serve {OBJECT_PATH}: {error}"))?;
    // For good: a second daemon would not see the machines whose only connection the first holds.
    conn.request_name_with_flags(BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await
        .map_err(|error| format!("cannot take {BUS_NAME} on the session bus: {error}"))?;
    tracing::info!("qvirtd {} serves {BUS_NAME}", qvirt_lib::BUILD);

    // Runs until the session ends; systemd stops the unit with SIGTERM.
    ended.recv().await;
    manager.let_go().await;
    // At once, as the signal alone would end it: the runtime would wait for a disk being written.
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use zbus::object_server::Interface;

    #[test]
    fn the_daemon_serves_the_interface_its_clients_call() {
        assert_eq!(crate::manager::Manager::name().as_str(), qvirt_lib::INTERFACE);
    }
}
