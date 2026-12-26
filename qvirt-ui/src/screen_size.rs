// SPDX-License-Identifier: GPL-3.0-only

//! The guest's screen following the size of its window: when to ask the guest for a size, and
//! when to take the request back.
//!
//! A graphical guest makes a buffer of the size asked and shows all of it. Linux's text console
//! does not: its buffer is made once, when the video driver loads, and a request changes the mode
//! alone. A smaller mode then shows the buffer's upper left corner, without the last lines and the
//! prompt among them; a mode the buffer cannot hold is replaced by one of the display's list, which
//! may be lower than the buffer too. Such a screen is asked back to the size it was whole at, and
//! the window scales the picture.

use std::time::{Duration, Instant};

use qvirt_lib::framebuffer::Screen;

/// A size for the guest's screen: pixels, then millimetres.
pub type GuestSize = (u32, u32, u16, u16);

/// How long the window's area holds still before the guest is asked to take it: a window being
/// dragged would otherwise flood the guest with modes.
const SETTLE: Duration = Duration::from_millis(500);

/// How long the guest shows a part of its buffer before it is asked back: a guest that makes a new
/// buffer may show a part of the old one in between.
const CUT_SETTLE: Duration = Duration::from_secs(1);

/// How long after a request a new mode of the guest counts as its answer; later it is the guest's
/// own choice.
const ANSWER: Duration = Duration::from_secs(5);

/// The step of the widths asked of a guest (`screen_menu::guest_size`): a buffer wider than the
/// screen by less is the padding of its rows.
const STEP: u32 = 8;

/// The least width asked of a guest.
const LEAST_WIDTH: u32 = 640;

/// What was asked of a guest's screen and what came of it. One for each screen, called with the
/// frames' tick.
#[derive(Debug, Default)]
pub struct Follow {
    /// The size of the area last asked of the guest, and one waiting to settle since when.
    asked: Option<GuestSize>,
    pending: Option<(GuestSize, Instant)>,
    /// The pixels last sent, for the area or to take that back, and when.
    sent: Option<((u32, u32), Instant)>,
    /// The guest's screen at the last call.
    screen: Option<Screen>,
    /// The size the guest last showed its whole buffer at.
    whole: Option<(u32, u32)>,
    /// Since when the guest shows a part of its buffer.
    cut: Option<Instant>,
    /// That part was already asked back; if it stays, asking again changes nothing.
    taken_back: bool,
    /// The width of the buffer the guest showed whole for the last request it answered.
    made: Option<u32>,
    /// It answered another request with a buffer of another width: it makes them anew, and never
    /// shows a part.
    remakes: bool,
}

impl Follow {
    /// The size to ask of the guest now, if any. `area` is what the window gives the screen
    /// (`screen_menu::guest_size`), none for a screen that follows no window: a guest left with a
    /// part of its buffer is still asked back.
    pub fn next(&mut self, area: Option<GuestSize>, screen: Screen, now: Instant) -> Option<GuestSize> {
        self.look(screen, now);
        if let Some(size) = self.settle(area, now) {
            return Some(self.send(size, now));
        }
        let since = self.cut.filter(|_| self.pending.is_none() && !self.taken_back)?;
        if now.duration_since(since) < CUT_SETTLE {
            return None;
        }
        self.taken_back = true;
        // A buffer never seen whole: the shape of QEMU's own first mode, 1280x800.
        let (width, height) = self
            .whole
            .filter(|(width, _)| *width == screen.buffer_width)
            .unwrap_or((screen.buffer_width, screen.buffer_width * 5 / 8));
        self.sent = Some(((width, height), now));
        Some((width, height, millimetres(width), millimetres(height)))
    }

    /// The area goes to the guest again, though it is the same: following was just turned on.
    pub fn again(&mut self) {
        (self.asked, self.pending) = (None, None);
    }

