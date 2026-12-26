// SPDX-License-Identifier: GPL-3.0-only

//! The guest's screen as RGBA pixels, built from what QEMU's D-Bus display sends: the whole
//! frame on `Scanout`, one rectangle on `Update`. No toolkit and no D-Bus here, so every front
//! end draws the same buffer.

/// pixman `x8r8g8b8`: one native 32-bit word 0xXXRRGGBB per pixel, the bytes B, G, R, X in
/// memory on a little-endian machine. What QEMU sends for a 32-bit console.
pub const PIXMAN_X8R8G8B8: u32 = 0x2002_0888;
/// pixman `a8r8g8b8`: the same layout with alpha, which a screen has no use for.
pub const PIXMAN_A8R8G8B8: u32 = 0x2002_8888;
/// pixman `r8g8b8`: three bytes per pixel, a native 24-bit 0xRRGGBB.
pub const PIXMAN_R8G8B8: u32 = 0x1802_0888;
/// pixman `r5g6b5`: a native 16-bit word RRRRRGGGGGGBBBBB.
pub const PIXMAN_R5G6B5: u32 = 0x1002_0565;
/// pixman `x1r5g5b5`: a native 16-bit word XRRRRRGGGGGBBBBB.
pub const PIXMAN_X1R5G5B5: u32 = 0x1002_0555;

/// The formats a frame comes in: QEMU sends the guest's own when it shares the guest's video
/// memory, which an old system in 16 or 24 bits makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Xrgb8888,
    Rgb888,
    Rgb565,
    Xrgb1555,
}

impl Format {
    fn from_pixman(code: u32) -> Result<Self, Error> {
        match code {
            PIXMAN_X8R8G8B8 | PIXMAN_A8R8G8B8 => Ok(Self::Xrgb8888),
            PIXMAN_R8G8B8 => Ok(Self::Rgb888),
            PIXMAN_R5G6B5 => Ok(Self::Rgb565),
            PIXMAN_X1R5G5B5 => Ok(Self::Xrgb1555),
            other => Err(Error::Format(other)),
        }
    }

    fn bytes(self) -> usize {
        match self {
            Self::Xrgb8888 => 4,
            Self::Rgb888 => 3,
            Self::Rgb565 | Self::Xrgb1555 => 2,
        }
    }

    /// One pixel as it lies in memory, to RGBA.
    fn rgba(self, pixel: &[u8]) -> [u8; 4] {
        match self {
            Self::Xrgb8888 => {
                // A native-endian 0xXXRRGGBB word; big-endian bytes give X, R, G, B in order.
                let [_, red, green, blue] = u32::from_ne_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]).to_be_bytes();
                [red, green, blue, 0xff]
            }
            Self::Rgb888 => {
                let value = if cfg!(target_endian = "little") {
                    u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])
                } else {
                    u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]])
                };
                let [_, red, green, blue] = value.to_be_bytes();
                [red, green, blue, 0xff]
            }
            Self::Rgb565 => {
                let value = u16::from_ne_bytes([pixel[0], pixel[1]]);
                [widen(value >> 11, 5), widen(value >> 5, 6), widen(value, 5), 0xff]
            }
            Self::Xrgb1555 => {
                let value = u16::from_ne_bytes([pixel[0], pixel[1]]);
                [widen(value >> 10, 5), widen(value >> 5, 5), widen(value, 5), 0xff]
            }
        }
    }
}

