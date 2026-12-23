// SPDX-License-Identifier: GPL-3.0-only

//! What a guest can put another file of the user's in the place of. A guest writes in a shared
//! folder with the user's own rights: it takes a file or a directory away there and leaves a
//! link of the same name to anything the user can open. So no path the host opens for a machine
//! may be looked up in such a folder: a disk behind one is any file of the user's, read and
//! written by the guest. The daemon and every front end that takes paths ask [`through`].

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// How many links a path is followed through; the kernel follows no more either.
const MAX_LINKS: usize = 40;

/// A shared folder a guest writes in. One counts by its machine's configuration, whether or not
/// the machine runs: a link left in it stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub path: PathBuf,
    /// The machine's name, for the refusal.
    pub machine: String,
}

/// Where a path goes through a folder a guest writes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Through<'a> {
    pub folder: &'a Written,
    /// The folder's directory, reached by names no guest can replace.
    pub dir: PathBuf,
    /// The rest of the path, looked up in `dir`: what the guest can replace.
    pub rest: PathBuf,
}

/// The first of the `written` folders `path`, an absolute path, is looked up in; `None` when
/// none of its names is, those of the links on the way included.
///
/// The path is walked name by name as the kernel walks it, and directories are compared by
/// device and inode, so neither a link outside the folder nor another way to it hides it. The
/// folder's own directory is not in the folder: its name is looked up in its parent. A
/// directory from inside a folder bound to another place is not seen.
#[must_use]
pub fn through<'a>(path: &Path, written: &'a [Written]) -> Option<Through<'a>> {
    if !path.is_absolute() {
        return None;
    }
    let folders: Vec<_> = written.iter().filter_map(|folder| Some((identity(&folder.path)?, folder))).collect();
    if folders.is_empty() {
        return None;
    }
    // Never a link in it, so its parent is the kernel's `..`.
    let mut at = PathBuf::from("/");
    let mut left: VecDeque<OsString> = names(path).collect();
    let mut links = 0;
    while let Some(name) = left.pop_front() {
        if name == ".." {
            at.pop();
            continue;
        }
        if let Some(here) = identity(&at)
            && let Some((_, folder)) = folders.iter().find(|(folder, _)| *folder == here)
        {
            return Some(Through { folder, dir: at, rest: std::iter::once(name).chain(left).collect() });
        }
        let next = at.join(name);
        // What is no link is a directory, or the file at the end; what is not there is no
        // folder either.
        let Ok(target) = std::fs::read_link(&next) else {
            at = next;
            continue;
        };
        links += 1;
        if links > MAX_LINKS {
            return None;
        }
        if target.is_absolute() {
            at = PathBuf::from("/");
        }
        for name in names(&target).rev() {
            left.push_front(name);
        }
    }
    None
}

/// Whether both paths lead to one directory or file that is there.
#[must_use]
pub fn same(one: &Path, other: &Path) -> bool {
    identity(one).is_some_and(|one| identity(other) == Some(one))
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
}

