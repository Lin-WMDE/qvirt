// SPDX-License-Identifier: GPL-3.0-only

//! What an assistant may do: the levels of tools the options turn on, the group it is held to,
//! the directories of the host whose files it may give a machine, and the checks of what it
//! asks for. The daemon does not tell one caller from another; the boundary is here.

use std::path::{Path, PathBuf};

use qvirt_lib::folder::FolderInfo;
use qvirt_lib::group;
use qvirt_lib::network::{Mode, NetworkInfo};
use qvirt_lib::storage::{DiskInfo, Storage};
use qvirt_lib::swap::{Through, Written, through};
use qvirt_lib::vbox::ImportPlan;

pub const USAGE: &str = "\
Usage: qvirt-mcp [--guest] [--manage [--allow-dir DIR]..] [--group GROUP]

QVirt's MCP server on stdin and stdout, for an MCP client to start. Without options the
assistant sees the machines, their screens and logs, and starts, stops, resets, pauses and
saves them.

Options:
  --guest          also work inside the guests: keys, text and the mouse, and commands and files
                   by the guest agent
  --manage         also create, change and delete machines, change the images in their CD
                   drives, and take, go back to and delete their snapshots
  --allow-dir DIR  with --manage: a directory whose files a machine may get - ISO and system
                   images, a VirtualBox machine or an appliance to import, folders shared
                   for reading; none without it. May be given more than once
  --group GROUP    see and touch only the machines of this group, create machines in it, and
                   join only the internal networks its machines are on; \"\" holds the
                   assistant to the machines of no group
  -h, --help       show this help
  -V, --version    show the version of this program";

/// The address every forward an assistant adds listens on: the host's own, not its network's.
pub const FORWARD_ADDR: &str = "127.0.0.1";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Serve(Policy),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// `--guest`: input, commands and files inside the guests.
    pub guest: bool,
    /// `--manage`: creating, changing and deleting machines and their snapshots.
    pub manage: bool,
    /// `--group`, in the form [`group::normalize`] gives it; `Some("")` is no group.
    pub group: Option<String>,
    /// `--allow-dir`, each canonical: symbolic links and `..` resolved.
    pub allow_dirs: Vec<PathBuf>,
}

/// The command line, without the program's name.
///
/// # Errors
///
/// An unknown option, an option without its value, a group the daemon would refuse, an
/// `--allow-dir` that is no directory or comes without `--manage`.
pub fn parse(args: Vec<String>) -> Result<Command, String> {
    let mut policy = Policy::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--guest" => policy.guest = true,
            "--manage" => policy.manage = true,
            "--group" => {
                let value = args.next().ok_or("--group needs a value")?;
                if policy.group.is_some() {
                    return Err("--group is given twice".into());
                }
                policy.group = Some(normalize(&value)?);
            }
            "--allow-dir" => {
                let value = args.next().ok_or("--allow-dir needs a value")?;
                let dir = std::fs::canonicalize(&value).map_err(|error| format!("--allow-dir {value}: {error}"))?;
                if !dir.is_dir() {
                    return Err(format!("--allow-dir {value}: not a directory"));
                }
                policy.allow_dirs.push(dir);
            }
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if !policy.allow_dirs.is_empty() && !policy.manage {
        return Err("--allow-dir goes with --manage: without it no tool takes a file of the host".into());
    }
    Ok(Command::Serve(policy))
}

/// A group name in its one form, refused as the daemon refuses it.
///
/// # Errors
///
/// A control character, or too long a name.
pub fn normalize(name: &str) -> Result<String, String> {
    group::normalize(name).map_err(|error| match error {
        group::Error::Control => "the group has a control character".to_owned(),
        group::Error::TooLong => format!("the group name is longer than {} characters", group::MAX_LENGTH),
    })
}

impl Policy {
    /// Whether the assistant sees the machines of `group`.
    pub fn sees(&self, group: &str) -> bool {
        self.group.as_deref().is_none_or(|own| own == group)
    }

    /// The group a machine the assistant creates or moves goes into: `asked`, which `--group`
    /// leaves no choice of.
    ///
    /// # Errors
    ///
    /// `--group` holds the assistant to another group, or `asked` is no group name.
    pub fn group_for(&self, asked: Option<&str>) -> Result<Option<String>, String> {
        let asked = asked.map(normalize).transpose()?;
        match (&self.group, asked) {
            (Some(own), Some(asked)) if *own != asked => Err(format!("this server keeps to the group '{own}'")),
            (Some(own), _) => Ok(Some(own.clone())),
            (None, asked) => Ok(asked),
        }
    }

    /// The file of the host `path` names, for a machine to get: canonical, a regular file, in
    /// one of the `--allow-dir` directories. Symbolic links and `..` are resolved before the
    /// comparison, so the file that counts is the one the machine would read; the comparison is
    /// by whole components, so `/a/bc` is not in `/a/b`. `written` is what [`check_unwritten`]
    /// takes.
    ///
    /// # Errors
    ///
    /// No `--allow-dir`, a relative path, no regular file in those directories, or one a guest
    /// can replace. A file that is not there is refused in the same words as one outside: the
    /// answer does not tell which files of the host exist.
    pub fn host_file(&self, path: &str, written: &[Written]) -> Result<PathBuf, String> {
        let file = self.of_the_host(path, "file", Path::is_file)?;
        check_unwritten(path, written)?;
        Ok(file)
    }

