// SPDX-License-Identifier: GPL-3.0-only

//! The images browsers send into `~/.qvirt/iso`. A file is written beside its place under a
//! hidden name and moved there once it is whole, so a half of one is never offered to a machine.
//! How far each is belongs to the session and not to the page that sends it: every open page
//! shows it.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::body::{Body, Bytes};
use futures_util::StreamExt;
use qvirt_web_text::Text;
use rustix::fs::FallocateFlags;
use rustix::io::Errno;
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::interval;

use crate::images;

/// The hidden files of uploads begin with it.
const PART: &str = ".upload-";
/// How many pieces wait for the disk; a browser faster than it waits as well.
const WAITING: usize = 8;
/// How often the pages are told how far an upload is.
const TELL: Duration = Duration::from_millis(250);

/// An image on its way, or one that did not get there.
#[derive(Clone)]
pub struct Upload {
    pub id: u64,
    pub name: String,
    pub total: u64,
    pub received: u64,
    /// Why it is not there; it stays in the list until somebody takes it out.
    pub failed: Option<String>,
    stop: Arc<Notify>,
}

/// Why an image is not there.
#[derive(Debug)]
enum Failure {
    Name,
    Exists,
    /// The browser went away.
    Broken,
    /// Somebody took it out of the list.
    Stopped,
    Disk(io::Error),
}

