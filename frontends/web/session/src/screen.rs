// SPDX-License-Identifier: GPL-3.0-only

//! The screens of machines in the page. A machine's screen is one connection to its QEMU for all
//! the pages that show it, kept while there are any; each of them has a WebSocket of its own,
//! where `rfb.rs` says what noVNC takes.
//!
//! QEMU takes the keyboard and the mouse from one client alone, the one that came last: when a
//! window opens the screen of a machine the page shows, the page goes on seeing it and no more.
//! A click or a key on the page's screen opens it anew, which takes them back.

use std::collections::{BTreeSet, HashMap};
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message as Socketed, WebSocket};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use qvirt_lib::display::{Display, Frame, Input, button};
use qvirt_lib::{ManagerProxy, State, describe, keymap};
use qvirt_ui::keys::Keys;
use qvirt_ui::screen_size::{Follow, GuestSize};
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{MissedTickBehavior, interval, sleep, timeout};

use crate::daemon::{Change, Daemon};
use crate::rfb::{self, Encoder, Message, Reader};

/// How often the guest's screen is looked at, as the windows do.
const TICK: Duration = Duration::from_millis(33);
/// The most pixels of a screen that is shown, 7680x4320: a guest may ask for more, and every picture
/// of it is copied.
const LARGEST: u64 = 7680 * 4320;
/// How long QEMU may take to open a screen.
const OPENING: Duration = Duration::from_secs(10);
/// How long the first picture of a screen that is open may take.
const DRAWING: Duration = Duration::from_secs(1);
/// How often a browser is asked whether it is still there, and how long it may say nothing, or
/// take to take what it is sent, before it counts as gone.
const PING: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(90);

/// The bits of a pointer's buttons in RFB, and QEMU's names of them.
const BUTTONS: [(u8, u32); 5] = [(1, button::LEFT), (2, button::MIDDLE), (4, button::RIGHT), (8, button::WHEEL_UP), (16, button::WHEEL_DOWN)];

/// Every screen the pages of the session show.
#[derive(Default)]
pub struct Screens {
    open: Mutex<HashMap<String, Weak<Screen>>>,
    /// One screen is opened at a time: two pages of one machine have one.
    opening: tokio::sync::Mutex<()>,
    /// What is wrong with the screens, by their machines.
    troubles: Arc<watch::Sender<BTreeSet<(String, Trouble)>>>,
    /// How many pages there were.
    pages: AtomicU64,
    /// The rooms of the pages by their numbers.
    rooms: Arc<Mutex<HashMap<u64, Room>>>,
}

/// What a page says of a screen it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    /// Somebody else took the keyboard and the mouse.
    Lost,
    /// It has more than [`LARGEST`] pixels.
    Large,
}

fn is_large((width, height): (u32, u32)) -> bool {
    u64::from(width) * u64::from(height) > LARGEST
}

/// The size a page has for the screen of a machine that is to fit it.
#[derive(Clone, PartialEq)]
pub struct Room {
    pub uuid: String,
    pub size: GuestSize,
    /// When somebody last did something there: of two pages the guest fits that one.
    pub used: Instant,
}

/// The screen of a machine; closed when the last page that has it lets go.
pub struct Screen {
    orders: mpsc::UnboundedSender<Order>,
    /// Ends with the machine.
    frames: watch::Receiver<Option<Arc<Frame>>>,
}

enum Order {
    Input(Input),
    /// The keyboard and the mouse are to be the pages'.
    Take,
}