/// The names of a path, `..` among them.
fn names(path: &Path) -> impl DoubleEndedIterator<Item = OsString> + '_ {
    path.components().filter_map(|component| match component {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some(OsStr::new("..").to_owned()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use super::{Written, same, through};

    /// A directory of its own for a test, gone with it.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("qvirt-swap-{name}-{}", std::process::id()));
            for sub in ["share/sub", "safe", "other"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            for file in ["share/a.iso", "share/sub/b.iso", "safe/c.iso"] {
                std::fs::write(dir.join(file), "x").unwrap();
            }
            Self(dir.canonicalize().unwrap())
        }

        fn written(&self, folder: &str) -> Vec<Written> {
            vec![Written { path: self.0.join(folder), machine: "debian".into() }]
        }

        /// The rest of `path` in the folder `folder`, when it goes through it.
        fn rest(&self, path: &str, folder: &str) -> Option<String> {
            through(&self.0.join(path), &self.written(folder)).map(|through| through.rest.to_string_lossy().into_owned())
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_looked_up_in_the_folder_is_the_guests() {
        let root = Root::new("names");
        assert_eq!(root.rest("share/a.iso", "share").as_deref(), Some("a.iso"));
        assert_eq!(root.rest("share/sub/b.iso", "share").as_deref(), Some("sub/b.iso"));
        // Not there yet, and the guest can make it.
        assert_eq!(root.rest("share/new/d.iso", "share").as_deref(), Some("new/d.iso"));
        assert_eq!(root.rest("safe/c.iso", "share"), None);
        assert_eq!(root.rest("other/none.iso", "share"), None);
        // The folder itself, given to a second machine: its name is its parent's.
        assert_eq!(root.rest("share", "share"), None);
        assert_eq!(root.rest("share/", "share"), None);
        assert_eq!(root.rest("share/sub", "share").as_deref(), Some("sub"));
        // A folder that is not there, and none at all, hold nothing.
        assert_eq!(root.rest("share/a.iso", "gone"), None);
        assert_eq!(through(&root.0.join("share/a.iso"), &[]), None);
        assert_eq!(through(Path::new("share/a.iso"), &root.written("share")), None);
    }

    #[test]
    fn dots_leave_the_folder_only_by_names_that_are_not_in_it() {
        let root = Root::new("dots");
        assert_eq!(root.rest("share/../safe/c.iso", "share"), None);
        assert_eq!(root.rest("safe/../share/a.iso", "share").as_deref(), Some("a.iso"));
        // `sub` may be a link by the time the path is opened, and `..` then leads elsewhere.
        assert_eq!(root.rest("share/sub/../../safe/c.iso", "share").as_deref(), Some("sub/../../safe/c.iso"));
        assert_eq!(root.rest("share/../../../../../../../..", "share"), None);
    }

    #[test]
    fn a_link_does_not_hide_the_folder() {
        let root = Root::new("links");
        symlink(root.0.join("share/a.iso"), root.0.join("safe/absolute.iso")).unwrap();
        symlink("../share/sub", root.0.join("safe/relative")).unwrap();
        symlink("relative", root.0.join("safe/twice")).unwrap();
        assert_eq!(root.rest("safe/absolute.iso", "share").as_deref(), Some("a.iso"));
        assert_eq!(root.rest("safe/relative/b.iso", "share").as_deref(), Some("sub/b.iso"));
        assert_eq!(root.rest("safe/twice/b.iso", "share").as_deref(), Some("sub/b.iso"));
        // A link in the folder is the guest's, wherever it leads now.
        symlink("../safe/c.iso", root.0.join("share/out.iso")).unwrap();
        assert_eq!(root.rest("share/out.iso", "share").as_deref(), Some("out.iso"));
        // The folder by another way: a link to it, and a link above it.
        symlink("share", root.0.join("alias")).unwrap();
        symlink(&root.0, root.0.join("other/up")).unwrap();
        assert_eq!(root.rest("share/a.iso", "alias").as_deref(), Some("a.iso"));
        assert_eq!(root.rest("other/up/share/a.iso", "alias").as_deref(), Some("a.iso"));
        let found = root.written("alias");
        let through = through(&root.0.join("other/up/share/a.iso"), &found).unwrap();
        assert_eq!((through.dir, through.folder.machine.as_str()), (root.0.join("share"), "debian"));
        // A link to itself ends the walk.
        symlink("loop", root.0.join("safe/loop")).unwrap();
        assert_eq!(root.rest("safe/loop/a.iso", "share"), None);
    }

    #[test]
    fn the_outer_folder_is_found_first() {
        let root = Root::new("nested");
        let written = [root.written("share/sub"), root.written("share")].concat();
        assert_eq!(through(&root.0.join("share/sub/b.iso"), &written).unwrap().rest, Path::new("sub/b.iso"));
        assert_eq!(root.rest("share/sub/b.iso", "share/sub").as_deref(), Some("b.iso"));
        assert_eq!(root.rest("share/a.iso", "share/sub"), None);
        // The root of the host holds every path.
        assert!(through(&root.0.join("safe/c.iso"), &[Written { path: "/".into(), machine: String::new() }]).is_some());
    }

    #[test]
    fn one_directory_by_two_paths_is_the_same() {
        let root = Root::new("same");
        symlink("share", root.0.join("alias")).unwrap();
        assert!(same(&root.0.join("alias"), &root.0.join("share")));
        assert!(!same(&root.0.join("safe"), &root.0.join("share")));
        assert!(!same(&root.0.join("gone"), &root.0.join("gone")));
    }
}
