// SPDX-License-Identifier: GPL-3.0-only

//! The server's side of RFB, the protocol of VNC (RFC 6143), as much of it as the client in the
//! page needs, noVNC: what a browser says, read out of the bytes it sends, and a picture of the
//! guest's screen as an update of the one before. No password: who is signed in is known.
//!
//! The picture goes in one encoding, ZRLE: tiles of 64 x 64 pixels, one of few colours as the
//! places of its pixels among them, all of it one stream of zlib for the whole connection.
//! Keys come by QEMU's own numbers (its extension of the protocol), so the guest has the layout.

use std::io::Write;
use std::sync::Arc;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use qvirt_lib::display::Frame;

pub const VERSION: &[u8; 12] = b"RFB 003.008\n";
/// The ways to sign in: one, and that is none.
pub const SECURITY: [u8; 2] = [1, NO_SECURITY];
pub const NO_SECURITY: u8 = 1;
/// The sign-in went well.
pub const WELCOME: [u8; 4] = [0; 4];

/// Red, green, blue and a byte of nothing, as a [`Frame`] has them: 32 bits of which 24 count,
/// little-endian, true colour, up to 255 of each, from the bits 0, 8 and 16.
const PIXELS: [u8; 13] = [32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16];

const ZRLE: i32 = 16;
const DESKTOP_SIZE: i32 = -223;
const QEMU_KEYS: i32 = -258;

/// A tile's width and height.
const TILE: u32 = 64;
/// The most colours a tile's palette has when its pixels are places in it.
const FEW: usize = 16;

/// What the browser says after the greeting.
#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    /// It wants the next picture: what is new in it, or `all` of it.
    Wanted { all: bool },
    /// A key by QEMU's number.
    Key { code: u32, down: bool },
    /// The pointer in pixels of the picture, and a bit for each button held, as RFB numbers them.
    Pointer { x: u32, y: u32, buttons: u8 },
    /// Nothing to answer.
    Other,
}

/// Why the connection cannot go on.
#[derive(Debug, PartialEq, Eq)]
pub struct Broken(pub &'static str);

/// What came from the browser and is not read yet.
#[derive(Default)]
pub struct Reader(Vec<u8>);

impl Reader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// The next `count` bytes, once they are there.
    pub fn take(&mut self, count: usize) -> Option<Vec<u8>> {
        (self.0.len() >= count).then(|| self.0.drain(..count).collect())
    }

    /// The next message, once all of it is there.
    pub fn message(&mut self) -> Result<Option<Message>, Broken> {
        let Some(kind) = self.0.first() else { return Ok(None) };
        let length = match kind {
            // SetPixelFormat
            0 => 20,
            // SetEncodings: how many there are, and each of them.
            2 => match self.number(2) {
                Some(count) => 4 + usize::from(count) * 4,
                None => return Ok(None),
            },
            // FramebufferUpdateRequest
            3 => 10,
            // KeyEvent, PointerEvent
            4 => 8,
            5 => 6,
            // ClientCutText: noVNC sends none unless told to. The upper half of its length is
            // that of a text no page has.
            6 => match (self.number(4), self.number(6)) {
                (Some(0), Some(length)) => 8 + usize::from(length),
                (Some(0) | None, _) => return Ok(None),
                (Some(_), _) => return Err(Broken("a text too long")),
            },
            // QEMU's own, of which a key is the only one here.
            255 => 12,
            _ => return Err(Broken("an unknown message")),
        };
        let Some(bytes) = self.take(length) else { return Ok(None) };
        let short = |at: usize| u32::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]));
        let long = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        match bytes[0] {
            0 if bytes[4..17] != PIXELS => Err(Broken("pixels of another kind")),
            2 if !bytes[4..].as_chunks().0.iter().any(|encoding| i32::from_be_bytes(*encoding) == ZRLE) => Err(Broken("no ZRLE")),
            3 => Ok(Some(Message::Wanted { all: bytes[1] == 0 })),
            5 => Ok(Some(Message::Pointer { x: short(2), y: short(4), buttons: bytes[1] })),
            255 if bytes[1] == 0 => Ok(Some(Message::Key { code: long(8), down: short(2) != 0 })),
            255 => Err(Broken("an unknown message of QEMU's")),
            // Of keys by their signs nothing is known here: every key with a place on a keyboard
            // comes by its number.
            _ => Ok(Some(Message::Other)),
        }
    }

    fn number(&self, at: usize) -> Option<u16> {
        Some(u16::from_be_bytes([*self.0.get(at)?, *self.0.get(at + 1)?]))
    }
}

