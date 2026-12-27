// SPDX-License-Identifier: GPL-3.0-only

//! How many guesses at a password there are. The server is in the network, and what it checks is
//! the password of the computer itself; so guesses are counted, here and not in the server, which
//! somebody may have broken into.
//!
//! An attempt is written down before the password is looked at and struck out when it was right:
//! many at once are no way past the count. The time is read when it is written down: a process that
//! was kept waiting has no older one. Attempts are counted for an hour by the address they
//! come from, by the account and in all. The account's own count alone would let anybody keep its
//! owner out, so a browser that has signed in before is told apart: it has a mark, a random
//! number, and attempts with the mark count for that browser and for nothing else. Whoever
//! guesses has no mark, whatever address they name. A mark is not a password: all it is good for
//! is some guesses more, and after those it is forgotten.
//!
//! Nothing here locks the account for the rest of the computer, as `pam_faillock` does. On Arch
//! `/etc/pam.d/qvirt-web` leaves that module out; on Fedora and Ubuntu it is in the stack when an
//! administrator has turned it on.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qvirt_web_link::{MARK, Reach, network};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// For how long an attempt counts, in seconds.
const WINDOW: u64 = 60 * 60;
/// The attempts from one address.
const PER_ADDRESS: usize = 10;
/// The attempts at one account, by browsers without a mark. More than those of one address:
/// one guesser does not use up what others have.
const PER_ACCOUNT: usize = 30;
/// The attempts in all, by browsers without a mark: how much there is to write down.
const IN_ALL: usize = 1000;
/// The wrong passwords in a row after which a mark is forgotten.
const PER_MARK: u32 = 10;
/// The marks of one account; the one not used for the longest goes first.
const MARKS: usize = 16;
/// For how long a mark that is not used is kept, in seconds.
const KEPT: u64 = 90 * 24 * 60 * 60;
/// The sessions of one account at once. More than the browsers the server keeps signed in as one
/// user (`MOST` in `server/src/sessions.rs`): it lets go of the oldest once there is another one.
/// Far fewer than there may be sign-ins in all (`MaxConnections` of `qvirt-web-login.socket`): the
/// programs of a session are the user's, who may keep them from ending.
const PER_USER: u32 = 24;
/// The longest name written down.
const NAME: usize = 64;

/// The time by the clock that nobody sets, and by the calendar, in seconds.
#[derive(Clone, Copy)]
pub struct Now {
    pub running: u64,
    pub calendar: u64,
}

impl Now {
    pub fn read() -> Self {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a place for the answer; the clock is there on every Linux.
        unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut time) };
        let calendar = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        Self { running: u64::try_from(time.tv_sec).unwrap_or(0), calendar }
    }
}

/// An attempt of a browser without a mark.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    at: u64,
    address: IpAddr,
    name: String,
}

/// A browser that has signed in before.
#[derive(Serialize, Deserialize)]
struct Known {
    uid: u32,
    mark: String,
    used: u64,
    wrong: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct Attempts {
    #[serde(default)]
    attempt: Vec<Attempt>,
}

#[derive(Default, Serialize, Deserialize)]
struct Browsers {
    #[serde(default)]
    browser: Vec<Known>,
}

/// Who asks to be let in.
pub struct Who<'a> {
    /// The account's name, or what was typed when there is no such account: the counts tell
    /// nobody which of the two it is.
    pub name: &'a str,
    /// The account's number when there is one.
    pub uid: Option<u32>,
    pub address: IpAddr,
    /// The browser's mark, if it has one.
    pub mark: Option<&'a str>,
}

/// An attempt that was written down.
pub enum Charge {
    /// Of the browser with the mark.
    Mark(String),
    Attempt(Box<Attempt>),
}

/// What an attempt came to before the password was looked at.
pub enum Counted {
    Charged(Charge),
    /// Too many; how long until there is another one, and for whom.
    Later(Duration, Reach),
}

pub struct Limits {
    /// The attempts, gone with the computer's restart.
    attempts: PathBuf,
    /// The marks, kept through it.
    browsers: PathBuf,
    /// Where the places of sessions are.
    places: PathBuf,
}

