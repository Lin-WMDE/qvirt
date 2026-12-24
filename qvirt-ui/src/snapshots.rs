// SPDX-License-Identifier: GPL-3.0-only

//! The page of a machine's snapshots: its lines, what stands in the way of a new one, the
//! questions a window asks before it does anything, and what the answers have the daemon do. The
//! window draws them and keeps the clock of its own calls.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use qvirt_lib::hardware::Hardware;
use qvirt_lib::snapshot::{Obstacle, SnapshotInfo, Snapshots, obstacle};
use qvirt_lib::storage::{DiskInfo, Format};
use qvirt_lib::{ManagerProxy, State, describe};

use crate::text::file_name;
use crate::{fl, units};

/// The longest name the daemon takes, in characters.
const NAME_MAX: usize = 64;

/// A snapshot in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub id: String,
    pub name: String,
    /// When it was taken, what it holds, and whether the machine goes on from it.
    pub text: String,
    /// It can be deleted: not while going back to it is not finished.
    pub deletable: bool,
}

/// What the page shows of a machine's snapshots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Going back to a snapshot did not finish, and what to do; the user is to put it right.
    pub unfinished: Option<String>,
    /// Why the machine cannot have a snapshot taken. The ones it has are gone back to all the same.
    pub obstacle: Option<String>,
    /// The newest first.
    pub lines: Vec<Line>,
}

impl Page {
    /// The page of a machine with this hardware and these disks, the times in the user's zone.
    #[must_use]
    pub fn of(snapshots: &Snapshots, hardware: &Hardware, disks: &[DiskInfo]) -> Self {
        Self::in_zone(snapshots, hardware, disks, &TimeZone::system())
    }

    fn in_zone(snapshots: &Snapshots, hardware: &Hardware, disks: &[DiskInfo], zone: &TimeZone) -> Self {
        // A format this build does not know has no snapshots it knows of.
        let formats = disks.iter().map(|disk| (Format::parse(&disk.format).unwrap_or(Format::Raw), disk.read_only));
        let obstacle = obstacle(hardware, formats).map(|obstacle| match obstacle {
            Obstacle::Board => fl!("snapshot-no-board"),
            Obstacle::Disk(index) => {
                let (disk, number) = (&disks[index], index + 1);
                fl!("snapshot-no-disk", number = number, file = file_name(&disk.file), format = disk.format.clone())
            }
        });
        let unfinished = (!snapshots.going.is_empty()).then(|| {
            let name = snapshots.with_id(&snapshots.going).map_or(&snapshots.going, |snapshot| &snapshot.name);
            fl!("snapshot-unfinished", name = name.clone())
        });
        let lines = snapshots.list.iter().rev().map(|snapshot| Line {
            id: snapshot.id.clone(),
            name: snapshot.name.clone(),
            text: text(snapshot, snapshot.id == snapshots.current, zone),
            deletable: snapshot.id != snapshots.going,
        });
        Self { unfinished, obstacle, lines: lines.collect() }
    }

    /// The machine can have a snapshot taken.
    #[must_use]
    pub fn can_take(&self) -> bool {
        self.unfinished.is_none() && self.obstacle.is_none()
    }
}

/// The line under a snapshot's name.
fn text(snapshot: &SnapshotInfo, current: bool, zone: &TimeZone) -> String {
    let date = date(snapshot.created, zone);
    let text = if snapshot.memory_bytes > 0 {
        fl!("snapshot-memory", date = date, size = units::size(snapshot.memory_bytes))
    } else {
        fl!("snapshot-off", date = date)
    };
    if current { format!("{text}. {}", fl!("snapshot-current")) } else { text }
}

/// A moment, in seconds since the Unix epoch, as the interface's language writes it.
fn date(seconds: i64, zone: &TimeZone) -> String {
    let moment = Timestamp::from_second(seconds).unwrap_or_default().to_zoned_datetime(zone.clone());
    let part = |format: &str| moment.strftime(format).to_string();
    fl!("date-time", day = part("%d"), month = part("%m"), year = part("%Y"), time = part("%H:%M"))
}

/// What a new snapshot is called unless the user says otherwise: the first number after as many
/// as there are that no snapshot is called by.
fn free_name(snapshots: &Snapshots) -> String {
    let mut number = snapshots.list.len() + 1;
    loop {
        let name = fl!("snapshot-name", number = number);
        if snapshots.named(&name).is_none() {
            return name;
        }
        number += 1;
    }
}

/// What a window asks before it changes anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// How the new snapshot is called.
    Take { name: String },
    Restore {
        id: String,
        name: String,
        /// The guest's memory is in it.
        memory: bool,
        /// A snapshot of the present state is taken first, what the switch says; no switch for a
        /// machine that cannot have one.
        first: Option<bool>,
    },
    Delete { id: String, name: String },
}

impl Question {
    #[must_use]
    pub fn take(snapshots: &Snapshots) -> Self {
        Self::Take { name: free_name(snapshots) }
    }

