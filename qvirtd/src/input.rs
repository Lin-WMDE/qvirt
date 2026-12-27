// SPDX-License-Identifier: GPL-3.0-only

//! The keyboard and the mouse of a machine with a QEMU, as the requests of the clients work them
//! over QMP, and what `Hold` keeps down on them. The daemon remembers that and not the client:
//! every call of the command line is a client of its own.
//!
//! A key that is forgotten spoils all the input after it, and nothing on the screen says why. So
//! what is held is let go of after [`HELD_FOR`] without a sign of a client, when a client that
//! holds it only for itself leaves, and before the guest stops: a paused guest hears no release,
//! and one brought back from a file would have the key down with nobody left who knows of it.

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use qvirt_lib::input::{BUTTONS, DRAG_MS, HELD_FOR, HeldInput};
use qvirt_lib::keymap;
use serde_json::{Value, json};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout};

use crate::qmp::{self, Qmp};

/// The most chords one `SendKeys` takes, and the most keys of one chord: a chord of N keys is 2N
/// events in QEMU's keyboard queue, which drops what goes past 1024.
const MAX_CHORDS: usize = 4096;
const MAX_CHORD_KEYS: usize = 16;
/// How long one key event takes in QEMU's keyboard queue: `send-key` without a hold time spaces
/// the events by its default delay. Held keys go down and up as far apart: a PS/2 keyboard has
/// room for few at once.
const KEY_EVENT: Duration = Duration::from_millis(10);
/// How long the guest gets between the press and the release of a mouse button, and between two
/// clicks of the wheel.
const CLICK_STEP: Duration = Duration::from_millis(20);
/// How far aside the pointer comes from when it is only led somewhere, on the axes of [`Point`]:
/// a pixel or two on most screens.
const ASIDE: u32 = 32;
/// The most clicks of the wheel one `Scroll` takes.
const MAX_SCROLL: u32 = 100;
/// A drag: how long the way of the pointer takes and how often it moves on it, in milliseconds,
/// and how long it stands after the press and before the release. A pointer that is at its goal at
/// once is no drag to most programs.
const DRAG_TIME: RangeInclusive<u32> = 100..=10_000;
const DRAG_STEP: u32 = 16;
const DRAG_REST: Duration = Duration::from_millis(200);
/// Why a drag has not come to its end: someone else let go of its button.
const CUT_SHORT: &str = "the drag was cut short: the machine was paused, reset, saved or shut down meanwhile";

/// How long the end of the daemon waits for the machines to let go. One that is being saved keeps
/// its lock until it is, and has nothing down; a QEMU that hangs does not answer.
const END_WAIT: Duration = Duration::from_secs(2);

/// A key or a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Key(u32),
    Button(&'static str),
}

impl Control {
    /// Its press or its release, for `input-send-event`.
    fn event(self, down: bool) -> Value {
        match self {
            Self::Key(number) => json!({ "type": "key", "data": { "down": down, "key": { "type": "number", "data": number } } }),
            Self::Button(button) => json!({ "type": "btn", "data": { "down": down, "button": button } }),
        }
    }

    fn name(self) -> String {
        match self {
            Self::Key(number) => keymap::code(number).map_or_else(|| format!("key {number}"), str::to_owned),
            Self::Button(button) => format!("the {button} button"),
        }
    }
}

/// A point on the axes of an absolute pointer, which span 0 to 0x7fff whatever the screen: QEMU's
/// own scaling of a display's pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    x: u32,
    y: u32,
}

impl Point {
    /// The pixel `(x, y)` of a screen.
    pub fn on_screen((x, y): (u32, u32), (width, height): (u32, u32)) -> Result<Self, String> {
        if x >= width || y >= height {
            return Err(format!("({x}, {y}) is off the screen of {width}x{height}"));
        }
        let axis = |point: u32, size: u32| u32::try_from(u64::from(point) * 0x7fff / u64::from(size)).unwrap_or(0x7fff);
        Ok(Self { x: axis(x, width), y: axis(y, height) })
    }

    /// A point next to this one.
    fn aside(self) -> Self {
        Self { x: self.x.checked_sub(ASIDE).unwrap_or(self.x + ASIDE), y: self.y }
    }

    /// Where the pointer is after `step` of `steps` steps from here to `to`. It starts slowly and
    /// comes to rest slowly, as a hand leads it: a title bar the first step leaves is not dragged.
    fn on_way(self, to: Self, step: u32, steps: u32) -> Self {
        let (step, steps) = (u64::from(step), u64::from(steps));
        // Of all the way, 3t^2 - 2t^3 at the time t.
        let (gone, whole) = (step * step * (3 * steps - 2 * step), steps * steps * steps);
        let part = |from: u32, to: u32| u32::try_from((u64::from(from) * (whole - gone) + u64::from(to) * gone) / whole).unwrap_or(to);
        Self { x: part(self.x, to.x), y: part(self.y, to.y) }
    }
}