impl Order {
    /// Whether somebody does something at the page's screen. A pointer that passes over it is
    /// nobody, and neither is a key let go of when a page leaves.
    fn takes(&self) -> bool {
        matches!(self, Self::Take | Self::Input(Input::KeyPress(_) | Input::ButtonPress(_)))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Screens {
    /// The screen of the machine `uuid`, opened for the pages when none has it. It is their
    /// keyboard and mouse from now on, whoever had them.
    pub async fn open(&self, daemon: &Daemon, uuid: &str) -> Result<Arc<Screen>, String> {
        let _one = self.opening.lock().await;
        if let Some(screen) = self.find(uuid) {
            screen.order(Order::Take);
            return Ok(screen);
        }
        let hold = Hold::take(&daemon.manager, uuid).await?;
        let (orders, taken) = mpsc::unbounded_channel();
        let (sender, frames) = watch::channel(None);
        let screen = Arc::new(Screen { orders, frames });
        let mut open = lock(&self.open);
        open.retain(|_, screen| screen.strong_count() > 0);
        open.insert(uuid.to_owned(), Arc::downgrade(&screen));
        let keeper = Keeper {
            uuid: uuid.to_owned(),
            manager: daemon.manager.clone(),
            hold,
            holds: true,
            pointer: None,
            frames: sender,
            troubles: Arc::clone(&self.troubles),
            rooms: Arc::clone(&self.rooms),
            follow: Follow::default(),
            fits: false,
        };
        tokio::spawn(keeper.keep(taken, daemon.changes()));
        Ok(screen)
    }

    /// The screen of `uuid` when a page has it and its machine runs.
    fn find(&self, uuid: &str) -> Option<Arc<Screen>> {
        lock(&self.open).get(uuid).and_then(Weak::upgrade).filter(|screen| !screen.orders.is_closed())
    }

    /// What is wrong with the screens, for a page to follow.
    pub fn troubles(&self) -> watch::Receiver<BTreeSet<(String, Trouble)>> {
        self.troubles.subscribe()
    }

    /// Presses the keys of W3C `codes` in order and lets them go in the reverse, on the machine
    /// `uuid` whose screen a page has; whether it was so and all of them are keys.
    pub fn chord(&self, uuid: &str, codes: &[&str]) -> bool {
        let keys: Option<Vec<u32>> = codes.iter().map(|code| keymap::qnum(code)).collect();
        let Some((screen, keys)) = self.find(uuid).zip(keys) else { return false };
        for key in &keys {
            screen.send(Input::KeyPress(*key));
        }
        for key in keys.iter().rev() {
            screen.send(Input::KeyRelease(*key));
        }
        true
    }

    /// A number for a page, to say what room it has.
    pub fn page(&self) -> u64 {
        self.pages.fetch_add(1, Ordering::Relaxed)
    }

    /// The page of the number `page` has so much room for the screen of a machine that is to fit
    /// it, or shows none such.
    pub fn fit(&self, page: u64, room: Option<Room>) {
        let mut rooms = lock(&self.rooms);
        match room {
            Some(room) => rooms.insert(page, room),
            None => rooms.remove(&page),
        };
    }
}

impl Screen {
    fn send(&self, input: Input) {
        self.order(Order::Input(input));
    }

    fn order(&self, order: Order) {
        // The machine may have ended; the page is told by its frames.
        let _ = self.orders.send(order);
    }
}

/// A connection to a machine's QEMU, the one that has the keyboard and the mouse until QEMU
/// closes it.
struct Hold {
    display: Display,
    /// The same socket once more, to hear of its end.
    socket: UnixStream,
}

impl Hold {
    async fn take(manager: &ManagerProxy<'static>, uuid: &str) -> Result<Self, String> {
        let opening = async {
            let socket = OwnedFd::from(manager.open_display(uuid).await?);
            let again = StdStream::from(socket.try_clone()?);
            again.set_nonblocking(true)?;
            Ok::<_, zbus::Error>(Self { display: Display::connect(socket).await?, socket: UnixStream::from_std(again)? })
        };
        match timeout(OPENING, opening).await {
            Ok(hold) => hold.map_err(|error| describe(&error)),
            Err(_) => Err("QEMU did not open the screen in time".into()),
        }
    }

    /// Waits for the first picture: until then a place in it means nothing. A machine may have none.
    async fn drawn(&self) {
        let waiting = async {
            while self.display.size() == (0, 0) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        let _ = timeout(DRAWING, waiting).await;
    }

    /// QEMU closed it: it ended, or another client came.
    async fn ended(&self) {
        while let Ok(ready) = self.socket.ready(Interest::READABLE).await {
            if ready.is_read_closed() {
                return;
            }
            // The answers on it are for the display to read: this only waits for the next one.
            let _ = self.socket.try_io(Interest::READABLE, || Err::<(), _>(ErrorKind::WouldBlock.into()));
        }
    }
}

/// What keeps a screen while pages have it.
struct Keeper {
    uuid: String,
    manager: ManagerProxy<'static>,
    hold: Hold,
    /// The keyboard and the mouse are ours.
    holds: bool,
    /// Where the pointer is, for a guest that did not hear of it while they were not.
    pointer: Option<Input>,
    frames: watch::Sender<Option<Arc<Frame>>>,
    troubles: Arc<watch::Sender<BTreeSet<(String, Trouble)>>>,
    rooms: Arc<Mutex<HashMap<u64, Room>>>,
    follow: Follow,
    /// The guest's screen follows a page.
    fits: bool,
}

impl Keeper {
    /// Until no page has the screen, or the machine ends.
    async fn keep(mut self, mut orders: mpsc::UnboundedReceiver<Order>, mut changes: broadcast::Receiver<Change>) {
        let mut ticks = interval(TICK);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                order = orders.recv() => match order {
                    Some(order) => {
                        if let Err(error) = self.obey(order).await {
                            tracing::debug!("the screen of {} did not open again: {error}", self.uuid);
                            break;
                        }
                    }
                    None => break,
                },
                () = self.hold.ended(), if self.holds => {
                    if !self.runs().await {
                        break;
                    }
                    self.holds = false;
                    self.is(Trouble::Lost, true);
                }
                // The connection does not tell of the end any more.
                change = changes.recv(), if !self.holds => match change {
                    Ok(Change::Machines | Change::Daemon) | Err(broadcast::error::RecvError::Lagged(_)) => {
                        if !self.runs().await {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                _ = ticks.tick() => self.look(),
            }
        }
        self.is(Trouble::Lost, false);
        self.is(Trouble::Large, false);
    }

    /// Whether the machine has a QEMU.
    async fn runs(&self) -> bool {
        match self.manager.list_machines().await {
            Ok(machines) => machines.iter().any(|machine| machine.uuid == self.uuid && machine.state().is_some_and(State::alive)),
            Err(error) => {
                tracing::debug!("whether {} runs is not known: {}", self.uuid, describe(&error));
                false
            }
        }
    }

    async fn obey(&mut self, order: Order) -> Result<(), String> {
        if let Order::Input(input @ Input::MouseMove(..)) = order {
            self.pointer = Some(input);
        }
        if !self.holds && order.takes() {
            self.hold = Hold::take(&self.manager, &self.uuid).await?;
            self.holds = true;
            self.follow = Follow::default();
            self.is(Trouble::Lost, false);
            if let Some(pointer) = self.pointer {
                // Else the click would be where the other window left the pointer.
                self.hold.drawn().await;
                self.hold.display.send(pointer);
            }
        }
        if let Order::Input(input) = order {
            self.hold.display.send(input);
        }
        Ok(())
    }

    fn is(&self, trouble: Trouble, there: bool) {
        let trouble = (self.uuid.clone(), trouble);
        self.troubles.send_if_modified(|troubles| if there { troubles.insert(trouble) } else { troubles.remove(&trouble) });
    }

    /// Takes the picture if it changed, and has the guest's screen follow the page.
    fn look(&mut self) {
        let large = is_large(self.hold.display.size());
        self.is(Trouble::Large, large);
        if !large
            && let Some(frame) = self.hold.display.take_frame().filter(|frame| frame.width > 0 && frame.height > 0) {
            self.frames.send_replace(Some(Arc::new(frame)));
        }
        let room = lock(&self.rooms).values().filter(|room| room.uuid == self.uuid).max_by_key(|room| room.used).map(|room| room.size);
        if room.is_some() && !self.fits {
            self.follow.again();
        }
        self.fits = room.is_some();
        // Whoever has the keyboard has the size as well.
        if self.holds
            && let Some((width, height, width_mm, height_mm)) = self.follow.next(room, self.hold.display.screen(), Instant::now())
        {
            self.hold.display.send(Input::ScreenSize(width, height, width_mm, height_mm));
        }
    }
}

/// Shows `screen` in the browser at the other end of `socket` until either is gone.
pub async fn show(screen: Arc<Screen>, mut socket: WebSocket) {
    let mut frames = screen.frames.clone();
    let mut reader = Reader::default();
    let Ok(Some(size)) = timeout(PATIENCE, greet(&mut socket, &mut reader, &mut frames)).await else { return };
    let (sink, stream) = socket.split();
    let (wants, wanted) = mpsc::unbounded_channel();
    tokio::select! {
        () = draw(sink, frames, wanted, Encoder::new(size)) => {}
        () = listen(stream, reader, &screen, &wants) => {}
    }
}

/// The greeting, to the size of the picture; `None` when the browser does not speak RFB or the
/// machine ended.
async fn greet(socket: &mut WebSocket, reader: &mut Reader, frames: &mut watch::Receiver<Option<Arc<Frame>>>) -> Option<(u32, u32)> {
    async fn say(socket: &mut WebSocket, words: &[u8]) -> Option<()> {
        socket.send(Socketed::Binary(words.to_vec().into())).await.ok()
    }
    async fn hear(socket: &mut WebSocket, reader: &mut Reader, count: usize) -> Option<Vec<u8>> {
        loop {
            if let Some(words) = reader.take(count) {
                return Some(words);
            }
            match socket.recv().await?.ok()? {
                Socketed::Binary(bytes) => reader.push(&bytes),
                Socketed::Close(_) => return None,
                _ => {}
            }
        }
    }
    say(socket, rfb::VERSION).await?;
    if hear(socket, reader, rfb::VERSION.len()).await? != rfb::VERSION {
        return None;
    }
    say(socket, &rfb::SECURITY).await?;
    if hear(socket, reader, 1).await? != [rfb::NO_SECURITY] {
        return None;
    }
    say(socket, &rfb::WELCOME).await?;
    // Whether others may have the screen beside it: they may.
    hear(socket, reader, 1).await?;
    let size = frames.wait_for(Option::is_some).await.ok()?.as_ref().map(|frame| (frame.width, frame.height))?;
    say(socket, &rfb::beginning(size.0, size.1)).await?;
    Some(size)
}

/// Sends the browser a picture each time it wants one and there is a new one: a slow browser
/// has fewer of them, and each is the newest.
async fn draw(mut sink: SplitSink<WebSocket, Socketed>, mut frames: watch::Receiver<Option<Arc<Frame>>>, mut wanted: mpsc::UnboundedReceiver<bool>, mut encoder: Encoder) {
    let mut pings = interval(PING);
    let mut wants = false;
    loop {
        // The machine ended.
        if frames.has_changed().is_err() {
            return;
        }
        let frame = frames.borrow_and_update().clone().filter(|_| wants);
        if let Some(frame) = frame {
            // It takes a processor for a while.
            let drawn = tokio::task::spawn_blocking(move || {
                let update = encoder.update(&frame);
                (encoder, update)
            });
            let Ok((again, update)) = drawn.await else { return };
            encoder = again;
            if let Some(update) = update {
                wants = false;
                if !send(&mut sink, Socketed::Binary(update.into())).await {
                    return;
                }
            }
        }
        tokio::select! {
            all = wanted.recv() => match all {
                Some(all) => {
                    wants = true;
                    if all {
                        encoder.forget();
                    }
                }
                None => return,
            },
            changed = frames.changed(), if wants => if changed.is_err() {
                return;
            },
            _ = pings.tick() => if !send(&mut sink, Socketed::Ping(Vec::new().into())).await {
                return;
            },
        }
    }
}

async fn send(sink: &mut SplitSink<WebSocket, Socketed>, message: Socketed) -> bool {
    matches!(timeout(PATIENCE, sink.send(message)).await, Ok(Ok(())))
}

/// What a browser holds down in the guest; let go of when it leaves.
struct Hands<'a> {
    screen: &'a Screen,
    keys: Keys,
    buttons: u8,
}

impl Hands<'_> {
    fn key(&mut self, code: u32, down: bool) {
        if down && self.keys.press(code) {
            self.screen.send(Input::KeyPress(code));
        } else if !down && self.keys.release(code) {
            self.screen.send(Input::KeyRelease(code));
        }
    }

    fn pointer(&mut self, x: u32, y: u32, buttons: u8) {
        self.screen.send(Input::MouseMove(x, y));
        self.press(buttons);
    }

    fn press(&mut self, buttons: u8) {
        let before = std::mem::replace(&mut self.buttons, buttons);
        for (bit, button) in BUTTONS {
            match (before & bit != 0, buttons & bit != 0) {
                (false, true) => self.screen.send(Input::ButtonPress(button)),
                (true, false) => self.screen.send(Input::ButtonRelease(button)),
                _ => {}
            }
        }
    }
}

impl Drop for Hands<'_> {
    fn drop(&mut self) {
        for key in self.keys.leave() {
            self.screen.send(Input::KeyRelease(key));
        }
        self.press(0);
    }
}

/// Takes what the browser says until it goes or says what nobody understands.
async fn listen(mut stream: SplitStream<WebSocket>, mut reader: Reader, screen: &Screen, wants: &mpsc::UnboundedSender<bool>) {
    let mut hands = Hands { screen, keys: Keys::default(), buttons: 0 };
    loop {
        loop {
            match reader.message() {
                Ok(Some(Message::Wanted { all })) => {
                    // The other half ends with this one.
                    let _ = wants.send(all);
                }
                Ok(Some(Message::Key { code, down })) => hands.key(code, down),
                Ok(Some(Message::Pointer { x, y, buttons })) => hands.pointer(x, y, buttons),
                Ok(Some(Message::Other)) => {}
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!("a browser at a screen said what is not known: {}", error.0);
                    return;
                }
            }
        }
        // It answers the pings at least.
        match timeout(PATIENCE, stream.next()).await {
            Ok(Some(Ok(Socketed::Binary(bytes)))) => reader.push(&bytes),
            Ok(Some(Ok(Socketed::Close(_)) | Err(_)) | None) | Err(_) => return,
            Ok(Some(Ok(_))) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_screen_of_8k_is_shown_and_a_larger_one_is_not() {
        for shown in [(0, 0), (1280, 800), (7680, 4320), (4320, 7680)] {
            assert!(!super::is_large(shown), "{shown:?}");
        }
        for large in [(7681, 4320), (16384, 16384), (u32::MAX, u32::MAX)] {
            assert!(super::is_large(large), "{large:?}");
        }
    }
}
