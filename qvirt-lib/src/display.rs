// SPDX-License-Identifier: GPL-3.0-only

//! The client of QEMU's D-Bus display (`-display dbus,p2p=yes`) on the socket the daemon's
//! `OpenDisplay` hands out. The protocol is QEMU's `ui/dbus-display1.xml`:
//!
//! - QEMU is the D-Bus server on that socket; the client talks peer to peer, without a bus,
//!   and addresses objects by path;
//! - `/org/qemu/Display1/VM` lists the consoles; the one whose `Type` is `Graphic` is the
//!   screen;
//! - the client serves `org.qemu.Display1.Listener` on a socket pair of its own and hands the
//!   other end to `Console.RegisterListener`; QEMU, again the server there, then calls
//!   `Scanout` and `Update` with plain pixels, because the listener's `Interfaces` names
//!   neither shared memory nor DMA-BUF;
//! - keys go to `org.qemu.Display1.Keyboard` as [`crate::keymap`] numbers, the pointer to
//!   `org.qemu.Display1.Mouse` in frame pixels (the machine has an absolute `usb-tablet`).

// The listener's stubs take QEMU's arguments under unused names, and the interface macro
// reads those names in code it generates, where an attribute on the impl does not reach.
#![allow(clippy::used_underscore_binding)]

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_bytes::ByteBuf;
use tokio::sync::mpsc;
use zbus::proxy::CacheProperties;
use zbus::{Fd, OwnedFd as BusFd};

use crate::framebuffer::{Framebuffer, Screen};

const LISTENER_PATH: &str = "/org/qemu/Display1/Listener";

// A peer-to-peer connection has no bus to route by, but a zbus proxy wants a destination: the
// name QEMU takes when it is on a bus is as good as any.
#[zbus::proxy(
    interface = "org.qemu.Display1.VM",
    default_service = "org.qemu",
    default_path = "/org/qemu/Display1/VM"
)]
trait Vm {
    #[zbus(property, name = "ConsoleIDs")]
    fn console_ids(&self) -> zbus::Result<Vec<u32>>;
}