/// A key or a button that is down.
struct Held {
    control: Control,
    /// The bus name of the client it is let go of with, when there is one.
    client: Option<String>,
}

/// What is down in the guest, by the daemon's doing.
#[derive(Default)]
pub struct Down {
    /// In the order they went down.
    held: Vec<Held>,
    /// What was let go of for the silence, until someone asks.
    lapsed: Vec<String>,
    /// Where the pointer was led last.
    pointer: Option<Point>,
}

impl Down {
    fn holds(&self, control: Control) -> bool {
        self.held.iter().any(|held| held.control == control)
    }

    fn input(&self) -> HeldInput {
        let mut input = HeldInput::default();
        for held in &self.held {
            match held.control {
                Control::Key(_) => input.keys.push(held.control.name()),
                Control::Button(button) => input.buttons.push(button.to_owned()),
            }
        }
        input
    }

    /// The keys of a chord that are to be pressed for it. `send-key` lets go of every key it
    /// presses, one that was down before it too.
    fn free(&self, chord: &[u32]) -> Vec<u32> {
        chord.iter().copied().filter(|key| !self.holds(Control::Key(*key))).collect()
    }

    /// Whether a mouse button is down, so that the pointer pulls what is under it.
    fn drags(&self) -> bool {
        self.held.iter().any(|held| matches!(held.control, Control::Button(_)))
    }
}

pub struct Input {
    qmp: Arc<Qmp>,
    /// Held for the length of a request, so two do not interleave their keys and clicks.
    turn: Arc<Mutex<()>>,
    /// Held for one press or one release, and by who is about to stop the guest until it stands:
    /// that one does not wait for the end of a long request.
    down: Arc<Mutex<Down>>,
    /// When a client last gave a sign that it works the machine.
    heard: std::sync::Mutex<Instant>,
    /// Whether the silence is waited for: one wait is enough, however many requests there are.
    waits: AtomicBool,
}

impl Input {
    pub fn new(qmp: Arc<Qmp>) -> Self {
        Self { qmp, turn: Arc::default(), down: Arc::default(), heard: std::sync::Mutex::new(Instant::now()), waits: AtomicBool::new(false) }
    }

    /// Waits until the requests before this one are done.
    pub async fn turn(self: &Arc<Self>) -> Turn {
        let alone = self.turn.clone().lock_owned().await;
        Turn { input: self.clone(), _alone: alone }
    }

    /// What is held, for a client that goes on with it: the question is a sign of that client, and
    /// what the silence has let go of is told once.
    pub async fn held(&self) -> HeldInput {
        self.heard();
        let mut down = self.down.lock().await;
        let lapsed = std::mem::take(&mut down.lapsed);
        HeldInput { lapsed, ..down.input() }
    }

    /// A client works the machine: what is held stays down for [`HELD_FOR`] from now on.
    pub fn heard(&self) {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn silence(&self) -> Duration {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).elapsed()
    }

    /// Lets go of everything before the guest stops, is reset or shuts down. Nothing goes down
    /// again while the guard is there.
    pub async fn let_go(&self) -> OwnedMutexGuard<Down> {
        let mut down = self.down.clone().lock_owned().await;
        self.lift_or_forget(&mut down, |_| true).await;
        down
    }

    /// Lets go of what was down as QEMU stopped the guest by itself, which it does when the host
    /// has no room for the guest's disk. Called as the guest goes on.
    pub async fn went_on(&self) {
        // A lock that is taken is of someone who lets go of everything, or has.
        if let Ok(mut down) = self.down.try_lock() {
            self.lift_or_forget(&mut down, |_| true).await;
        }
    }

    /// Lets go of what this client held for as long as it is there: it has left the bus.
    pub async fn client_left(&self, client: &str) {
        // The client's last request may be under way.
        let _alone = self.turn.lock().await;
        let mut down = self.down.lock().await;
        let its = |held: &Held| held.client.as_deref() == Some(client);
        if down.held.iter().any(its) && self.hears().await {
            self.lift_or_forget(&mut down, its).await;
        }
    }

    /// Whether the guest runs: one that stands is let go of by `went_on`, and a QEMU that is gone
    /// holds nothing.
    async fn hears(&self) -> bool {
        self.qmp.execute("query-status", None).await.is_ok_and(|status| !qmp::paused(&status))
    }

