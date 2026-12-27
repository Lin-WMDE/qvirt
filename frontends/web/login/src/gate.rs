// SPDX-License-Identifier: GPL-3.0-only

//! Who is let in. What asks is the server, which the network reaches and which may be somebody
//! else's by now, so nothing it says is taken for true: not that a password was checked, nor whom
//! a session is for, nor where a browser is. The one way to an [`Admitted`], without which no
//! program is started, is a password PAM found right.

use std::ffi::{CStr, CString};
use std::io;
use std::net::IpAddr;
use std::time::Duration;

use qvirt_web_link::account::Account;
use qvirt_web_link::{MARK, Reach, SignIn, wipe};

use crate::limits::{Counted, Limits, Now, Place, Who};

/// Why a user is not let in.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The user or the password is wrong.
    Wrong,
    /// The account may not be used, or not now.
    NotAllowed,
    /// The password is to be changed first.
    Expired,
    /// The password was not looked at: there were too many attempts. How long until the next, and
    /// for whom.
    Later(Duration, Reach),
    /// The sign-in did not work, and why.
    Failed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Wrong => f.write_str("wrong name or password"),
            Self::NotAllowed => f.write_str("the account may not sign in here"),
            Self::Expired => f.write_str("the password has expired"),
            Self::Later(wait, _) => write!(f, "too many attempts, the next in {} s", wait.as_secs()),
            Self::Failed(error) => f.write_str(error),
        }
    }
}

fn failed(what: &str, error: &dyn std::fmt::Display) -> Refusal {
    Refusal::Failed(format!("{what}: {error}"))
}

/// A password, wiped when it is let go of.
pub struct Secret(Option<CString>);

impl Secret {
    pub fn new(password: CString) -> Self {
        Self(Some(password))
    }

    /// The password, for the one question about it.
    pub fn take(&mut self) -> Option<CString> {
        self.0.take()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        if let Some(password) = self.0.take() {
            wipe(password.into_bytes());
        }
    }
}

/// A sign-in of the server's with every field what it has to be.
pub struct Wish {
    user: CString,
    password: Secret,
    remote: IpAddr,
    pub language: String,
    mark: Option<String>,
}

impl Wish {
    /// `None` when a field is not what the server sends.
    pub fn of(request: SignIn) -> Option<Self> {
        let SignIn { user, password, remote, language, mark } = request;
        let password = Secret::new(CString::new(password).ok()?);
        // It becomes an argument of a program: a language and nothing else.
        let is_language = language.len() == 2 && language.bytes().all(|letter| letter.is_ascii_lowercase());
        let is_mark = mark.len() == MARK && mark.bytes().all(|letter| letter.is_ascii_hexdigit());
        // A module of PAM may write the name into the log, and a line break in it is another line.
        if !is_language || !(mark.is_empty() || is_mark) || user.contains(char::is_control) {
            return None;
        }
        Some(Self { user: CString::new(user).ok()?, password, remote: remote.parse().ok()?, language, mark: is_mark.then_some(mark) })
    }

    /// Whose the sign-in is to be, for the log: the server's words, on one line and of a length,
    /// and no quote to end them early.
    pub fn told(&self) -> String {
        let user = self.user.to_string_lossy();
        let user: String = user.chars().take(64).map(|letter| if letter == '"' { '?' } else { letter }).collect();
        format!("{}, user \"{user}\"", self.remote)
    }
}

/// What is asked of the computer; the tests have one of their own.
pub trait Computer {
    /// A sign-in whose password was right.
    type Session;

    fn account(&self, name: &CStr) -> io::Result<Option<Account>>;

    /// Checks the password; the sign-in and whom it lets in: a module of PAM may have made
    /// another user of the one who asked.
    fn authenticate(&self, user: &CStr, password: Secret, remote: IpAddr) -> Result<(Self::Session, CString), Refusal>;

    /// Whether the settings let the account in.
    fn may_sign_in(&self, account: &Account) -> io::Result<bool>;
}

/// A user whose password was right and who may sign in. Nothing outside this module makes one.
pub struct Admitted<S> {
    session: S,
    account: Account,
    mark: String,
    /// Among the sessions of the account, until this one is over.
    _place: Place,
}

impl<S> Admitted<S> {
    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn session(&mut self) -> &mut S {
        &mut self.session
    }

    /// The mark of the browser for the next time.
    pub fn mark(&self) -> &str {
        &self.mark
    }
}

/// Lets the user in or not.
pub fn decide<C: Computer>(computer: &C, limits: &Limits, wish: Wish, clock: impl Fn() -> Now) -> Result<Admitted<C::Session>, Refusal> {
    let asked = computer.account(&wish.user).map_err(|error| failed("the account", &error))?;
    let name = asked.as_ref().map_or_else(|| wish.user.to_string_lossy().to_lowercase(), |account| account.name.to_string_lossy().into_owned());
    let who = Who { name: &name, uid: asked.as_ref().map(|account| account.uid), address: wish.remote, mark: wish.mark.as_deref() };
    let charge = match limits.charge(&who, &clock).map_err(|error| failed("the count of attempts", &error))? {
        Counted::Charged(charge) => charge,
        Counted::Later(wait, reach) => return Err(Refusal::Later(wait, reach)),
    };
    // Root's password is not even looked at, or this would be a place to guess it.
    if asked.is_some_and(|account| account.uid == 0) {
        return Err(Refusal::NotAllowed);
    }
    let (session, user) = computer.authenticate(&wish.user, wish.password, wish.remote)?;
    let account = computer.account(&user).map_err(|error| failed("the account", &error))?.ok_or(Refusal::NotAllowed)?;
    if account.uid == 0 || !computer.may_sign_in(&account).map_err(|error| failed("the group in the settings", &error))? {
        return Err(Refusal::NotAllowed);
    }
    let place = limits.place(account.uid).map_err(|error| failed("the count of sessions", &error))?;
    let place = place.ok_or_else(|| Refusal::Failed("the account has too many sessions that have not ended".to_owned()))?;
    let mark = limits.welcome(charge, account.uid, &clock).unwrap_or_else(|error| {
        // The user is let in all the same; the browser is a new one the next time.
        eprintln!("<4>the browser is not remembered: {error}");
        "0".repeat(MARK)
    });
    Ok(Admitted { session, account, mark, _place: place })
}
