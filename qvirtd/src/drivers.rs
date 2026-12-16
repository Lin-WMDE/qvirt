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
/// Where the part came from: the versioned file the stable link led to. A part of another
/// version is no beginning of this one.
const PART_SOURCE: &str = "virtio-win.iso.part.from";
/// HTTPS and nothing else, on the way through the redirects too.
const HTTPS_ONLY: [&str; 4] = ["--proto", "=https", "--proto-redir", "=https"];
/// What curl writes after the headers: the address the redirects ended at.
const URL_LINE: &str = "qvirt-url: ";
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

/// The address the redirects ended at, from the line curl writes after the headers.
fn effective_url(output: &str) -> Option<String> {
    output
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(URL_LINE))
        .map(str::trim)
        .filter(|url| url.starts_with("https://"))
        .map(str::to_owned)
}

/// The image as the server has it now: the versioned file the stable link leads to, and its size.
#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    pub size: u64,
}

/// Asks the server where the image is and how large it is; `None` when it does not say.
pub async fn probe(curl: &Path) -> Option<Source> {
    let output = Command::new(curl)
        .args(HTTPS_ONLY)
        .args(["--silent", "--show-error", "--fail", "--location", "--head", "--max-time", "30"])
        .args(["--write-out", &format!("\n{URL_LINE}%{{url_effective}}\n"), URL])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Some(Source { url: effective_url(&text)?, size: content_length(&text)? })
}

/// What a part a broken download left is good for.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    /// None there, or not the beginning of the file the server has now: the download starts afresh.
    Fresh,
    /// The beginning of the file: the download goes on from it.
    Resume,
    /// The file whole: only its name is left to change.
    Whole,
}

/// The part of `len` bytes downloaded from `from`, against the image the server has now. A
/// server that did not say leaves nothing to compare with.
fn part_of(from: Option<&str>, len: u64, source: Option<&Source>) -> Part {
    match source {
        Some(source) if len > 0 && from == Some(source.url.as_str()) => match len.cmp(&source.size) {
            std::cmp::Ordering::Less => Part::Resume,
            std::cmp::Ordering::Equal => Part::Whole,
            std::cmp::Ordering::Greater => Part::Fresh,
        },
        _ => Part::Fresh,
    }
}

/// A download under way.
pub struct Download {
    /// curl, unless the part was whole already.
    child: Option<tokio::process::Child>,
    pub part: PathBuf,
    source_file: PathBuf,
    image: PathBuf,
    /// The size the server announced, which the image must have.
    size: Option<u64>,
}