/// The place of a session among those of its account. The kernel frees it with the process that
/// holds it, however that ends.
pub struct Place(#[expect(dead_code, reason = "the lock on it is the place")] File);

impl Limits {
    pub fn new(runtime: &Path, state: &Path) -> Self {
        Self { attempts: runtime.join("attempts"), browsers: state.join("browsers"), places: runtime.to_owned() }
    }

    /// Writes an attempt down, or says that there are too many.
    ///
    /// # Errors
    ///
    /// It could not be written down, and then the password must not be looked at.
    pub fn charge(&self, who: &Who, clock: impl Fn() -> Now) -> io::Result<Counted> {
        if let (Some(uid), Some(mark)) = (who.uid, who.mark) {
            match self.charge_mark(uid, mark, &clock) {
                Ok(true) => return Ok(Counted::Charged(Charge::Mark(mark.to_owned()))),
                Ok(false) => {}
                // It counts as any other browser then.
                Err(error) => eprintln!("<4>{}: {error}", self.browsers.display()),
            }
        }
        change(&self.attempts, |Attempts { attempt: attempts }| {
            let now = clock();
            let attempt = Attempt { at: now.running, address: network(who.address), name: who.name.chars().take(NAME).collect() };
            attempts.retain(|known| now.running.saturating_sub(known.at) < WINDOW);
            let wait = [
                (full(attempts, PER_ADDRESS, |known| known.address == attempt.address), Reach::Address),
                (full(attempts, PER_ACCOUNT, |known| known.name == attempt.name), Reach::Account),
                (full(attempts, IN_ALL, |_| true), Reach::Everybody),
            ];
            if let Some((oldest, reach)) = wait.into_iter().filter_map(|(oldest, reach)| Some((oldest?, reach))).max() {
                return Counted::Later(Duration::from_secs(oldest + WINDOW - now.running), reach);
            }
            attempts.push(attempt.clone());
            Counted::Charged(Charge::Attempt(Box::new(attempt)))
        })
    }

    /// Whether `mark` is one of the account `uid`, with an attempt left; it is one fewer then.
    fn charge_mark(&self, uid: u32, mark: &str, clock: impl Fn() -> Now) -> io::Result<bool> {
        change(&self.browsers, |Browsers { browser: browsers }| {
            let now = clock();
            browsers.retain(|known| now.calendar.saturating_sub(known.used) < KEPT && known.wrong < PER_MARK);
            let known = browsers.iter_mut().find(|known| known.uid == uid && known.mark == mark);
            known.map(|known| known.wrong += 1).is_some()
        })
    }

    /// The password was right: the attempt does not count, those before it still do. The mark of
    /// the browser from here on, of the account `uid`.
    pub fn welcome(&self, charge: Charge, uid: u32, clock: impl Fn() -> Now) -> io::Result<String> {
        let mark = match charge {
            Charge::Mark(mark) => mark,
            Charge::Attempt(attempt) => {
                change(&self.attempts, |Attempts { attempt: attempts }| {
                    if let Some(at) = attempts.iter().rposition(|known| *known == *attempt) {
                        attempts.remove(at);
                    }
                })?;
                new_mark()?
            }
        };
        change(&self.browsers, |Browsers { browser: browsers }| {
            // PAM may have let in another account than the one the mark was of.
            browsers.retain(|known| known.mark != mark);
            while browsers.iter().filter(|known| known.uid == uid).count() >= MARKS {
                let oldest = browsers.iter().enumerate().filter(|(_, known)| known.uid == uid).min_by_key(|(_, known)| known.used).map(|(at, _)| at);
                let Some(oldest) = oldest else { break };
                browsers.remove(oldest);
            }
            browsers.push(Known { uid, mark: mark.clone(), used: clock().calendar, wrong: 0 });
        })?;
        Ok(mark)
    }

    /// A place for one more session of the account `uid`; `None` when it has [`PER_USER`].
    pub fn place(&self, uid: u32) -> io::Result<Option<Place>> {
        for at in 0..PER_USER {
            let path = self.places.join(format!("session-{uid}-{at}"));
            let file = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(path)?;
            match file.try_lock() {
                Ok(()) => return Ok(Some(Place(file))),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(None)
    }
}

/// When the first of the `limit` attempts that `counts` was, if there are as many.
fn full(attempts: &[Attempt], limit: usize, counts: impl Fn(&Attempt) -> bool) -> Option<u64> {
    let of: Vec<u64> = attempts.iter().filter(|known| counts(known)).map(|known| known.at).collect();
    (of.len() >= limit).then(|| of.into_iter().min()).flatten()
}

fn new_mark() -> io::Result<String> {
    use std::fmt::Write as _;
    let mut bytes = [0_u8; MARK / 2];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// Reads the file `path`, has `change` change what is in it and writes it, one process at a time.
/// The new file takes the place of the old one when it is whole: with no room left, what was
/// there stays.
///
/// # Errors
///
/// It cannot be read or written, or there is something else in it. It never begins anew by itself:
/// who could bring that about would have the attempts forgotten.
fn change<T: Default + Serialize + DeserializeOwned, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> io::Result<R> {
    let open = |extension: &str, empty| OpenOptions::new().write(true).create(true).truncate(empty).mode(0o600).open(path.with_extension(extension));
    let turn = open("lock", false)?;
    // Until it is closed.
    turn.lock()?;
    let mut value = match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|error| io::Error::other(format!("{} is damaged: {}", path.display(), error.message())))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => T::default(),
        Err(error) => return Err(error),
    };
    let result = change(&mut value);
    let text = toml::to_string(&value).map_err(io::Error::other)?;
    let mut new = open("new", true)?;
    new.write_all(text.as_bytes())?;
    // The name must not get to the disk before what is in the file: a power cut leaves an empty one then.
    new.sync_all()?;
    std::fs::rename(path.with_extension("new"), path)?;
    Ok(result)
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;

    use qvirt_web_link::Reach;

    use super::{Charge, Counted, IN_ALL, KEPT, Limits, MARKS, Now, PER_ACCOUNT, PER_ADDRESS, PER_MARK, PER_USER, WINDOW, Who};

    pub const NOW: Now = Now { running: 10_000, calendar: 1_800_000_000 };

    /// Counts in a directory of their own, which goes with them.
    pub struct Own {
        pub limits: Limits,
        dir: PathBuf,
    }

    impl Own {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qvirt-web-login-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a directory");
            Self { limits: Limits::new(&dir, &dir), dir }
        }

        pub fn dir(&self) -> &std::path::Path {
            &self.dir
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn who<'a>(name: &'a str, address: &str, mark: Option<&'a str>) -> Who<'a> {
        Who { name, uid: Some(1000), address: address.parse().expect("an address"), mark }
    }

    fn charge(own: &Own, who: &Who, now: Now) -> Option<Charge> {
        match own.limits.charge(who, || now).expect("counted") {
            Counted::Charged(charge) => Some(charge),
            Counted::Later(..) => None,
        }
    }

    fn later(seconds: u64) -> Now {
        Now { running: NOW.running + seconds, calendar: NOW.calendar + seconds }
    }

    #[test]
    fn an_address_has_so_many_attempts_an_hour() {
        let own = Own::new("address");
        for at in 0..PER_ADDRESS {
            assert!(charge(&own, &who(&format!("user{at}"), "192.0.2.7", None), NOW).is_some());
        }
        let Counted::Later(wait, reach) = own.limits.charge(&who("olha", "192.0.2.7", None), || later(60)).expect("counted") else { panic!("one too many") };
        assert_eq!((wait.as_secs(), reach), (WINDOW - 60, Reach::Address));
        assert!(charge(&own, &who("olha", "192.0.2.8", None), later(60)).is_some());
        assert!(charge(&own, &who("olha", "192.0.2.7", None), later(WINDOW)).is_some());
    }

    #[test]
    fn an_ipv6_network_is_one_address() {
        let own = Own::new("network");
        for at in 0..PER_ADDRESS {
            assert!(charge(&own, &who("olha", &format!("2001:db8:1:2::{at}"), None), NOW).is_some());
        }
        assert!(charge(&own, &who("petro", "2001:db8:1:2:ffff::1", None), NOW).is_none());
        assert!(charge(&own, &who("petro", "2001:db8:1:3::1", None), NOW).is_some());
    }

    #[test]
    fn guesses_of_others_do_not_keep_a_known_browser_out() {
        let own = Own::new("known");
        let first = charge(&own, &who("olha", "198.51.100.1", None), NOW).expect("the first sign-in");
        let mark = own.limits.welcome(first, 1000, || NOW).expect("a mark");
        for at in 0..PER_ACCOUNT {
            assert!(charge(&own, &who("olha", &format!("192.0.2.{at}"), None), NOW).is_some());
        }
        let refused = own.limits.charge(&who("olha", "203.0.113.1", None), || NOW).expect("counted");
        assert!(matches!(refused, Counted::Later(_, Reach::Account)), "the account has no attempts left");
        assert!(charge(&own, &who("petro", "203.0.113.1", None), NOW).is_some(), "another one has");
        // Even from an address that has none left.
        for _ in 0..PER_ADDRESS {
            charge(&own, &who("ivan", "192.0.2.200", None), NOW);
        }
        let known = charge(&own, &who("olha", "192.0.2.200", Some(&mark)), NOW).expect("the owner");
        assert_eq!(own.limits.welcome(known, 1000, || NOW).expect("a mark"), mark);
    }

    #[test]
    fn a_mark_is_good_for_some_guesses_and_for_its_account_alone() {
        let own = Own::new("mark");
        let first = charge(&own, &who("olha", "198.51.100.1", None), NOW).expect("the first sign-in");
        let mark = own.limits.welcome(first, 1000, || NOW).expect("a mark");
        let marked = |uid, mark| matches!(charge(&own, &Who { uid, ..who("x", "192.0.2.1", Some(mark)) }, NOW), Some(Charge::Mark(_)));
        assert!(!marked(Some(1001), &mark) && !marked(None, &mark) && !marked(Some(1000), "0"));
        for _ in 0..PER_MARK {
            assert!(marked(Some(1000), &mark));
        }
        assert!(!marked(Some(1000), &mark), "it is forgotten");
    }

    #[test]
    fn a_right_password_strikes_out_its_own_attempt_alone() {
        let own = Own::new("own");
        for _ in 1..PER_ADDRESS {
            assert!(charge(&own, &who("olha", "192.0.2.7", None), NOW).is_some());
        }
        // Whoever has an account does not win guesses at another by signing in to their own.
        for _ in 0..3 {
            let right = charge(&own, &who("petro", "192.0.2.7", None), NOW).expect("the last one");
            own.limits.welcome(right, 1001, || NOW).expect("a mark");
        }
        assert!(charge(&own, &who("olha", "192.0.2.7", None), NOW).is_some());
        assert!(charge(&own, &who("petro", "192.0.2.7", None), NOW).is_none());
    }

    #[test]
    fn what_is_written_down_has_an_end() {
        let own = Own::new("all");
        for at in 0..IN_ALL {
            let address = format!("10.0.{}.{}", at / 250, at % 250);
            assert!(charge(&own, &who(&format!("{at}{}", "x".repeat(4000)), &address, None), NOW).is_some());
        }
        assert!(matches!(own.limits.charge(&who("olha", "192.0.2.7", None), || NOW).expect("counted"), Counted::Later(_, Reach::Everybody)));
        assert!(std::fs::metadata(own.dir.join("attempts")).expect("the file").len() < 200_000);
        for _ in 0..MARKS + 3 {
            let mark = own.limits.welcome(Charge::Mark("old".into()), 1000, || NOW).expect("a mark");
            assert_eq!(mark, "old");
        }
        let marks: Vec<_> = (0..=MARKS).map(|at| own.limits.welcome(Charge::Mark(at.to_string()), 1000, || later(at as u64)).expect("a mark")).collect();
        let has = |mark: &str, now| matches!(charge(&own, &who("olha", "192.0.2.7", Some(mark)), now), Some(Charge::Mark(_)));
        assert!(!has("old", NOW) && !has(&marks[0], NOW) && has(&marks[1], NOW) && has(&marks[MARKS], NOW));
        assert!(!has(&marks[2], later(KEPT + 2)), "not used for so long");
    }

    #[test]
    fn many_at_once_are_all_counted() {
        let own = Own::new("at-once");
        let let_through = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..PER_ADDRESS * 4).map(|_| scope.spawn(|| charge(&own, &who("olha", "192.0.2.7", None), NOW).is_some())).collect();
            threads.into_iter().map(|thread| thread.join().expect("counted")).filter(|passed| *passed).count()
        });
        assert_eq!(let_through, PER_ADDRESS);
    }

    #[test]
    fn an_account_has_so_many_sessions_and_takes_no_place_of_others() {
        let own = Own::new("places");
        let place = |uid| own.limits.place(uid).expect("looked at");
        let mut held: Vec<_> = (0..PER_USER).map(|_| place(1000).expect("a place")).collect();
        assert!(place(1000).is_none());
        assert!(place(1001).is_some());
        // One that ended, not the last.
        held.remove(3);
        let again = place(1000);
        assert!(again.is_some() && place(1000).is_none());
    }

    #[test]
    fn what_cannot_be_written_down_is_no_attempt() {
        let own = Own::new("unwritable");
        std::fs::create_dir(own.dir.join("attempts")).expect("in the way");
        assert!(own.limits.charge(&who("olha", "192.0.2.7", None), || NOW).is_err());
    }

    #[test]
    fn an_older_time_forgets_nothing() {
        let own = Own::new("older");
        for at in 0..PER_ACCOUNT {
            assert!(charge(&own, &who("olha", &format!("192.0.2.{at}"), None), later(WINDOW)).is_some());
        }
        // Whoever comes with the time of an hour ago.
        assert!(charge(&own, &who("petro", "198.51.100.1", None), NOW).is_some());
        assert!(charge(&own, &who("olha", "198.51.100.2", None), later(WINDOW)).is_none());
    }

    #[test]
    fn the_time_is_that_of_the_turn() {
        let own = Own::new("turn");
        let turn = std::fs::File::create(own.dir.join("attempts.lock")).expect("the lock");
        turn.lock().expect("locked");
        let time = std::sync::atomic::AtomicU64::new(0);
        let clock = || later(time.load(std::sync::atomic::Ordering::SeqCst));
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| own.limits.charge(&who("olha", "192.0.2.7", None), clock).expect("counted"));
            std::thread::sleep(std::time::Duration::from_millis(50));
            time.store(500, std::sync::atomic::Ordering::SeqCst);
            drop(turn);
            let Counted::Charged(Charge::Attempt(attempt)) = waiting.join().expect("counted") else { panic!("the first one") };
            assert_eq!(attempt.at, NOW.running + 500);
        });
    }

    #[test]
    fn a_damaged_file_is_not_begun_anew() {
        let own = Own::new("damaged");
        let file = own.dir.join("attempts");
        assert!(charge(&own, &who("olha", "192.0.2.7", None), NOW).is_some());
        let whole = std::fs::read(&file).expect("the file");
        std::fs::write(&file, &whole[..whole.len() - 3]).expect("cut off");
        assert!(own.limits.charge(&who("olha", "192.0.2.7", None), || NOW).is_err());
        std::fs::write(&file, &whole).expect("whole again");
        // No room for the new one: the old one stays.
        std::fs::create_dir(own.dir.join("attempts.new")).expect("in the way");
        assert!(own.limits.charge(&who("olha", "192.0.2.7", None), || NOW).is_err());
        assert_eq!(std::fs::read(&file).expect("the file"), whole);
    }
}
