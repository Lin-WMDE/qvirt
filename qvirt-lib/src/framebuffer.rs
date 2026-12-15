// SPDX-License-Identifier: GPL-3.0-only

//! The guest's screen as RGBA pixels, built from what QEMU's D-Bus display sends: the whole
//! frame on `Scanout`, one rectangle on `Update`. No toolkit and no D-Bus here, so every front
//! end draws the same buffer.

/// pixman `x8r8g8b8`: one native 32-bit word 0xXXRRGGBB per pixel, the bytes B, G, R, X in
/// memory on a little-endian machine. What QEMU sends for a 32-bit console.
pub const PIXMAN_X8R8G8B8: u32 = 0x2002_0888;
/// pixman `a8r8g8b8`: the same layout with alpha, which a screen has no use for.
pub const PIXMAN_A8R8G8B8: u32 = 0x2002_8888;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A pixman format other than the two 32-bit ones.
    Format(u32),
    /// Fewer bytes than the size and stride call for.
    Short,
    /// An update reaching outside the current frame.
    OutOfFrame,
}

#[derive(Clone, Debug, Default)]
pub struct Framebuffer {
    width: u32,
    height: u32,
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
        check_format(format)?;
        let row = width as usize * 4;
        check_length(data, row, height as usize, stride as usize)?;
        self.width = width;
        self.height = height;
        self.rgba.clear();
        self.rgba.resize(row * height as usize, 0);
        copy_rows(data, stride as usize, &mut self.rgba, row, 0, row, height as usize);
        Ok(())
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
        check_format(format)?;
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
        let row = width * 4;
        check_length(data, row, height, stride as usize)?;
        let frame_row = self.width as usize * 4;
        let start = y * frame_row + x * 4;
        copy_rows(data, stride as usize, &mut self.rgba, frame_row, start, row, height);
        Ok(())
    }
}

fn check_format(format: u32) -> Result<(), Error> {
    match format {
        PIXMAN_X8R8G8B8 | PIXMAN_A8R8G8B8 => Ok(()),
        other => Err(Error::Format(other)),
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

/// Copies `height` rows of `row` bytes from `src` (rows `stride` apart) into `dst` (rows
/// `dst_stride` apart, the first at `dst_start`), turning each pixel into RGBA.
fn copy_rows(
    src: &[u8],
    stride: usize,
    dst: &mut [u8],
    dst_stride: usize,
    dst_start: usize,
    row: usize,
    height: usize,
) {
    for line in 0..height {
        let from = &src[line * stride..line * stride + row];
        let at = dst_start + line * dst_stride;
        let (pixels, _) = from.as_chunks::<4>();
        let (outs, _) = dst[at..at + row].as_chunks_mut::<4>();
        for (pixel, out) in pixels.iter().zip(outs) {
            // A native-endian 0xXXRRGGBB word; big-endian bytes give X, R, G, B in order.
            let [_, red, green, blue] = u32::from_ne_bytes(*pixel).to_be_bytes();
            *out = [red, green, blue, 0xff];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, Framebuffer, PIXMAN_X8R8G8B8};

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
}