impl Download {
    /// Starts curl on the image, going on from a part a broken download of the same file left.
    ///
    /// # Errors
    ///
    /// The directory cannot be made, or curl cannot be started.
    pub fn start(curl: &Path, dir: &Path, source: Option<&Source>) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        let part = dir.join(PART);
        let source_file = dir.join(PART_SOURCE);
        let from = std::fs::read_to_string(&source_file).ok();
        let len = std::fs::metadata(&part).map_or(0, |metadata| metadata.len());
        let state = part_of(from.as_deref().map(str::trim), len, source);
        let download = |child| Self { child, part: part.clone(), source_file: source_file.clone(), image: dir.join(IMAGE), size: source.map(|source| source.size) };
        match state {
            Part::Whole => return Ok(download(None)),
            Part::Resume => {}
            Part::Fresh => {
                if let Err(error) = std::fs::remove_file(&part)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(format!("cannot remove {}: {error}", part.display()));
                }
            }
        }
        let url = source.map_or(URL, |source| source.url.as_str());
        std::fs::write(&source_file, url).map_err(|error| format!("cannot write {}: {error}", source_file.display()))?;
        let child = Command::new(curl)
            .args(HTTPS_ONLY)
            .args(["--silent", "--show-error", "--fail", "--location", "--retry", "3", "--connect-timeout", "30"])
            .args(["--continue-at", "-", "--output"])
            .arg(&part)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("cannot run curl: {error}"))?;
        Ok(download(Some(child)))
    }

    /// Bytes on disk so far.
    pub fn done(&self) -> u64 {
        std::fs::metadata(&self.part).map_or(0, |metadata| metadata.len())
    }

    /// Waits for curl at most `interval`: `None` while it runs, then how it ended. A whole image
    /// takes its final name.
    pub async fn poll(&mut self, interval: Duration) -> Option<Result<(), String>> {
        let ended = match &mut self.child {
            Some(child) => {
                let status = tokio::time::timeout(interval, child.wait()).await.ok()?;
                let mut error = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut error).await;
                }
                match status {
                    Ok(status) if status.success() => Ok(()),
                    Ok(status) => {
                        let reason = error.lines().last().unwrap_or_default().trim().to_owned();
                        Err(if reason.is_empty() { format!("curl ended with {status}") } else { reason })
                    }
                    Err(error) => Err(format!("curl: {error}")),
                }
            }
            None => Ok(()),
        };
        Some(ended.and_then(|()| self.finish()))
    }

    /// Gives the whole image its name. One of another size than announced is broken and goes.
    fn finish(&self) -> Result<(), String> {
        let got = self.done();
        if let Some(size) = self.size
            && got != size
        {
            let _ = std::fs::remove_file(&self.part);
            let _ = std::fs::remove_file(&self.source_file);
            return Err(format!("the image came with {got} bytes, the server announced {size}"));
        }
        std::fs::rename(&self.part, &self.image)
            .map_err(|error| format!("cannot move {} into place: {error}", self.part.display()))?;
        let _ = std::fs::remove_file(&self.source_file);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Part, Source, content_length, effective_url, part_of};

    #[test]
    fn the_address_is_where_the_redirects_ended() {
        let output = "HTTP/1.1 302 Found\r\nLocation: x\r\n\r\nHTTP/1.1 200 OK\r\n\r\n\n\
                      qvirt-url: https://fedorapeople.org/archive-virtio/virtio-win-0.1.285-1/virtio-win.iso\n";
        assert_eq!(
            effective_url(output).as_deref(),
            Some("https://fedorapeople.org/archive-virtio/virtio-win-0.1.285-1/virtio-win.iso")
        );
        assert_eq!(effective_url("qvirt-url: http://example.org/x.iso\n"), None);
        assert_eq!(effective_url("HTTP/1.1 200 OK\r\n"), None);
    }

    #[test]
    fn a_part_goes_on_only_as_the_beginning_of_the_same_file() {
        let source = Source { url: "https://host/0.1.285/virtio-win.iso".into(), size: 100 };
        let same = Some(source.url.as_str());
        assert_eq!(part_of(same, 40, Some(&source)), Part::Resume);
        assert_eq!(part_of(same, 100, Some(&source)), Part::Whole);
        assert_eq!(part_of(same, 140, Some(&source)), Part::Fresh);
        assert_eq!(part_of(same, 0, Some(&source)), Part::Fresh);
        // A part of the version before, one of unknown origin, a server that did not say.
        assert_eq!(part_of(Some("https://host/0.1.271/virtio-win.iso"), 40, Some(&source)), Part::Fresh);
        assert_eq!(part_of(None, 40, Some(&source)), Part::Fresh);
        assert_eq!(part_of(same, 40, None), Part::Fresh);
    }

    #[test]
    fn the_last_content_length_is_the_file_s() {
        let headers = "HTTP/1.1 302 Found\r\nContent-Length: 312\r\nLocation: virtio-win-0.1.285.iso\r\n\r\n\
                       HTTP/1.1 200 OK\r\ncontent-length: 754950144\r\nContent-Type: application/x-iso9660-image\r\n\r\n";
        assert_eq!(content_length(headers), Some(754_950_144));
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n\r\n"), None);
    }
}