/// The last word of the greeting: the size of the picture, its pixels and its name.
pub fn beginning(width: u32, height: u32) -> Vec<u8> {
    const NAME: &[u8] = b"QVirt";
    let mut bytes = Vec::new();
    bytes.extend(short(width));
    bytes.extend(short(height));
    bytes.extend(PIXELS);
    bytes.extend([0; 3]);
    bytes.extend(long(NAME.len()));
    bytes.extend(NAME);
    bytes
}

// reason: the width and the height of a screen, and places in it; RFB has no larger one.
#[allow(clippy::cast_possible_truncation)]
fn short(number: u32) -> [u8; 2] {
    (number.min(u32::from(u16::MAX)) as u16).to_be_bytes()
}

fn long(number: usize) -> [u8; 4] {
    // reason: no picture of a screen is four gigabytes.
    u32::try_from(number).expect("a picture of a screen").to_be_bytes()
}

/// A part of the picture, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Place {
    fn head(self, encoding: i32) -> impl Iterator<Item = u8> {
        [self.x, self.y, self.width, self.height].into_iter().flat_map(short).chain(encoding.to_be_bytes())
    }
}

/// The pictures of one connection.
pub struct Encoder {
    stream: ZlibEncoder<Vec<u8>>,
    /// The picture the browser has.
    shown: Option<Arc<Frame>>,
    size: (u32, u32),
    /// The browser knows that keys go by QEMU's numbers.
    keys: bool,
}

impl Encoder {
    /// `size` is what the browser was greeted with.
    pub fn new(size: (u32, u32)) -> Self {
        // The fastest: what changes on a screen compresses well anyhow.
        Self { stream: ZlibEncoder::new(Vec::new(), Compression::fast()), shown: None, size, keys: false }
    }

    /// The browser wants all of the next picture.
    pub fn forget(&mut self) {
        self.shown = None;
    }

    /// The message that makes `frame` of the picture the browser has; `None` when it is that one.
    pub fn update(&mut self, frame: &Arc<Frame>) -> Option<Vec<u8>> {
        let whole = Place { x: 0, y: 0, width: frame.width, height: frame.height };
        let mut parts = Vec::new();
        if !std::mem::replace(&mut self.keys, true) {
            parts.push(whole.head(QEMU_KEYS).collect());
        }
        if self.size == (frame.width, frame.height) {
            for place in changed(self.shown.as_deref(), frame) {
                let mut part: Vec<u8> = place.head(ZRLE).collect();
                let picture = self.pack(frame, place);
                part.extend(long(picture.len()));
                part.extend(picture);
                parts.push(part);
            }
            self.shown = Some(Arc::clone(frame));
        } else {
            // It is the last part of a message; what is on the screen comes with the next.
            self.size = (frame.width, frame.height);
            self.shown = None;
            parts.push(whole.head(DESKTOP_SIZE).collect());
        }
        if parts.is_empty() {
            return None;
        }
        let mut message = vec![0, 0];
        // reason: a screen has thousands of tiles at most.
        message.extend(u16::try_from(parts.len()).expect("the tiles of a screen").to_be_bytes());
        message.extend(parts.into_iter().flatten());
        Some(message)
    }

    fn pack(&mut self, frame: &Frame, place: Place) -> Vec<u8> {
        let mut plain = Vec::new();
        for y in (place.y..place.y + place.height).step_by(TILE as usize) {
            for x in (place.x..place.x + place.width).step_by(TILE as usize) {
                tile(frame, Place { x, y, width: TILE.min(place.x + place.width - x), height: TILE.min(place.y + place.height - y) }, &mut plain);
            }
        }
        // reason: it writes into memory. After a flush the browser can read all there is so far.
        self.stream.write_all(&plain).and_then(|()| self.stream.flush()).expect("memory takes what is written");
        std::mem::take(self.stream.get_mut())
    }
}

