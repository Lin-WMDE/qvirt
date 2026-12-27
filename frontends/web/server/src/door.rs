// SPDX-License-Identifier: GPL-3.0-only

//! How many come in at once. Whoever is in the network may open connections and ask for
//! sign-ins without end; what one address does must not keep the others out, nor what many do those
//! who are signed in. [`Room`] counts the connections, [`Door`] lets the sign-ins through to `qvirt-web-login`, each a process of root's:
//! one at a time from an address, and none whose answer is known to be "later".

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use qvirt_web_link::{Reach, network};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

use crate::login::Problem;
use crate::rules;

/// How many connections of browsers there may be. Each takes up to three descriptors, which
/// `LimitNOFILE` of `qvirt-web.service` allows for.
const CONNECTIONS: usize = 1024;
/// How many of them from one address: every open page has one and loads what it shows over some
/// more.
const PER_ADDRESS: usize = 128;
/// How many passwords are checked at once.
const CHECKS: usize = 4;
/// How long a sign-in waits for its turn.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a "later" is taken for true before `qvirt-web-login` is asked again: what it counts by
/// may have been removed.
const AGAIN: Duration = Duration::from_secs(60);
/// How long an address waits after a mark that was of no use. A browser with a mark is let through
/// in spite of a "later", and anybody can make up something that looks like one.
const PAUSE: Duration = Duration::from_secs(1);

/// A lock whose holder panicked is taken as it is: the maps are whole between two calls.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The connections of browsers.
pub struct Room {
    places: Arc<Semaphore>,
    by_address: Mutex<HashMap<IpAddr, usize>>,
    /// The addresses that are many browsers.
    proxies: Vec<IpAddr>,
    /// When the log last said that an address has all it may have.
    told: Mutex<Option<Instant>>,
    /// The connections nobody has signed in on, in the order they came, and what ends each.
    strangers: Mutex<BTreeMap<u64, Arc<Notify>>>,
    /// How many connections there were.
    count: AtomicU64,
}

/// A connection's place, kept for as long as it is open.
pub struct Place {
    room: Arc<Room>,
    from: IpAddr,
    number: u64,
    end: Arc<Notify>,
    _in_all: OwnedSemaphorePermit,
}

impl Room {
    pub fn new(proxies: Vec<IpAddr>) -> Arc<Self> {
        Arc::new(Self { places: Arc::new(Semaphore::new(CONNECTIONS)), by_address: Mutex::default(), proxies, told: Mutex::default(), strangers: Mutex::default(), count: AtomicU64::default() })
    }

    /// Waits until there is a place for one more connection. When all are taken, the oldest of
    /// those nobody has signed in on makes room: they are cheap to have, and would keep everybody
    /// out.
    pub async fn place(&self) -> Option<OwnedSemaphorePermit> {
        if let Ok(place) = Arc::clone(&self.places).try_acquire_owned() {
            return Some(place);
        }
        if let Some((_, end)) = lock(&self.strangers).pop_first() {
            end.notify_one();
        }
        Arc::clone(&self.places).acquire_owned().await.ok()
    }

    /// The connection from `far` takes `place`; `None` when its address has all it may have.
    pub fn enter(self: &Arc<Self>, place: OwnedSemaphorePermit, far: IpAddr) -> Option<Arc<Place>> {
        let from = network(far);
        let mut by_address = lock(&self.by_address);
        let has = by_address.entry(from).or_default();
        if *has >= PER_ADDRESS && !rules::is_one_of(far, &self.proxies) {
            drop(by_address);
            self.tell(far);
            return None;
        }
        *has += 1;
        let (number, end) = (self.count.fetch_add(1, Ordering::Relaxed), Arc::new(Notify::new()));
        lock(&self.strangers).insert(number, Arc::clone(&end));
        Some(Arc::new(Place { room: Arc::clone(self), from, number, end, _in_all: place }))
    }

    /// Says it in the log, once a minute at most.
    fn tell(&self, far: IpAddr) {
        let mut told = lock(&self.told);
        if told.is_none_or(|told| told.elapsed() >= Duration::from_secs(60)) {
            *told = Some(Instant::now());
            eprintln!("<4>{far} has {PER_ADDRESS} connections and gets no more; if it is a proxy, it belongs into `proxies` of /etc/qvirt/web.toml");
        }
    }
}