    /// Lets go of everything after [`HELD_FOR`] without a sign of a client.
    async fn let_go_when_silent(&self) {
        loop {
            let left = HELD_FOR.saturating_sub(self.silence());
            if !left.is_zero() {
                sleep(left).await;
                continue;
            }
            // A request under way is a sign when it is done.
            let _alone = self.turn.lock().await;
            if self.silence() < HELD_FOR {
                continue;
            }
            let mut down = self.down.lock().await;
            let held = down.input();
            if !held.is_empty() && self.hears().await {
                tracing::info!("{held} let go of after {} s of silence", HELD_FOR.as_secs());
                self.lift_or_forget(&mut down, |_| true).await;
                for name in held.names() {
                    if !down.lapsed.contains(&name) {
                        down.lapsed.push(name);
                    }
                }
            }
            self.waits.store(false, Ordering::Relaxed);
            return;
        }
    }

    async fn send(&self, events: Value) -> Result<(), String> {
        self.qmp.execute("input-send-event", Some(json!({ "events": events }))).await.map(drop)
    }

    async fn point(&self, down: &mut Down, to: Point) -> Result<(), String> {
        self.send(json!([
            { "type": "abs", "data": { "axis": "x", "value": to.x } },
            { "type": "abs", "data": { "axis": "y", "value": to.y } },
        ]))
        .await?;
        down.pointer = Some(to);
        Ok(())
    }

    async fn press(&self, control: Control, client: Option<&str>) -> Result<(), String> {
        let mut down = self.down.lock().await;
        self.send(json!([control.event(true)])).await?;
        down.held.push(Held { control, client: client.map(str::to_owned) });
        Ok(())
    }

    /// Lets go of a key or a button; whether it was down until now.
    async fn lift(&self, control: Control) -> Result<bool, String> {
        let mut down = self.down.lock().await;
        let Some(index) = down.held.iter().position(|held| held.control == control) else {
            return Ok(false);
        };
        self.send(json!([control.event(false)])).await?;
        down.held.remove(index);
        Ok(true)
    }

    /// Lets go of what `which` says, the last one down first.
    async fn lift_all(&self, down: &mut Down, which: impl Fn(&Held) -> bool) -> Result<(), String> {
        while let Some(index) = down.held.iter().rposition(&which) {
            self.send(json!([down.held[index].control.event(false)])).await?;
            down.held.remove(index);
            sleep(KEY_EVENT).await;
        }
        Ok(())
    }

    /// The same when nobody waits for the answer: what QEMU does not take back is held no more.
    async fn lift_or_forget(&self, down: &mut Down, which: impl Fn(&Held) -> bool) {
        if let Err(error) = self.lift_all(down, &which).await {
            tracing::warn!("what was held down is not let go of: {error}");
            down.held.retain(|held| !which(held));
        }
    }
}

/// One request at the keyboard and the mouse; the others wait until it is gone.
pub struct Turn {
    input: Arc<Input>,
    _alone: OwnedMutexGuard<()>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.input.heard();
        let held = self.input.down.try_lock().map_or(true, |down| !down.held.is_empty());
        // The wait ends with a turn of its own, so none ends between the two questions.
        if held && !self.input.waits.swap(true, Ordering::Relaxed) {
            let input = self.input.clone();
            tokio::spawn(async move { input.let_go_when_silent().await });
        }
    }
}

impl Turn {
    /// Presses chords, one after another; a key that is held stays down through them.
    pub async fn chords(&self, chords: &[Vec<u32>]) -> Result<(), String> {
        {
            let down = self.input.down.lock().await;
            if let Some(chord) = chords.iter().find(|chord| down.free(chord).is_empty()) {
                let names: Vec<_> = chord.iter().map(|key| Control::Key(*key).name()).collect();
                return Err(format!("{} is held down already: let go of it to press it again", names.join("+")));
            }
        }
        for chord in chords {
            let free = self.input.down.lock().await.free(chord);
            let keys: Vec<Value> = free.iter().map(|number| json!({ "type": "number", "data": number })).collect();
            self.input.qmp.execute("send-key", Some(json!({ "keys": keys }))).await?;
            // The next chord waits for this one's events to leave QEMU's queue.
            sleep(chord_time(keys.len())).await;
        }
        Ok(())
    }

    /// Leads the pointer to a point and leaves it there. It comes from the side: a program shows
    /// its tooltip for a pointer that moves on a button, not for one that has just appeared on it.
    pub async fn hover(&self, at: Point) -> Result<(), String> {
        if self.drags_from().await.is_none() {
            self.input.point(&mut *self.input.down.lock().await, at.aside()).await?;
            sleep(CLICK_STEP).await;
        }
        self.move_to(at).await
    }