    /// Before going back to the snapshot `id`; `can_take` is [`Page::can_take`].
    #[must_use]
    pub fn restore(snapshots: &Snapshots, id: &str, can_take: bool) -> Option<Self> {
        let snapshot = snapshots.with_id(id)?;
        Some(Self::Restore {
            id: snapshot.id.clone(),
            name: snapshot.name.clone(),
            memory: snapshot.memory_bytes > 0,
            first: can_take.then_some(true),
        })
    }

    #[must_use]
    pub fn delete(snapshots: &Snapshots, id: &str) -> Option<Self> {
        let snapshot = snapshots.with_id(id)?;
        Some(Self::Delete { id: snapshot.id.clone(), name: snapshot.name.clone() })
    }

    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Take { .. } => fl!("snapshot-take-title"),
            Self::Restore { name, .. } => fl!("snapshot-restore-title", name = name.clone()),
            Self::Delete { name, .. } => fl!("snapshot-delete-title", name = name.clone()),
        }
    }

    /// What happens to a machine in this state; none for one there is nothing to say of.
    #[must_use]
    pub fn body(&self, state: Option<State>) -> Option<String> {
        let alive = state.is_some_and(State::alive);
        match self {
            Self::Take { .. } => (state == Some(State::Running)).then(|| fl!("snapshot-take-body")),
            Self::Restore { memory, first, .. } => {
                let mut body = vec![fl!("snapshot-restore-body")];
                if *first != Some(true) {
                    body.push(fl!("snapshot-restore-lost"));
                }
                if alive {
                    body.push(if *memory { fl!("snapshot-restore-starts") } else { fl!("snapshot-restore-off") });
                }
                Some(body.join(" "))
            }
            Self::Delete { .. } => Some(fl!("snapshot-delete-body")),
        }
    }

    /// The name of the button that says yes.
    #[must_use]
    pub fn confirm(&self) -> String {
        match self {
            Self::Take { .. } => fl!("create"),
            Self::Restore { .. } => fl!("snapshot-restore"),
            Self::Delete { .. } => fl!("delete"),
        }
    }

    /// What is wrong with the answer, for words under the field. A name still empty has none, but
    /// no [`Question::request`] either.
    #[must_use]
    pub fn problem(&self, snapshots: &Snapshots) -> Option<String> {
        let Self::Take { name } = self else {
            return None;
        };
        let name = name.trim();
        if name.chars().count() > NAME_MAX {
            Some(fl!("snapshot-name-long", max = NAME_MAX))
        } else {
            snapshots.named(name).map(|_| fl!("snapshot-name-taken"))
        }
    }

    /// What the daemon is to do on yes; `None` while the answer will not do.
    #[must_use]
    pub fn request(&self, snapshots: &Snapshots) -> Option<Request> {
        match self {
            Self::Take { name } => {
                let name = name.trim();
                (!name.is_empty() && self.problem(snapshots).is_none()).then(|| Request::Take { name: name.to_owned() })
            }
            Self::Restore { id, first, .. } => {
                Some(Request::Restore { id: id.clone(), first: (*first == Some(true)).then(|| free_name(snapshots)) })
            }
            Self::Delete { id, .. } => Some(Request::Delete { id: id.clone() }),
        }
    }
}

/// What a window has the daemon do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Take { name: String },
    /// `first` is the name of the snapshot of the present state to take before it.
    Restore { id: String, first: Option<String> },
    Delete { id: String },
}

impl Request {
    /// What the page says while it is being done to a machine that was in this state.
    #[must_use]
    pub fn progress(&self, state: Option<State>) -> String {
        match self {
            Self::Take { .. } if state == Some(State::Running) => fl!("snapshot-taking-running"),
            Self::Take { .. } => fl!("snapshot-taking"),
            Self::Restore { .. } => fl!("snapshot-restoring"),
            Self::Delete { .. } => fl!("snapshot-deleting"),
        }
    }

    /// Does it to the machine `uuid`.
    ///
    /// # Errors
    /// What the daemon refused, in words. A machine whose present state could not be taken first
    /// does not go back.
    pub async fn run(self, manager: &ManagerProxy<'_>, uuid: &str) -> Result<(), String> {
        let done = match self {
            Self::Take { name } => manager.create_snapshot(uuid, &name).await.map(drop),
            Self::Restore { id, first } => {
                if let Some(name) = first {
                    manager.create_snapshot(uuid, &name).await.map_err(|error| describe(&error))?;
                }
                manager.restore_snapshot(uuid, &id).await
            }
            Self::Delete { id } => manager.delete_snapshot(uuid, &id).await,
        };
        done.map_err(|error| describe(&error))
    }
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;
    use qvirt_lib::State;
    use qvirt_lib::hardware::{Board, Hardware};
    use qvirt_lib::snapshot::{SnapshotInfo, Snapshots};
    use qvirt_lib::storage::DiskInfo;