impl Place {
    /// Somebody who is signed in asked for something on the connection: it makes room for nobody.
    pub fn known(&self) {
        lock(&self.room.strangers).remove(&self.number);
    }

    /// What tells the connection to end and make room for another.
    pub fn end(&self) -> Arc<Notify> {
        Arc::clone(&self.end)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.known();
        let mut by_address = lock(&self.room.by_address);
        if let Some(has) = by_address.get_mut(&self.from) {
            *has -= 1;
            if *has == 0 {
                by_address.remove(&self.from);
            }
        }
    }
}

/// Of whom a "later" is true.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Whom {
    Address(IpAddr),
    Account(String),
    Everybody,
}

/// A "later" of `qvirt-web-login`.
struct Later {
    /// When the next attempt is.
    until: Instant,
    /// When it was said.
    said: Instant,
}

/// The way to `qvirt-web-login`.
pub struct Door {
    checks: Arc<Semaphore>,
    /// The addresses with a sign-in under way, and those of the same that wait for its end.
    queues: Mutex<HashMap<IpAddr, Arc<Semaphore>>>,
    later: Mutex<HashMap<Whom, Later>>,
}

/// The leave to ask `qvirt-web-login` once. The fields go in their order: the queue last, when
/// nothing else holds it.
pub struct Turn {
    check: OwnedSemaphorePermit,
    _own: OwnedSemaphorePermit,
    queue: Queue,
    user: String,
    marked: bool,
}

/// The queue of one address, there while somebody is in it.
struct Queue {
    door: Arc<Door>,
    from: IpAddr,
    turns: Arc<Semaphore>,
}

impl Drop for Queue {
    fn drop(&mut self) {
        let mut queues = lock(&self.door.queues);
        // The map's and this one.
        if Arc::strong_count(&self.turns) <= 2 {
            queues.remove(&self.from);
        }
    }
}

impl Door {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { checks: Arc::new(Semaphore::new(CHECKS)), queues: Mutex::default(), later: Mutex::default() })
    }

    /// Waits for the turn of a browser at `address` that signs in as `user`; `marked` is whether
    /// it has a mark. Those of one address go one after another, and all in the order they came.
    ///
    /// # Errors
    ///
    /// The answer is known without asking, or the turn did not come.
    pub async fn turn(self: &Arc<Self>, address: IpAddr, user: &str, marked: bool) -> Result<Turn, Problem> {
        let from = network(address);
        // A mark may be good for an attempt when nothing else is; that `qvirt-web-login` knows.
        let known = || if marked { Ok(()) } else { self.known(from, user, Instant::now()) };
        known()?;
        let queue = Queue { door: Arc::clone(self), from, turns: Arc::clone(lock(&self.queues).entry(from).or_insert_with(|| Arc::new(Semaphore::new(1)))) };
        let turn = async {
            let own = Arc::clone(&queue.turns).acquire_owned().await.map_err(|_| Problem::Busy)?;
            // Those before may have used up the attempts.
            known()?;
            Ok((own, Arc::clone(&self.checks).acquire_owned().await.map_err(|_| Problem::Busy)?))
        };
        let (own, check) = tokio::time::timeout(PATIENCE, turn).await.map_err(|_| Problem::Busy)??;
        Ok(Turn { check, _own: own, queue, user: user.to_owned(), marked })
    }

    /// Whether a browser without a mark would be told "later".
    fn known(&self, from: IpAddr, user: &str, now: Instant) -> Result<(), Problem> {
        let later = lock(&self.later);
        let whom = [(Whom::Address(from), Reach::Address), (Whom::Account(user.to_owned()), Reach::Account), (Whom::Everybody, Reach::Everybody)];
        let longest = whom.iter().filter_map(|(whom, reach)| later.get(whom).filter(|later| later.holds(now)).map(|later| (later.until, *reach))).max();
        let seconds = |until: Instant| u32::try_from((until - now).as_millis().div_ceil(1000)).unwrap_or(u32::MAX);
        longest.map_or(Ok(()), |(until, reach)| Err(Problem::Later(seconds(until), reach)))
    }

    fn remember(&self, whom: Whom, seconds: u32, now: Instant) {
        let mut later = lock(&self.later);
        // Each took a process of root's to learn, so there are not many.
        later.retain(|_, later| later.holds(now));
        later.insert(whom, Later { until: now + Duration::from_secs(seconds.into()), said: now });
    }
}

