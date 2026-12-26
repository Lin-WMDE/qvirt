// SPDX-License-Identifier: GPL-3.0-only

//! The sign-in page, plain HTML that needs no script, and the question to `qvirt-web-login`.

use std::io;
use std::os::unix::net::UnixStream as StdStream;
use std::path::Path;
use std::time::Duration;

use qvirt_web_link::{Answer, MARK, Reach, SignIn};
use qvirt_web_text::{Text, escape};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// How long PAM may take: a wrong password alone makes it wait some seconds.
const PATIENCE: Duration = Duration::from_secs(60);

/// What `qvirt-web-login` let in.
#[derive(Debug)]
pub struct Welcome {
    pub uid: u32,
    /// The browser's mark from here on.
    pub mark: String,
    /// The connection to the session.
    pub link: StdStream,
}

/// What went wrong with a sign-in, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Refused(Answer),
    /// Too many attempts; the seconds until the next, and for whom.
    Later(u32, Reach),
    /// Too many at once.
    Busy,
}

/// The page, with the words of `problem` when a sign-in failed. `user` is filled in again;
/// `next` is where the sign-in leads.
pub fn page(language: &str, host: &str, user: &str, next: &str, problem: Option<Problem>) -> String {
    let text = Text::new(language);
    let problem = problem.map_or_else(String::new, |problem| {
        let words = match problem {
            Problem::Busy => text.busy(),
            Problem::Later(seconds, _) => text.later(seconds.div_ceil(60)),
            Problem::Refused(Answer::Wrong) => text.wrong(),
            Problem::Refused(Answer::NotAllowed) => text.not_allowed(),
            Problem::Refused(Answer::Expired) => text.expired(),
            Problem::Refused(Answer::Failed | Answer::Later | Answer::Welcome) => text.failed(),
        };
        format!("<p class=\"problem\" role=\"alert\">{}</p>\n", escape(&words))
    });
    // The password is what is left to type once there is a name.
    let (at_user, at_password) = if user.is_empty() { (" autofocus", "") } else { ("", " autofocus") };
    format!(
        "<!DOCTYPE html>
<html lang=\"{language}\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>QVirt</title>
<link rel=\"icon\" href=\"/static/icon/fun.wmde.QVirt.svg\">
<link rel=\"stylesheet\" href=\"/static/app.css\">
</head>
<body class=\"login\">
<form method=\"post\" action=\"/login\">
<img src=\"/static/icon/fun.wmde.QVirt.svg\" alt=\"\" width=\"64\" height=\"64\">
<h1>QVirt</h1>
<p class=\"hint\">{hint}</p>
{problem}<input type=\"hidden\" name=\"next\" value=\"{next}\">
<label>{user_label}<input name=\"user\" value=\"{user}\" autocomplete=\"username\" autocapitalize=\"none\" spellcheck=\"false\" required{at_user}></label>
<label>{password_label}<input name=\"password\" type=\"password\" autocomplete=\"current-password\" required{at_password}></label>
<button class=\"suggested\">{sign_in}</button>
</form>
</body>
</html>
",
        hint = escape(&text.sign_in_hint(host)),
        next = escape(next),
        user = escape(user),
        user_label = escape(&text.user()),
        password_label = escape(&text.password()),
        sign_in = escape(&text.sign_in()),
    )
}

/// Asks `qvirt-web-login` at `socket` to let somebody in.
pub async fn ask(socket: &Path, request: &SignIn) -> io::Result<Result<Welcome, Problem>> {
    // What cannot be asked is nobody's name or password.
    let Some(request) = request.encode() else {
        return Ok(Err(Problem::Refused(Answer::Wrong)));
    };
    let no_answer = || io::Error::new(io::ErrorKind::InvalidData, "no answer of a sign-in");
    let asked = async {
        let mut stream = UnixStream::connect(socket).await?;
        stream.write_all(&request).await?;
        match Answer::of(stream.read_u8().await?) {
            Some(Answer::Welcome) => {
                let uid = stream.read_u32().await?;
                let mut mark = vec![0; MARK];
                stream.read_exact(&mut mark).await?;
                let mark = String::from_utf8(mark).map_err(io::Error::other)?;
                Ok(Ok(Welcome { uid, mark, link: stream.into_std()? }))
            }
            Some(Answer::Later) => {
                let seconds = stream.read_u32().await?;
                let reach = Reach::of(stream.read_u8().await?).ok_or_else(no_answer)?;
                Ok(Err(Problem::Later(seconds, reach)))
            }
            Some(answer) => Ok(Err(Problem::Refused(answer))),
            None => Err(no_answer()),
        }
    };
    let answer = tokio::time::timeout(PATIENCE, asked).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
    qvirt_web_link::wipe(request);
    answer
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    use qvirt_web_link::{Answer, MARK, Reach, SignIn};

    use super::{Problem, ask, page};

    #[test]
    fn what_was_typed_stays_words() {
        let page = page("en", "vm\"", "<b>\"", "/m/a", Some(Problem::Refused(Answer::Wrong)));
        assert!(page.contains("value=\"&lt;b&gt;&quot;\"") && page.contains("on vm&quot;<") && page.contains("value=\"/m/a\""));
        assert!(page.contains("role=\"alert\"") && !page.contains("<b>"));
    }

    #[tokio::test]
    async fn the_answer_of_the_sign_in_is_the_helper_s() {
        let path = std::env::temp_dir().join(format!("qvirt-web-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("a socket");
        let helper = std::thread::spawn(move || {
            for answer in [Answer::Welcome, Answer::Wrong, Answer::Later] {
                let (mut stream, _) = listener.accept().expect("asked");
                let request = SignIn::read(&mut stream).expect("a sign-in");
                assert_eq!(request.user, "olha");
                stream.write_all(&[answer.byte()]).expect("answered");
                if answer == Answer::Later {
                    stream.write_all(&[0, 0, 0, 61, b'a']).expect("answered");
                } else if answer == Answer::Welcome {
                    stream.write_all(&[0, 0, 3, 232]).expect("answered");
                    stream.write_all(&[b'a'; MARK]).expect("answered");
                    // The connection is the session's from here on.
                    assert_eq!(stream.read(&mut [0]).expect("the end"), 0);
                }
            }
        });
        let request = SignIn { user: "olha".into(), password: "x".into(), remote: "::1".into(), language: "uk".into(), mark: String::new() };
        let welcome = ask(&path, &request).await.expect("asked").expect("let in");
        assert_eq!((welcome.uid, welcome.mark), (1000, "a".repeat(MARK)));
        drop(welcome.link);
        assert_eq!(ask(&path, &request).await.expect("asked").err(), Some(Problem::Refused(Answer::Wrong)));
        assert_eq!(ask(&path, &request).await.expect("asked").err(), Some(Problem::Later(61, Reach::Address)));
        assert!(page("en", "vm", "olha", "/", Some(Problem::Later(61, Reach::Address))).contains("in 2 min"));
        helper.join().expect("the helper");
        std::fs::remove_file(&path).expect("removed");
        assert!(ask(&path, &request).await.is_err());
    }
}
