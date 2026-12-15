// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus.

use std::process::ExitCode;

use qvirt_lib::ManagerProxy;

const USAGE: &str = "\
Usage: qvirt COMMAND

Commands:
  ping        ask the daemon for its version; starts the daemon if it is not running

Options:
  -h, --help     show this help
  -V, --version  show the version of this program";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(command), None) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match command.as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "-V" | "--version" => {
            println!("qvirt {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "ping" => ping(),
        other => {
            eprintln!("qvirt: unknown command '{other}'\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn ping() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("qvirt: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(daemon_version()) {
        Ok(version) => {
            println!("qvirtd {version}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("qvirt: the daemon does not answer: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn daemon_version() -> zbus::Result<String> {
    let connection = zbus::Connection::session().await?;
    ManagerProxy::new(&connection).await?.version().await
}
