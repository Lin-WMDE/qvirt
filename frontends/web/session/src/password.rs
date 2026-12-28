// SPDX-License-Identifier: GPL-3.0-only

//! One question for an administrator's password: what the page shows of it, and the talk with
//! polkit's helper, which checks the answer with PAM as root. The password goes from the browser's
//! message to the helper's socket; the model, the page and the log never have it.

use std::io;
use std::path::Path;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// polkit's helper: one process of root's for each connection.
pub const HELPER: &str = "/run/polkit/agent-helper.socket";
/// How many passwords may be tried, as with `sudo`.
const ATTEMPTS: u32 = 3;
/// The longest answer PAM takes, `PAM_MAX_RESP_SIZE` without its end.
const LONGEST: usize = 511;

/// What was typed; its memory is overwritten when it goes.
pub struct Secret(Vec<u8>);

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(text.into_bytes())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        qvirt_web_link::wipe(std::mem::take(&mut self.0));
    }
}

impl Secret {
    /// The helper reads a line: what is more than one cannot be anybody's password.
    fn fits(&self) -> bool {
        self.0.len() <= LONGEST && !self.0.iter().any(|byte| matches!(byte, b'\n' | 0))
    }
}

/// What is asked.
pub struct Question {
    /// Tells one question from the next.
    pub number: u64,
    /// polkit's words, with the device in them.
    pub message: String,
    /// The names of the administrators any of whom may answer; not empty.
    pub people: Vec<String>,
    /// polkit's name for the question.
    pub cookie: String,
}

/// What the page shows of a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub number: u64,
    pub message: String,
    pub people: Vec<String>,
    /// Whose password it is, a place in `people`.
    pub chosen: usize,
    /// What PAM asks for after the password, in its words.
    pub prompt: Option<String>,
    /// What is typed is not to be seen.
    pub hidden: bool,
    /// What PAM said besides.
    pub notes: Vec<String>,
    /// The last password was wrong: how many may still be tried.
    pub left: Option<u32>,
    /// An answer is being checked.
    pub busy: bool,
}

impl Shown {
    /// Whether another administrator can be chosen: a talk with the helper is about one.
    pub fn chooses(&self) -> bool {
        !self.busy && self.prompt.is_none()
    }

    /// The answer `secret`, on its way from now on; `None` when none is waited for. An empty
    /// password is a slip of the finger, not worth an attempt; to another question it is an answer.
    pub fn answer(&mut self, secret: Secret) -> Option<Reply> {
        let good = !self.busy && (self.prompt.is_some() || !secret.0.is_empty());
        good.then(|| {
            self.busy = true;
            Reply { who: self.chosen, secret }
        })
    }
}

/// An answer, of the administrator at the place `who`.
pub struct Reply {
    pub who: usize,
    pub secret: Secret,
}

/// What a question says to the page it is asked on. The page closes the question by letting go of
/// the sender of the replies.
pub enum Said {
    Asked(Shown, UnboundedSender<Reply>),
    Changed(Shown),
    /// It is answered, or not wanted any more.
    Over,
    /// No password was right; with what PAM said to the last.
    Refused(Vec<String>),
    /// It could not be asked.
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Right,
    Refused(Vec<String>),
    /// The page closed it.
    Closed,
}

/// Asks `question` on `page` until a password is right, [`ATTEMPTS`] were not, or the page closes
/// it.
///
/// The helper is not spoken to before there is a password: a talk that is broken off may count as
/// a wrong password.
pub async fn ask(question: Question, helper: &Path, page: &UnboundedSender<Said>) -> io::Result<Outcome> {
    let Question { number, message, people, cookie } = question;
    let shown = Shown { number, message, people, chosen: 0, prompt: None, hidden: true, notes: Vec::new(), left: None, busy: false };
    let (answers, replies) = unbounded_channel();
    // To a closed page it does not get, and then there are no replies either.
    let _ = page.send(Said::Asked(shown.clone(), answers));
    let mut talk = Talk { shown, page, replies };
    for left in (0..ATTEMPTS).rev() {
        let Some(Reply { who, secret }) = talk.replies.recv().await else { return Ok(Outcome::Closed) };
        match talk.check(helper, &cookie, who, secret).await? {
            None => return Ok(Outcome::Closed),
            Some(true) => return Ok(Outcome::Right),
            Some(false) if left > 0 => talk.show(|shown| (shown.left, shown.prompt, shown.hidden, shown.busy) = (Some(left), None, true, false)),
            Some(false) => {}
        }
    }
    Ok(Outcome::Refused(talk.shown.notes))
}

