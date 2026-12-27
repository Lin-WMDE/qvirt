// SPDX-License-Identifier: GPL-3.0-only

//! Root's part of `qvirt-web`: one sign-in. systemd starts it with a connection of the server on
//! its standard input (`qvirt-web-login.socket`). It counts the attempt (`limits`), checks the name
//! and the password with PAM (`gate`, `pam`), opens the user's session and starts
//! `qvirt-web-session` in it as that user, with the connection; then it waits for its end and
//! closes the session. It decides alone who is let in and takes the server for somebody who wants
//! in themselves.

mod gate;
mod limits;
mod pam;

use std::ffi::{CStr, CString};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use qvirt_web_link::account::{self, Account};
use qvirt_web_link::{Answer, CONFIG, Config, SignIn};

use gate::{Admitted, Computer, Refusal, Secret, Wish, decide};
use limits::{Limits, Now};
use pam::Session;

/// The PAM stack, `/etc/pam.d/qvirt-web`.
const SERVICE: &CStr = c"qvirt-web";
const SESSION_PROGRAM: &str = "/usr/lib/qvirt/qvirt-web-session";
/// Starts a program with a stream of the journal's own as its output, part of systemd.
const JOURNAL_PROGRAM: &str = "/usr/bin/systemd-cat";
/// Where the attempts and the browsers' marks are, root's alone: the directories of
/// `qvirt-web-login@.service`.
const RUNTIME: &str = "/run/qvirt-web-login";
const STATE: &str = "/var/lib/qvirt-web-login";
/// How long the server may take to say who signs in, all of it.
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
    let limits = Limits::new(Path::new(RUNTIME), Path::new(STATE));
    let config = Config::load(Path::new(CONFIG));
    let Some((admitted, mut child)) = attend(&mut server, &System { config }, &limits, Now::read, start)? else { return Ok(()) };
    // The session is alone at this end: it ends when the server lets go.
    drop(server);
    let status = child.wait()?;
    let user = admitted.account().name.to_string_lossy().into_owned();
    drop(admitted);
    eprintln!("<6>\"{user}\" signed out, {status}");
    Ok(())
}

/// What is read from the server until a moment: each byte on its own could be waited for without end.
struct Until<'a>(&'a UnixStream, Instant);

impl Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        self.0.read(buffer)
    }
}

/// One sign-in of the server's: reads it, decides, has `start` start the session of whoever is
/// admitted and says what it came to. Whatever does not end in an [`Admitted`] starts nothing.
fn attend<C: Computer, P>(
    server: &mut UnixStream,
    computer: &C,
    limits: &Limits,
    clock: impl Fn() -> Now,
    start: impl FnOnce(&mut Admitted<C::Session>, &str, &UnixStream) -> Result<P, Refusal>,
) -> io::Result<Option<(Admitted<C::Session>, P)>> {
    let wish = SignIn::read(&mut Until(server, Instant::now() + PATIENCE)).map(Wish::of);
    server.set_read_timeout(None)?;
    let Ok(Some(wish)) = wish else {
        eprintln!("<4>the server sent what is no sign-in");
        server.write_all(&[Answer::Failed.byte()])?;
        return Ok(None);
    };
    let (told, language) = (wish.told(), wish.language.clone());
    let started = decide(computer, limits, wish, clock).and_then(|mut admitted| {
        let program = start(&mut admitted, &language, server)?;
        Ok((admitted, program))
    });
    let mut answer = Vec::new();
    let result = match started {
        Ok((admitted, program)) => {
            eprintln!("<6>sign-in from {told}");
            answer.push(Answer::Welcome.byte());
            answer.extend_from_slice(&admitted.account().uid.to_be_bytes());
            answer.extend_from_slice(admitted.mark().as_bytes());
            Some((admitted, program))
        }
        Err(refusal) => {
            // Every one of them, in one form: what stands guard over the log reads it too.
            let priority = if matches!(refusal, Refusal::Failed(_)) { 3 } else { 5 };
            eprintln!("<{priority}>refused sign-in from {told}: {refusal}");
            match refusal {
                Refusal::Wrong => answer.push(Answer::Wrong.byte()),
                Refusal::NotAllowed => answer.push(Answer::NotAllowed.byte()),
                Refusal::Expired => answer.push(Answer::Expired.byte()),
                Refusal::Failed(_) => answer.push(Answer::Failed.byte()),
                Refusal::Later(wait, reach) => {
                    answer.push(Answer::Later.byte());
                    answer.extend_from_slice(&u32::try_from(wait.as_secs()).unwrap_or(u32::MAX).to_be_bytes());
                    answer.push(reach.byte());
                }
            }
            None
        }
    };
    server.write_all(&answer)?;
    Ok(result)
}

/// This computer: its accounts, its PAM and the settings.
struct System {
    config: io::Result<Config>,
}

impl Computer for System {
    type Session = Session;

    fn account(&self, name: &CStr) -> io::Result<Option<Account>> {
        account::find(name)
    }

    fn authenticate(&self, user: &CStr, password: Secret, remote: IpAddr) -> Result<(Session, CString), Refusal> {
        let remote = CString::new(remote.to_string()).map_err(|error| Refusal::Failed(error.to_string()))?;
        let session = Session::start(SERVICE, user, password, &remote)?;
        let user = session.user().ok_or_else(|| Refusal::Failed("PAM names no user".to_owned()))?;
        Ok((session, user))
    }

    fn may_sign_in(&self, account: &Account) -> io::Result<bool> {
        // Settings with a mistake in them may be there to keep somebody out.
        let config = self.config.as_ref().map_err(|error| io::Error::new(error.kind(), error.to_string()))?;
        account.may_sign_in(&config.group)
    }
}

/// Opens the session of whoever was admitted and starts `qvirt-web-session` in it as them, with
/// the connection of the server.
///
/// This process' own output is a stream of the journal under the name of `qvirt-web-login`, and the
/// program is the user's, who may have it say anything: with that stream they would write
/// "refused sign-in from" whom they like. So it gets none of it, and `systemd-cat`, the user's
/// already, opens another one.
fn start(admitted: &mut Admitted<Session>, language: &str, server: &UnixStream) -> Result<Child, Refusal> {
    let account = admitted.account().clone();
    account.take_groups().map_err(|error| Refusal::Failed(format!("the user's groups: {error}")))?;
    admitted.session().open(&session_variables(&account))?;
    let environment = admitted.session().environment();
    let words = |text: &CString| text.to_string_lossy().into_owned();
    let mut command = Command::new(JOURNAL_PROGRAM);
    command
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .envs(environment)
        .env("HOME", words(&account.home))
        .env("USER", words(&account.name))
        .env("LOGNAME", words(&account.name))
        .env("SHELL", words(&account.shell))
        .args(["--identifier=qvirt-web-session", SESSION_PROGRAM, "--language", language])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::from(server.as_fd().try_clone_to_owned().map_err(|error| Refusal::Failed(error.to_string()))?));
    // SAFETY: `become_user` makes system calls and nothing else, no allocation and no lock.
    unsafe { command.pre_exec(move || account.become_user()) };
    command.spawn().map_err(|error| Refusal::Failed(format!("{JOURNAL_PROGRAM}: {error}")))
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

#[cfg(test)]
mod tests;