impl Later {
    fn holds(&self, now: Instant) -> bool {
        now < self.until && now.saturating_duration_since(self.said) < AGAIN
    }
}

impl Turn {
    /// The sign-in is over; `problem` is what `qvirt-web-login` had against it.
    pub async fn over(self, problem: Option<Problem>) {
        let Some(Problem::Later(seconds, reach)) = problem else { return };
        // They go in the reverse order, the queue last here too.
        let Self { queue, _own, check, user, marked } = self;
        let whom = match reach {
            Reach::Address => Whom::Address(queue.from),
            Reach::Account => Whom::Account(user),
            Reach::Everybody => Whom::Everybody,
        };
        queue.door.remember(whom, seconds, Instant::now());
        // Another address may have its password checked meanwhile.
        drop(check);
        if marked {
            tokio::time::sleep(PAUSE).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use qvirt_web_link::Reach;

    use super::{AGAIN, CHECKS, CONNECTIONS, Door, PATIENCE, PAUSE, PER_ADDRESS, Place, Room, Turn, lock};
    use crate::login::Problem;

    fn address(at: usize) -> IpAddr {
        format!("192.0.2.{at}").parse().expect("an address")
    }

    /// The turn, if it comes at once.
    async fn at_once(door: &Arc<Door>, at: usize) -> Option<Turn> {
        tokio::time::timeout(Duration::from_millis(50), door.turn(address(at), "olha", false)).await.ok().and_then(Result::ok)
    }

    #[tokio::test]
    async fn one_address_leaves_room_for_others() {
        let proxy = address(200);
        let room = Room::new(vec![proxy]);
        let enter = async |far: &str| room.enter(room.place().await.expect("a place"), far.parse().expect("an address"));
        let mut held = Vec::new();
        for at in 0..PER_ADDRESS {
            held.push(enter(&format!("2001:db8:1:2::{at:x}")).await.expect("a place"));
        }
        assert!(enter("2001:db8:1:2:ffff::1").await.is_none(), "of the same network");
        assert!(enter("192.0.2.7").await.is_some());
        held.pop();
        held.push(enter("2001:db8:1:2:ffff::1").await.expect("the one that was left"));
        // Behind a proxy there are many; no more than there may be in all.
        while held.len() < CONNECTIONS {
            held.push(enter(&proxy.to_string()).await.expect("a place"));
        }
        // The oldest nobody has signed in on is to make room, and there is a place once it has.
        held[0].known();
        assert!(tokio::time::timeout(Duration::from_millis(50), room.place()).await.is_err());
        let told = async |place: &Arc<Place>| tokio::time::timeout(Duration::from_millis(5), place.end().notified()).await.is_ok();
        assert!(!told(&held[0]).await && told(&held[1]).await && !told(&held[2]).await);
        held.remove(1);
        assert!(enter("192.0.2.9").await.is_some());
        // With nobody but those who are signed in, whoever comes waits.
        held.push(enter("192.0.2.9").await.expect("a place"));
        for place in &held {
            place.known();
        }
        assert!(tokio::time::timeout(Duration::from_millis(50), room.place()).await.is_err());
        held.clear();
        assert!(lock(&room.by_address).is_empty() && lock(&room.strangers).is_empty());
    }

    #[tokio::test]
    async fn this_computer_is_one_address() {
        let room = Room::new(Vec::new());
        let enter = async |far: String| room.enter(room.place().await.expect("a place"), far.parse().expect("an address"));
        let mut held = Vec::new();
        for at in 0..PER_ADDRESS {
            held.push(enter(format!("127.0.{at}.2")).await.expect("a place"));
        }
        assert!(enter("127.1.1.1".into()).await.is_none() && enter("::1".into()).await.is_none() && enter("::ffff:127.0.0.1".into()).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn one_address_has_one_sign_in_at_a_time() {
        let door = Door::new();
        let first = at_once(&door, 1).await.expect("the first");
        assert!(at_once(&door, 1).await.is_none());
        let others: Vec<_> = [at_once(&door, 2).await, at_once(&door, 3).await, at_once(&door, 4).await].into_iter().flatten().collect();
        assert_eq!(others.len(), CHECKS - 1);
        assert!(at_once(&door, 5).await.is_none(), "all are taken");
        // Those who wait get their turn, and not for ever.
        let waiting = tokio::spawn({
            let door = Arc::clone(&door);
            async move { door.turn(address(1), "olha", false).await.is_ok() }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        first.over(Some(Problem::Refused(qvirt_web_link::Answer::Wrong))).await;
        assert!(waiting.await.expect("waited"));
        let since = tokio::time::Instant::now();
        let _own = door.turn(address(1), "olha", false).await.expect("a turn");
        assert!(matches!(door.turn(address(1), "olha", false).await, Err(Problem::Busy)));
        assert_eq!(since.elapsed(), PATIENCE);
        drop(others);
        assert_eq!(lock(&door.queues).len(), 1, "the queues nobody is in are gone");
    }

    #[tokio::test(start_paused = true)]
    async fn a_later_is_not_asked_for_twice() {
        let door = Door::new();
        let known = |at, user: &str| door.known(address(at), user, Instant::now());
        at_once(&door, 1).await.expect("a turn").over(Some(Problem::Later(600, Reach::Address))).await;
        assert!(matches!(known(1, "petro"), Err(Problem::Later(590..=600, Reach::Address))));
        assert!(known(2, "olha").is_ok());
        assert!(matches!(door.turn(address(1), "olha", false).await, Err(Problem::Later(..))));
        // The owner's browser is another matter.
        assert!(door.turn(address(1), "olha", true).await.is_ok());

        at_once(&door, 2).await.expect("a turn").over(Some(Problem::Later(900, Reach::Account))).await;
        assert!(known(3, "olha").is_err() && known(3, "petro").is_ok());
        assert!(matches!(known(1, "olha"), Err(Problem::Later(890..=900, Reach::Account))), "the longer of the two");
        door.turn(address(3), "petro", false).await.expect("a turn").over(Some(Problem::Later(5, Reach::Everybody))).await;
        assert!(known(4, "ivan").is_err());
        let now = Instant::now();
        assert!(door.known(address(4), "ivan", now + Duration::from_secs(5)).is_ok(), "the time is over");
        assert!(door.known(address(1), "olha", now + AGAIN).is_ok(), "it is asked again");
    }

    #[tokio::test(start_paused = true)]
    async fn what_waits_behind_a_later_does_not_ask() {
        let door = Door::new();
        let first = at_once(&door, 1).await.expect("the first");
        let waiting: Vec<_> = (0..20)
            .map(|_| {
                let door = Arc::clone(&door);
                tokio::spawn(async move { matches!(door.turn(address(1), "olha", false).await, Err(Problem::Later(..))) })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(10)).await;
        first.over(Some(Problem::Later(600, Reach::Address))).await;
        for waited in waiting {
            assert!(waited.await.expect("waited"));
        }
        assert!(lock(&door.queues).is_empty());
        at_once(&door, 2).await.expect("a turn").over(Some(Problem::Later(600, Reach::Address))).await;
        assert!(lock(&door.queues).is_empty(), "nobody waited");
    }

    #[tokio::test(start_paused = true)]
    async fn made_up_marks_come_one_a_second_and_hold_up_nobody_else() {
        let door = Door::new();
        let turn = door.turn(address(1), "olha", true).await.expect("a turn");
        let since = tokio::time::Instant::now();
        let over = tokio::spawn(turn.over(Some(Problem::Later(600, Reach::Address))));
        tokio::task::yield_now().await;
        assert_eq!(door.checks.available_permits(), CHECKS);
        door.turn(address(1), "olha", true).await.expect("the next");
        assert!(since.elapsed() >= PAUSE);
        over.await.expect("over");
    }
}
