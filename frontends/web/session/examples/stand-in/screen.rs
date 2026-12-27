// SPDX-License-Identifier: GPL-3.0-only

//! The screen of a made-up machine, as QEMU's D-Bus display shows it to a client: a picture with a
//! bar that moves a step a second and a cross at the pointer, which takes the size it is asked. As
//! with QEMU, the last client alone has the keyboard and the mouse, and those before it go on
//! seeing the picture. What they do is written to `input.log` in the home directory.

use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_bytes::Bytes;
use tokio::sync::watch;
use zbus::connection::Builder;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Guid, interface};

const CONSOLE: &str = "/org/qemu/Display1/Console_0";
/// Blue, green, red and a byte of nothing: pixman's `x8r8g8b8`.
const FORMAT: u32 = 0x2002_0888;

#[zbus::proxy(interface = "org.qemu.Display1.Listener", default_service = "org.qemu", default_path = "/org/qemu/Display1/Listener")]
trait Listener {
    fn scanout(&self, width: u32, height: u32, stride: u32, pixman_format: u32, data: &Bytes) -> zbus::Result<()>;
    #[allow(clippy::too_many_arguments)] // QEMU's signature
    fn update(&self, x: i32, y: i32, width: i32, height: i32, stride: u32, pixman_format: u32, data: &Bytes) -> zbus::Result<()>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Picture {
    size: (u32, u32),
    pointer: (u32, u32),
    pressed: bool,
    second: u64,
}

pub struct Screen {
    name: String,
    picture: Arc<Mutex<Picture>>,
    since: Instant,
    /// The client that has the keyboard and the mouse.
    client: Mutex<Option<Connection>>,
    /// Moves when the machine ends.
    ended: watch::Sender<u64>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes down what somebody did to the machine `name`.
pub fn write(name: &str, what: &str) {
    let path = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/tmp")).join("input.log");
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Err(error) = file.and_then(|mut file| writeln!(file, "{name}: {what}")) {
        eprintln!("input.log: {error}");
    }
}

impl Screen {
    pub fn new(name: &str) -> Arc<Self> {
        let picture = Picture { size: (1024, 768), pointer: (0, 0), pressed: false, second: 0 };
        Arc::new(Self { name: name.into(), picture: Arc::new(Mutex::new(picture)), since: Instant::now(), client: Mutex::default(), ended: watch::Sender::new(0) })
    }

    /// Opens it for one more client, whose end of a socket this is.
    pub fn open(self: &Arc<Self>) -> zbus::Result<OwnedFd> {
        let (ours, theirs) = UnixStream::pair()?;
        let inputs = || Inputs { name: self.name.clone(), picture: Arc::clone(&self.picture) };
        let client = Builder::unix_stream(ours)
            .server(Guid::generate())
            .p2p()
            .serve_at("/org/qemu/Display1/VM", Vm)
            .serve_at(CONSOLE, Console(Arc::clone(self)))
            .serve_at(CONSOLE, Keyboard(inputs()))
            .serve_at(CONSOLE, Mouse(inputs()));
        let screen = Arc::clone(self);
        tokio::spawn(async move {
            match client.build().await {
                // The one before is closed with this.
                Ok(client) => *lock(&screen.client) = Some(client),
                Err(error) => eprintln!("a client of the screen: {error}"),
            }
        });
        Ok(theirs.into())
    }

    /// The machine ended.
    pub fn close(&self) {
        lock(&self.client).take();
        self.ended.send_modify(|ends| *ends += 1);
    }

