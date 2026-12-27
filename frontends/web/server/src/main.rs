// SPDX-License-Identifier: GPL-3.0-only

//! QVirt in a browser. `qvirt-web serve` is the server, a system service of a user of its own
//! that has no rights: it answers browsers, and every page comes from a session, a process of
//! whoever is signed in. `qvirt-web open` opens the page on this computer without a password.

mod assets;
mod door;
mod local;
mod login;
mod open;
mod peer;
mod rules;
mod serve;
mod sessions;

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use qvirt_web_link::{CONFIG, Config, LOCAL_SOCKET};
use tokio::signal::unix::{SignalKind, signal};

const USAGE: &str = "Web interface of QVirt

qvirt-web open       open the page in this computer's browser, without a password
qvirt-web serve      answer browsers: the service qvirt-web runs this
qvirt-web --version  the version

The settings of the server are in /etc/qvirt/web.toml.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["open"] => open::run(),
        ["serve"] => serve(),
        ["--version" | "-V"] => {
            println!("qvirt-web {}", option_env!("QVIRT_BUILD").unwrap_or(env!("CARGO_PKG_VERSION")));
            Ok(())
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qvirt-web: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> io::Result<()> {
    let config = Config::load(Path::new(CONFIG))?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    runtime.block_on(async {
        let address = SocketAddr::new(config.address, config.port);
        let listener = tokio::net::TcpListener::bind(address).await.map_err(|error| io::Error::new(error.kind(), format!("{address}: {error}")))?;
        let local = local::listen(Path::new(LOCAL_SOCKET)).map_err(|error| io::Error::new(error.kind(), format!("{LOCAL_SOCKET}: {error}")))?;
        let page = serve::own_address(listener.local_addr()?);
        eprintln!("<6>listening on {address}, the page is {page}");
        let server = serve::Server::new(config);
        tokio::spawn(local::run(Arc::clone(&server), local, page));
        let mut stop = signal(SignalKind::terminate())?;
        tokio::select! {
            ended = serve::run(server, listener) => ended,
            _ = stop.recv() => Ok(()),
        }
    })
}
