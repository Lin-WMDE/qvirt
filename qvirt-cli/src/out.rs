// SPDX-License-Identifier: GPL-3.0-only

//! What the command prints. The standard `println!` panics when it cannot write, and the release
//! build aborts on a panic: `qvirt list | true` left a core dump. The macros here take its place
//! in the whole crate. A stream that cannot be written gets no more output, and the command goes
//! on: what it asked of the daemon is not left half done because nobody reads. [`end`] tells of
//! the failure, but for a reader that has gone, which is no error.

use std::fmt::Arguments;
use std::io::{Error, ErrorKind, Write};
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};

/// Why the standard output and the standard error get nothing more.
static OUTPUT: Mutex<Option<Error>> = Mutex::new(None);
static ERRORS: Mutex<Option<Error>> = Mutex::new(None);

macro_rules! print {
    ($($what:tt)*) => { $crate::out::output(format!($($what)*).as_bytes()) };
}

macro_rules! println {
    () => { $crate::out::output(b"\n") };
    ($($what:tt)*) => { $crate::out::output($crate::out::line(format_args!($($what)*)).as_bytes()) };
}

macro_rules! eprintln {
    () => { $crate::out::errors(b"\n") };
    ($($what:tt)*) => { $crate::out::errors($crate::out::line(format_args!($($what)*)).as_bytes()) };
}

macro_rules! eprint {
    ($($what:tt)*) => { $crate::out::errors(format!($($what)*).as_bytes()) };
}

pub fn line(what: Arguments) -> String {
    format!("{what}\n")
}

/// Writes to the standard output.
pub fn output(what: &[u8]) {
    write(&OUTPUT, &mut std::io::stdout(), what);
}

/// Writes to the standard error.
pub fn errors(what: &[u8]) {
    write(&ERRORS, &mut std::io::stderr(), what);
}

/// Whether the standard output still takes anything: with more to fetch for it alone, a command
/// need not go on.
pub fn taken() -> bool {
    OUTPUT.lock().unwrap_or_else(PoisonError::into_inner).is_none()
}

fn write(failed: &Mutex<Option<Error>>, to: &mut impl Write, what: &[u8]) {
    let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
    if failed.is_none() {
        *failed = to.write_all(what).and_then(|()| to.flush()).err();
    }
}

/// The exit code of a command that ended with `code`: a failure, and told, when its output could
/// not be written for another reason than that nobody reads it.
pub fn end(code: ExitCode) -> ExitCode {
    let mut failed = [&OUTPUT, &ERRORS].into_iter().filter_map(|failed| failed.lock().unwrap_or_else(PoisonError::into_inner).take());
    let Some(error) = failed.find(|error| error.kind() != ErrorKind::BrokenPipe) else {
        return code;
    };
    eprintln!("qvirt: cannot write the output: {error}");
    ExitCode::FAILURE
}
