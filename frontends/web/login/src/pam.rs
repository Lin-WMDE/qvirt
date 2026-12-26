// SPDX-License-Identifier: GPL-3.0-only

//! What of libpam a sign-in needs. The conversation has one thing to say, the password, and says
//! it once: a stack that asks for more than that, a second factor for one, does not let in here.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

use qvirt_web_link::wipe;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

type Converse = extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    converse: Converse,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conversation: *const Conversation, handle: *mut *mut c_void) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
    fn pam_set_item(handle: *mut c_void, item: c_int, value: *const c_void) -> c_int;
    fn pam_get_item(handle: *const c_void, item: c_int, value: *mut *const c_void) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_open_session(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_close_session(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_putenv(handle: *mut c_void, variable: *const c_char) -> c_int;
    fn pam_getenvlist(handle: *mut c_void) -> *mut *mut c_char;
    fn pam_strerror(handle: *mut c_void, code: c_int) -> *const c_char;
}

const SUCCESS: c_int = 0;
const PERM_DENIED: c_int = 6;
const AUTH_ERR: c_int = 7;
const USER_UNKNOWN: c_int = 10;
const MAXTRIES: c_int = 11;
const NEW_AUTHTOK_REQD: c_int = 12;
const ACCT_EXPIRED: c_int = 13;
const CONV_ERR: c_int = 19;
const BUF_ERR: c_int = 5;

const ITEM_USER: c_int = 2;
const ITEM_RHOST: c_int = 4;

const PROMPT_ECHO_OFF: c_int = 1;
const ERROR_MSG: c_int = 3;
const TEXT_INFO: c_int = 4;

const ESTABLISH_CRED: c_int = 0x2;
const DELETE_CRED: c_int = 0x4;
/// An empty password is no password.
const DISALLOW_NULL_AUTHTOK: c_int = 0x1;

/// Why PAM does not let a user in.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The user or the password is wrong.
    Wrong,
    /// The account may not be used, or not now.
    NotAllowed,
    /// The password is to be changed first.
    Expired,
    /// PAM did not work, in its own words.
    Failed(String),
}

impl Refusal {
    fn of_authentication(code: c_int, words: String) -> Self {
        match code {
            AUTH_ERR | USER_UNKNOWN | MAXTRIES | PERM_DENIED => Self::Wrong,
            _ => Self::Failed(words),
        }
    }

    fn of_account(code: c_int, words: String) -> Self {
        match code {
            NEW_AUTHTOK_REQD => Self::Expired,
            AUTH_ERR | USER_UNKNOWN | PERM_DENIED | ACCT_EXPIRED => Self::NotAllowed,
            _ => Self::Failed(words),
        }
    }
}

/// The password until the one question about it, wiped when it is asked or never was.
struct Secret(Option<CString>);

impl Drop for Secret {
    fn drop(&mut self) {
        if let Some(password) = self.0.take() {
            wipe(password.into_bytes());
        }
    }
}

/// Answers a module's questions: the password for the first one that is not to be shown, and
/// nothing else. What it only says goes to the log.
extern "C" fn converse(count: c_int, messages: *mut *const Message, responses: *mut *mut Response, data: *mut c_void) -> c_int {
    let Some(count) = usize::try_from(count).ok().filter(|count| (1..=32).contains(count)) else {
        return CONV_ERR;
    };
    // SAFETY: calloc of a plain structure; a null is checked. libpam frees it with free().
    let answers = unsafe { libc::calloc(count, size_of::<Response>()) }.cast::<Response>();
    if answers.is_null() {
        return BUF_ERR;
    }
    // SAFETY: `data` is the `Secret` that `Session::start` keeps in a box for as long as the
    // handle lives, and libpam converses from the thread that calls it, one call at a time.
    let secret = unsafe { &mut *data.cast::<Secret>() };
    for index in 0..count {
        // SAFETY: Linux-PAM gives an array of `count` pointers to messages, whose text is a
        // string or null.
        let (style, text) = unsafe {
            let message = &**messages.add(index);
            let text = if message.text.is_null() { String::new() } else { CStr::from_ptr(message.text).to_string_lossy().into_owned() };
            (message.style, text)
        };
        match style {
            PROMPT_ECHO_OFF if secret.0.is_some() => {
                let password = secret.0.take().unwrap_or_default();
                // SAFETY: `answers` has `count` elements; strdup's copy is libpam's to free.
                unsafe { (*answers.add(index)).text = libc::strdup(password.as_ptr()) };
                wipe(password.into_bytes());
            }
            ERROR_MSG | TEXT_INFO => eprintln!("<6>PAM says: {}", text.trim()),
            _ => {
                eprintln!("<4>PAM asks for more than a password: {}", text.trim());
                // SAFETY: what was given out so far is strdup's or null, the array calloc's.
                unsafe {
                    for given in 0..index {
                        libc::free((*answers.add(given)).text.cast());
                    }
                    libc::free(answers.cast());
                }
                return CONV_ERR;
            }
        }
    }
    // SAFETY: libpam gives a place for the answers.
    unsafe { *responses = answers };
    SUCCESS
}

