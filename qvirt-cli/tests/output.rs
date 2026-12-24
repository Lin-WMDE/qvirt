// SPDX-License-Identifier: GPL-3.0-only

//! The command when what it prints cannot be written.

use std::fs::File;
use std::process::{Command, Output, Stdio};

/// `qvirt` with `args`, its output given to `stdout` and its errors to `stderr`.
fn qvirt(args: &[&str], stdout: impl Into<Stdio>, stderr: impl Into<Stdio>) -> Output {
    let command = Command::new(env!("CARGO_BIN_EXE_qvirt")).args(args).stdout(stdout).stderr(stderr).spawn();
    command.unwrap().wait_with_output().unwrap()
}

/// The end of a pipe nobody reads.
fn unread() -> std::io::PipeWriter {
    std::io::pipe().unwrap().1
}

#[test]
fn nobody_reading_is_no_error() {
    for args in [["--help"], ["--version"]] {
        let ended = qvirt(&args, unread(), Stdio::piped());
        assert_eq!((ended.status.code(), String::from_utf8_lossy(&ended.stderr).as_ref()), (Some(0), ""), "{args:?}");
    }
    // Nor for what goes to the standard error: the command ends as it would.
    assert_eq!(qvirt(&["no-such-command"], Stdio::null(), unread()).status.code(), Some(2));
}

#[test]
fn a_full_disk_is_told() {
    let full = || File::options().write(true).open("/dev/full").unwrap();
    let ended = qvirt(&["--help"], full(), Stdio::piped());
    let told = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(ended.status.code(), Some(1));
    assert!(told.starts_with("qvirt: cannot write the output: No space left"), "{told}");
    assert_eq!(told.lines().count(), 1, "{told}");
}