    /// Takes in the guest's screen if it changed.
    fn look(&mut self, screen: Screen, now: Instant) {
        if screen.width == 0 || screen.height == 0 || self.screen == Some(screen) {
            return;
        }
        self.screen = Some(screen);
        let size = (screen.width, screen.height);
        let asked = self.sent.filter(|(_, at)| now.duration_since(*at) < ANSWER).map(|(sent, _)| sent);
        let wider = screen.buffer_width >= screen.width + STEP;
        // The guest answered with neither the size asked nor a new width, but with fewer lines: a
        // buffer as wide as the screen, whose rows do not tell the part shown.
        let lower = asked.is_some_and(|asked| asked != size)
            && self.whole.is_some_and(|(width, height)| width == size.0 && size.1 < height);
        if asked != Some(size) {
            // A mode of the guest's own: it starts anew, or another program of it has the screen.
            (self.made, self.remakes) = (None, false);
        } else if !wider {
            // One buffer proves nothing: a text console asked back shows the one it has, and one
            // whose driver loads right after a request has the size asked.
            self.remakes |= self.made.is_some_and(|made| made != screen.buffer_width);
            self.made = Some(screen.buffer_width);
        }
        if wider || lower {
            self.cut = Some(now);
        } else {
            self.whole = Some(size);
            self.cut = None;
            self.taken_back = false;
        }
    }

    /// The area once it has held still for `SETTLE`, unless it was the last one asked.
    fn settle(&mut self, area: Option<GuestSize>, now: Instant) -> Option<GuestSize> {
        let Some(area) = area.filter(|area| self.asked != Some(*area)) else {
            self.pending = None;
            return None;
        };
        match self.pending {
            Some((pending, since)) if pending == area => {
                if now.duration_since(since) < SETTLE {
                    return None;
                }
                self.pending = None;
                self.asked = Some(area);
                Some(area)
            }
            _ => {
                self.pending = Some((area, now));
                None
            }
        }
    }

    /// The area's size as it goes to the guest.
    fn send(&mut self, (width, height, width_mm, height_mm): GuestSize, now: Instant) -> GuestSize {
        // The same width and fewer lines look alike whether the guest made a new buffer or shows a
        // part of the old one; a width one step less tells them apart by the rows' length. A guest
        // known to make new ones is spared the bars it would have at the sides.
        let alike = !self.remakes && self.whole.is_some_and(|whole| whole.0 == width && height < whole.1);
        let width = if alike && width > LEAST_WIDTH { width - STEP } else { width };
        self.sent = Some(((width, height), now));
        // The guest gets its time to answer before the part it shows now is judged.
        self.cut = self.cut.map(|_| now);
        self.taken_back = false;
        (width, height, width_mm, height_mm)
    }
}