/// A sign-in under way and then the user's session, closed when it is dropped.
pub struct Session {
    handle: *mut c_void,
    status: c_int,
    open: bool,
    /// What `converse` gets; behind a pointer, as libpam holds it.
    secret: *mut Secret,
}

impl Session {
    /// Checks the password of `user`, who comes from `remote`, and that the account may be used,
    /// by the stack `service`.
    pub fn start(service: &CStr, user: &CStr, password: CString, remote: &CStr) -> Result<Self, Refusal> {
        let secret = Box::into_raw(Box::new(Secret(Some(password))));
        let conversation = Conversation { converse, data: secret.cast() };
        let mut handle = ptr::null_mut();
        // SAFETY: strings that live through the call, and libpam copies the conversation.
        let status = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &raw const conversation, &raw mut handle) };
        let mut session = Self { handle, status, open: false, secret };
        if status != SUCCESS {
            return Err(Refusal::Failed("PAM did not start".to_owned()));
        }
        // SAFETY: the handle is started; libpam copies the item, a string.
        session.status = unsafe { pam_set_item(session.handle, ITEM_RHOST, remote.as_ptr().cast()) };
        if session.status != SUCCESS {
            return Err(Refusal::Failed(session.words()));
        }
        // SAFETY: the handle is started.
        session.status = unsafe { pam_authenticate(session.handle, DISALLOW_NULL_AUTHTOK) };
        if session.status != SUCCESS {
            return Err(Refusal::of_authentication(session.status, session.words()));
        }
        // SAFETY: as above.
        session.status = unsafe { pam_acct_mgmt(session.handle, DISALLOW_NULL_AUTHTOK) };
        if session.status != SUCCESS {
            return Err(Refusal::of_account(session.status, session.words()));
        }
        Ok(session)
    }

    /// Whom PAM let in: a module may have made another user of the one who asked.
    pub fn user(&self) -> Option<CString> {
        let mut user = ptr::null();
        // SAFETY: the handle is started; the item is a string of libpam's or null, copied here.
        unsafe {
            let status = pam_get_item(self.handle, ITEM_USER, &raw mut user);
            (status == SUCCESS && !user.is_null()).then(|| CStr::from_ptr(user.cast()).to_owned())
        }
    }

    /// Opens the user's session with `variables` in its environment, `NAME=value`: systemd starts
    /// the user's services with it, and this process is in the session from here on.
    pub fn open(&mut self, variables: &[CString]) -> Result<(), Refusal> {
        for variable in variables {
            // SAFETY: the handle is started; libpam copies the variable.
            self.status = unsafe { pam_putenv(self.handle, variable.as_ptr()) };
            if self.status != SUCCESS {
                return Err(Refusal::Failed(self.words()));
            }
        }
        // SAFETY: the handle is started.
        self.status = unsafe { pam_setcred(self.handle, ESTABLISH_CRED) };
        if self.status != SUCCESS {
            return Err(Refusal::Failed(self.words()));
        }
        // SAFETY: as above.
        self.status = unsafe { pam_open_session(self.handle, 0) };
        if self.status != SUCCESS {
            return Err(Refusal::Failed(self.words()));
        }
        self.open = true;
        Ok(())
    }

    /// The environment of the session as the modules made it.
    pub fn environment(&self) -> Vec<(String, String)> {
        let mut variables = Vec::new();
        // SAFETY: a null-terminated array of strings, all of it this caller's to free.
        unsafe {
            let list = pam_getenvlist(self.handle);
            if list.is_null() {
                return variables;
            }
            let mut at = list;
            while !(*at).is_null() {
                if let Some((name, value)) = CStr::from_ptr(*at).to_string_lossy().split_once('=') {
                    variables.push((name.to_owned(), value.to_owned()));
                }
                libc::free((*at).cast());
                at = at.add(1);
            }
            libc::free(list.cast());
        }
        variables
    }

    fn words(&self) -> String {
        // SAFETY: the handle is started; the string is libpam's own and is copied.
        unsafe {
            let words = pam_strerror(self.handle, self.status);
            if words.is_null() { self.status.to_string() } else { CStr::from_ptr(words).to_string_lossy().into_owned() }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: each is called once and in this order, on a handle that was started; the secret
        // came from Box::into_raw, and after pam_end nobody converses.
        unsafe {
            if !self.handle.is_null() {
                if self.open {
                    pam_close_session(self.handle, 0);
                    pam_setcred(self.handle, DELETE_CRED);
                }
                pam_end(self.handle, self.status);
            }
            drop(Box::from_raw(self.secret));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString, c_int, c_void};
    use std::ptr;

    use super::{CONV_ERR, ERROR_MSG, Message, PROMPT_ECHO_OFF, Refusal, Response, SUCCESS, Secret, TEXT_INFO, converse};

    /// Asks `styles` of the conversation at once; the answers, or its error.
    fn ask(secret: &mut Secret, styles: &[c_int]) -> Result<Vec<Option<CString>>, c_int> {
        let messages: Vec<Message> = styles.iter().map(|style| Message { style: *style, text: c"Password: ".as_ptr() }).collect();
        let mut pointers: Vec<*const Message> = messages.iter().map(ptr::from_ref).collect();
        let mut responses: *mut Response = ptr::null_mut();
        let count = c_int::try_from(styles.len()).unwrap();
        let code = converse(count, pointers.as_mut_ptr(), &raw mut responses, ptr::from_mut(secret).cast::<c_void>());
        if code != SUCCESS {
            assert!(responses.is_null());
            return Err(code);
        }
        let mut answers = Vec::new();
        for index in 0..styles.len() {
            // SAFETY: the conversation made an array of that many.
            unsafe {
                let text = (*responses.add(index)).text;
                answers.push((!text.is_null()).then(|| CStr::from_ptr(text).to_owned()));
                libc::free(text.cast());
            }
        }
        // SAFETY: calloc's.
        unsafe { libc::free(responses.cast()) };
        Ok(answers)
    }

    #[test]
    fn the_password_is_said_once_and_nothing_else_is() {
        let mut secret = Secret(Some(c"s3cret".to_owned()));
        assert_eq!(ask(&mut secret, &[TEXT_INFO, ERROR_MSG]), Ok(vec![None, None]));
        assert_eq!(ask(&mut secret, &[TEXT_INFO, PROMPT_ECHO_OFF]), Ok(vec![None, Some(c"s3cret".to_owned())]));
        // A second factor, a new password, the user's name.
        assert_eq!(ask(&mut secret, &[PROMPT_ECHO_OFF]), Err(CONV_ERR));
        let mut secret = Secret(Some(c"s3cret".to_owned()));
        assert_eq!(ask(&mut secret, &[PROMPT_ECHO_OFF, PROMPT_ECHO_OFF]), Err(CONV_ERR));
        assert_eq!(ask(&mut Secret(Some(c"s3cret".to_owned())), &[2]), Err(CONV_ERR));
        assert_eq!(ask(&mut Secret(None), &[]), Err(CONV_ERR));
    }

    #[test]
    fn a_wrong_user_reads_as_a_wrong_password() {
        let of = |code| Refusal::of_authentication(code, String::new());
        assert_eq!(of(super::USER_UNKNOWN), Refusal::Wrong);
        assert_eq!(of(super::AUTH_ERR), Refusal::Wrong);
        assert_eq!(of(CONV_ERR), Refusal::Failed(String::new()));
        assert_eq!(Refusal::of_account(super::NEW_AUTHTOK_REQD, String::new()), Refusal::Expired);
        assert_eq!(Refusal::of_account(super::ACCT_EXPIRED, String::new()), Refusal::NotAllowed);
    }
}
