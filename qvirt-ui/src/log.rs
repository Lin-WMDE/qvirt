// SPDX-License-Identifier: GPL-3.0-only

//! The log of a window, on its standard error. Started from the menu, a window is a unit of the
//! session and its standard error is the journal, which gives every line one priority unless the
//! line brings its own: there each line starts with its level as `<N>` (sd-daemon(3)), so that
//! `journalctl -p warning` finds the warnings. On a terminal the lines are as they were, in
//! colour.

use std::fs::File;
use std::io::IsTerminal;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

use tracing::{Event, Level, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::{Format, Writer};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

/// Starts the log. `default` is what it lets through, as `RUST_LOG` writes it (`warn`); a valid
/// `RUST_LOG` decides alone.
pub fn init(default: &str) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let log = tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr);
    if stderr_is_journal() {
        log.event_format(Prioritized(Format::default())).init();
    } else {
        log.with_ansi(std::io::stderr().is_terminal()).init();
    }
}

/// Whether the standard error is the journal's own stream. `JOURNAL_STREAM` alone does not tell:
/// a terminal started from the menu hands it down to everything run in it.
fn stderr_is_journal() -> bool {
    let Ok(stream) = std::env::var("JOURNAL_STREAM") else {
        return false;
    };
    let stderr = std::io::stderr().as_fd().try_clone_to_owned().and_then(|fd| File::from(fd).metadata());
    stderr.is_ok_and(|stderr| names(&stream, stderr.dev(), stderr.ino()))
}

/// Whether `stream`, `device:inode` as systemd writes it, is the file `device` and `inode` name.
fn names(stream: &str, device: u64, inode: u64) -> bool {
    stream
        .split_once(':')
        .is_some_and(|(of_device, of_inode)| of_device.parse() == Ok(device) && of_inode.parse() == Ok(inode))
}

/// The syslog priority of a level.
fn priority(level: Level) -> u8 {
    match level {
        Level::ERROR => 3,
        Level::WARN => 4,
        Level::INFO => 6,
        _ => 7,
    }
}

/// Another format with the event's priority before each of its lines: the journal takes every
/// line for an entry of its own.
struct Prioritized<F>(F);

impl<S, N, F> FormatEvent<S, N> for Prioritized<F>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
    F: FormatEvent<S, N>,
{
    fn format_event(&self, context: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> std::fmt::Result {
        let mut text = String::new();
        self.0.format_event(context, Writer::new(&mut text), event)?;
        let priority = priority(*event.metadata().level());
        for line in text.lines() {
            writeln!(writer, "<{priority}>{line}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::format::Format;

    use super::{Prioritized, names};

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn every_line_of_the_journal_has_its_priority() {
        let lines = Lines::default();
        let writer = lines.clone();
        let log = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .event_format(Prioritized(Format::default().without_time().with_target(false)))
            .finish();
        tracing::subscriber::with_default(log, || {
            tracing::error!("a");
            tracing::warn!("two\nlines");
            tracing::info!("c");
            tracing::debug!("d");
        });
        let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        assert_eq!(text, "<3>ERROR a\n<4> WARN two\n<4>lines\n<6> INFO c\n<7>DEBUG d\n");
    }

    #[test]
    fn the_journal_s_stream_is_told_by_device_and_inode() {
        assert!(names("12:653655", 12, 653_655));
        assert!(!names("12:653655", 12, 653_656));
        assert!(!names("12:653655", 13, 653_655));
        for bad in ["", "12", "12:", ":653655", "a:b"] {
            assert!(!names(bad, 12, 653_655), "{bad}");
        }
    }
}
