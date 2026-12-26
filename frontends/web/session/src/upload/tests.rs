// SPDX-License-Identifier: GPL-3.0-only

use std::fs::File;
use std::io;
use std::path::PathBuf;

use axum::body::{Body, Bytes};
use futures_util::stream;
use qvirt_web_text::Text;
use tokio::sync::mpsc;

use super::{PART, Part, Uploads, tidy};
use crate::store::Store;

/// A directory of the test's own, with what is in it at the end.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!("qvirt-web-upload-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        Self(directory)
    }

    fn files(&self) -> Vec<(String, usize)> {
        let mut files: Vec<_> = std::fs::read_dir(&self.0)
            .map(|entries| entries.flatten().map(|entry| (entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).expect("read").len())).collect())
            .unwrap_or_default();
        files.sort();
        files
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn words() -> Text {
    Text::new("en")
}

/// A body that comes piece by piece as the test sends them.
fn piecemeal() -> (mpsc::Sender<io::Result<Bytes>>, Body) {
    let (sender, receiver) = mpsc::channel(1);
    (sender, Body::from_stream(stream::unfold(receiver, |mut receiver| async { Some((receiver.recv().await?, receiver)) })))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_is_there_once_all_of_it_has_come() {
    let place = Place::new("whole");
    let (uploads, words) = (Uploads::default(), words());
    let (sender, body) = piecemeal();
    let taking = async { uploads.take(Store::Images, place.0.clone(), "a b.iso".into(), 6, body, &words).await };
    let sending = async {
        sender.send(Ok("abc".into())).await.expect("taken");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let half = (place.files(), uploads.follow().borrow().len());
        sender.send(Ok("def".into())).await.expect("taken");
        drop(sender);
        half
    };
    let (taken, (half, listed)) = tokio::join!(taking, sending);
    assert_eq!((taken, listed), (Ok(()), 1));
    // Its room is taken from the start, under a name nobody is shown.
    assert!(half.len() == 1 && half[0].0.starts_with(PART), "{half:?}");
    assert_eq!(place.files(), [("a b.iso".to_owned(), 6)]);
    assert_eq!(std::fs::read(place.0.join("a b.iso")).expect("read"), b"abcdef");
    assert!(uploads.follow().borrow().is_empty() && uploads.is_lost(Store::Images, "a b.iso"));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_does_not_come_whole_leaves_nothing() {
    let place = Place::new("broken");
    let (uploads, words) = (Uploads::default(), words());
    // The connection breaks; it ends too early; it brings more than was said.
    let (sender, broken) = piecemeal();
    sender.try_send(Ok("abc".into())).expect("taken");
    let breaking = async {
        sender.send(Err(io::ErrorKind::ConnectionReset.into())).await.expect("taken");
        drop(sender);
    };
    let (taken, ()) = tokio::join!(uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 6, broken, &words), breaking);
    assert_eq!(taken, Err(words.image_broken()));
    for body in ["abc", "abcdefgh"] {
        assert_eq!(uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 6, Body::from(body), &words).await, Err(words.image_broken()));
    }
    assert_eq!(place.files(), []);
    // The last attempt alone is in the list, with why.
    let listed: Vec<_> = uploads.follow().borrow().iter().map(|upload| (upload.name.clone(), upload.failed.clone())).collect();
    assert_eq!(listed, [("a.iso".to_owned(), Some(words.image_broken()))]);
    assert!(!uploads.is_lost(Store::Images, "a.iso"));
    assert_eq!(uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 3, Body::from("abc"), &words).await, Ok(()));
    assert!(uploads.follow().borrow().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn no_image_is_written_over_and_no_name_leads_elsewhere() {
    let place = Place::new("names");
    let (uploads, words) = (Uploads::default(), words());
    std::fs::create_dir(&place.0).expect("made");
    std::fs::write(place.0.join("a.iso"), "old").expect("written");
    // A link that leads nowhere is a name too.
    std::os::unix::fs::symlink("/nowhere", place.0.join("link.iso")).expect("linked");
    for (name, why) in [("a.iso", words.image_exists()), ("link.iso", words.image_exists()), ("../a.iso", words.image_name()), (".a.iso", words.image_name()), ("", words.image_name())] {
        assert_eq!(uploads.take(Store::Images, place.0.clone(), name.into(), 3, Body::from("new"), &words).await, Err(why), "{name}");
    }
    // The answer does not wait for a file nobody will take.
    let (sender, body) = piecemeal();
    assert_eq!(uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 3, body, &words).await, Err(words.image_exists()));
    drop(sender);
    // A machine comes in one file or not at all.
    assert_eq!(uploads.take(Store::Imports, place.0.clone(), "a.vbox".into(), 3, Body::from("new"), &words).await, Err(words.import_kind()));
    assert_eq!(std::fs::read(place.0.join("a.iso")).expect("read"), b"old");
    assert_eq!(std::fs::read_dir(&place.0).expect("read").count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_stops_an_upload() {
    let place = Place::new("stopped");
    let (uploads, words) = (Uploads::default(), words());
    let (sender, body) = piecemeal();
    sender.try_send(Ok("abc".into())).expect("taken");
    let stopping = async {
        let mut list = uploads.follow();
        let id = list.wait_for(|list| !list.is_empty()).await.expect("listed")[0].id;
        // A second of the same name does not get in the first one's way.
        let second = uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 3, Body::from("new"), &words).await;
        assert_eq!(second, Err(words.image_exists()));
        uploads.remove(id);
    };
    let (taken, ()) = tokio::join!(uploads.take(Store::Images, place.0.clone(), "a.iso".into(), 6, body, &words), stopping);
    assert!(taken.is_err());
    assert_eq!(place.files(), []);
    let refused = uploads.follow().borrow()[0].id;
    uploads.remove(refused);
    // The browser will say that it did not get there: that is no news.
    assert!(uploads.follow().borrow().is_empty() && !uploads.is_lost(Store::Images, "a.iso") && uploads.is_lost(Store::Images, "b.iso"));
}

#[test]
fn what_a_session_left_is_deleted_by_the_next() {
    let place = Place::new("left");
    std::fs::create_dir(&place.0).expect("made");
    for name in [&format!("{PART}1-0"), ".other", "a.iso"] {
        File::create(place.0.join(name)).expect("made");
    }
    let part = Part::new(&place.0).expect("made");
    tidy(&place.0);
    let mut left: Vec<_> = place.files().into_iter().map(|(name, _)| name).collect();
    left.retain(|name| *name != part.path.file_name().expect("a name").to_string_lossy());
    assert_eq!(left, [".other", "a.iso"]);
    assert!(part.path.exists());
    drop(part);
    assert_eq!(place.files().len(), 2);
}

#[test]
fn a_full_disk_is_known_before_the_file_comes() {
    let place = Place::new("full");
    std::fs::create_dir(&place.0).expect("made");
    let part = Part::new(&place.0).expect("made");
    let refused = part.reserve(&place.0, 1 << 62);
    assert!(refused.is_err_and(|error| error.kind() == io::ErrorKind::StorageFull));
    assert_eq!(part.file.metadata().expect("a file").len(), 0);
    part.reserve(&place.0, 4096).expect("room");
}