    /// The image for a CD drive `path` names, checked as [`Self::host_file`], but it may lie in a
    /// folder a guest writes in: the daemon opens an image there itself and follows no link. So
    /// none may lead to it there, and the canonical path the daemon gets then shows the folder.
    ///
    /// # Errors
    ///
    /// What [`Self::host_file`] refuses of any file, or a link or a `..` in such a folder.
    pub fn host_iso(&self, path: &str, written: &[Written]) -> Result<PathBuf, String> {
        let file = self.of_the_host(path, "file", Path::is_file)?;
        match through(Path::new(path), written) {
            Some(Through { dir, rest, .. }) if dir.join(&rest) != file => Err(format!(
                "{path} goes through a link or a .. in a shared folder a guest writes in, and the guest chooses where that leads; give the image itself"
            )),
            _ => Ok(file),
        }
    }

    /// What `path` names, checked as [`Self::host_file`] says, when it `fits`; `what` it is in
    /// the refusal.
    fn of_the_host(&self, path: &str, what: &str, fits: fn(&Path) -> bool) -> Result<PathBuf, String> {
        if self.allow_dirs.is_empty() {
            return Err(format!("this server gives machines no file of the host, {path} neither: it was started without --allow-dir"));
        }
        if !Path::new(path).is_absolute() {
            return Err(format!("give an absolute path, not {path}"));
        }
        let refused = || format!("{path} is no {what} in the directories this server takes files from (--allow-dir)");
        let file = std::fs::canonicalize(path).map_err(|_| refused())?;
        if !self.allow_dirs.iter().any(|dir| file.starts_with(dir)) || !fits(&file) {
            return Err(refused());
        }
        Ok(file)
    }

    /// The file `import_machine` imports, checked as [`Self::host_file`], and for an `.ovf` the
    /// manifest beside it (`.mf`) when there is one: the daemon reads that with the descriptor,
    /// before the plan's `sources` are there to check.
    ///
    /// # Errors
    ///
    /// The file, or the manifest beside an `.ovf`, is no file this server gives.
    pub fn import_file(&self, path: &str, written: &[Written]) -> Result<PathBuf, String> {
        let file = self.host_file(path, written)?;
        let manifest = file.with_extension("mf");
        if file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("ovf")) && manifest.is_file() {
            self.host_file(&manifest.to_string_lossy(), written)
                .map_err(|error| format!("the appliance's manifest must be a file this server gives: {error}"))?;
        }
        Ok(file)
    }

    /// The files of the host the import `plan` reads, each checked as [`Self::host_file`], an
    /// image for a CD drive as [`Self::host_iso`]: their canonical paths, for the daemon to hold
    /// the import to. The shared folders are not among them: they stay behind.
    ///
    /// # Errors
    ///
    /// One of them is no file this server gives.
    pub fn import_sources(&self, plan: &ImportPlan, written: &[Written]) -> Result<Vec<String>, String> {
        plan.sources
            .iter()
            .filter(|source| plan.folders.iter().all(|folder| folder.path != **source))
            .map(|source| {
                let file = if plan.cds.contains(source) { self.host_iso(source, written) } else { self.host_file(source, written) };
                file.map(|file| file.to_string_lossy().into_owned())
                    .map_err(|error| format!("the machine's disks and CD images must be files this server gives: {error}"))
            })
            .collect()
    }

    /// The shared folders an assistant asks a machine to have, for the daemon, against the ones
    /// it has. A new one is for the guest to read only and is a directory in one of the
    /// `--allow-dir` directories, checked as [`Self::host_file`]: the assistant can give the guest
    /// the files there anyway. The folders the user shared pass as they are, one the guest writes
    /// in also closed for writing. `written` is what [`check_unwritten`] takes.
    ///
    /// # Errors
    ///
    /// A folder newly open for writing, or a new one this server does not give.
    pub fn folders(&self, before: &[FolderInfo], after: Vec<FolderInfo>, written: &[Written]) -> Result<Vec<FolderInfo>, String> {
        after
            .into_iter()
            .enumerate()
            .map(|(index, folder)| {
                let number = index + 1;
                if before.iter().any(|known| known.path == folder.path && (folder.read_only || !known.read_only)) {
                    return Ok(folder);
                }
                if !folder.read_only {
                    return Err(format!(
                        "shared folder {number}: a guest that writes in {} can change and delete everything there; share it with read_only true, or open it for writing in QVirt itself",
                        folder.path
                    ));
                }
                let numbered = |error| format!("shared folder {number}: {error}");
                let path = self.of_the_host(&folder.path, "folder", Path::is_dir).map_err(numbered)?;
                check_unwritten(&folder.path, written).map_err(numbered)?;
                Ok(FolderInfo { path: path.to_string_lossy().into_owned(), ..folder })
            })
            .collect()
    }

    /// Checks going back to a snapshot, which gives a machine that has `now` what it had `then`:
    /// the assistant opens nothing by it that it could not open by changing the machine, and gives
    /// the machine no file it could not give. The user may have closed the one and taken the other
    /// away since the snapshot was taken. `group_networks` is what [`check_internal`] takes,
    /// `written` what [`check_unwritten`] takes.
    ///
    /// # Errors
    ///
    /// Everything [`check_cards`], [`check_internal`], [`Self::folders`] and [`Self::storage`]
    /// refuse of `then`.
    pub fn going_back(
        &self,
        now: &Settings,
        then: &Settings,
        group_networks: Option<&[String]>,
        written: &[Written],
    ) -> Result<(), String> {
        let refused = [
            check_cards(&now.cards, &then.cards),
            check_internal(&then.cards, group_networks),
            self.folders(&now.folders, then.folders.clone(), written).map(drop),
        ];
        let mut refused: Vec<String> = refused.into_iter().filter_map(Result::err).collect();
        refused.extend(self.storage(&now.storage, &then.storage, written));
        if refused.is_empty() { Ok(()) } else { Err(refused.join("; ")) }
    }

    /// Why the disks and the CD images of `then` may not come back to a machine that has `now`,
    /// one reason for each. The disks QVirt made come back, and so does an image the machine has
    /// now, but a disk the guest does not write now does not come back for writing: that also
    /// takes the image itself back to the snapshot. Another image comes back when it is one this
    /// server gives: a disk for reading only as [`Self::host_file`], an ISO as [`Self::host_iso`].
    fn storage(&self, now: &Storage, then: &Storage, written: &[Written]) -> Vec<String> {
        let disk = |disk: &DiskInfo| {
            if disk.own || now.disks.iter().any(|known| known.file == disk.file && (disk.read_only || !known.read_only)) {
                Ok(())
            } else if disk.read_only {
                self.host_file(&disk.file, written).map(drop)
            } else {
                Err(format!(
                    "the guest does not write {} now; it would again, and what was written there since the snapshot would be lost",
                    disk.file
                ))
            }
        };
        let iso = |iso: &str| {
            if iso.is_empty() || now.cds.iter().any(|known| known.iso == iso) {
                Ok(())
            } else {
                self.host_iso(iso, written).map(drop)
            }
        };
        let numbered = |what, index, checked: Result<(), String>| checked.err().map(|error| format!("{what} {}: {error}", index + 1));
        let disks = then.disks.iter().enumerate().filter_map(|(index, info)| numbered("disk", index, disk(info)));
        let cds = then.cds.iter().enumerate().filter_map(|(index, cd)| numbered("CD drive", index, iso(&cd.iso)));
        disks.chain(cds).collect()
    }
}

