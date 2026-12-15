// SPDX-License-Identifier: GPL-3.0-only

//! qvirtd, the QVirt daemon. It will own every virtual machine of the user: start QEMU, hold
//! the single QMP connection each machine accepts and tell every front end what happens.
//! For now it only answers on the session bus.
//!
//! It is started on demand: the bus activates `qvirtd.service` (a systemd user unit) when a
//! front end first calls `fun.wmde.QVirtd`.

use std::process::ExitCode;

use qvirt_lib::{BUS_NAME, OBJECT_PATH};

/// The object behind `qvirt_lib::INTERFACE`.
struct Manager;

// The macro takes a literal only; the test below keeps it equal to `qvirt_lib::INTERFACE`.
#[zbus::interface(name = "fun.wmde.QVirt.Manager1")]
impl Manager {
    #[allow(clippy::unused_self)] // the macro needs a method, not an associated function
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let connection = zbus::connection::Builder::session()
        .name(BUS_NAME)
        .serve_at(OBJECT_PATH, Manager)
        .build()
        .await;
    let _connection = match connection {
        Ok(connection) => connection,
        Err(error) => {
            tracing::error!("cannot take {BUS_NAME} on the session bus: {error}");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!("qvirtd {} serves {BUS_NAME}", env!("CARGO_PKG_VERSION"));

    // Runs until the session ends; systemd stops the unit with SIGTERM.
    std::future::pending::<()>().await;
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use zbus::object_server::Interface;

    #[test]
    fn the_daemon_serves_the_interface_its_clients_call() {
        assert_eq!(super::Manager::name().as_str(), qvirt_lib::INTERFACE);
    }
}