    /// Leads the pointer to a point: at once, or on the way of a drag with a mouse button down.
    pub async fn move_to(&self, to: Point) -> Result<(), String> {
        match self.drags_from().await {
            Some(from) => self.lead(from, to, DRAG_MS).await,
            None => self.input.point(&mut *self.input.down.lock().await, to).await,
        }
    }

    /// Where the pointer is, when a mouse button is held and its next move is a drag.
    async fn drags_from(&self) -> Option<Point> {
        let down = self.input.down.lock().await;
        down.pointer.filter(|_| down.drags())
    }

    pub async fn click(&self, at: Point, button: &'static str, count: u32) -> Result<(), String> {
        self.up(button).await?;
        self.move_to(at).await?;
        // A press and its release go apart: in one batch the tablet would report neither.
        for _ in 0..count {
            sleep(CLICK_STEP).await;
            self.input.press(Control::Button(button), None).await?;
            sleep(CLICK_STEP).await;
            self.input.lift(Control::Button(button)).await?;
        }
        Ok(())
    }

    /// Drags from one point to another, the pointer being on its way for `duration` milliseconds.
    pub async fn drag(&self, from: Point, to: Point, button: &'static str, duration: u32) -> Result<(), String> {
        self.up(button).await?;
        self.move_to(from).await?;
        sleep(CLICK_STEP).await;
        self.input.press(Control::Button(button), None).await?;
        self.lead(from, to, duration).await?;
        if self.input.lift(Control::Button(button)).await? { Ok(()) } else { Err(CUT_SHORT.into()) }
    }

    /// Turns the wheel, which is a button of its own for each direction ([`wheel`]).
    pub async fn scroll(&self, at: Point, wheel: &'static str, count: u32) -> Result<(), String> {
        self.move_to(at).await?;
        let click = json!([Control::Button(wheel).event(true), Control::Button(wheel).event(false)]);
        for _ in 0..count {
            sleep(CLICK_STEP).await;
            self.input.send(click.clone()).await?;
        }
        Ok(())
    }

    /// Presses what is not down yet and leaves it down, no longer than `client` is there when one is
    /// named.
    pub async fn hold(&self, controls: &[Control], client: Option<&str>) -> Result<(), String> {
        let new = {
            let down = self.input.down.lock().await;
            let mut new: Vec<Control> = Vec::new();
            for control in controls {
                if !down.holds(*control) && !new.contains(control) {
                    new.push(*control);
                }
            }
            if down.held.len() + new.len() > MAX_CHORD_KEYS {
                return Err(format!("{MAX_CHORD_KEYS} keys and buttons are held down at most"));
            }
            new
        };
        for control in new {
            self.input.press(control, client).await?;
            sleep(KEY_EVENT).await;
        }
        Ok(())
    }

    /// Lets go of what is held, the last one down first; nothing when one of them is not.
    pub async fn release(&self, controls: &[Control]) -> Result<(), String> {
        let held: Vec<Control> = self.input.down.lock().await.held.iter().map(|held| held.control).collect();
        if let Some(control) = controls.iter().find(|control| !held.contains(control)) {
            return Err(format!("{} is not held down", control.name()));
        }
        for control in held.into_iter().rev().filter(|control| controls.contains(control)) {
            self.input.lift(control).await?;
            sleep(KEY_EVENT).await;
        }
        Ok(())
    }

    pub async fn release_all(&self) -> Result<(), String> {
        let mut down = self.input.down.lock().await;
        self.input.lift_all(&mut down, |_| true).await
    }

    /// Refuses a button that is held: it cannot be pressed.
    async fn up(&self, button: &'static str) -> Result<(), String> {
        if self.input.down.lock().await.holds(Control::Button(button)) {
            return Err(format!("the {button} button is held down: let go of it first"));
        }
        Ok(())
    }

    /// Leads the pointer with a mouse button down in steps, for as long as the button is down.
    async fn lead(&self, from: Point, to: Point, duration: u32) -> Result<(), String> {
        sleep(DRAG_REST).await;
        let steps = duration.div_ceil(DRAG_STEP);
        for step in 1..=steps {
            let mut down = self.input.down.lock().await;
            if !down.drags() {
                return Err(CUT_SHORT.into());
            }
            self.input.point(&mut down, from.on_way(to, step, steps)).await?;
            drop(down);
            sleep(Duration::from_millis(DRAG_STEP.into())).await;
        }
        sleep(DRAG_REST).await;
        Ok(())
    }
}

