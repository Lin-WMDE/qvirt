// SPDX-License-Identifier: GPL-3.0-only

//! The server when what it says cannot be written.

use std::fs::File;
use std::process::{Command, Output, Stdio};

/// `qvirt-mcp` with `args` and no session bus, its output given to `stdout` and its errors to
/// `stderr`.
fn qvirt_mcp(args: &[&str], stdout: impl Into<Stdio>, stderr: impl Into<Stdio>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_qvirt-mcp"));
    command.args(args).env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    command.stdin(Stdio::null()).stdout(stdout).stderr(stderr).spawn().unwrap().wait_with_output().unwrap()
}

/// The end of a pipe nobody reads.
fn unread() -> std::io::PipeWriter {
    std::io::pipe().unwrap().1
}

#[test]
fn nobody_reading_is_no_error() {
    for args in [["--help"], ["--version"]] {
        let ended = qvirt_mcp(&args, unread(), Stdio::piped());
        assert_eq!((ended.status.code(), String::from_utf8_lossy(&ended.stderr).as_ref()), (Some(0), ""), "{args:?}");
    }
    // Nor for what goes to the standard error: the server ends as it would.
    assert_eq!(qvirt_mcp(&["--listen"], Stdio::null(), unread()).status.code(), Some(2));
    assert_eq!(qvirt_mcp(&[], Stdio::null(), unread()).status.code(), Some(1));
}

#[test]
fn a_full_disk_is_told() {
    let full = File::options().write(true).open("/dev/full").unwrap();
    let ended = qvirt_mcp(&["--help"], full, Stdio::piped());
    let told = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(ended.status.code(), Some(1));
    assert!(told.starts_with("qvirt-mcp: cannot write the output: No space left"), "{told}");
}