#[zbus::proxy(interface = "org.qemu.Display1.Console", default_service = "org.qemu")]
trait Console {
    fn register_listener(&self, listener: Fd<'_>) -> zbus::Result<()>;

    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;

    /// The size of the screen QEMU draws now.
    #[zbus(property)]
    fn width(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn height(&self) -> zbus::Result<u32>;

    /// The size the window gives the screen; QEMU passes it on as the display's preferred mode.
    #[zbus(name = "SetUIInfo")]
    fn set_ui_info(&self, width_mm: u16, height_mm: u16, xoff: i32, yoff: i32, width: u32, height: u32) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.qemu.Display1.Keyboard", default_service = "org.qemu")]
trait Keyboard {
    fn press(&self, keycode: u32) -> zbus::Result<()>;
    fn release(&self, keycode: u32) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.qemu.Display1.Mouse", default_service = "org.qemu")]
trait Mouse {
    fn press(&self, button: u32) -> zbus::Result<()>;
    fn release(&self, button: u32) -> zbus::Result<()>;
    fn set_abs_position(&self, x: u32, y: u32) -> zbus::Result<()>;
}

/// QEMU's `InputButton` numbers.
pub mod button {
    pub const LEFT: u32 = 0;
    pub const MIDDLE: u32 = 1;
    pub const RIGHT: u32 = 2;
    pub const WHEEL_UP: u32 = 3;
    pub const WHEEL_DOWN: u32 = 4;
}

/// What a front end sends to the machine.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    KeyPress(u32),
    KeyRelease(u32),
    /// Frame pixels; kept inside the frame.
    MouseMove(u32, u32),
    ButtonPress(u32),
    ButtonRelease(u32),
    /// The guest's screen asked to take this size: pixels, then millimetres. Only a virtio
    /// video adapter takes it (QEMU refuses the others), and the guest's driver decides.
    ScreenSize(u32, u32, u16, u16),
}

/// A copy of the frame for drawing.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// An open display. Dropping it closes both connections.
pub struct Display {
    frame: Arc<Mutex<Framebuffer>>,
    changed: Arc<AtomicBool>,
    input: mpsc::UnboundedSender<Input>,
    _qemu: zbus::Connection,
    _listener: zbus::Connection,
}

impl Display {
    /// Connects over the socket from `OpenDisplay`. Must run inside a Tokio runtime.
    ///
    /// # Errors
    ///
    /// The connection or a call of the handshake failed, or the machine has no graphical
    /// console.
    pub async fn connect(socket: OwnedFd) -> zbus::Result<Self> {
        let qemu = zbus::connection::Builder::unix_stream(UnixStream::from(socket))
            .p2p()
            .build()
            .await?;
        let vm = VmProxy::builder(&qemu)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let mut graphic = None;
        for id in vm.console_ids().await? {
            let path = format!("/org/qemu/Display1/Console_{id}");
            let console = ConsoleProxy::builder(&qemu)
                .path(path.clone())
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            if console.kind().await? == "Graphic" {
                graphic = Some((console, path));
                break;
            }
        }
        let Some((console, path)) = graphic else {
            return Err(zbus::Error::Failure("the machine has no graphical console".into()));
        };
        let keyboard = KeyboardProxy::builder(&qemu)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let mouse = MouseProxy::builder(&qemu)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;

        let frame = Arc::new(Mutex::new(Framebuffer::default()));
        let changed = Arc::new(AtomicBool::new(false));
        let listener = Listener {
            frame: frame.clone(),
            changed: changed.clone(),
            console: console.clone(),
        };
        let (ours, theirs) = UnixStream::pair()?;
        // QEMU answers RegisterListener first and only then starts its side of the handshake
        // on `theirs`, so our side has to be under way already.
        let building = tokio::spawn(
            zbus::connection::Builder::unix_stream(ours)
                .p2p()
                .serve_at(LISTENER_PATH, listener)
                .build(),
        );
        console
            .register_listener(Fd::from(theirs.as_fd()))
            .await?;
        drop(theirs);
        let listener = building
            .await
            .map_err(|error| zbus::Error::Failure(error.to_string()))??;

        let (input, queue) = mpsc::unbounded_channel();
        tokio::spawn(forward(queue, keyboard, mouse, console));

        Ok(Self {
            frame,
            changed,
            input,
            _qemu: qemu,
            _listener: listener,
        })
    }

    /// Queues `input`; it reaches the machine in the order sent.
    pub fn send(&self, input: Input) {
        let input = match input {
            Input::MouseMove(x, y) => {
                let (width, height) = self.size();
                if width == 0 || height == 0 {
                    return;
                }
                Input::MouseMove(x.min(width - 1), y.min(height - 1))
            }
            other => other,
        };
        // The receiver lives as long as the connection; a send after that has nowhere to go.
        let _ = self.input.send(input);
    }

    /// The size of the guest's screen in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        (frame.width(), frame.height())
    }

    /// The guest's screen and the buffer it is taken from.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner).screen()
    }

    /// A copy of the frame if it changed since the last call.
    #[must_use]
    pub fn take_frame(&self) -> Option<Frame> {
        if !self.changed.swap(false, Ordering::AcqRel) {
            return None;
        }
        let frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        Some(Frame {
            width: frame.width(),
            height: frame.height(),
            rgba: frame.rgba().to_vec(),
        })
    }
}

async fn forward(
    mut queue: mpsc::UnboundedReceiver<Input>,
    keyboard: KeyboardProxy<'static>,
    mouse: MouseProxy<'static>,
    console: ConsoleProxy<'static>,
) {
    while let Some(input) = queue.recv().await {
        let sent = match input {
            Input::KeyPress(code) => keyboard.press(code).await,
            Input::KeyRelease(code) => keyboard.release(code).await,
            Input::MouseMove(x, y) => mouse.set_abs_position(x, y).await,
            Input::ButtonPress(button) => mouse.press(button).await,
            Input::ButtonRelease(button) => mouse.release(button).await,
            Input::ScreenSize(width, height, width_mm, height_mm) => {
                console.set_ui_info(width_mm, height_mm, 0, 0, width, height).await
            }
        };
        if let Err(error) = sent {
            // A position from before a mode change, a key QEMU does not know: the next input
            // still goes through.
            tracing::debug!("input {input:?} not taken: {error}");
        }
    }
}

/// `org.qemu.Display1.Listener`, what QEMU draws into.
struct Listener {
    frame: Arc<Mutex<Framebuffer>>,
    changed: Arc<AtomicBool>,
    /// The console, asked for its size when an update does not fit the frame.
    console: ConsoleProxy<'static>,
}

impl Listener {
    fn draw(&self, draw: impl FnOnce(&mut Framebuffer) -> Result<(), crate::framebuffer::Error>) {
        let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        match draw(&mut frame) {
            Ok(()) => self.changed.store(true, Ordering::Release),
            Err(error) => tracing::warn!("frame from QEMU not drawn: {error:?}"),
        }
    }
}

// The signatures are QEMU's: owned frames, and arguments the stubs do not use.
#[allow(clippy::needless_pass_by_value, clippy::unused_self)]
#[zbus::interface(name = "org.qemu.Display1.Listener")]
impl Listener {
    fn scanout(&self, width: u32, height: u32, stride: u32, pixman_format: u32, data: ByteBuf) {
        self.draw(|frame| frame.scanout(width, height, stride, pixman_format, &data));
    }