/// `pixels` at 96 to the inch, as a guest at 100 % has them.
fn millimetres(pixels: u32) -> u16 {
    u16::try_from(pixels * 254 / 960).unwrap_or(u16::MAX).max(1)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use qvirt_lib::framebuffer::Screen;

    use super::{Follow, GuestSize};

    /// A screen with its window: every step is one tick of 100 ms.
    struct Desk {
        follow: Follow,
        area: Option<GuestSize>,
        screen: Screen,
        now: Instant,
    }

    impl Desk {
        fn new(screen: Screen) -> Self {
            Self { follow: Follow::default(), area: None, screen, now: Instant::now() }
        }

        fn area(&mut self, width: u32, height: u32) {
            self.area = Some((width, height, 1, 1));
        }

        /// What is asked of the guest in the next `ticks`, by the tick.
        fn run(&mut self, ticks: u32) -> Vec<(u32, (u32, u32))> {
            (1..=ticks)
                .filter_map(|tick| {
                    self.now += Duration::from_millis(100);
                    let (width, height, ..) = self.follow.next(self.area, self.screen, self.now)?;
                    Some((tick, (width, height)))
                })
                .collect()
        }
    }

    fn whole(width: u32, height: u32) -> Screen {
        Screen { width, height, buffer_width: width }
    }

    fn part(width: u32, height: u32, buffer_width: u32) -> Screen {
        Screen { width, height, buffer_width }
    }

    #[test]
    fn a_graphical_guest_follows_its_window() {
        let mut desk = Desk::new(whole(1280, 800));
        desk.area(1000, 700);
        assert_eq!(desk.run(4), []);
        // Still being dragged: the wait starts again.
        desk.area(1024, 720);
        assert_eq!(desk.run(20), [(6, (1024, 720))]);
        // The guest keeps a part of its old buffer for a moment, then has a new one.
        desk.screen = part(1024, 720, 1280);
        assert_eq!(desk.run(5), []);
        desk.screen = whole(1024, 720);
        assert_eq!(desk.run(50), []);
        // Turned off and on: the same area once more.
        desk.follow.again();
        assert_eq!(desk.run(20), [(6, (1024, 720))]);
        // Another mode chosen in the guest, long after: its own business.
        desk.run(100);
        desk.screen = whole(1024, 600);
        assert_eq!(desk.run(50), []);
    }

    #[test]
    fn a_guest_that_makes_new_buffers_gets_the_width_as_it_is() {
        let mut desk = Desk::new(whole(1280, 800));
        // Only the height changes from the second size on: narrower once, to tell the guest.
        for (height, asked) in [(720, 1024), (650, 1016), (600, 1024), (550, 1024), (500, 1024)] {
            desk.area(1024, height);
            assert_eq!(desk.run(6), [(6, (asked, height))]);
            desk.screen = whole(asked, height);
            assert_eq!(desk.run(100), []);
        }
        // It starts anew and comes up with a text console of the size last asked.
        desk.screen = whole(720, 400);
        assert_eq!(desk.run(100), []);
        desk.screen = whole(1024, 500);
        assert_eq!(desk.run(100), []);
        desk.area(1024, 480);
        assert_eq!(desk.run(6), [(6, (1016, 480))]);
        desk.screen = part(1016, 480, 1024);
        assert_eq!(desk.run(100), [(11, (1024, 500))]);
    }

    #[test]
    fn a_console_that_comes_up_right_after_a_request_is_no_new_buffer() {
        let mut desk = Desk::new(whole(720, 400));
        desk.area(1024, 592);
        assert_eq!(desk.run(6), [(6, (1024, 592))]);
        desk.screen = whole(1024, 592);
        assert_eq!(desk.run(100), []);
        desk.area(1024, 500);
        assert_eq!(desk.run(6), [(6, (1016, 500))]);
    }

    #[test]
    fn a_text_console_is_asked_back_to_its_whole_buffer() {
        let mut desk = Desk::new(whole(1280, 800));
        desk.area(1024, 592);
        assert_eq!(desk.run(6), [(6, (1024, 592))]);
        desk.screen = part(1024, 592, 1280);
        assert_eq!(desk.run(20), [(11, (1280, 800))]);
        desk.screen = whole(1280, 800);
        assert_eq!(desk.run(100), []);

        // A window larger than the buffer: the guest falls back to a lower mode of the same width.
        desk.area(1600, 976);
        assert_eq!(desk.run(6), [(6, (1600, 976))]);
        desk.screen = whole(1280, 768);
        assert_eq!(desk.run(20), [(11, (1280, 800))]);
        desk.screen = whole(1280, 800);
        assert_eq!(desk.run(100), []);

        // As wide as the buffer and lower: asked one step narrower, so that the part shows.
        desk.area(1280, 700);
        assert_eq!(desk.run(6), [(6, (1272, 700))]);
        desk.screen = part(1272, 700, 1280);
        assert_eq!(desk.run(20), [(11, (1280, 800))]);
    }

    #[test]
    fn a_part_that_stays_is_asked_back_once_for_each_size() {
        // Never seen whole: QEMU's own shape for the buffer's width.
        let mut desk = Desk::new(part(1024, 592, 1280));
        desk.area(1024, 592);
        assert_eq!(desk.run(100), [(6, (1024, 592)), (16, (1280, 800))]);
        // The next size of the window, then its own wait before the part is judged.
        desk.area(1100, 640);
        assert_eq!(desk.run(100), [(6, (1100, 640)), (16, (1280, 800))]);
        // The window being resized: nothing is taken back meanwhile.
        desk.area(1200, 640);
        desk.run(6);
        desk.screen = part(1200, 640, 1280);
        for width in (1000..1160).step_by(8) {
            desk.area(width, 640);
            assert_eq!(desk.run(1), []);
        }
    }

    #[test]
    fn a_screen_back_in_the_main_window_is_whole_too() {
        let mut desk = Desk::new(whole(1280, 800));
        desk.area(1024, 592);
        desk.run(6);
        // Attached before the part was asked back.
        desk.screen = part(1024, 592, 1280);
        desk.run(3);
        desk.area = None;
        assert_eq!(desk.run(100), [(8, (1280, 800))]);
        desk.screen = whole(1280, 800);
        assert_eq!(desk.run(100), []);
    }

    #[test]
    fn padded_rows_are_no_part() {
        let mut desk = Desk::new(part(1001, 700, 1004));
        assert_eq!(desk.run(100), []);
        // No frame yet.
        desk = Desk::new(Screen::default());
        assert_eq!(desk.run(100), []);
    }
}
