// SPDX-License-Identifier: GPL-3.0-only

//! Root's part of `qvirt-web`: one sign-in. systemd starts it with a connection of the server on
//! its standard input (`qvirt-web-login.socket`). It checks the name and the password with PAM,
//! opens the user's session and starts `qvirt-web-session` in it as that user, with the
//! connection; then it waits for its end and closes the session. It decides alone who is let in:
//! the server only carries the words, and one that is broken into has no more than a guess at a
//! password.

mod pam;

use std::ffi::CString;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::Duration;

use qvirt_web_link::account::{self, Account};
use qvirt_web_link::{Answer, CONFIG, Config, SignIn, wipe};

use pam::{Refusal, Session};

/// The PAM stack, `/etc/pam.d/qvirt-web`.
const SERVICE: &std::ffi::CStr = c"qvirt-web";
const SESSION_PROGRAM: &str = "/usr/lib/qvirt/qvirt-web-session";
/// How long the server may take to say who signs in.
const PATIENCE: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    // The journal takes `<N>` before a line for its priority (sd-daemon(3)).
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("<3>{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let mut server = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    server.set_read_timeout(Some(PATIENCE))?;
    let request = SignIn::read(&mut server)?;
    server.set_read_timeout(None)?;
    let (user, remote) = (printable(&request.user), printable(&request.remote));
    match sign_in(request, &server) {
        Ok((session, mut child, uid)) => {
            eprintln!("<6>{user} signed in from {remote}");
            let mut welcome = vec![Answer::Welcome.byte()];
            welcome.extend_from_slice(&uid.to_be_bytes());
            server.write_all(&welcome)?;
            // The session is alone at this end: it ends when the server lets go.
            drop(server);
            let status = child.wait()?;
            drop(session);
            eprintln!("<6>{user} signed out, {status}");
            Ok(())
        }
        Err(refusal) => {
            let answer = match &refusal {
                Refusal::Wrong => Answer::Wrong,
                Refusal::NotAllowed => Answer::NotAllowed,
                Refusal::Expired => Answer::Expired,
                Refusal::Failed(_) => Answer::Failed,
            };
            match refusal {
                Refusal::Failed(error) => eprintln!("<3>{user} did not sign in from {remote}: {error}"),
                refusal => eprintln!("<5>{user} did not sign in from {remote}: {refusal:?}"),
            }
            server.write_all(&[answer.byte()])
        }
    }
}

/// Lets the user in or not; the PAM session, the program started in it and the user's number.
fn sign_in(request: SignIn, server: &UnixStream) -> Result<(Session, Child, u32), Refusal> {
    let failed = |what: &str, error: &dyn std::fmt::Display| Refusal::Failed(format!("{what}: {error}"));
    let config = Config::load(Path::new(CONFIG)).map_err(|error| failed("the settings", &error))?;
    let SignIn { user, password, remote, language } = request;
    // A string cannot have a NUL here: the fields were parted by them.
    let text = |text: String| CString::new(text).map_err(|error| failed("the request", &error));
    let (user, password, remote) = (text(user)?, text(password)?, text(remote)?);

    // Root's password is not even looked at, or this would be a place to guess it.
    if account::find(&user).map_err(|error| failed("the account", &error))?.is_some_and(|account| account.uid == 0) {
        wipe(password.into_bytes());
        return Err(Refusal::NotAllowed);
    }
    let mut session = Session::start(SERVICE, &user, password, &remote)?;
    let user = session.user().ok_or_else(|| Refusal::Failed("PAM names no user".to_owned()))?;
    let account = account::find(&user).map_err(|error| failed("the account", &error))?.ok_or(Refusal::NotAllowed)?;
    if !account.may_sign_in(&config.group).map_err(|error| failed("the group in the settings", &error))? {
        return Err(Refusal::NotAllowed);
    }
    account.take_groups().map_err(|error| failed("the user's groups", &error))?;
    session.open(&session_variables(&account))?;
    let child = start(&account, &session, &language, server).map_err(|error| failed(SESSION_PROGRAM, &error))?;
    Ok((session, child, account.uid))
}

/// What logind is told of the session, and the home the modules look into.
fn session_variables(account: &Account) -> Vec<CString> {
    let mut home = b"HOME=".to_vec();
    home.extend_from_slice(account.home.as_bytes());
    let mut variables = vec![c"XDG_SESSION_CLASS=user".to_owned(), c"XDG_SESSION_TYPE=web".to_owned()];
    // A CString's bytes have no NUL.
    variables.extend(CString::new(home));
    variables
}

/// `qvirt-web-session` as the user, with the connection of the server.
fn start(account: &Account, session: &Session, language: &str, server: &UnixStream) -> io::Result<Child> {
    let words = |text: &CString| text.to_string_lossy().into_owned();
    let mut command = Command::new(SESSION_PROGRAM);
    command
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .envs(session.environment())
        .env("HOME", words(&account.home))
        .env("USER", words(&account.name))
        .env("LOGNAME", words(&account.name))
        .env("SHELL", words(&account.shell))
        .args(["--language", language])
        .stdin(Stdio::from(server.as_fd().try_clone_to_owned()?));
    let account = account.clone();
    // SAFETY: `become_user` makes system calls and nothing else, no allocation and no lock.
    unsafe { command.pre_exec(move || account.become_user()) };
    command.spawn()
}

/// A name from the network as the log takes it: one line, of a length.
fn printable(text: &str) -> String {
    text.chars().take(64).map(|letter| if letter.is_control() { '?' } else { letter }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_cannot_write_lines_of_the_log() {
        assert_eq!(super::printable("a\n<0>b\u{1b}[31m"), "a?<0>b?[31m");
        assert_eq!(super::printable(&"x".repeat(100)).len(), 64);
    }
}