struct Talk<'a> {
    shown: Shown,
    page: &'a UnboundedSender<Said>,
    replies: UnboundedReceiver<Reply>,
}

impl Talk<'_> {
    fn show(&mut self, change: impl FnOnce(&mut Shown)) {
        change(&mut self.shown);
        // As in `ask`: a page that is gone closes the question.
        let _ = self.page.send(Said::Changed(self.shown.clone()));
    }

    /// Whether PAM lets the administrator `who` in with `secret`, its answer to the first hidden
    /// question; the others the page is asked. `None` when it closed the question meanwhile.
    async fn check(&mut self, helper: &Path, cookie: &str, who: usize, secret: Secret) -> io::Result<Option<bool>> {
        self.show(|shown| (shown.chosen, shown.left, shown.busy, shown.notes) = (who, None, true, Vec::new()));
        if !secret.fits() {
            return Ok(Some(false));
        }
        let mut socket = UnixStream::connect(helper).await.map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", helper.display())))?;
        let (read, mut write) = socket.split();
        write.write_all(format!("{}\n{cookie}\n", self.shown.people[who]).as_bytes()).await?;
        let mut lines = BufReader::new(read).lines();
        let mut secret = Some(secret);
        loop {
            let line = tokio::select! {
                line = lines.next_line() => line?,
                reply = self.replies.recv() => match reply {
                    None => return Ok(None),
                    // Sent twice.
                    Some(_) => continue,
                },
            };
            let line = line.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, format!("{}: it ended without an answer", helper.display())))?;
            let (kind, text) = line.split_once(' ').unwrap_or((&line, ""));
            match kind {
                "SUCCESS" => return Ok(Some(true)),
                "FAILURE" => return Ok(Some(false)),
                "PAM_TEXT_INFO" | "PAM_ERROR_MSG" => self.show(|shown| shown.notes.push(plain(text))),
                "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => {
                    let hidden = kind == "PAM_PROMPT_ECHO_OFF";
                    let answer = if let Some(secret) = secret.take_if(|_| hidden) {
                        secret
                    } else {
                        self.show(|shown| (shown.prompt, shown.hidden, shown.busy) = (Some(plain(text)), hidden, false));
                        let Some(reply) = self.replies.recv().await else { return Ok(None) };
                        self.show(|shown| shown.busy = true);
                        reply.secret
                    };
                    if !answer.fits() {
                        return Ok(Some(false));
                    }
                    write.write_all(&answer.0).await?;
                    write.write_all(b"\n").await?;
                }
                // Its text may repeat what was typed.
                _ => tracing::warn!("polkit's helper said something unknown"),
            }
        }
    }
}

