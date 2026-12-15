// SPDX-License-Identifier: GPL-3.0-only

//! The virtio-win image: drivers and the guest agent for Windows guests. The daemon downloads
//! it once, into `~/.qvirt/drivers/`, the first time a machine with the drivers drive needs it.
//! curl does the download: it is on every Arch system (pacman needs it), and an HTTP client in
//! Rust would pull in TLS code the package build has trouble with.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// The stable build, as the virtio-win project publishes it; the server redirects to the
/// versioned file.
pub const URL: &str = "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso";
/// The image, once downloaded whole.
pub const IMAGE: &str = "virtio-win.iso";
/// The image while it is downloaded; a broken download leaves it for the next one to go on from.
const PART: &str = "virtio-win.iso.part";
/// How often the progress is looked at and reported.
pub const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

/// The size the server announces, from the headers of every response on the way through the
/// redirects: the last `Content-Length` is the file's.
pub fn content_length(headers: &str) -> Option<u64> {
    headers.lines().rev().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
    })
}

/// Asks the server for the image's size.
pub async fn size(curl: &Path) -> Option<u64> {
    let output = Command::new(curl)
        .args(["--silent", "--show-error", "--fail", "--location", "--head", "--max-time", "30", URL])
        .output()
        .await
        .ok()?;
    content_length(&String::from_utf8_lossy(&output.stdout))
}

/// A download under way.
pub struct Download {
    child: tokio::process::Child,
    pub part: PathBuf,
    image: PathBuf,
}

impl Download {
    /// Starts curl on the image, going on from a part a broken download left.
    ///
    /// # Errors
    ///
    /// The directory cannot be made, or curl cannot be started.
    pub fn start(curl: &Path, dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        let part = dir.join(PART);
        let child = Command::new(curl)
            .args(["--silent", "--show-error", "--fail", "--location", "--retry", "3", "--connect-timeout", "30"])
            .args(["--continue-at", "-", "--output"])
            .arg(&part)
            .arg(URL)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("cannot run curl: {error}"))?;
        Ok(Self { child, part, image: dir.join(IMAGE) })
    }

    /// Bytes on disk so far.
    pub fn done(&self) -> u64 {
        std::fs::metadata(&self.part).map_or(0, |metadata| metadata.len())
    }

    /// Waits for curl at most `interval`: `None` while it runs, then how it ended. A whole image
    /// takes its final name.
    pub async fn poll(&mut self, interval: Duration) -> Option<Result<(), String>> {
        let status = tokio::time::timeout(interval, self.child.wait()).await.ok()?;
        let mut error = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            let _ = stderr.read_to_string(&mut error).await;
        }
        Some(match status {
            Ok(status) if status.success() => std::fs::rename(&self.part, &self.image)
                .map_err(|error| format!("cannot move {} into place: {error}", self.part.display())),
            Ok(status) => {
                let reason = error.lines().last().unwrap_or_default().trim().to_owned();
                Err(if reason.is_empty() { format!("curl ended with {status}") } else { reason })
            }
            Err(error) => Err(format!("curl: {error}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::content_length;

    #[test]
    fn the_last_content_length_is_the_file_s() {
        let headers = "HTTP/1.1 302 Found\r\nContent-Length: 312\r\nLocation: virtio-win-0.1.285.iso\r\n\r\n\
                       HTTP/1.1 200 OK\r\ncontent-length: 754950144\r\nContent-Type: application/x-iso9660-image\r\n\r\n";
        assert_eq!(content_length(headers), Some(754_950_144));
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n\r\n"), None);
    }
}