/// What opens the host or the machine, its network cards and its shared folders, and the images
/// it has, its disks and those in its CD drives.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub cards: Vec<NetworkInfo>,
    pub folders: Vec<FolderInfo>,
    pub storage: Storage,
}

/// Refuses a file or a folder of the host that a guest can replace: `path` goes through one of
/// `written`, the shared folders guests write in. A machine opens what it was given by its path
/// at every start, and such a guest could have put a link there, to anything the user can read.
/// `path` is as the assistant gave it: a link the guest left there does not show in the canonical
/// one. The refusal does not name the machine, which the assistant may not see.
///
/// # Errors
///
/// `path` goes through one of them.
fn check_unwritten(path: &str, written: &[Written]) -> Result<(), String> {
    match through(Path::new(path), written) {
        Some(_) => Err(format!(
            "{path} leads through a shared folder a guest writes in, and the guest could put a link to another file in its place; give one outside that folder"
        )),
        None => Ok(()),
    }
}

/// Checks the network cards an assistant asks a machine to have against the ones it has. A
/// forward that listens on another address than [`FORWARD_ADDR`], a tunnel, which listens on
/// every address of the host, and a bridged card, which puts the machine in the host's network,
/// pass only as the machine already has them: the assistant keeps what the user set up and
/// opens neither the host nor the machine to the network.
///
/// # Errors
///
/// A new forward on another address, a new or changed tunnel, or a card bridged anew or to
/// another bridge.
pub fn check_cards(before: &[NetworkInfo], after: &[NetworkInfo]) -> Result<(), String> {
    for (index, card) in after.iter().enumerate() {
        let number = index + 1;
        for forward in &card.forwards {
            if forward.host_addr != FORWARD_ADDR && !before.iter().any(|known| known.forwards.contains(forward)) {
                return Err(format!(
                    "card {number}: a new forward listens on {FORWARD_ADDR} only, not on {} (port {})",
                    forward.host_addr, forward.host_port
                ));
            }
        }
        let tunnel = Mode::Tunnel.as_str();
        if card.mode == tunnel
            && !before.iter().any(|known| {
                known.mode == tunnel && known.tunnel_port == card.tunnel_port && known.tunnel_remote == card.tunnel_remote
            })
        {
            return Err(format!(
                "card {number}: a tunnel listens on every address of the host; make or change it in QVirt itself"
            ));
        }
        let bridge = Mode::Bridge.as_str();
        if card.mode == bridge && !before.iter().any(|known| known.mode == bridge && known.bridge == card.bridge) {
            return Err(format!(
                "card {number}: a bridge puts the machine in the host's network; bridge a card, or change its bridge, in QVirt itself"
            ));
        }
    }
    Ok(())
}