/// The words of the helper as PAM said them: it escapes them as a string of C, every byte beyond
/// ASCII in octal.
fn plain(text: &str) -> String {
    let mut plain = Vec::with_capacity(text.len());
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            plain.push(byte);
            continue;
        }
        match bytes.next() {
            Some(first @ b'0'..=b'7') => {
                let mut value = first - b'0';
                for _ in 0..2 {
                    let Some(digit) = bytes.next_if(|byte| matches!(byte, b'0'..=b'7')) else { break };
                    value = value.wrapping_mul(8).wrapping_add(digit - b'0');
                }
                plain.push(value);
            }
            Some(b'n') => plain.push(b'\n'),
            Some(b'b' | b'f' | b'r' | b't' | b'v') => plain.push(b' '),
            Some(other) => plain.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&plain).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixListener;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
    use tokio::task::JoinHandle;

    use super::{Outcome, Question, Reply, Said, Shown, ask, plain};

    /// A helper that says the lines of each of `talks` in turn, reads a line after every prompt, and
    /// returns what it was told.
    fn helper(name: &str, talks: Vec<Vec<&'static str>>) -> (PathBuf, JoinHandle<Vec<String>>) {
        let path = std::env::temp_dir().join(format!("qvirt-web-helper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("a socket");
        let told = tokio::spawn(async move {
            let mut told = Vec::new();
            for talk in talks {
                let (mut socket, _) = listener.accept().await.expect("a talk");
                let (read, mut write) = socket.split();
                let mut lines = BufReader::new(read).lines();
                let mut hear = async || lines.next_line().await.ok().flatten().unwrap_or_else(|| "nothing".to_owned());
                told.push(format!("{} {}", hear().await, hear().await));
                for line in talk {
                    write.write_all(format!("{line}\n").as_bytes()).await.expect("the other end");
                    if line.starts_with("PAM_PROMPT") {
                        told.push(hear().await);
                    }
                }
            }
            told
        });
        (path, told)
    }

    struct Page {
        said: UnboundedReceiver<Said>,
        answers: Option<UnboundedSender<Reply>>,
        shown: Option<Shown>,
    }

    impl Page {
        /// Takes what the question says until what it shows is `wanted`.
        async fn until(&mut self, wanted: impl Fn(&Shown) -> bool) -> Shown {
            loop {
                if let Some(shown) = self.shown.as_ref().filter(|shown| wanted(shown)) {
                    return shown.clone();
                }
                match self.said.recv().await.expect("more of the question") {
                    Said::Asked(shown, answers) => (self.shown, self.answers) = (Some(shown), Some(answers)),
                    Said::Changed(shown) => self.shown = Some(shown),
                    Said::Over | Said::Refused(_) | Said::Failed(_) => panic!("the agent says that"),
                }
            }
        }

        /// Whether the question waited for that.
        fn answer(&mut self, who: usize, text: &str) -> bool {
            let shown = self.shown.as_mut().expect("a question");
            shown.chosen = who;
            let Some(reply) = shown.answer(text.to_owned().into()) else { return false };
            self.answers.as_ref().expect("a question").send(reply).is_ok()
        }
    }

    fn asked(path: PathBuf) -> (Page, JoinHandle<std::io::Result<Outcome>>) {
        let (page, said) = unbounded_channel();
        let question = Question { number: 7, message: "Give the stick".into(), people: vec!["olha".into(), "petro".into()], cookie: "c00k1e".into() };
        let asked = tokio::spawn(async move {
            let outcome = ask(question, &path, &page).await;
            let _ = std::fs::remove_file(&path);
            outcome
        });
        (Page { said, answers: None, shown: None }, asked)
    }

    #[tokio::test]
    async fn a_wrong_password_is_asked_again_and_a_right_one_ends_it() {
        let wrong = vec!["PAM_PROMPT_ECHO_OFF Password: ", "PAM_ERROR_MSG \\320\\235\\321\\226\\n", "FAILURE"];
        let (path, told) = helper("again", vec![wrong, vec!["PAM_PROMPT_ECHO_OFF Password: ", "SUCCESS"]]);
        let (mut page, asked) = asked(path);
        let first = page.until(|_| true).await;
        assert!(first.chooses() && first.hidden && first.prompt.is_none() && first.left.is_none());
        // An empty one is no attempt, and one at a time is checked.
        assert!(!page.answer(1, "") && page.answer(1, "wrong") && !page.answer(1, "wrong"));
        assert!(!page.until(|shown| shown.busy).await.chooses());
        let again = page.until(|shown| shown.left.is_some()).await;
        assert_eq!((again.left, again.chosen, again.notes.as_slice(), again.busy), (Some(2), 1, ["Ні".to_owned()].as_slice(), false));
        page.answer(0, "пароль");
        assert_eq!(asked.await.expect("the question").expect("the helper"), Outcome::Right);
        assert_eq!(told.await.expect("the helper"), ["petro c00k1e", "wrong", "olha c00k1e", "пароль"]);
    }

    #[tokio::test]
    async fn three_wrong_ones_are_all() {
        let no = || vec!["PAM_PROMPT_ECHO_OFF Password: ", "PAM_TEXT_INFO locked", "FAILURE"];
        let (path, told) = helper("three", vec![no(), no()]);
        let (mut page, asked) = asked(path);
        page.until(|_| true).await;
        page.answer(0, "one");
        page.until(|shown| shown.left == Some(2)).await;
        // It cannot be a password, so the helper is not troubled with it.
        page.answer(0, "two\nlines");
        page.until(|shown| shown.left == Some(1)).await;
        page.answer(0, "three");
        assert_eq!(asked.await.expect("the question").expect("the helper"), Outcome::Refused(vec!["locked".to_owned()]));
        assert_eq!(told.await.expect("the helper"), ["olha c00k1e", "one", "olha c00k1e", "three"]);
    }

    #[tokio::test]
    async fn what_pam_asks_besides_the_page_is_asked() {
        let talk = vec!["PAM_PROMPT_ECHO_ON Site: ", "PAM_PROMPT_ECHO_OFF Password: ", "PAM_PROMPT_ECHO_OFF One-time code: ", "SUCCESS"];
        let (path, told) = helper("more", vec![talk]);
        let (mut page, asked) = asked(path);
        page.until(|_| true).await;
        page.answer(0, "word");
        let site = page.until(|shown| shown.prompt.is_some()).await;
        assert_eq!((site.prompt.as_deref(), site.hidden, site.chooses()), (Some("Site:"), false, false));
        page.answer(0, "kyiv");
        let code = page.until(|shown| !shown.busy && shown.prompt.as_deref() == Some("One-time code:")).await;
        assert!(code.hidden);
        assert!(page.answer(0, ""));
        assert_eq!(asked.await.expect("the question").expect("the helper"), Outcome::Right);
        // The password was kept for the first hidden question; an empty answer to another is one.
        assert_eq!(told.await.expect("the helper"), ["olha c00k1e", "kyiv", "word", ""]);
    }

    #[tokio::test]
    async fn a_page_that_lets_go_closes_it() {
        // Before a password the helper hears nothing: there is none here.
        let (mut page, before) = asked("/nonexistent/helper".into());
        page.until(|_| true).await;
        drop(page);
        assert_eq!(before.await.expect("the question").expect("no helper"), Outcome::Closed);
        // While it is checked, too.
        let (path, _told) = helper("close", vec![vec!["PAM_PROMPT_ECHO_OFF Password: ", "PAM_PROMPT_ECHO_OFF Code: "]]);
        let (mut page, during) = asked(path);
        page.until(|_| true).await;
        page.answer(0, "word");
        page.until(|shown| shown.prompt.is_some()).await;
        drop(page);
        assert_eq!(during.await.expect("the question").expect("the helper"), Outcome::Closed);
        // A helper that is not there is said.
        let (mut page, without) = asked("/nonexistent/helper".into());
        page.until(|_| true).await;
        page.answer(0, "word");
        assert!(without.await.expect("the question").is_err_and(|error| error.to_string().contains("/nonexistent/helper")));
    }

    #[test]
    fn words_of_pam_are_words_again() {
        assert_eq!(plain("\\\"a\\\\b\\\" \\303\\251\\t1\\n"), "\"a\\b\" é 1");
        assert_eq!(plain("\\"), "");
        assert_eq!(plain("\\777 \\0"), "\u{fffd} \0");
    }
}