impl Failure {
    fn words(&self, words: &Text) -> String {
        match self {
            Self::Name => words.image_name(),
            Self::Exists => words.image_exists(),
            Self::Broken | Self::Stopped => words.image_broken(),
            Self::Disk(error) if matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => words.image_space(),
            Self::Disk(error) => error.to_string(),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

#[derive(Default)]
pub struct Uploads {
    list: watch::Sender<Vec<Upload>>,
    /// The names of those somebody ended.
    stopped: Mutex<HashSet<String>>,
}

impl Uploads {
    pub fn follow(&self) -> watch::Receiver<Vec<Upload>> {
        self.list.subscribe()
    }

    fn stopped(&self) -> MutexGuard<'_, HashSet<String>> {
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `id` out of the list; one that is on its way ends.
    pub fn remove(&self, id: u64) {
        self.list.send_if_modified(|uploads| {
            let before = uploads.len();
            uploads.retain(|upload| {
                let gone = upload.id == id;
                if gone {
                    self.stopped().insert(upload.name.clone());
                    upload.stop.notify_one();
                }
                !gone
            });
            uploads.len() != before
        });
    }

    /// Whether nothing is known of an upload of `name` that did not get there: it is not in the
    /// list, and nobody took it out.
    pub fn is_lost(&self, name: &str) -> bool {
        !self.list.borrow().iter().any(|upload| upload.name == name) && !self.stopped().contains(name)
    }

    /// Takes `body`, `total` bytes, as the image `name` of `directory`; why not, in words.
    pub async fn take(&self, directory: PathBuf, name: String, total: u64, body: Body, words: &Text) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::new(Notify::new());
        let mut twice = false;
        self.stopped().remove(&name);
        self.list.send_modify(|uploads| {
            twice = uploads.iter().any(|upload| upload.name == name && upload.failed.is_none());
            // Another attempt takes the place of one that failed.
            uploads.retain(|upload| upload.name != name || upload.failed.is_none());
            uploads.push(Upload { id, name: name.clone(), total, received: 0, failed: None, stop: Arc::clone(&stop) });
        });
        let taken = if twice { Err(Failure::Exists) } else { self.write(id, directory, name, total, body, &stop).await };
        let failed = taken.as_ref().err().map(|failure| failure.words(words));
        self.list.send_modify(|uploads| match &failed {
            Some(_) => uploads.iter_mut().filter(|upload| upload.id == id).for_each(|upload| upload.failed.clone_from(&failed)),
            None => uploads.retain(|upload| upload.id != id),
        });
        match &taken {
            Err(Failure::Disk(error)) => tracing::warn!("an upload was not written: {error}"),
            Err(failure) => tracing::debug!("an upload did not get there: {failure:?}"),
            Ok(()) => {}
        }
        failed.map_or(Ok(()), Err)
    }

    async fn write(&self, id: u64, directory: PathBuf, name: String, total: u64, body: Body, stop: &Notify) -> Result<(), Failure> {
        if !images::is_name(&name) {
            return Err(Failure::Name);
        }
        let (pieces, coming) = mpsc::channel(WAITING);
        let writing = tokio::task::spawn_blocking(move || write(&directory, &name, total, coming));
        // The writer puts the image in its place only when all of it has come, so an end of any
        // other kind needs no word to it.
        let come = self.receive(id, body, pieces, stop).await;
        let written = writing.await.map_err(io::Error::other)?;
        come.and(written)
    }

    /// Hands what comes on to the writer until all has come or the writer takes no more.
    async fn receive(&self, id: u64, body: Body, pieces: mpsc::Sender<Bytes>, stop: &Notify) -> Result<(), Failure> {
        let mut body = body.into_data_stream();
        let mut received = 0;
        let mut ticks = interval(TELL);
        loop {
            let piece = tokio::select! {
                piece = body.next() => piece,
                () = stop.notified() => return Err(Failure::Stopped),
                // It has refused, before anything came: its own error says why.
                () = pieces.closed() => return Ok(()),
                _ = ticks.tick() => {
                    self.received(id, received);
                    continue;
                }
            };
            let piece = match piece {
                Some(Ok(piece)) => piece,
                Some(Err(_)) => return Err(Failure::Broken),
                None => break,
            };
            received += piece.len() as u64;
            if pieces.send(piece).await.is_err() {
                return Ok(());
            }
        }
        // The disk may still be at it.
        self.received(id, received);
        Ok(())
    }

    fn received(&self, id: u64, received: u64) {
        self.list.send_if_modified(|uploads| {
            let upload = uploads.iter_mut().find(|upload| upload.id == id && upload.received != received);
            upload.map(|upload| upload.received = received).is_some()
        });
    }
}

/// A file being written, locked so that [`tidy`] of another session leaves it; gone when it is
/// let go of before its time.
struct Part {
    path: PathBuf,
    file: File,
}

impl Part {
    fn new(directory: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = directory.join(format!("{PART}{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let part = Self { file: File::create_new(&path)?, path };
        if let Err(error) = part.file.lock() {
            // A file system without locks: nobody takes the file for an old one there either.
            tracing::debug!("{}: {error}", part.path.display());
        }
        Ok(part)
    }

    /// Takes the room for all of the file now, so that a full disk is known before gigabytes
    /// have come. A file system that cannot goes without.
    fn reserve(&self, directory: &Path, total: u64) -> io::Result<()> {
        if total == 0 {
            return Ok(());
        }
        // Asked first: ext4 would fill the disk to the last block before it says no, under the
        // machines that write to theirs.
        if images::free(directory)? < total {
            return Err(io::ErrorKind::StorageFull.into());
        }
        match rustix::fs::fallocate(&self.file, FallocateFlags::empty(), 0, total) {
            Err(error @ (Errno::NOSPC | Errno::DQUOT | Errno::FBIG)) => Err(error.into()),
            _ => Ok(()),
        }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // Once it is in its place there is nothing here.
        if let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("{} stays: {error}", self.path.display());
        }
    }
}

/// Writes what comes as the image `name` of `directory`, if it comes to `total` bytes.
fn write(directory: &Path, name: &str, total: u64, mut pieces: mpsc::Receiver<Bytes>) -> Result<(), Failure> {
    let place = directory.join(name);
    let is_there = || place.symlink_metadata().is_ok();
    images::make(directory)?;
    if is_there() {
        return Err(Failure::Exists);
    }
    let mut part = Part::new(directory)?;
    part.reserve(directory, total)?;
    let mut written = 0;
    while let Some(piece) = pieces.blocking_recv() {
        part.file.write_all(&piece)?;
        written += piece.len() as u64;
    }
    if written != total {
        return Err(Failure::Broken);
    }
    // Or a power cut leaves an image of the right name and size with nothing in it.
    part.file.sync_data()?;
    if is_there() {
        return Err(Failure::Exists);
    }
    std::fs::rename(&part.path, &place)?;
    Ok(())
}

/// Deletes what uploads that ended with their session left in `directory`.
pub fn tidy(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else { return };
    for entry in entries.flatten().filter(|entry| entry.file_name().to_str().is_some_and(|name| name.starts_with(PART))) {
        // One that another session of the user is writing is locked.
        if File::open(entry.path()).is_ok_and(|file| file.try_lock().is_ok())
            && let Err(error) = std::fs::remove_file(entry.path())
        {
            tracing::warn!("{} stays: {error}", entry.path().display());
        }
    }
}

#[cfg(test)]
mod tests;
