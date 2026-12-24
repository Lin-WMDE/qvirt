// SPDX-License-Identifier: GPL-3.0-only

//! The installer of `WinFsp`, the file system layer virtiofs needs in a Windows guest. The daemon
//! downloads one release, whose sum it knows, the first time a guest needs it, and keeps it in
//! `~/.qvirt/drivers/` beside the virtio-win image. `WinFsp` is Copyright (C) Bill Zissimopoulos;
//! its licence lets free software hand on the unmodified installer.

use std::path::Path;
use std::process::Stdio;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The release's file, which is its name in `~/.qvirt/drivers/` and in the guest too.
pub const FILE: &str = "winfsp-2.2.26323.msi";
const URL: &str = "https://github.com/winfsp/winfsp/releases/download/v2.2/winfsp-2.2.26323.msi";
const SHA256: &str = "36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19";
const SIZE: &str = "2220032";

/// The installer's bytes, checked against its sum, downloaded unless it is in `dir`. Two of these
/// at once would write one file: the caller sees to that.
///
/// # Errors
///
/// It does not download, or what came is another file.
pub async fn installer(curl: &Path, dir: &Path) -> Result<Vec<u8>, String> {
    let file = dir.join(FILE);
    if let Some(data) = sound(&file).await? {
        return Ok(data);
    }
    tracing::info!("downloading {URL}");
    tokio::fs::create_dir_all(dir).await.map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let part = dir.join(format!("{FILE}.part"));
    let output = Command::new(curl)
        .args(["--proto", "=https", "--proto-redir", "=https", "--silent", "--show-error", "--fail", "--location"])
        .args(["--retry", "3", "--connect-timeout", "30", "--max-time", "300", "--max-filesize", SIZE, "--output"])
        .arg(&part)
        .arg(URL)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| format!("cannot run curl: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("WinFsp did not download: {}", error.lines().last().unwrap_or("curl failed").trim()));
    }
    let Some(data) = sound(&part).await? else {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!("{URL} gave another file than WinFsp's release: it is not installed"));
    };
    tokio::fs::rename(&part, &file).await.map_err(|error| format!("cannot move {} into place: {error}", part.display()))?;
    Ok(data)
}

/// The bytes of `file` if it is the release; `None` for no file and for another one.
async fn sound(file: &Path) -> Result<Option<Vec<u8>>, String> {
    let data = match tokio::fs::read(file).await {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read {}: {error}", file.display())),
    };
    let same = sum(&data).await.map_err(|error| format!("cannot run sha256sum: {error}"))? == SHA256;
    if !same {
        tracing::warn!("{} is not WinFsp's release", file.display());
    }
    Ok(same.then_some(data))
}

/// The SHA-256 sum of `data`, by the program the sums of imported appliances are checked with. It
/// gets the bytes themselves, so what is checked is what goes into the guest.
async fn sum(data: &[u8]) -> std::io::Result<String> {
    let mut child = Command::new("sha256sum").stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(data).await?;
    }
    let output = child.wait_with_output().await?;
    Ok(String::from_utf8_lossy(&output.stdout).split_whitespace().next().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::{FILE, SHA256, URL, sound, sum};

    #[tokio::test]
    async fn only_the_release_itself_goes_into_a_guest() {
        assert!(URL.starts_with("https://") && URL.ends_with(FILE) && SHA256.len() == 64);
        assert_eq!(sum(b"abc").await.unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let file = std::env::temp_dir().join(format!("qvirtd-winfsp-{}", std::process::id()));
        assert_eq!(sound(&file).await, Ok(None));
        std::fs::write(&file, "another file").unwrap();
        assert_eq!(sound(&file).await, Ok(None));
        std::fs::remove_file(&file).unwrap();
    }
}
