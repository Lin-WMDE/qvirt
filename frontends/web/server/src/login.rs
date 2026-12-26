// SPDX-License-Identifier: GPL-3.0-only

//! The sign-in page, plain HTML that needs no script, and the question to `qvirt-web-login`.

use std::io;
use std::os::unix::net::UnixStream as StdStream;
use std::path::Path;
use std::time::Duration;

use qvirt_web_link::{Answer, SignIn};
use qvirt_web_text::{Text, escape};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// How long PAM may take: a wrong password alone makes it wait some seconds.
const PATIENCE: Duration = Duration::from_secs(60);

/// What went wrong with a sign-in, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Refused(Answer),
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
            Problem::Refused(Answer::Wrong) => text.wrong(),
            Problem::Refused(Answer::NotAllowed) => text.not_allowed(),
            Problem::Refused(Answer::Expired) => text.expired(),
            Problem::Refused(Answer::Failed | Answer::Welcome) => text.failed(),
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

/// Asks `qvirt-web-login` at `socket`; the user's number and the connection to the session, or
/// why there is none.
pub async fn ask(socket: &Path, request: &SignIn) -> io::Result<Result<(u32, StdStream), Answer>> {
    // What cannot be asked is nobody's name or password.
    let Some(request) = request.encode() else {
        return Ok(Err(Answer::Wrong));
    };
    let asked = async {
        let mut stream = UnixStream::connect(socket).await?;
        stream.write_all(&request).await?;
        match Answer::of(stream.read_u8().await?) {
            Some(Answer::Welcome) => Ok(Ok((stream.read_u32().await?, stream.into_std()?))),
            Some(answer) => Ok(Err(answer)),
            None => Err(io::Error::new(io::ErrorKind::InvalidData, "no answer of a sign-in")),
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

    use qvirt_web_link::{Answer, SignIn};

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
            for known in [true, false] {
                let (mut stream, _) = listener.accept().expect("asked");
                let request = SignIn::read(&mut stream).expect("a sign-in");
                assert_eq!(request.user, "olha");
                if known {
                    stream.write_all(&[Answer::Welcome.byte(), 0, 0, 3, 232]).expect("answered");
                    // The connection is the session's from here on.
                    assert_eq!(stream.read(&mut [0]).expect("the end"), 0);
                } else {
                    stream.write_all(&[Answer::Wrong.byte()]).expect("answered");
                }
            }
        });
        let request = SignIn { user: "olha".into(), password: "x".into(), remote: "::1".into(), language: "uk".into() };
        let (uid, session) = ask(&path, &request).await.expect("asked").expect("let in");
        assert_eq!(uid, 1000);
        drop(session);
        assert_eq!(ask(&path, &request).await.expect("asked").err(), Some(Answer::Wrong));
        helper.join().expect("the helper");
        std::fs::remove_file(&path).expect("removed");
        assert!(ask(&path, &request).await.is_err());
    }
}
