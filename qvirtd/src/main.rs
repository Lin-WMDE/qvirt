// SPDX-License-Identifier: GPL-3.0-only

//! qvirtd, the QVirt daemon. It owns every virtual machine of the user: creates and deletes
//! them, starts QEMU, holds the single QMP connection each machine accepts and hands front
//! ends the way to a machine's screen.
//!
//! It is started on demand: the bus activates `qvirtd.service` (a systemd user unit) when a
//! front end first calls `fun.wmde.QVirtd`.

mod firmware;
mod machine;
mod manager;
mod qemu;
mod qmp;
mod unit;

use std::process::ExitCode;

use qvirt_lib::{BUS_NAME, OBJECT_PATH};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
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
    let conn = zbus::connection::Builder::session()
        .build()
        .await
        .map_err(|error| format!("cannot reach the session bus: {error}"))?;
    let manager = manager::Manager::new(conn.clone(), dirs);
    manager.reattach().await;
    // The object first, the name after it: a caller the name was activated for finds the object.
    conn.object_server()
        .at(OBJECT_PATH, manager)
        .await
        .map_err(|error| format!("cannot serve {OBJECT_PATH}: {error}"))?;
    conn.request_name(BUS_NAME)
        .await
        .map_err(|error| format!("cannot take {BUS_NAME} on the session bus: {error}"))?;
    tracing::info!("qvirtd {} serves {BUS_NAME}", env!("CARGO_PKG_VERSION"));

    // Runs until the session ends; systemd stops the unit with SIGTERM.
    std::future::pending::<()>().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use zbus::object_server::Interface;

    #[test]
    fn the_daemon_serves_the_interface_its_clients_call() {
        assert_eq!(crate::manager::Manager::name().as_str(), qvirt_lib::INTERFACE);
    }
}
