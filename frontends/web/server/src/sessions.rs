// SPDX-License-Identifier: GPL-3.0-only

//! Who is signed in. A session is a process of its user behind a socket; browsers name one by a
//! secret in a cookie, which nobody guesses and which is good until the user signs out, the
//! server stops or nothing has been heard of the browser for [`IDLE`].

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use qvirt_web_link as link;
use tokio::sync::watch;

/// How long a session lives with no page of it open.
pub const IDLE: Duration = Duration::from_hours(2);
/// How long a ticket of `qvirt-web open` is good for.
const TICKET: Duration = Duration::from_secs(60);
/// The most browsers signed in as one user; another one takes the place of the one longest gone.
/// Fewer than the sessions `qvirt-web-login` allows an account (`PER_USER` in its `limits.rs`).
const MOST: usize = 16;
/// What the socket to a session holds, in bytes the kernel counts: some dozens of connections the
/// session has not taken yet. A user can keep theirs from taking any, and of those on their way
/// the server has only so many for all sessions (`LimitNOFILE`).
const LINK: usize = 16 * 1024;

/// A session process.
pub struct Session {
    pub uid: u32,
    link: UnixStream,
    /// The requests and the open pages under way.
    open: AtomicUsize,
    /// When the last of them ended.
    seen: Mutex<Instant>,
}

impl Session {
    /// The session of the user `uid` at the other end of `link`.
    pub fn new(uid: u32, link: UnixStream) -> io::Result<Arc<Self>> {
        // A session that takes no connections must not hold the server.
        link.set_nonblocking(true)?;
        rustix::net::sockopt::set_socket_send_buffer_size(&link, LINK)?;
        Ok(Arc::new(Self { uid, link, open: AtomicUsize::new(0), seen: Mutex::new(Instant::now()) }))
    }

    /// A new connection to the session, and what keeps the session from ending meanwhile.
    pub fn connect(self: &Arc<Self>) -> io::Result<(UnixStream, Use)> {
        let (ours, theirs) = UnixStream::pair()?;
        link::give(&self.link, theirs)?;
        ours.set_nonblocking(true)?;
        self.open.fetch_add(1, Ordering::Relaxed);
        Ok((ours, Use(Arc::clone(self))))
    }

    pub fn is_there(&self) -> bool {
        link::is_there(&self.link)
    }

    /// How long nothing was open; `None` while something is.
    fn idle(&self, now: Instant) -> Option<Duration> {
        (self.open.load(Ordering::Relaxed) == 0).then(|| now.saturating_duration_since(*lock(&self.seen)))
    }
}

/// A connection to a session, counted until it ends.
pub struct Use(Arc<Session>);