    /// Draws for one client until it goes or the machine ends.
    async fn draw(self: Arc<Self>, socket: UnixStream) -> zbus::Result<()> {
        let mut ended = self.ended.subscribe();
        let connection = Builder::unix_stream(socket).server(Guid::generate()).p2p().build().await?;
        let listener = ListenerProxy::builder(&connection).cache_properties(CacheProperties::No).build().await?;
        let mut ticks = tokio::time::interval(Duration::from_millis(50));
        let mut shown = None;
        loop {
            tokio::select! {
                _ = ticks.tick() => {}
                _ = ended.changed() => return Ok(()),
            }
            let picture = {
                let mut picture = lock(&self.picture);
                picture.second = self.since.elapsed().as_secs();
                *picture
            };
            if shown.replace(picture) != Some(picture) {
                let (width, height) = picture.size;
                if picture.size == LARGE {
                    // Too long for a message: it comes in rows, as QEMU sends a text mode.
                    listener.update(0, 4319, 64, 1, 256, FORMAT, Bytes::new(&[255; 256])).await?;
                    continue;
                }
                listener.scanout(width, height, width * 4, FORMAT, Bytes::new(&pixels(picture))).await?;
            }
        }
    }
}

fn pixels(picture: Picture) -> Vec<u8> {
    let (width, height) = picture.size;
    let bar = u32::try_from(picture.second % 32).unwrap_or_default();
    // reason: shades of a colour.
    #[allow(clippy::cast_possible_truncation)]
    let colour = |x: u32, y: u32| {
        let cross = (x == picture.pointer.0 && y.abs_diff(picture.pointer.1) < 8) || (y == picture.pointer.1 && x.abs_diff(picture.pointer.0) < 8);
        match () {
            () if cross && picture.pressed => [0, 0, 255, 0],
            () if cross => [255, 255, 255, 0],
            () if x * 32 / width == bar && y * 24 / height == 23 => [255, 255, 255, 0],
            () if y * 24 / height == 23 => [64, 64, 64, 0],
            () => [(60 + x * 160 / width) as u8, (y * 100 / height) as u8, 0, 0],
        }
    };
    (0..height).flat_map(|y| (0..width).flat_map(move |x| colour(x, y))).collect()
}

/// More than a page shows.
const LARGE: (u32, u32) = (7681, 4320);

struct Vm;

// reason: the bus asks it of an object.
#[allow(clippy::unused_self)]
#[interface(name = "org.qemu.Display1.VM")]
impl Vm {
    #[zbus(property, name = "ConsoleIDs")]
    fn console_ids(&self) -> Vec<u32> {
        vec![0]
    }
}

struct Console(Arc<Screen>);

// reason: the bus asks it of an object, and gives more than is used.
#[allow(clippy::unused_self, clippy::too_many_arguments)]
#[interface(name = "org.qemu.Display1.Console")]
impl Console {
    fn register_listener(&self, listener: zbus::OwnedFd) {
        let screen = Arc::clone(&self.0);
        tokio::spawn(async move {
            // The client is gone, most often.
            let _ = screen.draw(UnixStream::from(OwnedFd::from(listener))).await;
        });
    }

    #[zbus(name = "SetUIInfo")]
    fn set_ui_info(&self, width_mm: u16, height_mm: u16, xoff: i32, yoff: i32, width: u32, height: u32) {
        write(&self.0.name, &format!("size {width}x{height} {width_mm}x{height_mm} mm {xoff},{yoff}"));
        lock(&self.0.picture).size = (width, height);
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> &'static str {
        "Graphic"
    }

    #[zbus(property)]
    fn width(&self) -> u32 {
        lock(&self.0.picture).size.0
    }

    #[zbus(property)]
    fn height(&self) -> u32 {
        lock(&self.0.picture).size.1
    }
}

struct Inputs {
    name: String,
    picture: Arc<Mutex<Picture>>,
}

struct Keyboard(Inputs);

#[interface(name = "org.qemu.Display1.Keyboard")]
impl Keyboard {
    /// F12 makes the screen larger than a page shows, F11 as it was.
    fn press(&self, keycode: u32) {
        write(&self.0.name, &format!("key {keycode} down"));
        match keycode {
            87 => lock(&self.0.picture).size = (1024, 768),
            88 => lock(&self.0.picture).size = LARGE,
            _ => {}
        }
    }

    fn release(&self, keycode: u32) {
        write(&self.0.name, &format!("key {keycode} up"));
    }
}

struct Mouse(Inputs);

#[interface(name = "org.qemu.Display1.Mouse")]
impl Mouse {
    fn press(&self, button: u32) {
        write(&self.0.name, &format!("button {button} down"));
        lock(&self.0.picture).pressed = true;
    }

    fn release(&self, button: u32) {
        write(&self.0.name, &format!("button {button} up"));
        lock(&self.0.picture).pressed = false;
    }

    fn set_abs_position(&self, x: u32, y: u32) {
        write(&self.0.name, &format!("pointer {x} {y}"));
        lock(&self.0.picture).pointer = (x, y);
    }
}