/// Lets go of what is held in all these machines, as the daemon ends. All at once, so that one that
/// does not let go in [`END_WAIT`] does not keep another from it.
pub async fn let_go_at_end(inputs: Vec<Arc<Input>>) {
    let mut machines: JoinSet<_> = inputs.into_iter().map(|input| async move { input.let_go().await }).collect();
    let all = async {
        // Kept to the end: a request that is still served presses nothing more.
        let mut stands = Vec::new();
        while let Some(machine) = machines.join_next().await {
            stands.push(machine);
        }
    };
    if timeout(END_WAIT, all).await.is_err() {
        tracing::warn!("not every machine has let go of its keys in {} s", END_WAIT.as_secs());
    }
}

/// The key numbers of chords named as `keymap::key` takes them, every name checked before any key
/// goes to the guest.
pub fn key_numbers(chords: &[Vec<String>]) -> Result<Vec<Vec<u32>>, String> {
    if chords.len() > MAX_CHORDS {
        return Err(format!("one call takes {MAX_CHORDS} chords at most"));
    }
    chords
        .iter()
        .map(|chord| {
            if chord.is_empty() || chord.len() > MAX_CHORD_KEYS {
                return Err(format!("a chord has 1 to {MAX_CHORD_KEYS} keys"));
            }
            chord.iter().map(|name| key_number(name)).collect()
        })
        .collect()
}

fn key_number(name: &str) -> Result<u32, String> {
    keymap::key(name).ok_or_else(|| format!("no key named '{name}'"))
}

/// The mouse button of that name.
pub fn button(name: &str) -> Result<&'static str, String> {
    BUTTONS.into_iter().find(|button| *button == name).ok_or_else(|| format!("there is no mouse button '{name}': left, middle or right"))
}

/// The keys and the buttons of a `Hold` or a `Release`, in that order.
pub fn controls(keys: &[String], buttons: &[String]) -> Result<Vec<Control>, String> {
    let keys = keys.iter().map(|name| key_number(name).map(Control::Key));
    let controls = keys.chain(buttons.iter().map(|name| button(name).map(Control::Button))).collect::<Result<Vec<_>, _>>()?;
    if controls.is_empty() {
        return Err("no key and no mouse button is named".into());
    }
    Ok(controls)
}

/// Refuses a drag that is too quick to be one or too long to wait for.
pub fn drag_time(duration: u32) -> Result<(), String> {
    if DRAG_TIME.contains(&duration) {
        Ok(())
    } else {
        Err(format!("a drag takes {} to {} ms", DRAG_TIME.start(), DRAG_TIME.end()))
    }
}

/// QEMU's button for `count` clicks of the wheel in that direction.
pub fn wheel(direction: &str, count: u32) -> Result<&'static str, String> {
    if !(1..=MAX_SCROLL).contains(&count) {
        return Err(format!("the wheel turns 1 to {MAX_SCROLL} clicks"));
    }
    match direction {
        "up" => Ok("wheel-up"),
        "down" => Ok("wheel-down"),
        _ => Err(format!("the wheel does not turn '{direction}': up or down")),
    }
}