/// The rows of `place`, four bytes a pixel.
fn rows(frame: &Frame, place: Place) -> impl Iterator<Item = &[u8]> {
    (place.y..place.y + place.height).map(move |y| {
        let start = (y as usize * frame.width as usize + place.x as usize) * 4;
        &frame.rgba[start..start + place.width as usize * 4]
    })
}

/// Where `new` differs from `old`, a picture of the same size; everywhere without one. Tiles side
/// by side are one place, and so are equal rows of them under each other.
fn changed(old: Option<&Frame>, new: &Frame) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    for y in (0..new.height).step_by(TILE as usize) {
        let height = TILE.min(new.height - y);
        let mut row: Vec<Place> = Vec::new();
        for x in (0..new.width).step_by(TILE as usize) {
            let tile = Place { x, y, width: TILE.min(new.width - x), height };
            if old.is_some_and(|old| rows(old, tile).eq(rows(new, tile))) {
                continue;
            }
            match row.last_mut().filter(|last| last.x + last.width == x) {
                Some(last) => last.width += tile.width,
                None => row.push(tile),
            }
        }
        for place in row {
            match places.iter_mut().find(|above| above.y + above.height == y && (above.x, above.width) == (place.x, place.width)) {
                Some(above) => above.height += height,
                None => places.push(place),
            }
        }
    }
    places
}