    /// One rectangle. QEMU switches the screen to a new size without a `Scanout` when the new
    /// screen comes row by row, as VGA text mode does: a rectangle outside the frame means the
    /// size changed, and the console says to what.
    #[allow(clippy::too_many_arguments)] // QEMU's signature
    async fn update(
        &self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        stride: u32,
        pixman_format: u32,
        data: ByteBuf,
    ) {
        let first = {
            let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
            frame.update(x, y, width, height, stride, pixman_format, &data)
        };
        match first {
            Ok(()) => self.changed.store(true, Ordering::Release),
            Err(crate::framebuffer::Error::OutOfFrame) => {
                let size = async { Ok::<_, zbus::Error>((self.console.width().await?, self.console.height().await?)) };
                match size.await {
                    Ok((console_width, console_height)) => self.draw(|frame| {
                        if (frame.width(), frame.height()) != (console_width, console_height) {
                            frame.resize(console_width, console_height);
                        }
                        frame.update(x, y, width, height, stride, pixman_format, &data)
                    }),
                    Err(error) => tracing::warn!("no console size: {error}"),
                }
            }
            Err(error) => tracing::warn!("frame from QEMU not drawn: {error:?}"),
        }
    }

    // Not called while `Interfaces` stays empty and QEMU renders without OpenGL; served so
    // that a call does not end in an error on QEMU's side.
    #[zbus(name = "ScanoutDMABUF")]
    #[allow(clippy::too_many_arguments)]
    fn scanout_dmabuf(
        &self,
        _dmabuf: BusFd,
        _width: u32,
        _height: u32,
        _stride: u32,
        _fourcc: u32,
        _modifier: u64,
        _y0_top: bool,
    ) {
    }

    #[zbus(name = "UpdateDMABUF")]
    fn update_dmabuf(&self, _x: i32, _y: i32, _width: i32, _height: i32) {}

    fn disable(&self) {}

    fn mouse_set(&self, _x: i32, _y: i32, _on: i32) {}

    fn cursor_define(&self, _width: i32, _height: i32, _hot_x: i32, _hot_y: i32, _data: ByteBuf) {}

    /// No optional listener interface: plain pixels only.
    #[zbus(property)]
    fn interfaces(&self) -> Vec<String> {
        Vec::new()
    }
}