/// The low `bits` of `value` as eight bits, the high bits repeated into the low ones so that
/// full scale stays full scale.
fn widen(value: u16, bits: u32) -> u8 {
    let field = value & ((1 << bits) - 1);
    let wide = (field << (8 - bits)) | (field >> (2 * bits - 8));
    u8::try_from(wide).unwrap_or(u8::MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A pixman format none of the known ones.
    Format(u32),
    /// Fewer bytes than the size and stride call for.
    Short,
    /// An update reaching outside the current frame.
    OutOfFrame,
}

/// The guest's screen as it is now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
    /// The width of the guest's buffer the screen is taken from, by its rows' length: more than
    /// `width` when the guest shows a part of the buffer, or pads its rows.
    pub buffer_width: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Framebuffer {
    width: u32,
    height: u32,
    /// Pixels in a row of the guest's buffer.
    buffer_width: u32,
    rgba: Vec<u8>,
}

impl Framebuffer {
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The size of the frame and the width of the guest's buffer it was taken from.
    #[must_use]
    pub fn screen(&self) -> Screen {
        Screen { width: self.width, height: self.height, buffer_width: self.buffer_width }
    }

    /// Four bytes per pixel, rows without padding.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Replaces the frame.
    ///
    /// # Errors
    ///
    /// An unknown format or too few bytes; the frame is left as it was.
    pub fn scanout(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        format: u32,
        data: &[u8],
    ) -> Result<(), Error> {
        let format = Format::from_pixman(format)?;
        let row = width as usize * 4;
        let source_row = width as usize * format.bytes();
        check_length(data, source_row, height as usize, stride as usize)?;
        self.width = width;
        self.height = height;
        // reason: a pixel is at most four bytes.
        #[allow(clippy::cast_possible_truncation)]
        let bytes = format.bytes() as u32;
        self.buffer_width = stride / bytes;
        self.rgba.clear();
        self.rgba.resize(row * height as usize, 0);
        copy_rows(format, data, stride as usize, &mut self.rgba, row, 0, width as usize, height as usize);
        Ok(())
    }

    /// Gives the frame a new size and keeps what the two sizes share; the rest is black.
    ///
    /// For a mode change QEMU announces with the console's size alone: in VGA text mode it
    /// sends the new screen row by row and never as one `Scanout`.
    pub fn resize(&mut self, width: u32, height: u32) {
        let row = width as usize * 4;
        let mut rgba = [0, 0, 0, 0xff].repeat(width as usize * height as usize);
        let old_row = self.width as usize * 4;
        let shared = row.min(old_row);
        for line in 0..height.min(self.height) as usize {
            rgba[line * row..line * row + shared].copy_from_slice(&self.rgba[line * old_row..line * old_row + shared]);
        }
        self.width = width;
        self.height = height;
        // The rows that follow come one by one and say nothing of the buffer.
        self.buffer_width = width;
        self.rgba = rgba;
    }

    /// Draws one rectangle of the frame; `data` holds that rectangle only.
    ///
    /// # Errors
    ///
    /// An unknown format, too few bytes or a rectangle outside the frame; nothing is drawn.
    #[allow(clippy::too_many_arguments)] // the arguments of QEMU's Update call, one to one
    pub fn update(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        stride: u32,
        format: u32,
        data: &[u8],
    ) -> Result<(), Error> {
        let format = Format::from_pixman(format)?;
        let (Ok(x), Ok(y), Ok(width), Ok(height)) = (
            usize::try_from(x),
            usize::try_from(y),
            usize::try_from(width),
            usize::try_from(height),
        ) else {
            return Err(Error::OutOfFrame);
        };
        if x + width > self.width as usize || y + height > self.height as usize {
            return Err(Error::OutOfFrame);
        }
        check_length(data, width * format.bytes(), height, stride as usize)?;
        let frame_row = self.width as usize * 4;
        let start = y * frame_row + x * 4;
        copy_rows(format, data, stride as usize, &mut self.rgba, frame_row, start, width, height);
        Ok(())
    }
}

fn check_length(data: &[u8], row: usize, height: usize, stride: usize) -> Result<(), Error> {
    if height == 0 {
        return Ok(());
    }
    if stride < row || data.len() < stride * (height - 1) + row {
        return Err(Error::Short);
    }
    Ok(())
}

/// Copies `height` rows of `width` pixels in `format` from `src` (rows `stride` apart) into
/// `dst` (rows `dst_stride` apart, the first at `dst_start`), turning each pixel into RGBA.
#[allow(clippy::too_many_arguments)] // a rectangle in two buffers
fn copy_rows(
    format: Format,
    src: &[u8],
    stride: usize,
    dst: &mut [u8],
    dst_stride: usize,
    dst_start: usize,
    width: usize,
    height: usize,
) {
    let bytes = format.bytes();
    for line in 0..height {
        let from = &src[line * stride..line * stride + width * bytes];
        let at = dst_start + line * dst_stride;
        let (outs, _) = dst[at..at + width * 4].as_chunks_mut::<4>();
        for (pixel, out) in from.chunks_exact(bytes).zip(outs) {
            *out = format.rgba(pixel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, Framebuffer, PIXMAN_R5G6B5, PIXMAN_R8G8B8, PIXMAN_X1R5G5B5, PIXMAN_X8R8G8B8, Screen};

    /// One pixel of `x8r8g8b8` as it lies in memory on this machine.
    fn pixel(red: u8, green: u8, blue: u8) -> [u8; 4] {
        u32::from_be_bytes([0, red, green, blue]).to_ne_bytes()
    }

    #[test]
    fn scanout_turns_rows_with_padding_into_rgba() {
        // 2x2 frame, stride 12: one pixel of padding at the end of every row.
        let mut data = Vec::new();
        data.extend(pixel(1, 2, 3));
        data.extend(pixel(4, 5, 6));
        data.extend([9; 4]);
        data.extend(pixel(7, 8, 9));
        data.extend(pixel(10, 11, 12));
        data.extend([9; 4]);
        let mut frame = Framebuffer::default();
        frame.scanout(2, 2, 12, PIXMAN_X8R8G8B8, &data).unwrap();
        assert_eq!((frame.width(), frame.height()), (2, 2));
        assert_eq!(frame.screen().buffer_width, 3);
        assert_eq!(
            frame.rgba(),
            &[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
    }

    #[test]
    fn update_draws_only_its_rectangle() {
        let mut frame = Framebuffer::default();
        frame.scanout(3, 2, 12, PIXMAN_X8R8G8B8, &[0; 24]).unwrap();
        let data: Vec<u8> = pixel(200, 100, 50).into_iter().collect();
        frame.update(2, 1, 1, 1, 4, PIXMAN_X8R8G8B8, &data).unwrap();
        let rgba = frame.rgba();
        assert_eq!(&rgba[20..24], &[200, 100, 50, 255]);
        assert!(rgba[..20].chunks(4).all(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn update_outside_the_frame_is_refused() {
        let mut frame = Framebuffer::default();
        frame.scanout(2, 2, 8, PIXMAN_X8R8G8B8, &[0; 16]).unwrap();
        assert_eq!(
            frame.update(1, 1, 2, 1, 8, PIXMAN_X8R8G8B8, &[0; 8]),
            Err(Error::OutOfFrame)
        );
        assert_eq!(
            frame.update(-1, 0, 1, 1, 4, PIXMAN_X8R8G8B8, &[0; 4]),
            Err(Error::OutOfFrame)
        );
    }

    #[test]
    fn other_formats_and_short_data_are_refused() {
        let mut frame = Framebuffer::default();
        assert_eq!(frame.scanout(1, 1, 2, 0x1006_0565, &[0; 2]), Err(Error::Format(0x1006_0565)));
        assert_eq!(frame.scanout(2, 2, 8, PIXMAN_X8R8G8B8, &[0; 12]), Err(Error::Short));
        assert_eq!(frame.width(), 0);
    }

    #[test]
    fn sixteen_and_twenty_four_bit_frames_become_rgba() {
        let mut frame = Framebuffer::default();
        // White and pure red in r5g6b5: full scale stays full scale.
        let data: Vec<u8> = [0xffff_u16, 0xf800].iter().flat_map(|word| word.to_ne_bytes()).collect();
        frame.scanout(2, 1, 4, PIXMAN_R5G6B5, &data).unwrap();
        assert_eq!(frame.rgba(), &[255, 255, 255, 255, 255, 0, 0, 255]);
        // Pure green in x1r5g5b5, the unused top bit set.
        let data = (0x8000_u16 | 0x03e0).to_ne_bytes();
        frame.scanout(1, 1, 2, PIXMAN_X1R5G5B5, &data).unwrap();
        assert_eq!(frame.rgba(), &[0, 255, 0, 255]);
        // 0x123456 in r8g8b8, rows padded to four bytes.
        let pixel = 0x0012_3456_u32;
        let bytes = if cfg!(target_endian = "little") {
            let [a, b, c, _] = pixel.to_le_bytes();
            [a, b, c, 0]
        } else {
            let [_, a, b, c] = pixel.to_be_bytes();
            [a, b, c, 0]
        };
        frame.scanout(1, 1, 4, PIXMAN_R8G8B8, &bytes).unwrap();
        assert_eq!(frame.rgba(), &[0x12, 0x34, 0x56, 255]);
    }

    #[test]
    fn a_resized_frame_keeps_what_both_sizes_share() {
        let mut frame = Framebuffer::default();
        let data: Vec<u8> = (1..=4).flat_map(|n| pixel(n, n, n)).collect();
        frame.scanout(2, 2, 8, PIXMAN_X8R8G8B8, &data).unwrap();
        frame.resize(3, 1);
        assert_eq!(frame.screen(), Screen { width: 3, height: 1, buffer_width: 3 });
        assert_eq!(frame.rgba(), &[1, 1, 1, 255, 2, 2, 2, 255, 0, 0, 0, 255]);
        // A row that did not fit before fits now.
        assert_eq!(frame.update(0, 0, 3, 1, 12, PIXMAN_X8R8G8B8, &[0; 12]), Ok(()));
    }
}