/// Writes one tile: a colour alone, places in a palette of a few, or the pixels as they are.
fn tile(frame: &Frame, place: Place, out: &mut Vec<u8>) {
    let pixels = || rows(frame, place).flat_map(|row| row.as_chunks::<4>().0).map(|[red, green, blue, _]| [*red, *green, *blue]);
    let mut palette: Vec<[u8; 3]> = Vec::with_capacity(FEW);
    let mut places: Vec<u8> = Vec::with_capacity((TILE * TILE) as usize);
    let few = pixels().all(|pixel| {
        let known = palette.iter().position(|known| *known == pixel).or_else(|| {
            let new = palette.len();
            (new < FEW).then(|| palette.push(pixel)).map(|()| new)
        });
        // reason: below FEW.
        #[allow(clippy::cast_possible_truncation)]
        places.extend(known.map(|known| known as u8));
        known.is_some()
    });
    if !few {
        out.push(0);
        out.extend(pixels().flatten());
        return;
    }
    // reason: FEW at most.
    #[allow(clippy::cast_possible_truncation)]
    out.push(palette.len() as u8);
    out.extend(palette.iter().flatten());
    let bits = match palette.len() {
        1 => return,
        2 => 1,
        3 | 4 => 2,
        _ => 4,
    };
    // Every row begins with a byte of its own, its first pixel in the highest bits.
    for row in places.chunks(place.width as usize) {
        for group in row.chunks(8 / bits) {
            out.push(group.iter().enumerate().fold(0, |byte, (index, place)| byte | place << (8 - bits * (index + 1))));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::Arc;

    use flate2::write::ZlibDecoder;
    use qvirt_lib::display::Frame;

    use super::{Broken, DESKTOP_SIZE, Encoder, Message, PIXELS, Place, QEMU_KEYS, Reader, ZRLE, beginning, changed};

    fn frame(width: u32, height: u32, colour: impl Fn(u32, u32) -> [u8; 3]) -> Arc<Frame> {
        let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        Arc::new(Frame { width, height, rgba: pixels.flat_map(|(x, y)| { let [r, g, b] = colour(x, y); [r, g, b, 255] }).collect() })
    }

    /// The browser: what it makes of the updates, by the description of ZRLE.
    struct Client {
        stream: ZlibDecoder<Vec<u8>>,
        size: (u32, u32),
        picture: Vec<[u8; 3]>,
        /// The encodings of the parts of the last update.
        parts: Vec<i32>,
    }

    impl Client {
        fn new(width: u32, height: u32) -> Self {
            Self { stream: ZlibDecoder::new(Vec::new()), size: (width, height), picture: vec![[1, 2, 3]; (width * height) as usize], parts: Vec::new() }
        }

        fn take(&mut self, update: &[u8]) {
            let mut bytes = update.iter().copied();
            let mut number = |count: usize| bytes.by_ref().take(count).fold(0_u32, |number, byte| number << 8 | u32::from(byte));
            assert_eq!(number(2), 0);
            self.parts.clear();
            for _ in 0..number(2) {
                let (x, y, width, height) = (number(2), number(2), number(2), number(2));
                let encoding = number(4).cast_signed();
                self.parts.push(encoding);
                match encoding {
                    ZRLE => {
                        let packed: Vec<u8> = (0..number(4)).map(|_| u8::try_from(number(1)).unwrap()).collect();
                        self.stream.write_all(&packed).unwrap();
                        self.stream.flush().unwrap();
                        let plain = std::mem::take(self.stream.get_mut());
                        self.draw(&plain, x, y, width, height);
                    }
                    DESKTOP_SIZE => *self = Self { parts: self.parts.clone(), stream: std::mem::replace(&mut self.stream, ZlibDecoder::new(Vec::new())), ..Self::new(width, height) },
                    QEMU_KEYS => {}
                    other => panic!("{other}"),
                }
            }
            assert_eq!(bytes.count(), 0);
        }

        fn draw(&mut self, plain: &[u8], left: u32, top: u32, width: u32, height: u32) {
            let mut plain = plain.iter().copied();
            for y in (top..top + height).step_by(64) {
                for x in (left..left + width).step_by(64) {
                    let (w, h) = (64.min(left + width - x), 64.min(top + height - y));
                    let colours = plain.next().unwrap();
                    let mut colour = || [plain.next().unwrap(), plain.next().unwrap(), plain.next().unwrap()];
                    let palette: Vec<_> = (0..colours).map(|_| colour()).collect();
                    for row in y..y + h {
                        let (mut byte, mut left_over) = (0, 0);
                        for column in x..x + w {
                            let pixel = match colours {
                                0 => [plain.next().unwrap(), plain.next().unwrap(), plain.next().unwrap()],
                                1 => palette[0],
                                _ => {
                                    let bits = match colours { 2 => 1, 3 | 4 => 2, _ => 4 };
                                    if left_over == 0 {
                                        (byte, left_over) = (plain.next().unwrap(), 8);
                                    }
                                    left_over -= bits;
                                    palette[usize::from(byte >> left_over & ((1 << bits) - 1))]
                                }
                            };
                            self.picture[(row * self.size.0 + column) as usize] = pixel;
                        }
                    }
                }
            }
            assert_eq!(plain.count(), 0);
        }

        fn shows(&self, frame: &Frame) -> bool {
            self.size == (frame.width, frame.height) && self.picture.iter().zip(frame.rgba.as_chunks::<4>().0).all(|(shown, pixel)| shown == &pixel[..3])
        }
    }

    #[test]
    fn a_browser_has_every_picture_of_the_screen() {
        let (mut encoder, mut client) = (Encoder::new((150, 100)), Client::new(150, 100));
        let shade = |value: u32| u8::try_from(value % 256).unwrap();
        // One colour, two, four, sixteen and more than that, and pixels of a size no tile divides.
        for colours in [1, 2, 3, 4, 5, 16, 17, 3000] {
            let next = frame(150, 100, |x, y| { let place = (x * 7 + y * 13) % colours; [shade(place * 5), shade(place / 200), 9] });
            encoder.forget();
            client.take(&encoder.update(&next).expect("a new picture"));
            assert!(client.shows(&next), "{colours}");
            assert!(encoder.update(&next).is_none(), "{colours}");
        }
        let last = frame(150, 100, |x, y| if (x, y) == (149, 99) { [255, 0, 0] } else { [0, 0, 9] });
        client.take(&encoder.update(&last).expect("a new picture"));
        assert!(client.shows(&last));
    }

    #[test]
    fn only_what_changed_goes_and_a_new_size_goes_first() {
        let mut encoder = Encoder::new((640, 480));
        let mut client = Client::new(640, 480);
        client.take(&encoder.update(&frame(640, 480, |_, _| [0, 0, 0])).expect("the first picture"));
        assert_eq!(client.parts, [QEMU_KEYS, ZRLE]);
        let dot = frame(640, 480, |x, y| if (x, y) == (70, 130) { [255; 3] } else { [0; 3] });
        assert_eq!(changed(Some(&frame(640, 480, |_, _| [0; 3])), &dot), [Place { x: 64, y: 128, width: 64, height: 64 }]);
        client.take(&encoder.update(&dot).expect("a dot"));
        assert_eq!(client.parts, [ZRLE]);
        assert!(client.shows(&dot));

        let smaller = frame(320, 200, |x, _| [u8::try_from(x / 2).unwrap(), 0, 0]);
        client.take(&encoder.update(&smaller).expect("a new size"));
        assert_eq!((client.parts.as_slice(), client.size), ([DESKTOP_SIZE].as_slice(), (320, 200)));
        client.take(&encoder.update(&smaller).expect("what is on it"));
        assert!(client.shows(&smaller) && encoder.update(&smaller).is_none());
    }

    #[test]
    fn places_side_by_side_go_as_one() {
        let black = frame(256, 200, |_, _| [0; 3]);
        assert_eq!(changed(None, &black), [Place { x: 0, y: 0, width: 256, height: 200 }]);
        let window = frame(256, 200, |x, y| if (64..192).contains(&x) && y >= 64 { [9; 3] } else { [0; 3] });
        assert_eq!(changed(Some(&black), &window), [Place { x: 64, y: 64, width: 128, height: 136 }]);
    }

    #[test]
    fn what_a_browser_says_is_read_however_it_comes() {
        let format = [[0; 4].as_slice(), &PIXELS, &[0; 3]].concat();
        let encodings = [2, 0, 0, 2, 0, 0, 0, 16, 255, 255, 255, 33];
        let said = [
            format.as_slice(),
            &encodings,
            &[3, 0, 0, 0, 0, 0, 2, 128, 1, 224],
            &[3, 1, 0, 0, 0, 0, 2, 128, 1, 224],
            &[5, 0b101, 1, 0, 0, 9],
            &[255, 0, 0, 1, 0, 0, 0, 97, 0, 0, 0, 30],
            &[4, 1, 0, 0, 0, 0, 0, 97],
            &[6, 0, 0, 0, 0, 0, 0, 2, b'a', b'b'],
            &[255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x9d],
        ]
        .concat();
        let wanted = [
            Message::Other,
            Message::Other,
            Message::Wanted { all: true },
            Message::Wanted { all: false },
            Message::Pointer { x: 256, y: 9, buttons: 5 },
            Message::Key { code: 30, down: true },
            Message::Other,
            Message::Other,
            Message::Key { code: 0x9d, down: false },
        ];
        for size in [1, 5, said.len()] {
            let (mut reader, mut read) = (Reader::default(), Vec::new());
            for bytes in said.chunks(size) {
                reader.push(bytes);
                while let Some(message) = reader.message().expect("what noVNC says") {
                    read.push(message);
                }
            }
            assert_eq!(read, wanted, "{size}");
        }
    }

    #[test]
    fn what_no_browser_of_ours_says_ends_the_connection() {
        let mut other = [[0; 4].as_slice(), &PIXELS, &[0; 3]].concat();
        other[4] = 16;
        for said in [other.as_slice(), &[2, 0, 0, 1, 0, 0, 0, 7], &[6, 0, 0, 0, 0, 1, 0, 0], &[6, 0, 0, 0, 255, 255, 255, 0], &[255, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[251, 0], &[77]] {
            let mut reader = Reader::default();
            reader.push(said);
            assert!(matches!(reader.message(), Err(Broken(_))), "{said:?}");
        }
    }

    #[test]
    fn the_greeting_ends_with_the_size() {
        let bytes = beginning(1280, 800);
        assert_eq!((&bytes[..4], &bytes[4..17], &bytes[20..]), ([5, 0, 3, 32].as_slice(), PIXELS.as_slice(), b"\0\0\0\x05QVirt".as_slice()));
    }
}
