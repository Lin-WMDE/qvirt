// SPDX-License-Identifier: GPL-3.0-only

//! The page of one user, a process of theirs: a client of their daemon on their session bus,
//! like a window. `qvirt-web-login` starts it with the connection of the server on its standard
//! input; for a user of this computer it is a unit of their systemd and offers itself to the
//! server (`--offer`). Over that connection come the browser's connections, and with its end the
//! program ends. With `--agents` it is what answers the agents of the user, see `agents.rs`.

mod agents;
mod agents_view;
mod daemon;
mod form;
mod form_view;
mod graph;
mod html;
mod http;
mod import;
mod import_view;
mod keys;
mod model;
mod new;
mod new_view;
mod password;
mod password_view;
mod pick;
mod pick_view;
mod polkit;
mod rfb;
mod screen;
mod screen_view;
mod settings;
mod shared;
mod snapshots;
mod snapshots_view;
mod store;
mod store_view;
mod tab;
mod upload;
mod view;

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::Arc;

use qvirt_web_link::{Answer, LOCAL_SOCKET, OFFER, take};

use settings::Settings;
use shared::Shared;

/// How the program was started.
struct Start {
    /// The language of the browser that signed in.
    language: Option<String>,
    /// Offer the session to the server instead of having been given a connection.
    offer: bool,
    /// The session is of the desktop.
    desktop: bool,
    /// Answer agents instead of showing the page.
    agents: bool,
}

fn main() -> ExitCode {
    qvirt_ui::log::init("warn");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    // Before an update can replace it: what it names afterwards is the new program.
    let program = std::env::current_exe()?;
    let start = arguments()?;
    if start.agents {
        return if agents::run()? { Err(anew(program, &start)) } else { Ok(()) };
    }
    if start.offer {
        offer(OFFER)?;
    }
    rustix::io::ioctl_fionbio(rustix::stdio::stdin(), false)?;
    let settings = Settings::load(&settings::file());
    let language = language(&settings, start.language.as_deref());
    speak(language);
    for store in store::Store::ALL {
        upload::tidy(&store.directory());
    }

    let shared = Arc::new(Shared::new(settings, language, start.desktop));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let again = runtime.block_on(async {
        tokio::select! {
            () = serve(http::router(Arc::clone(&shared))) => false,
            () = shared.restarted() => true,
        }
    });
    runtime.shutdown_background();
    if !again {
        return Ok(());
    }
    // The connection stays on the standard input, and what the server sends meanwhile waits in it.
    Err(anew(program, &start))
}

fn arguments() -> io::Result<Start> {
    let mut start = Start { language: None, offer: false, desktop: false, agents: false };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--language" => start.language = arguments.next(),
            "--offer" => (start.offer, start.desktop) = (true, true),
            "--desktop" => start.desktop = true,
            "--agents" => start.agents = true,
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("unknown argument {argument}: qvirt-web starts this program"))),
        }
    }
    Ok(start)
}

/// Starts the program again in place of this one; the error if that fails.
fn anew(program: PathBuf, start: &Start) -> io::Error {
    let mut command = Command::new(program);
    if let Some(language) = &start.language {
        command.args(["--language", language]);
    }
    if start.desktop {
        command.arg("--desktop");
    }
    if start.agents {
        command.arg("--agents");
    }
    command.exec()
}

/// Offers this process to the server for `wish` and puts the connection where `qvirt-web-login`
/// puts it.
fn offer(wish: u8) -> io::Result<()> {
    let mut server = UnixStream::connect(LOCAL_SOCKET).map_err(|error| io::Error::new(error.kind(), format!("{LOCAL_SOCKET}: {error}")))?;
    server.write_all(&[wish])?;
    let mut answer = [0];
    server.read_exact(&mut answer)?;
    match Answer::of(answer[0]) {
        Some(Answer::Welcome) => Ok(rustix::stdio::dup2_stdin(&server)?),
        answer => Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("the server does not take this process: {answer:?}"))),
    }
}

/// The user's own choice, else the browser's language, else the desktop's.
fn language(settings: &Settings, browser: Option<&str>) -> &'static str {
    let desktop = || ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|name| std::env::var(name).ok()).find(|value| !value.is_empty());
    let known = |name: &str| qvirt_web_text::known(name.split(['_', '.', '-']).next().unwrap_or_default());
    settings.language.as_deref().and_then(known).or_else(|| browser.and_then(known)).or_else(|| desktop().as_deref().and_then(known)).unwrap_or(qvirt_web_text::LANGUAGES[0].0)
}

fn locale(language: &str) -> &'static str {
    if language == "uk" { "uk_UA.UTF-8" } else { "en_US.UTF-8" }
}

/// Has the interface text and the numbers in `language`: they take it from the environment, as
/// the windows do.
fn speak(language: &str) {
    // SAFETY: the program has one thread so far, so nobody reads the environment meanwhile.
    unsafe {
        for name in ["LC_ALL", "LC_MESSAGES", "LC_NUMERIC", "LANGUAGE"] {
            std::env::remove_var(name);
        }
        std::env::set_var("LANG", locale(language));
    }
    qvirt_ui::localize::localize();
}

/// Answers with `router` on the connections the server hands over, until it lets go of this
/// process.
async fn serve(router: axum::Router) {
    let (connections, mut taken) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        loop {
            match take(rustix::stdio::stdin()) {
                Ok(Some(connection)) => {
                    if connections.send(connection).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::error!("the connection of the server broke: {error}");
                    break;
                }
            }
        }
    });
    while let Some(connection) = taken.recv().await {
        tokio::spawn(http::serve(connection, router.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::language;
    use crate::settings::Settings;

    #[test]
    fn the_user_s_own_language_goes_first() {
        let own = Settings { language: Some("uk".into()), ..Settings::default() };
        assert_eq!(language(&own, Some("en")), "uk");
        assert_eq!(language(&Settings::default(), Some("uk")), "uk");
        assert_eq!(language(&Settings { language: Some("de".into()), ..Settings::default() }, Some("en")), "en");
    }
}
