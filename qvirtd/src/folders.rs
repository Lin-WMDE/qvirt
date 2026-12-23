// SPDX-License-Identifier: GPL-3.0-only

//! virtiofsd, the program that serves one shared folder to one machine: where it is, what it is
//! started with, and whether the folder's directory is there.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use qvirt_lib::folder::Folder;

/// Where distributions put virtiofsd: it is not in `PATH`.
const PLACES: [&str; 3] = ["/usr/lib/virtiofsd", "/usr/libexec/virtiofsd", "/usr/lib/qemu/virtiofsd"];

/// The user the guest sees every file as: the first one of a Linux system.
const GUEST_ID: u32 = 1000;
/// Every id there is, for a map that takes them all.
const ALL_IDS: u32 = u32::MAX;

/// # Errors
///
/// virtiofsd is not installed.
pub fn virtiofsd() -> Result<PathBuf, String> {
    PLACES
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| "virtiofsd is not installed: shared folders need it".to_owned())
}

/// The user and the group of the daemon, whose own the guest's files become.
///
/// # Errors
///
/// `/proc` does not say.
pub fn ids() -> Result<(u32, u32), String> {
    let own = std::fs::metadata("/proc/self").map_err(|error| format!("cannot read /proc/self: {error}"))?;
    Ok((own.uid(), own.gid()))
}

/// Whether the folder's directory is on the host and the user can read it: what a start asks for,
/// and what a machine without QEMU says of its folders.
///
/// # Errors
///
/// It is missing, no directory, or closed to the user.
pub async fn there(folder: &Folder) -> std::io::Result<()> {
    tokio::fs::read_dir(&folder.path).await.map(|_| ())
}

/// Refuses folders that are not [`there`], naming the first one; virtiofsd would end at once
/// without saying which.
///
/// # Errors
///
/// A directory is missing or closed to the user.
pub async fn present(folders: &[Folder], saved: bool) -> Result<(), String> {
    for folder in folders {
        if let Err(error) = there(folder).await {
            // A saved machine keeps the hardware it was saved with, its folders included.
            let way_out = if saved { "or discard the saved state and take the folder off the machine" } else { "or take it off the machine" };
            return Err(format!(
                "the shared folder {} is missing or cannot be read ({error}): put it back, {way_out}",
                folder.path.display()
            ));
        }
    }
    Ok(())
}

/// virtiofsd's command line for `folder`, `binary` first, listening on `socket`; `uid` and `gid`
/// are the user's.
///
/// It runs without root, in a user namespace where the user is 0 and nobody else is. Whoever
/// makes a file in the guest, it is the user's on the host, and the guest sees every file as its
/// first user's; the guest's kernel checks who may write it.
///
/// A saved state and a snapshot hold the files the guest has open as paths. `verify-handles`
/// keeps a file that took another's place meanwhile from being read and written as the old one:
/// the guest gets an error for it, as for a file that is gone (`on-error=guest-error`), and goes
/// on with the rest.
pub fn command(binary: &Path, folder: &Folder, socket: &Path, (uid, gid): (u32, u32)) -> Vec<String> {
    let mut command = vec![
        binary.to_string_lossy().into_owned(),
        format!("--shared-dir={}", folder.path.display()),
        format!("--socket-path={}", socket.display()),
        "--sandbox=namespace".to_owned(),
        format!("--uid-map=:0:{uid}:1:"),
        format!("--gid-map=:0:{gid}:1:"),
        format!("--translate-uid=squash-guest:0:0:{ALL_IDS}"),
        format!("--translate-gid=squash-guest:0:0:{ALL_IDS}"),
        format!("--translate-uid=host:0:{GUEST_ID}:1"),
        format!("--translate-gid=host:0:{GUEST_ID}:1"),
        "--migration-mode=find-paths".to_owned(),
        "--migration-confirm-paths".to_owned(),
        "--migration-verify-handles".to_owned(),
        "--migration-on-error=guest-error".to_owned(),
    ];
    if folder.read_only {
        command.push("--readonly".to_owned());
    }
    command
}

/// virtiofsd's file with its process id, which it writes beside its socket and leaves there.
pub fn pidfile(socket: &Path) -> PathBuf {
    let mut name = socket.as_os_str().to_owned();
    name.push(".pid");
    name.into()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use qvirt_lib::folder::Folder;

    use super::{command, pidfile, present};

    fn folder(path: &str) -> Folder {
        Folder { path: path.into(), tag: "docs".into(), read_only: false }
    }

    #[test]
    fn a_folder_is_served_as_the_user_s_own() {
        let binary = Path::new("/usr/lib/virtiofsd");
        let socket = Path::new("/run/user/1000/qvirt/0f4c/fs0.sock");
        let line = command(binary, &folder("/home/u/Docs, old"), socket, (1000, 1001));
        assert_eq!(
            line,
            [
                "/usr/lib/virtiofsd",
                // An argument of its own, no list: a comma is a part of the name.
                "--shared-dir=/home/u/Docs, old",
                "--socket-path=/run/user/1000/qvirt/0f4c/fs0.sock",
                "--sandbox=namespace",
                "--uid-map=:0:1000:1:",
                "--gid-map=:0:1001:1:",
                "--translate-uid=squash-guest:0:0:4294967295",
                "--translate-gid=squash-guest:0:0:4294967295",
                "--translate-uid=host:0:1000:1",
                "--translate-gid=host:0:1000:1",
                "--migration-mode=find-paths",
                "--migration-confirm-paths",
                "--migration-verify-handles",
                "--migration-on-error=guest-error",
            ]
        );
        let closed = command(binary, &Folder { read_only: true, ..folder("/home/u/Docs") }, socket, (1000, 1001));
        assert_eq!(closed.last().map(String::as_str), Some("--readonly"));
        assert_eq!(pidfile(socket), Path::new("/run/user/1000/qvirt/0f4c/fs0.sock.pid"));
    }

    #[tokio::test]
    async fn a_missing_folder_is_named() {
        let here = folder(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(present(std::slice::from_ref(&here), false).await, Ok(()));
        let gone = [here, folder("/nowhere/at all")];
        let refused = present(&gone, false).await.unwrap_err();
        assert!(refused.contains("/nowhere/at all") && refused.contains("take it off"), "{refused}");
        assert!(present(&gone, true).await.unwrap_err().contains("discard the saved state"));
        // A file in the directory's place is no folder.
        assert!(present(&[folder(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))], false).await.is_err());
    }
}