    use super::{Page, Question, Request};

    fn snapshot(id: &str, name: &str, memory_bytes: u64) -> SnapshotInfo {
        SnapshotInfo { id: id.into(), name: name.into(), created: 1_798_115_467, memory_bytes, ..SnapshotInfo::default() }
    }

    fn two() -> Snapshots {
        Snapshots { current: "b".into(), going: String::new(), list: vec![snapshot("a", "clean", 0), snapshot("b", "Snapshot 3", 3 << 30)] }
    }

    fn disk(format: &str, read_only: bool) -> DiskInfo {
        DiskInfo { file: format!("/srv/{format}.img"), format: format.into(), read_only, ..DiskInfo::default() }
    }

    #[test]
    fn the_newest_snapshot_is_first_and_its_time_the_users() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let page = Page::in_zone(&two(), &Hardware::default(), &[disk("qcow2", false), disk("raw", true)], &zone);
        assert!(page.can_take());
        assert_eq!(page.lines.iter().map(|line| line.name.as_str()).collect::<Vec<_>>(), ["Snapshot 3", "clean"]);
        assert!(page.lines[0].text.starts_with("2026-12-24 14:31, ") && page.lines[0].text.contains("\u{a0}GB"), "{}", page.lines[0].text);
        // The machine goes on from the first of them only.
        assert!(page.lines[0].text.contains(". ") && !page.lines[1].text.contains(". "), "{}", page.lines[1].text);
    }

    #[test]
    fn what_stands_in_the_way_is_named() {
        let page = |snapshots: &Snapshots, hardware, disks: &[DiskInfo]| Page::in_zone(snapshots, &hardware, disks, &TimeZone::UTC);
        let raw = page(&two(), Hardware::default(), &[disk("qcow2", false), disk("raw", false)]);
        let text = raw.obstacle.as_ref().expect("an obstacle");
        assert!(text.contains('2') && text.contains("raw.img") && !raw.can_take() && raw.lines.len() == 2);
        assert!(page(&two(), Hardware::default(), &[disk("qed", false)]).obstacle.is_some());
        assert!(page(&two(), Board::Raspi4b.hardware(), &[]).obstacle.is_some());
        // Half-way back to one: no new one, and that one stays.
        let half = page(&Snapshots { going: "a".into(), ..two() }, Hardware::default(), &[]);
        assert!(half.unfinished.as_ref().is_some_and(|text| text.contains("clean")) && !half.can_take());
        assert_eq!(half.lines.iter().map(|line| line.deletable).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn a_new_snapshot_has_a_name_no_other_has() {
        let Question::Take { name } = Question::take(&two()) else { unreachable!() };
        assert_eq!(name, "Snapshot 4");
        let take = |name: &str| Question::Take { name: name.into() };
        assert_eq!(take(" new ").request(&two()), Some(Request::Take { name: "new".into() }));
        assert!(take(" ").request(&two()).is_none() && take(" ").problem(&two()).is_none());
        for wrong in ["clean ", &"x".repeat(65)] {
            assert!(take(wrong).problem(&two()).is_some() && take(wrong).request(&two()).is_none());
        }
    }

    #[test]
    fn going_back_takes_the_present_state_first_unless_told_not_to() {
        let snapshots = two();
        let Some(Question::Restore { id, name, memory, first }) = Question::restore(&snapshots, "b", true) else { unreachable!() };
        assert_eq!((id.as_str(), memory, first), ("b", true, Some(true)));
        let request = |first| Question::Restore { id: id.clone(), name: name.clone(), memory, first }.request(&snapshots);
        assert_eq!(request(Some(true)), Some(Request::Restore { id: "b".into(), first: Some("Snapshot 4".into()) }));
        assert_eq!(request(Some(false)), Some(Request::Restore { id: "b".into(), first: None }));
        // One that cannot have a snapshot taken is not offered it.
        let alone = Question::restore(&snapshots, "a", false).expect("the snapshot is there");
        assert_eq!(alone.request(&snapshots), Some(Request::Restore { id: "a".into(), first: None }));
        assert_eq!((Question::restore(&snapshots, "c", true), Question::delete(&snapshots, "c")), (None, None));
        // Only a machine that runs is told what becomes of its running.
        let stopped = alone.body(Some(State::Stopped)).expect("words");
        let running = alone.body(Some(State::Running)).expect("words");
        assert!(running.starts_with(&stopped) && running.len() > stopped.len());
        // The present state is lost unless a snapshot of it is taken first.
        let lost = |first| {
            let question = Question::Restore { id: id.clone(), name: name.clone(), memory, first };
            question.body(Some(State::Running)).is_some_and(|body| body.contains("will be lost"))
        };
        assert_eq!([None, Some(false), Some(true)].map(lost), [true, true, false]);
        assert!(Question::take(&snapshots).body(Some(State::Paused)).is_none());
    }
}
