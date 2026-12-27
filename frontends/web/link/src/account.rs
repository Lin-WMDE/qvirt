// SPDX-License-Identifier: GPL-3.0-only

//! A user's account from the system's databases, and how a process of root's becomes that user.
//! The server asks here about the users of this computer, `qvirt-web-login` about who signs in.

use std::ffi::{CStr, CString};
use std::io;
use std::ptr;

/// The most bytes an entry of the databases may take.
const MAX_ENTRY: usize = 1024 * 1024;

/// The group of the settings is not there: nobody is in it.
#[derive(Debug)]
struct NoGroup(CString);

impl std::fmt::Display for NoGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "there is no group {}", self.0.to_string_lossy())
    }
}

impl std::error::Error for NoGroup {}

/// Whether `error`, of [`Account::may_sign_in`], is that there is no such group, and not that the
/// databases did not say.
#[must_use]
pub fn is_no_group(error: &io::Error) -> bool {
    error.get_ref().is_some_and(<dyn std::error::Error + Send + Sync>::is::<NoGroup>)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: CString,
    pub uid: libc::uid_t,
    pub gid: libc::gid_t,
    pub home: CString,
    pub shell: CString,
}

/// Runs `read` with a larger and larger buffer until it says something else than `ERANGE`.
fn with_buffer<T>(mut read: impl FnMut(&mut [libc::c_char]) -> (libc::c_int, Option<T>)) -> io::Result<Option<T>> {
    let mut size = 1024;
    loop {
        let mut buffer = vec![0; size];
        match read(&mut buffer) {
            (0, found) => return Ok(found),
            (libc::ERANGE, _) if size < MAX_ENTRY => size *= 4,
            (error, _) => return Err(io::Error::from_raw_os_error(error)),
        }
    }
}

/// The account `name`; `None` when there is none.
///
/// # Errors
///
/// The databases cannot be read.
pub fn find(name: &CStr) -> io::Result<Option<Account>> {
    // SAFETY: every pointer is to a live value, and the length is the buffer's.
    find_by(|entry, buffer, found| unsafe { libc::getpwnam_r(name.as_ptr(), entry, buffer.as_mut_ptr(), buffer.len(), found) })
}

/// The account of the user `uid`; `None` when there is none.
///
/// # Errors
///
/// The databases cannot be read.
pub fn find_uid(uid: libc::uid_t) -> io::Result<Option<Account>> {
    // SAFETY: as in `find`.
    find_by(|entry, buffer, found| unsafe { libc::getpwuid_r(uid, entry, buffer.as_mut_ptr(), buffer.len(), found) })
}

fn find_by(mut read: impl FnMut(*mut libc::passwd, &mut [libc::c_char], *mut *mut libc::passwd) -> libc::c_int) -> io::Result<Option<Account>> {
    with_buffer(|buffer| {
        // SAFETY: an all-zero passwd is a valid one, of null pointers and zeroes.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found = ptr::null_mut();
        let error = read(&raw mut entry, buffer, &raw mut found);
        if error != 0 || found.is_null() {
            return (error, None);
        }
        // SAFETY: an entry that was found has its strings in the buffer, or null.
        let text = |text: *const libc::c_char| unsafe { if text.is_null() { CString::default() } else { CStr::from_ptr(text).to_owned() } };
        let account = Account { name: text(entry.pw_name), uid: entry.pw_uid, gid: entry.pw_gid, home: text(entry.pw_dir), shell: text(entry.pw_shell) };
        (0, Some(account))
    })
}

/// The number of the group `name`; `None` when there is none.
fn group(name: &CStr) -> io::Result<Option<libc::gid_t>> {
    with_buffer(|buffer| {
        // SAFETY: as in `find_by`.
        let mut entry: libc::group = unsafe { std::mem::zeroed() };
        let mut found = ptr::null_mut();
        // SAFETY: as in `find`.
        let error = unsafe { libc::getgrnam_r(name.as_ptr(), &raw mut entry, buffer.as_mut_ptr(), buffer.len(), &raw mut found) };
        (error, (error == 0 && !found.is_null()).then_some(entry.gr_gid))
    })
}

impl Account {
    /// Whether the settings let the account sign in: `group` is [`crate::Config::group`]. Root
    /// never does.
    ///
    /// # Errors
    ///
    /// There is no such group, or the databases cannot be read.
    pub fn may_sign_in(&self, group: &str) -> io::Result<bool> {
        if self.uid == 0 {
            return Ok(false);
        }
        if group.is_empty() {
            return Ok(true);
        }
        self.is_in(&CString::new(group)?)
    }

    /// Whether the account is in the group `name`, by its own group or another.
    fn is_in(&self, name: &CStr) -> io::Result<bool> {
        let Some(wanted) = group(name)? else {
            return Err(io::Error::other(NoGroup(name.to_owned())));
        };
        let mut groups: Vec<libc::gid_t> = vec![0; 64];
        loop {
            let mut count = libc::c_int::try_from(groups.len()).unwrap_or(libc::c_int::MAX);
            // SAFETY: the list has room for `count` numbers.
            let all = unsafe { libc::getgrouplist(self.name.as_ptr(), self.gid, groups.as_mut_ptr(), &raw mut count) };
            let count = usize::try_from(count).unwrap_or(0);
            if all >= 0 {
                return Ok(groups[..count].contains(&wanted));
            }
            if groups.len() >= 65536 {
                return Err(io::Error::other("the account is in too many groups"));
            }
            groups.resize((groups.len() * 2).max(count), 0);
        }
    }

    /// Gives this process, root's, the account's groups; what it starts inherits them, and those
    /// PAM adds after. Its user stays root.
    ///
    /// # Errors
    ///
    /// The process is not root's.
    pub fn take_groups(&self) -> io::Result<()> {
        // SAFETY: plain system calls; the name is a string.
        unsafe {
            if libc::setgid(self.gid) != 0 || libc::initgroups(self.name.as_ptr(), self.gid) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// Makes this process the account's for good, in its home directory. Between fork and exec:
    /// system calls alone.
    ///
    /// # Errors
    ///
    /// The process is not root's.
    pub fn become_user(&self) -> io::Result<()> {
        // SAFETY: plain system calls; the home is a string.
        unsafe {
            if libc::setresgid(self.gid, self.gid, self.gid) != 0 || libc::setresuid(self.uid, self.uid, self.uid) != 0 {
                return Err(io::Error::last_os_error());
            }
            // The directory as the user reaches it; without one there is still the root.
            if libc::chdir(self.home.as_ptr()) != 0 && libc::chdir(c"/".as_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{find, find_uid, is_no_group};

    #[test]
    fn root_is_found_and_nobody_else_is_made_up() {
        let root = find(c"root").expect("the database").expect("root");
        assert_eq!((root.uid, root.gid), (0, 0));
        assert!(root.is_in(c"root").expect("the groups"));
        assert!(root.is_in(c"no-such-group-here").is_err_and(|error| is_no_group(&error)));
        assert!(!is_no_group(&std::io::ErrorKind::NotFound.into()));
        assert!(!root.may_sign_in("").expect("the groups") && !root.may_sign_in("root").expect("the groups"));
        assert_eq!(find(c"no-such-user-here").expect("the database"), None);
        assert_eq!(find_uid(0).expect("the database"), Some(root));
    }
}