impl Drop for Use {
    fn drop(&mut self) {
        *lock(&self.0.seen) = Instant::now();
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A lock whose holder panicked is taken as it is: the maps are whole between two calls.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 256 bits nobody guesses, in hexadecimal digits.
fn secret() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// A signed-in browser: its session, which it may share with others, and what tells its open
/// pages that it is signed in no more, by going away.
struct Browser {
    session: Arc<Session>,
    signed_in: watch::Sender<()>,
}

/// Ends when a browser is signed out.
pub struct SignedIn(watch::Receiver<()>);

impl SignedIn {
    pub async fn ended(mut self) {
        while self.0.changed().await.is_ok() {}
    }
}

#[derive(Default)]
pub struct Sessions {
    /// By the secret in the browser's cookie.
    browsers: Mutex<HashMap<String, Browser>>,
    /// The sessions the users of this computer started themselves, by user.
    local: Mutex<HashMap<u32, Arc<Session>>>,
    /// What answers the agents of a user, by user: a process of theirs that keeps the keys. It
    /// lives for as long as there is a key, not by who asks.
    agents: Mutex<HashMap<u32, Arc<Session>>>,
    /// Tickets of `qvirt-web open`: whose they are and since when.
    tickets: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Sessions {
    /// Signs a browser in to `session`; the secret for its cookie.
    pub fn add(&self, session: Arc<Session>) -> io::Result<String> {
        let secret = secret()?;
        let now = Instant::now();
        let mut browsers = lock(&self.browsers);
        let mut of_user: Vec<_> = browsers
            .iter()
            .filter(|(_, known)| known.session.uid == session.uid)
            .map(|(secret, known)| (known.session.idle(now), secret.clone()))
            .collect();
        if of_user.len() >= MOST {
            of_user.sort();
            if let Some((_, oldest)) = of_user.pop() {
                browsers.remove(&oldest);
            }
        }
        browsers.insert(secret.clone(), Browser { session, signed_in: watch::Sender::new(()) });
        Ok(secret)
    }

    pub fn find(&self, secret: &str) -> Option<(Arc<Session>, SignedIn)> {
        lock(&self.browsers).get(secret).map(|browser| (Arc::clone(&browser.session), SignedIn(browser.signed_in.subscribe())))
    }

    /// Signs the browser out, every page it has open; its session ends with it unless another
    /// browser shares it.
    pub fn remove(&self, secret: &str) {
        lock(&self.browsers).remove(secret);
    }

    /// The session the user of this computer started, in place of an earlier one.
    pub fn offer(&self, session: Arc<Session>) {
        lock(&self.local).insert(session.uid, session);
    }

    /// What answers the agents of its user from now on.
    pub fn offer_agents(&self, session: Arc<Session>) {
        lock(&self.agents).insert(session.uid, session);
    }

    pub fn agents_of(&self, uid: u32) -> Option<Arc<Session>> {
        lock(&self.agents).get(&uid).cloned()
    }

    /// Lets no agent in any more whose user `may` not sign in now: a key is good for long.
    pub fn check_agents(&self, may: impl Fn(u32) -> bool) {
        // Asking about an account may take its time.
        let users: Vec<u32> = lock(&self.agents).keys().copied().collect();
        for uid in users.into_iter().filter(|uid| !may(*uid)) {
            lock(&self.agents).remove(&uid);
        }
    }

    /// A ticket to the session of the user `uid` of this computer; `None` when there is none.
    pub fn ticket(&self, uid: u32) -> io::Result<Option<String>> {
        if !lock(&self.local).get(&uid).is_some_and(|session| session.is_there()) {
            return Ok(None);
        }
        let secret = secret()?;
        lock(&self.tickets).insert(secret.clone(), (uid, Instant::now()));
        Ok(Some(secret))
    }

    /// The session a ticket is for; it is good once, and for its own user alone. Whose browser it
    /// is `owner` says, which is asked for a ticket there is and for no other: it takes its time.
    pub fn redeem(&self, ticket: &str, owner: impl FnOnce() -> Option<u32>) -> Option<Arc<Session>> {
        if !lock(&self.tickets).contains_key(ticket) {
            return None;
        }
        let uid = owner()?;
        let mut tickets = lock(&self.tickets);
        let (of, _) = tickets.get(ticket).filter(|(of, since)| *of == uid && since.elapsed() < TICKET)?;
        let session = lock(&self.local).get(of).cloned();
        tickets.remove(ticket);
        session
    }

    /// Lets go of what is over: sessions whose process is gone or which nobody has open for
    /// [`IDLE`], and old tickets.
    pub fn tidy(&self, now: Instant) {
        let lives = |session: &Session| session.is_there() && session.idle(now).is_none_or(|idle| idle < IDLE);
        lock(&self.browsers).retain(|_, browser| lives(&browser.session));
        lock(&self.local).retain(|_, session| lives(session));
        lock(&self.agents).retain(|_, session| session.is_there());
        lock(&self.tickets).retain(|_, (_, since)| now.saturating_duration_since(*since) < TICKET);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::time::Instant;

    use super::{IDLE, MOST, Session, Sessions, TICKET};

    fn session(uid: u32) -> (Arc<Session>, UnixStream) {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        (Session::new(uid, ours).expect("a session"), theirs)
    }

    #[test]
    fn a_session_ends_by_a_sign_out_its_own_end_or_time() {
        let sessions = Sessions::default();
        let (first, _process) = session(1000);
        let secret = sessions.add(first).expect("signed in");
        assert!(secret.len() == 64 && sessions.find(&secret).is_some() && sessions.find("").is_none());
        let (_connection, open) = sessions.find(&secret).expect("a session").0.connect().expect("connected");
        let later = Instant::now() + IDLE;
        sessions.tidy(later);
        assert!(sessions.find(&secret).is_some(), "a page is open");
        drop(open);
        sessions.tidy(later + IDLE);
        assert!(sessions.find(&secret).is_none());

        let (second, process) = session(1000);
        let secret = sessions.add(second).expect("signed in");
        sessions.tidy(Instant::now());
        assert!(sessions.find(&secret).is_some());
        drop(process);
        sessions.tidy(Instant::now());
        assert!(sessions.find(&secret).is_none());
    }

    #[test]
    fn a_session_that_takes_nothing_holds_little() {
        let (stopped, process) = session(1000);
        let mut held = Vec::new();
        let error = loop {
            match stopped.connect() {
                Ok(connection) => held.push(connection),
                Err(error) => break error,
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        // A page asks for some at a time.
        assert!((16..100).contains(&held.len()), "{}", held.len());
        assert!(stopped.is_there());
        drop(process);
        assert!(stopped.connect().is_err() && !stopped.is_there());
    }

    #[test]
    fn a_ticket_is_good_once_and_for_its_user() {
        let sessions = Sessions::default();
        assert!(sessions.ticket(1000).expect("asked").is_none());
        let (mine, _process) = session(1000);
        sessions.offer(mine);
        let ticket = sessions.ticket(1000).expect("asked").expect("a ticket");
        assert!(sessions.redeem(&ticket, || Some(1001)).is_none() && sessions.redeem(&ticket, || None).is_none());
        assert!(sessions.redeem(&ticket, || Some(1000)).is_some());
        assert!(sessions.redeem(&ticket, || panic!("asked for no ticket")).is_none());
        let old = sessions.ticket(1000).expect("asked").expect("a ticket");
        sessions.tidy(Instant::now() + TICKET);
        assert!(sessions.redeem(&old, || Some(1000)).is_none());
    }

    #[test]
    fn agents_are_answered_for_as_long_as_their_user_may_sign_in() {
        let sessions = Sessions::default();
        let (mine, _process) = session(1000);
        let (theirs, process) = session(1001);
        sessions.offer_agents(mine);
        sessions.offer_agents(theirs);
        // Nobody asks for days.
        sessions.tidy(Instant::now() + IDLE * 100);
        assert!(sessions.agents_of(1000).is_some() && sessions.agents_of(1001).is_some() && sessions.agents_of(0).is_none());
        // No page is opened by it.
        assert!(sessions.ticket(1000).expect("asked").is_none());
        sessions.check_agents(|uid| uid != 1000);
        assert!(sessions.agents_of(1000).is_none() && sessions.agents_of(1001).is_some());
        drop(process);
        sessions.tidy(Instant::now());
        assert!(sessions.agents_of(1001).is_none());
    }

    #[test]
    fn one_user_does_not_fill_the_server() {
        let sessions = Sessions::default();
        let mut processes = Vec::new();
        let mut secrets = Vec::new();
        for _ in 0..=MOST {
            let (session, process) = session(1000);
            processes.push(process);
            secrets.push(sessions.add(session).expect("signed in"));
        }
        assert_eq!(secrets.iter().filter(|secret| sessions.find(secret).is_some()).count(), MOST);
        assert!(sessions.find(&secrets[0]).is_none() && sessions.find(&secrets[MOST]).is_some());
    }
}