/// How long a chord of `keys` keys takes to leave QEMU's queue: a press and a release each, a
/// key event apart, and a little more.
fn chord_time(keys: usize) -> Duration {
    KEY_EVENT * u32::try_from(2 * keys).unwrap_or(u32::MAX) + KEY_EVENT * 2
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::mpsc;

    use super::{Control, HELD_FOR, Input, Point, button, chord_time, controls, drag_time, key_numbers, let_go_at_end, wheel};
    use crate::qmp::Qmp;

    const ALT: Control = Control::Key(0x38);
    const CTRL: Control = Control::Key(0x1d);
    const TAB: u32 = 0x0f;
    const LEFT: Control = Control::Button("left");

    /// A QEMU that takes everything, and what it was given: `+AltLeft` and `-AltLeft` for a press
    /// and a release, `[Tab]` for a chord, `(x y)` for a move of the pointer.
    struct Qemu {
        input: Arc<Input>,
        given: mpsc::UnboundedReceiver<String>,
    }

    impl Qemu {
        /// One whose guest runs or stands. The clock of the test goes by itself from here on.
        async fn new(test: &str, running: bool) -> Self {
            let path = std::env::temp_dir().join(format!("qvirtd-input-{}-{test}.sock", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let (sender, given) = mpsc::unbounded_channel();
            tokio::spawn(async move {
                let (reader, mut writer) = listener.accept().await.unwrap().0.into_split();
                let mut lines = BufReader::new(reader).lines();
                writer.write_all(b"{\"QMP\": {}}\n").await.unwrap();
                while let Some(line) = lines.next_line().await.unwrap() {
                    let command: Value = serde_json::from_str(&line).unwrap();
                    let arguments = &command["arguments"];
                    match command["execute"].as_str().unwrap() {
                        "input-send-event" => sender.send(events(&arguments["events"])).unwrap(),
                        "send-key" => {
                            let keys: Vec<_> = arguments["keys"].as_array().unwrap().iter().map(|key| key_name(&key["data"])).collect();
                            sender.send(format!("[{}]", keys.join("+"))).unwrap();
                        }
                        _ => {}
                    }
                    let answer = json!({ "return": { "running": running }, "id": command["id"] });
                    writer.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
                }
            });
            let input = Arc::new(Input::new(Qmp::connect(&path).await.unwrap()));
            let _ = std::fs::remove_file(&path);
            tokio::time::pause();
            Self { input, given }
        }

        /// What came since the last look.
        fn given(&mut self) -> Vec<String> {
            std::iter::from_fn(|| self.given.try_recv().ok()).collect()
        }

        async fn held(&self) -> String {
            self.input.held().await.to_string()
        }
    }

    fn key_name(number: &Value) -> String {
        Control::Key(u32::try_from(number.as_u64().unwrap()).unwrap()).name()
    }

    fn events(events: &Value) -> String {
        let events = events.as_array().unwrap();
        if let [x, y] = events.as_slice()
            && x["type"] == "abs"
        {
            assert_eq!((&x["data"]["axis"], &y["data"]["axis"]), (&json!("x"), &json!("y")));
            return format!("({} {})", x["data"]["value"], y["data"]["value"]);
        }
        let each = events.iter().map(|event| {
            let data = &event["data"];
            let name = if event["type"] == "key" { key_name(&data["key"]["data"]) } else { data["button"].as_str().unwrap().to_owned() };
            format!("{}{name}", if data["down"] == true { '+' } else { '-' })
        });
        each.collect::<Vec<_>>().join(" ")
    }

    fn at(x: u32, y: u32) -> Point {
        Point { x, y }
    }

    #[tokio::test]
    async fn a_held_key_stays_down_through_what_comes_after_it() {
        let mut qemu = Qemu::new("held", true).await;
        qemu.input.turn().await.hold(&[ALT], None).await.unwrap();
        qemu.input.turn().await.chords(&[vec![TAB], vec![0x38, TAB]]).await.unwrap();
        qemu.input.turn().await.click(at(1, 2), "left", 2).await.unwrap();
        qemu.input.turn().await.scroll(at(3, 4), "wheel-down", 2).await.unwrap();
        // The second chord is Alt+Tab: `send-key` would let go of Alt.
        let given = ["+AltLeft", "[Tab]", "[Tab]", "(1 2)", "+left", "-left", "+left", "-left", "(3 4)", "+wheel-down -wheel-down", "+wheel-down -wheel-down"];
        assert_eq!(qemu.given(), given);
        assert_eq!(qemu.held().await, "AltLeft");
        // What is down cannot be pressed, and held once more it stays as it is.
        let refused = qemu.input.turn().await.chords(&[vec![TAB], vec![0x38]]).await;
        assert_eq!(refused, Err("AltLeft is held down already: let go of it to press it again".to_owned()));
        qemu.input.turn().await.hold(&[ALT, CTRL, CTRL], None).await.unwrap();
        assert_eq!((qemu.given(), qemu.held().await), (vec!["+ControlLeft".to_owned()], "AltLeft, ControlLeft".to_owned()));
    }

    #[tokio::test]
    async fn what_is_not_held_is_not_let_go_of() {
        let mut qemu = Qemu::new("release", true).await;
        qemu.input.turn().await.hold(&[ALT, CTRL, LEFT], None).await.unwrap();
        qemu.given();
        let refused = qemu.input.turn().await.release(&[ALT, Control::Key(TAB)]).await;
        assert_eq!((refused, qemu.given()), (Err("Tab is not held down".to_owned()), Vec::new()));
        // The last one down goes up first, whatever the order they are named in.
        qemu.input.turn().await.release(&[ALT, LEFT]).await.unwrap();
        assert_eq!((qemu.given(), qemu.held().await), (vec!["-left".to_owned(), "-AltLeft".to_owned()], "ControlLeft".to_owned()));
        qemu.input.turn().await.release_all().await.unwrap();
        qemu.input.turn().await.release_all().await.unwrap();
        assert_eq!((qemu.given(), qemu.held().await), (vec!["-ControlLeft".to_owned()], String::new()));
        let many: Vec<Control> = (2..=18).map(Control::Key).collect();
        assert!(qemu.input.turn().await.hold(&many, None).await.is_err());
        assert_eq!((qemu.given(), qemu.held().await), (Vec::new(), String::new()));
    }

    #[tokio::test]
    async fn a_drag_goes_in_steps() {
        let mut qemu = Qemu::new("drag", true).await;
        let started = tokio::time::Instant::now();
        qemu.input.turn().await.drag(at(0, 1000), at(4000, 0), "left", 100).await.unwrap();
        // Slow at both ends.
        let way = ["(221 944)", "(793 801)", "(1574 606)", "(2425 393)", "(3206 198)", "(3778 55)", "(4000 0)"];
        assert_eq!(qemu.given(), [&["(0 1000)", "+left"][..], &way, &["-left"]].concat());
        assert!(started.elapsed() >= Duration::from_millis(500), "the way, and a rest before and after it");
        // The same by single requests: with the button down the pointer does not jump.
        let turn = qemu.input.turn().await;
        turn.hover(at(0, 0)).await.unwrap();
        assert_eq!(qemu.given(), ["(32 0)", "(0 0)"], "no jump right to the place, and nothing but moves");
        turn.hold(&[LEFT], None).await.unwrap();
        turn.hover(at(1000, 0)).await.unwrap();
        turn.release(&[LEFT]).await.unwrap();
        let given = qemu.given();
        assert_eq!((given.len(), &given[..2], &given[32..]), (34, &["+left", "(2 0)"].map(str::to_owned)[..], &["(1000 0)", "-left"].map(str::to_owned)[..]));
        turn.hold(&[LEFT], None).await.unwrap();
        for refused in [turn.click(at(0, 0), "left", 1).await, turn.drag(at(0, 0), at(1, 1), "left", 100).await] {
            assert_eq!(refused, Err("the left button is held down: let go of it first".to_owned()));
        }
        assert_eq!(qemu.given(), ["+left"]);
    }

    #[tokio::test]
    async fn who_stops_the_guest_does_not_wait_for_a_drag() {
        let mut qemu = Qemu::new("stop", true).await;
        qemu.input.turn().await.hold(&[ALT], None).await.unwrap();
        let turn = qemu.input.turn().await;
        let dragging = tokio::spawn(async move { turn.drag(at(0, 0), at(100, 0), "left", 10_000).await });
        tokio::time::sleep(Duration::from_secs(1)).await;
        let started = tokio::time::Instant::now();
        let stopping = qemu.input.let_go().await;
        assert!(started.elapsed() < Duration::from_millis(100));
        let given = qemu.given();
        assert_eq!(given[given.len() - 2..], ["-left", "-AltLeft"]);
        drop(stopping);
        assert!(dragging.await.unwrap().unwrap_err().starts_with("the drag was cut short"));
        assert_eq!(qemu.given(), Vec::<String>::new(), "let go of once, and the pointer stands");
    }

    #[tokio::test]
    async fn a_forgotten_key_is_let_go_of() {
        let mut qemu = Qemu::new("idle", true).await;
        let almost = HELD_FOR.saturating_sub(Duration::from_secs(1));
        qemu.input.turn().await.hold(&[ALT], None).await.unwrap();
        tokio::time::sleep(almost).await;
        // Any input keeps it down for as long again.
        qemu.input.turn().await.chords(&[vec![TAB]]).await.unwrap();
        tokio::time::sleep(almost).await;
        assert_eq!(qemu.given(), ["+AltLeft", "[Tab]"]);
        // So does the question what is held, which tells it is down and that nothing was let go of.
        let held = qemu.input.held().await;
        assert_eq!((held.to_string(), held.lapsed), ("AltLeft".to_owned(), Vec::new()));
        tokio::time::sleep(almost).await;
        // And any other sign of a client.
        qemu.input.heard();
        tokio::time::sleep(almost).await;
        assert_eq!(qemu.given(), Vec::<String>::new());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(qemu.given(), ["-AltLeft"]);
        // Told once, and the next one held is waited for anew.
        qemu.input.turn().await.hold(&[ALT, LEFT], None).await.unwrap();
        let held = qemu.input.held().await;
        assert_eq!((held.to_string(), held.lapsed), ("AltLeft, left button".to_owned(), vec!["AltLeft".to_owned()]));
        assert_eq!(qemu.input.held().await.lapsed, Vec::<String>::new());
        tokio::time::sleep(HELD_FOR * 2).await;
        assert_eq!(qemu.given(), ["+AltLeft", "+left", "-left", "-AltLeft"]);
        assert_eq!(qemu.input.held().await.lapsed, ["AltLeft", "left button"]);
    }

    #[tokio::test]
    async fn a_client_takes_only_its_own_keys_along() {
        let mut qemu = Qemu::new("client", true).await;
        qemu.input.turn().await.hold(&[ALT], Some(":1.7")).await.unwrap();
        qemu.input.turn().await.hold(&[ALT, CTRL], None).await.unwrap();
        qemu.input.turn().await.hold(&[LEFT], Some(":1.8")).await.unwrap();
        qemu.given();
        qemu.input.client_left(":1.9").await;
        assert_eq!(qemu.given(), Vec::<String>::new());
        qemu.input.client_left(":1.7").await;
        assert_eq!((qemu.given(), qemu.held().await), (vec!["-AltLeft".to_owned()], "ControlLeft, left button".to_owned()));
        // It waits for the request under way: that may be the client's own.
        let turn = qemu.input.turn().await;
        let input = qemu.input.clone();
        let left = tokio::spawn(async move { input.client_left(":1.8").await });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(qemu.given(), Vec::<String>::new());
        turn.hold(&[Control::Key(TAB)], Some(":1.8")).await.unwrap();
        drop(turn);
        left.await.unwrap();
        assert_eq!((qemu.given(), qemu.held().await), (vec!["+Tab".to_owned(), "-Tab".to_owned(), "-left".to_owned()], "ControlLeft".to_owned()));
        assert_eq!(qemu.input.held().await.lapsed, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_guest_that_stands_is_let_go_of_when_it_goes_on() {
        let mut qemu = Qemu::new("stands", false).await;
        qemu.input.turn().await.hold(&[ALT], None).await.unwrap();
        tokio::time::sleep(HELD_FOR * 2).await;
        assert_eq!((qemu.given(), qemu.held().await), (vec!["+AltLeft".to_owned()], "AltLeft".to_owned()));
        qemu.input.went_on().await;
        assert_eq!((qemu.given(), qemu.held().await), (vec!["-AltLeft".to_owned()], String::new()));
    }

    #[tokio::test]
    async fn the_end_of_the_daemon_does_not_wait_for_a_machine_that_is_saved() {
        let mut qemu = Qemu::new("end", true).await;
        qemu.input.turn().await.hold(&[ALT], None).await.unwrap();
        let saved = Arc::new(Input::new(qemu.input.qmp.clone()));
        let _saving = saved.let_go().await;
        let started = tokio::time::Instant::now();
        let_go_at_end(vec![saved.clone(), qemu.input.clone()]).await;
        assert_eq!(qemu.given(), ["+AltLeft", "-AltLeft"]);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        // With no machine in the way there is nothing to wait for.
        let started = tokio::time::Instant::now();
        let_go_at_end(vec![qemu.input.clone()]).await;
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_pixel_is_where_the_screen_shows_it() {
        let point = |x, y| Point::on_screen((x, y), (1280, 800));
        assert_eq!((point(0, 0), point(640, 400), point(1279, 799)), (Ok(at(0, 0)), Ok(at(16383, 16383)), Ok(at(32741, 32726))));
        assert_eq!(point(1280, 0), Err("(1280, 0) is off the screen of 1280x800".to_owned()));
        assert!(point(0, 800).is_err());
    }

    #[test]
    fn input_is_checked_before_any_goes() {
        let words = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(key_numbers(&[words(&["Ctrl", "Alt", "Delete"]), words(&["a"])]), Ok(vec![vec![0x1d, 0x38, 0xd3], vec![0x1e]]));
        assert_eq!(key_numbers(&[words(&["a"]), words(&["Hyper"])]), Err("no key named 'Hyper'".to_owned()));
        assert!(key_numbers(&[words(&[])]).is_err());
        assert!(key_numbers(&vec![words(&["a"]); 4097]).is_err());
        assert_eq!(chord_time(3), Duration::from_millis(80));
        assert_eq!(controls(&words(&["Alt"]), &words(&["left"])), Ok(vec![ALT, LEFT]));
        assert!(controls(&[], &[]).is_err() && controls(&words(&["left"]), &words(&["Alt"])).is_err());
        assert!(button("right").is_ok() && button("wheel-up").is_err());
        assert_eq!((wheel("up", 1), wheel("down", 100)), (Ok("wheel-up"), Ok("wheel-down")));
        assert!(wheel("left", 1).is_err() && wheel("up", 0).is_err() && wheel("up", 101).is_err());
        assert!(drag_time(99).is_err() && drag_time(100).is_ok() && drag_time(10_001).is_err());
    }
}