/// Checks the internal networks of `cards` against `group_networks`, the names of those the
/// machines of the `--group` are on, `None` without `--group`. A card of the group joins only
/// one of them: the machines of other groups, which the assistant does not see, are not reached
/// over a network of theirs.
///
/// # Errors
///
/// A card on an internal network that no machine of the group is on.
pub fn check_internal(cards: &[NetworkInfo], group_networks: Option<&[String]>) -> Result<(), String> {
    let Some(names) = group_networks else {
        return Ok(());
    };
    let internal = Mode::Internal.as_str();
    match cards.iter().position(|card| card.mode == internal && !names.contains(&card.internal)) {
        Some(index) => Err(format!(
            "card {}: no machine of this server's group is on the internal network '{}'; join one the group's machines are on, or make it in QVirt itself",
            index + 1,
            cards[index].internal
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use qvirt_lib::folder::FolderInfo;
    use qvirt_lib::network::{Forward, NetworkInfo};
    use qvirt_lib::storage::{CdInfo, DiskInfo, Storage};
    use qvirt_lib::swap::Written;
    use qvirt_lib::vbox::ImportPlan;

    use super::{Command, FORWARD_ADDR, Policy, Settings, check_cards, check_internal, parse, through};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// A directory of its own under the system's temporary one, gone with the value.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qvirt-mcp-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(std::fs::canonicalize(dir).unwrap())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text(path: PathBuf) -> String {
        path.into_os_string().into_string().unwrap()
    }

    /// The folder `path`, open for writing to the guest of another machine.
    fn written(path: PathBuf) -> [Written; 1] {
        [Written { path, machine: "secret-lab".into() }]
    }

    #[test]
    fn options_turn_on_the_levels() {
        assert_eq!(parse(Vec::new()), Ok(Command::Serve(Policy::default())));
        let Ok(Command::Serve(policy)) = parse(vec!["--manage".into(), "--guest".into(), "--group".into(), " Lab ".into()]) else {
            panic!("the options are good");
        };
        assert!(policy.guest && policy.manage);
        assert_eq!(policy.group.as_deref(), Some("Lab"));
        assert_eq!(parse(words("--guest --help")), Ok(Command::Help));
        assert_eq!(parse(words("-V")), Ok(Command::Version));
    }

    #[test]
    fn bad_options_are_refused() {
        assert!(parse(words("--listen")).is_err());
        assert!(parse(words("--group")).is_err());
        assert!(parse(words("--group a --group b")).is_err());
        assert!(parse(vec!["--group".into(), "a\u{7}b".into()]).is_err());
        assert!(parse(words("--manage --allow-dir /nonexistent/qvirt-mcp")).is_err());
        // A host file goes into a machine only with --manage.
        assert!(parse(words("--allow-dir /")).is_err());
        assert!(parse(words("--manage --allow-dir /")).is_ok());
    }

    #[test]
    fn a_group_holds_the_assistant() {
        let free = Policy::default();
        assert!(free.sees("") && free.sees("Lab"));
        assert_eq!(free.group_for(Some(" Lab ")), Ok(Some("Lab".to_owned())));
        assert_eq!(free.group_for(None), Ok(None));

        let held = Policy { group: Some("Lab".into()), ..Policy::default() };
        assert!(held.sees("Lab") && !held.sees("") && !held.sees("Lab2"));
        assert_eq!(held.group_for(None), Ok(Some("Lab".to_owned())));
        assert_eq!(held.group_for(Some("Lab ")), Ok(Some("Lab".to_owned())));
        assert!(held.group_for(Some("Other")).is_err());

        let ungrouped = Policy { group: Some(String::new()), ..Policy::default() };
        assert!(ungrouped.sees("") && !ungrouped.sees("Lab"));
    }

    #[test]
    fn host_files_come_only_from_the_allowed_directories() {
        let root = Scratch::new("allow");
        let allowed = root.0.join("isos");
        let sibling = root.0.join("isos-other");
        std::fs::create_dir_all(allowed.join("sub")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        for file in [allowed.join("alpine.iso"), allowed.join("sub/deep.iso"), sibling.join("x.iso"), root.0.join("secret")] {
            std::fs::write(file, b"image").unwrap();
        }
        std::os::unix::fs::symlink(root.0.join("secret"), allowed.join("link.iso")).unwrap();
        std::os::unix::fs::symlink(allowed.join("alpine.iso"), sibling.join("in.iso")).unwrap();
        let policy = Policy { manage: true, allow_dirs: vec![allowed.clone()], ..Policy::default() };

        assert_eq!(policy.host_file(&text(allowed.join("alpine.iso")), &[]), Ok(allowed.join("alpine.iso")));
        assert_eq!(policy.host_file(&text(allowed.join("sub/deep.iso")), &[]), Ok(allowed.join("sub/deep.iso")));
        // A link from outside to a file inside gives the file inside.
        assert_eq!(policy.host_file(&text(sibling.join("in.iso")), &[]), Ok(allowed.join("alpine.iso")));
        // `..` out, a link out, a directory whose name only starts the same, a directory, a
        // file that is not there, a relative path.
        assert!(policy.host_file(&text(allowed.join("../secret")), &[]).is_err());
        assert!(policy.host_file(&text(allowed.join("link.iso")), &[]).is_err());
        assert!(policy.host_file(&text(sibling.join("x.iso")), &[]).is_err());
        assert!(policy.host_file(&text(allowed.join("sub")), &[]).is_err());
        assert_eq!(
            policy.host_file(&text(allowed.join("none.iso")), &[]).unwrap_err(),
            format!("{} is no file in the directories this server takes files from (--allow-dir)", text(allowed.join("none.iso")))
        );
        assert!(policy.host_file("isos/alpine.iso", &[]).is_err());
        // Without --allow-dir nothing of the host goes in.
        assert!(Policy { manage: true, ..Policy::default() }.host_file(&text(allowed.join("alpine.iso")), &[]).is_err());

        // An import goes only when every file it reads is inside, and names the one outside. The
        // folders it shares are not asked of --allow-dir.
        let plan = |sources: &[PathBuf]| ImportPlan {
            sources: sources.iter().cloned().map(text).collect(),
            folders: vec![FolderInfo { path: text(root.0.clone()), ..FolderInfo::default() }],
            ..ImportPlan::default()
        };
        let inside = plan(&[sibling.join("in.iso"), allowed.join("sub/deep.iso"), root.0.clone()]);
        assert_eq!(policy.import_sources(&inside, &[]), Ok(vec![text(allowed.join("alpine.iso")), text(allowed.join("sub/deep.iso"))]));
        assert_eq!(
            policy.import_sources(&plan(&[allowed.join("alpine.iso"), root.0.join("secret")]), &[]).unwrap_err(),
            format!(
                "the machine's disks and CD images must be files this server gives: {} is no file in the directories this server takes files from (--allow-dir)",
                text(root.0.join("secret"))
            )
        );
    }

    #[test]
    fn a_guest_s_link_gives_no_file() {
        let root = Scratch::new("written");
        let allowed = root.0.join("isos");
        std::fs::create_dir_all(allowed.join("open/sub")).unwrap();
        for file in ["a.iso", "a.ovf", "open/b.iso", "open/sub/c.iso"] {
            std::fs::write(allowed.join(file), b"image").unwrap();
        }
        let link = |to: &str, at: &str| std::os::unix::fs::symlink(allowed.join(to), allowed.join(at)).unwrap();
        // The guest's: to a file the assistant may give, and to a directory of them.
        link("a.iso", "open/chosen.iso");
        link("", "open/dir");
        // The user's, into the folder.
        link("open", "alias");
        link("open/b.iso", "user.iso");
        link("open/b.iso", "a.mf");
        let at = |name: &str| text(allowed.join(name));
        let policy = Policy { manage: true, allow_dirs: vec![allowed.clone()], ..Policy::default() };
        let open = written(allowed.join("open"));

        // No file a guest can replace, whatever way it is given by. The canonical path of
        // `chosen.iso` and `dir/a.iso` is outside the folder: only the one given shows it.
        for name in ["open/b.iso", "open/sub/c.iso", "open/chosen.iso", "open/dir/a.iso", "alias/b.iso", "user.iso"] {
            let error = policy.host_file(&at(name), &open).unwrap_err();
            assert!(error.starts_with(&format!("{} leads through a shared folder", at(name))) && !error.contains("secret-lab"), "{error}");
        }
        assert_eq!(policy.host_file(&at("a.iso"), &open), Ok(allowed.join("a.iso")));
        assert_eq!(policy.host_file(&at("open/../a.iso"), &open), Ok(allowed.join("a.iso")));
        assert!(policy.import_file(&at("a.ovf"), &open).unwrap_err().contains("leads through a shared folder"));

        // An image for a CD drive may lie there, and its canonical path shows the folder to the
        // daemon; no link in the folder leads to it.
        for (name, file) in [("open/b.iso", "open/b.iso"), ("alias/sub/c.iso", "open/sub/c.iso"), ("user.iso", "open/b.iso"), ("a.iso", "a.iso")] {
            assert_eq!(policy.host_iso(&at(name), &open), Ok(allowed.join(file)));
            assert_eq!(through(&allowed.join(file), &open).is_some(), file.starts_with("open/"));
        }
        for name in ["open/chosen.iso", "open/dir/a.iso", "alias/chosen.iso", "open/sub/../b.iso"] {
            let error = policy.host_iso(&at(name), &open).unwrap_err();
            assert!(error.contains("goes through a link or a .. in a shared folder") && !error.contains("secret-lab"), "{error}");
        }
        assert!(policy.host_iso(&text(root.0.join("none.iso")), &open).is_err());

        // An import's CD images are such images, its disks are not.
        let plan = |cd: &str| ImportPlan { sources: vec![at("a.iso"), at("open/b.iso")], cds: vec![String::new(), at(cd)], ..ImportPlan::default() };
        assert_eq!(policy.import_sources(&plan("open/b.iso"), &open), Ok(vec![at("a.iso"), at("open/b.iso")]));
        assert!(policy.import_sources(&plan("a.iso"), &open).unwrap_err().contains("leads through a shared folder"));
    }

    #[test]
    fn an_ovf_s_manifest_comes_from_the_allowed_directories() {
        let root = Scratch::new("manifest");
        let allowed = root.0.join("appliances");
        std::fs::create_dir_all(&allowed).unwrap();
        for name in ["a.ovf", "a.mf", "b.ovf", "c.ovf", "d.ova", "E.OVF"] {
            std::fs::write(allowed.join(name), b"text").unwrap();
        }
        std::fs::write(root.0.join("secret"), b"key").unwrap();
        for name in ["b.mf", "d.mf", "E.mf"] {
            std::os::unix::fs::symlink(root.0.join("secret"), allowed.join(name)).unwrap();
        }
        let at = |name: &str| text(allowed.join(name));
        let policy = Policy { manage: true, allow_dirs: vec![allowed.clone()], ..Policy::default() };

        // A manifest inside, none, and one an .ova has beside it, which the daemon does not read.
        assert_eq!(policy.import_file(&at("a.ovf"), &[]), Ok(allowed.join("a.ovf")));
        assert_eq!(policy.import_file(&at("c.ovf"), &[]), Ok(allowed.join("c.ovf")));
        assert_eq!(policy.import_file(&at("d.ova"), &[]), Ok(allowed.join("d.ova")));
        // A manifest that is a link out, named as the link is, not as the file it leads to.
        assert_eq!(
            policy.import_file(&at("b.ovf"), &[]).unwrap_err(),
            format!(
                "the appliance's manifest must be a file this server gives: {} is no file in the directories this server takes files from (--allow-dir)",
                at("b.mf")
            )
        );
        assert!(policy.import_file(&at("E.OVF"), &[]).is_err());
    }

    #[test]
    fn new_shared_folders_are_for_reading_and_from_the_allowed_directories() {
        let root = Scratch::new("folders");
        let allowed = root.0.join("share");
        let home = root.0.join("home");
        for dir in [allowed.join("docs"), allowed.join("open/sub"), home.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(allowed.join("a.iso"), b"image").unwrap();
        std::os::unix::fs::symlink(&home, allowed.join("link")).unwrap();
        std::os::unix::fs::symlink(allowed.join("docs"), root.0.join("in")).unwrap();
        let folder = |path: PathBuf, read_only| FolderInfo { path: text(path), tag: "t".into(), read_only, ..FolderInfo::default() };
        let policy = Policy { manage: true, allow_dirs: vec![allowed.clone()], ..Policy::default() };
        let docs = folder(allowed.join("docs"), true);

        // Inside, the directory itself, and a link from outside, which gives the one inside.
        assert_eq!(policy.folders(&[], vec![docs.clone()], &[]), Ok(vec![docs.clone()]));
        assert!(policy.folders(&[], vec![folder(allowed.clone(), true)], &[]).is_ok());
        assert_eq!(policy.folders(&[], vec![folder(root.0.join("in"), true)], &[]), Ok(vec![docs.clone()]));
        // For writing, outside, a link out, a file, a directory that is not there, no --allow-dir.
        assert!(policy.folders(&[], vec![folder(allowed.join("docs"), false)], &[]).unwrap_err().contains("read_only true"));
        assert!(policy.folders(&[], vec![folder(home.clone(), true)], &[]).is_err());
        assert_eq!(
            policy.folders(&[], vec![docs.clone(), folder(allowed.join("link"), true)], &[]).unwrap_err(),
            format!(
                "shared folder 2: {} is no folder in the directories this server takes files from (--allow-dir)",
                text(allowed.join("link"))
            )
        );
        assert!(policy.folders(&[], vec![folder(allowed.join("a.iso"), true)], &[]).is_err());
        assert!(policy.folders(&[], vec![folder(allowed.join("none"), true)], &[]).is_err());
        assert!(Policy { manage: true, ..Policy::default() }.folders(&[], vec![docs.clone()], &[]).is_err());

        // What the user shared stays, wherever it is, and may be closed for writing, not opened.
        let users = [folder(home.clone(), false), folder(root.0.join("gone"), true)];
        assert_eq!(policy.folders(&users, users.to_vec(), &[]), Ok(users.to_vec()));
        assert!(policy.folders(&users, vec![folder(home.clone(), true)], &[]).is_ok());
        assert!(policy.folders(&users, vec![folder(root.0.join("gone"), false)], &[]).is_err());

        // Below a folder a guest writes in, where it could put a link, one of its links too; that
        // folder itself is not.
        std::os::unix::fs::symlink(allowed.join("docs"), allowed.join("open/link")).unwrap();
        let open = written(allowed.join("open"));
        for name in ["open/sub", "open/link"] {
            let error = policy.folders(&[], vec![folder(allowed.join(name), true)], &open).unwrap_err();
            assert!(error.starts_with("shared folder 1: ") && error.contains("could put a link"), "{error}");
        }
        assert!(policy.folders(&[], vec![folder(allowed.join("open"), true), docs], &open).is_ok());
    }

    fn card(mode: &str, forwards: &[(&str, u16)]) -> NetworkInfo {
        NetworkInfo {
            mode: mode.to_owned(),
            nic: String::new(),
            nat_net: String::new(),
            forwards: forwards
                .iter()
                .map(|&(addr, port)| Forward {
                    protocol: "tcp".into(),
                    host_addr: addr.into(),
                    host_port: port,
                    guest_port: 22,
                })
                .collect(),
            internal: String::new(),
            tunnel_port: if mode == "tunnel" { 5555 } else { 0 },
            tunnel_remote: if mode == "tunnel" { "10.0.0.2:5555".into() } else { String::new() },
            mac: String::new(),
            link: true,
            capture: false,
            capture_file: String::new(),
            boot: 0,
            bridge: String::new(),
        }
    }

    #[test]
    fn forwards_listen_on_the_host_alone() {
        let before = [card("nat", &[("0.0.0.0", 2222)])];
        assert_eq!(check_cards(&before, &[card("nat", &[(FORWARD_ADDR, 8080)])]), Ok(()));
        // The user's own forward stays, on any card.
        assert_eq!(check_cards(&before, &[card("nat", &[]), card("nat", &[("0.0.0.0", 2222)])]), Ok(()));
        assert!(check_cards(&before, &[card("nat", &[("0.0.0.0", 2223)])]).is_err());
        assert!(check_cards(&[], &[card("nat", &[("192.168.1.5", 80)])]).is_err());
    }

    #[test]
    fn a_tunnel_stays_only_as_it_is() {
        let tunnel = card("tunnel", &[]);
        assert_eq!(check_cards(std::slice::from_ref(&tunnel), &[tunnel.clone(), card("nat", &[])]), Ok(()));
        assert!(check_cards(&[], std::slice::from_ref(&tunnel)).is_err());
        let moved = NetworkInfo { tunnel_port: 6666, ..tunnel.clone() };
        assert!(check_cards(&[tunnel], &[moved]).is_err());
    }

    #[test]
    fn a_bridge_stays_only_as_it_is() {
        let bridged = NetworkInfo { bridge: "br0".into(), ..card("bridge", &[]) };
        assert_eq!(check_cards(std::slice::from_ref(&bridged), &[card("nat", &[]), bridged.clone()]), Ok(()));
        // Its cable and its model stay the assistant's to change.
        let unplugged = NetworkInfo { link: false, nic: "virtio".into(), ..bridged.clone() };
        assert_eq!(check_cards(std::slice::from_ref(&bridged), &[unplugged]), Ok(()));
        assert!(check_cards(&[card("nat", &[])], std::slice::from_ref(&bridged)).is_err());
        let other = NetworkInfo { bridge: "br1".into(), ..bridged.clone() };
        assert!(check_cards(&[bridged], &[other]).is_err());
    }

    #[test]
    fn going_back_opens_nothing_the_user_closed() {
        let folder = |read_only| FolderInfo { path: "/home/u/work".into(), tag: "work".into(), read_only, ..FolderInfo::default() };
        let settings = |cards: &[NetworkInfo], folders: &[FolderInfo]| Settings {
            cards: cards.to_vec(),
            folders: folders.to_vec(),
            ..Settings::default()
        };
        let policy = Policy { manage: true, ..Policy::default() };
        let open = settings(&[card("nat", &[("0.0.0.0", 2222)])], &[folder(false)]);
        let closed = settings(&[card("nat", &[])], &[folder(true)]);

        // What the machine has now comes back, and so does less.
        assert_eq!(policy.going_back(&open, &open, None, &[]), Ok(()));
        assert_eq!(policy.going_back(&open, &closed, None, &[]), Ok(()));
        assert_eq!(policy.going_back(&closed, &settings(&[card("nat", &[(FORWARD_ADDR, 2222)])], &[]), None, &[]), Ok(()));
        // All of what it would open is named.
        let error = policy.going_back(&closed, &open, None, &[]).unwrap_err();
        for part in ["card 1: ", "0.0.0.0 (port 2222)", "shared folder 1: ", "/home/u/work"] {
            assert!(error.contains(part), "{part} is not in: {error}");
        }
        let (tunnel, bridge) = (settings(&[card("tunnel", &[])], &[]), settings(&[card("bridge", &[])], &[]));
        assert!(policy.going_back(&closed, &tunnel, None, &[]).unwrap_err().contains("a tunnel listens"));
        assert!(policy.going_back(&closed, &bridge, None, &[]).unwrap_err().contains("a bridge puts"));
        assert_eq!(policy.going_back(&tunnel, &tunnel, None, &[]), Ok(()));
        assert_eq!(policy.going_back(&bridge, &bridge, None, &[]), Ok(()));
        // A folder no longer shared is a new one, for reading too.
        let bare = settings(&[], &[]);
        assert!(policy.going_back(&bare, &settings(&[], &[folder(true)]), None, &[]).unwrap_err().contains("/home/u/work"));
        // A network of another group.
        let corp = settings(&[NetworkInfo { internal: "corp".into(), ..card("internal", &[]) }], &[]);
        assert_eq!(policy.going_back(&closed, &corp, None, &[]), Ok(()));
        assert!(policy.going_back(&closed, &corp, Some(&["lab".to_owned()]), &[]).unwrap_err().contains("'corp'"));
    }

    #[test]
    fn going_back_brings_no_image_the_user_took_away() {
        let root = Scratch::new("back");
        let allowed = root.0.join("isos");
        std::fs::create_dir_all(allowed.join("open")).unwrap();
        for file in [allowed.join("in.qcow2"), allowed.join("in.iso"), allowed.join("open/c.iso"), root.0.join("out.qcow2")] {
            std::fs::write(file, b"image").unwrap();
        }
        std::os::unix::fs::symlink(root.0.join("out.qcow2"), allowed.join("link.qcow2")).unwrap();
        std::os::unix::fs::symlink(allowed.join("in.iso"), allowed.join("open/chosen.iso")).unwrap();
        let (inside, outside) = (text(allowed.join("in.qcow2")), text(root.0.join("out.qcow2")));
        let (iso, gone) = (text(allowed.join("in.iso")), text(root.0.join("gone.iso")));
        let disk = |file: &str, read_only| DiskInfo { file: file.into(), read_only, ..DiskInfo::default() };
        let own = |read_only| DiskInfo { own: true, ..disk("/machines/1/disk.qcow2", read_only) };
        let cd = |iso: &str| CdInfo { iso: iso.into(), ..CdInfo::default() };
        let settings = |disks: &[DiskInfo], cds: &[CdInfo]| Settings {
            storage: Storage { disks: disks.to_vec(), cds: cds.to_vec() },
            ..Settings::default()
        };
        let policy = Policy { manage: true, allow_dirs: vec![allowed.clone()], ..Policy::default() };
        let bare = settings(&[own(false)], &[cd("")]);
        let back = |now: &Settings, then: &Settings| policy.going_back(now, then, None, &[]);

        // QVirt's own disks come back whatever the machine has of them now, and so does the
        // drivers drive.
        let drivers = CdInfo { drivers: true, ..CdInfo::default() };
        assert_eq!(back(&settings(&[own(true)], &[]), &settings(&[own(false), own(false)], &[drivers])), Ok(()));
        // What the machine has now comes back wherever it lies, an ISO into another drive too, and
        // a disk the guest writes now also for reading only.
        let full = settings(&[own(false), disk(&outside, false)], &[cd(&gone), cd("")]);
        assert_eq!(back(&full, &full), Ok(()));
        assert_eq!(back(&full, &settings(&[disk(&outside, true)], &[cd(""), cd(&gone)])), Ok(()));
        let read = settings(&[disk(&outside, true)], &[]);
        assert_eq!(back(&read, &read), Ok(()));

        // For writing nothing else comes back: not a disk that is only read now, nor one the
        // machine does not have, inside --allow-dir too.
        for (now, file) in [(&read, &outside), (&bare, &outside), (&bare, &inside)] {
            let error = back(now, &settings(&[own(false), disk(file, false)], &[])).unwrap_err();
            assert!(error.starts_with(&format!("disk 2: the guest does not write {file} now")), "{error}");
        }
        // For reading, what this server gives.
        assert_eq!(back(&bare, &settings(&[disk(&inside, true)], &[cd(&iso)])), Ok(()));
        let link = text(allowed.join("link.qcow2"));
        for file in [&outside, &link] {
            assert_eq!(
                back(&bare, &settings(&[disk(file, true)], &[])).unwrap_err(),
                format!("disk 1: {file} is no file in the directories this server takes files from (--allow-dir)")
            );
        }
        let closed = Policy { manage: true, ..Policy::default() };
        assert!(closed.going_back(&bare, &settings(&[], &[cd(&iso)]), None, &[]).unwrap_err().contains("without --allow-dir"));
        // An ISO may lie where a guest writes, a disk may not, and no link of the guest leads to one.
        let open = written(allowed.join("open"));
        let (lies, chosen) = (text(allowed.join("open/c.iso")), text(allowed.join("open/chosen.iso")));
        let there = |then: &Settings| policy.going_back(&bare, then, None, &open);
        assert_eq!(there(&settings(&[], &[cd(&lies)])), Ok(()));
        assert!(there(&settings(&[], &[cd(&chosen)])).unwrap_err().starts_with("CD drive 1: "));
        assert!(there(&settings(&[disk(&lies, true)], &[])).unwrap_err().contains("leads through a shared folder"));

        // Each is named, with what else is refused.
        let then = Settings {
            cards: vec![card("bridge", &[])],
            ..settings(&[own(false), disk(&outside, false), disk(&outside, true)], &[cd(""), cd(&gone)])
        };
        let error = back(&bare, &then).unwrap_err();
        for part in ["card 1: ", "; disk 2: ", "; disk 3: ", "; CD drive 2: ", outside.as_str(), gone.as_str()] {
            assert!(error.contains(part), "{part} is not in: {error}");
        }
    }

    #[test]
    fn a_group_joins_only_its_own_internal_networks() {
        let on = |name: &str| NetworkInfo { internal: name.into(), ..card("internal", &[]) };
        let lab = [on("lab")];
        // Without --group any network goes.
        assert_eq!(check_internal(&[on("corp")], None), Ok(()));
        let group = ["lab".to_owned()];
        assert_eq!(check_internal(&[card("nat", &[]), on("lab")], Some(&group)), Ok(()));
        // Only an internal card counts: a NAT card's leftover name joins nothing.
        let nat = NetworkInfo { internal: "corp".into(), ..card("nat", &[]) };
        assert_eq!(check_internal(&[nat], Some(&group)), Ok(()));
        assert_eq!(
            check_internal(&[lab[0].clone(), on("corp")], Some(&group)).unwrap_err(),
            "card 2: no machine of this server's group is on the internal network 'corp'; join one the group's machines are on, or make it in QVirt itself"
        );
        // A group whose machines are on no internal network joins none.
        assert!(check_internal(&lab, Some(&[])).is_err());
    }
}
