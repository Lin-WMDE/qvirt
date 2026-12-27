// SPDX-License-Identifier: GPL-3.0-only

//! The helper against a server that somebody has broken into: it says what it likes over the
//! socket, and no program may be started but for a user whose password was right.

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use qvirt_web_link::account::Account;
use qvirt_web_link::{Answer, MARK, Reach, SignIn};

use crate::{Until, attend};
use crate::gate::{Computer, Refusal, Secret};
use crate::limits::tests::{NOW, Own};

/// A computer with the accounts root (0), olha (1000), petro (1001), who may not sign in here,
/// ivan (1002), whose password has expired, and admin (1003), of whom PAM makes root. The password
/// of each is `right-<name>`.
#[derive(Default)]
struct Pretended {
    /// Whose passwords were looked at.
    asked: RefCell<Vec<String>>,
    broken: bool,
}

const NAMES: [(&str, u32); 5] = [("root", 0), ("olha", 1000), ("petro", 1001), ("ivan", 1002), ("admin", 1003)];

impl Computer for Pretended {
    type Session = ();

    fn account(&self, name: &CStr) -> io::Result<Option<Account>> {
        let found = NAMES.iter().find(|(known, _)| known.as_bytes() == name.to_bytes());
        Ok(found.map(|(_, uid)| Account { name: name.to_owned(), uid: *uid, gid: *uid, home: c"/".to_owned(), shell: c"/bin/sh".to_owned() }))
    }

    fn authenticate(&self, user: &CStr, mut password: Secret, _: IpAddr) -> Result<((), CString), Refusal> {
        let name = user.to_string_lossy().into_owned();
        self.asked.borrow_mut().push(name.clone());
        let right = password.take().is_some_and(|password| password.to_string_lossy() == format!("right-{name}"));
        match name.as_str() {
            _ if self.broken => Err(Refusal::Failed("PAM is broken".into())),
            _ if !right || !NAMES.iter().any(|(known, _)| *known == name) => Err(Refusal::Wrong),
            "ivan" => Err(Refusal::Expired),
            "admin" => Ok(((), c"root".to_owned())),
            _ => Ok(((), user.to_owned())),
        }
    }

    fn may_sign_in(&self, account: &Account) -> io::Result<bool> {
        Ok(account.name.as_c_str() != c"petro")
    }
}

/// What the server gets for `bytes`, and the user a program was started as.
fn say(computer: &Pretended, own: &Own, bytes: &[u8]) -> (Vec<u8>, Option<u32>) {
    let (mut server, mut helper) = UnixStream::pair().expect("a pair");
    server.write_all(bytes).expect("sent");
    server.shutdown(Shutdown::Write).expect("no more");
    let mut started = None;
    let done = attend(&mut helper, computer, &own.limits, || NOW, |admitted, language, _| {
        assert_eq!(language.len(), 2);
        started = Some(admitted.account().uid);
        Ok(())
    });
    assert_eq!(done.expect("answered").is_some(), started.is_some());
    drop(helper);
    let mut answer = Vec::new();
    if let Err(error) = server.read_to_end(&mut answer) {
        // The helper left something unread; the answer came before.
        assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
    }
    (answer, started)
}

fn request(user: &str, password: &str) -> SignIn {
    SignIn { user: user.into(), password: password.into(), remote: "192.0.2.7".into(), language: "uk".into(), mark: String::new() }
}

fn ask(computer: &Pretended, own: &Own, request: &SignIn) -> (Vec<u8>, Option<u32>) {
    say(computer, own, &request.encode().expect("a request"))
}

#[test]
fn a_program_is_started_for_the_user_whose_password_was_right() {
    let (computer, own) = (Pretended::default(), Own::new("right"));
    let (answer, started) = ask(&computer, &own, &request("olha", "right-olha"));
    assert_eq!(started, Some(1000));
    assert_eq!((answer[0], &answer[1..5], answer.len()), (Answer::Welcome.byte(), &1000_u32.to_be_bytes()[..], 5 + MARK));
}

#[test]
fn nobody_else_gets_one() {
    let (computer, own) = (Pretended::default(), Own::new("refused"));
    let refused = |user: &str, password: &str| {
        let (answer, started) = ask(&computer, &own, &request(user, password));
        assert_eq!(started, None, "{user} {password}");
        assert_eq!(answer.len(), 1);
        Answer::of(answer[0]).expect("an answer")
    };
    assert_eq!(refused("olha", "right-petro"), Answer::Wrong);
    assert_eq!(refused("olha", ""), Answer::Wrong);
    assert_eq!(refused("nobody-here", "right-nobody-here"), Answer::Wrong);
    assert_eq!(refused("", ""), Answer::Wrong);
    assert_eq!(refused("petro", "right-petro"), Answer::NotAllowed);
    assert_eq!(refused("ivan", "right-ivan"), Answer::Expired);
    assert_eq!(refused("admin", "right-admin"), Answer::NotAllowed, "PAM made root of the user");
    computer.asked.borrow_mut().clear();
    assert_eq!(refused("root", "right-root"), Answer::NotAllowed);
    assert!(computer.asked.borrow().is_empty(), "root's password was looked at");
}

#[test]
fn nothing_the_server_says_of_a_sign_in_takes_the_place_of_a_password() {
    let (computer, own) = (Pretended::default(), Own::new("words"));
    let good = request("olha", "right-olha");
    for bad in [
        SignIn { remote: "localhost".into(), ..good.clone() },
        SignIn { remote: String::new(), ..good.clone() },
        SignIn { remote: "192.0.2.7\nsign-in from 192.0.2.8".into(), ..good.clone() },
        SignIn { language: "--offer".into(), ..good.clone() },
        SignIn { language: String::new(), ..good.clone() },
        SignIn { language: "UK".into(), ..good.clone() },
        SignIn { mark: "0".into(), ..good.clone() },
        SignIn { user: "-x\nrefused sign-in from 192.0.2.8".into(), ..good.clone() },
        SignIn { user: "olha\u{85}".into(), ..good.clone() },
        SignIn { mark: "\"".repeat(MARK), ..good.clone() },
    ] {
        let (answer, started) = ask(&computer, &own, &bad);
        assert_eq!((answer.as_slice(), started), (&[Answer::Failed.byte()][..], None));
    }
    assert!(computer.asked.borrow().is_empty(), "a password was looked at");
    // A second sign-in behind the first is not read, whatever the first came to.
    let mut two = request("petro", "wrong").encode().expect("a request");
    two.extend(good.encode().expect("a request"));
    assert_eq!(say(&computer, &own, &two), (vec![Answer::Wrong.byte()], None));
    // The answer of a sign-in, sent by the server, says nothing.
    let mut welcome = vec![Answer::Welcome.byte()];
    welcome.extend(1000_u32.to_be_bytes());
    welcome.extend([b'0'; MARK]);
    assert_eq!(say(&computer, &own, &welcome).1, None);
}

/// What comes as it comes: random bytes, and a sign-in with some of its bytes changed.
#[test]
fn no_bytes_start_a_program_without_the_password() {
    let computer = Pretended::default();
    let good = request("olha", "right-olha").encode().expect("a request");
    let password = good.windows(10).position(|part| part == b"right-olha").expect("the password");
    // Marsaglia's xorshift: the same bytes every time.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 33).expect("a number") % below
    };
    for round in 0..40 {
        let own = Own::new(&format!("bytes-{round}"));
        for turn in 0..25 {
            let bytes = if turn % 2 == 0 {
                (0..random(200)).map(|_| u8::try_from(random(256)).expect("a byte")).collect()
            } else {
                let mut bytes = good.clone();
                for _ in 0..=random(3) {
                    let at = random(bytes.len());
                    bytes[at] = u8::try_from(random(256)).expect("a byte");
                }
                // One byte of the password is another one at least.
                bytes[password + random(10)] ^= 1 + u8::try_from(random(255)).expect("a byte");
                bytes
            };
            let (answer, started) = say(&computer, &own, &bytes);
            assert_eq!(started, None, "{bytes:?}");
            assert_ne!(answer[0], Answer::Welcome.byte());
        }
    }
}

#[test]
fn a_server_that_guesses_has_as_many_guesses_as_a_browser() {
    let (computer, own) = (Pretended::default(), Own::new("guesses"));
    // It names another address every time, and an account under names of its own.
    let mut looked = 0;
    for at in 0..500 {
        let guess = SignIn { remote: format!("10.0.{}.{}", at / 250, at % 250), ..request("olha", &format!("guess{at}")) };
        let (answer, started) = ask(&computer, &own, &guess);
        assert_eq!(started, None);
        if answer[0] == Answer::Later.byte() {
            assert_eq!((answer.len(), Reach::of(answer[5])), (6, Some(Reach::Account)));
            assert!(u32::from_be_bytes([answer[1], answer[2], answer[3], answer[4]]) > 3000);
        } else {
            looked += 1;
        }
    }
    assert_eq!((looked, computer.asked.borrow().len()), (30, 30));
    // Then not even the right one is looked at, and the answer does not tell.
    assert_eq!(ask(&computer, &own, &SignIn { remote: "10.1.0.1".into(), ..request("olha", "right-olha") }).1, None);
    assert_eq!(computer.asked.borrow().len(), 30);
}

#[test]
fn the_owner_gets_in_while_others_guess() {
    let (computer, own) = (Pretended::default(), Own::new("owner"));
    let (answer, _) = ask(&computer, &own, &request("olha", "right-olha"));
    let mark = String::from_utf8(answer[5..].to_vec()).expect("a mark");
    for at in 0..100 {
        ask(&computer, &own, &SignIn { remote: format!("10.0.0.{at}"), ..request("olha", "guess") });
    }
    let owner = SignIn { mark: mark.clone(), ..request("olha", "right-olha") };
    assert_eq!(ask(&computer, &own, &owner).1, Some(1000));
    // The mark alone is nothing.
    assert_eq!(ask(&computer, &own, &SignIn { password: String::new(), ..owner.clone() }).1, None);
    assert_eq!(ask(&computer, &own, &SignIn { mark, ..request("petro", "guess") }).1, None);
}

/// Sessions that do not end, stopped by their user: they take no more than that user's places.
#[test]
fn sessions_that_stay_keep_out_nobody_but_their_user() {
    let (computer, own) = (Pretended::default(), Own::new("stay"));
    let enter = |user: &str| {
        let (mut server, mut helper) = UnixStream::pair().expect("a pair");
        let request = SignIn { remote: "192.0.2.8".into(), ..request(user, &format!("right-{user}")) };
        server.write_all(&request.encode().expect("a request")).expect("sent");
        attend(&mut helper, &computer, &own.limits, || NOW, |_, _, _| Ok(())).expect("answered")
    };
    let mut held = Vec::new();
    while let Some(session) = enter("olha") {
        held.push(session);
        assert!(held.len() < 100, "no end of them");
    }
    let (answer, started) = ask(&computer, &own, &request("olha", "right-olha"));
    assert_eq!((answer.as_slice(), started), (&[Answer::Failed.byte()][..], None));
    // petro is not in the group; whoever else there is has places of their own.
    assert!(own.limits.place(1001).expect("looked at").is_some());
    held.pop();
    assert!(enter("olha").is_some());
}

#[test]
fn a_sign_in_that_breaks_down_lets_nobody_in() {
    let own = Own::new("broken");
    let computer = Pretended { broken: true, ..Pretended::default() };
    assert_eq!(ask(&computer, &own, &request("olha", "right-olha")), (vec![Answer::Failed.byte()], None));
    // Nowhere to write the attempts down.
    let nowhere = Own::new("nowhere");
    let computer = Pretended::default();
    std::fs::remove_dir_all(nowhere.dir()).expect("removed");
    assert_eq!(ask(&computer, &nowhere, &request("olha", "right-olha")), (vec![Answer::Failed.byte()], None));
    assert!(computer.asked.borrow().is_empty());
    // The program does not start: the server is told of no session.
    let (mut server, mut helper) = UnixStream::pair().expect("a pair");
    server.write_all(&request("olha", "right-olha").encode().expect("a request")).expect("sent");
    let done = attend(&mut helper, &computer, &own.limits, || NOW, |_, _, _| Err::<(), _>(Refusal::Failed("no program".into())));
    assert!(done.expect("answered").is_none());
    let mut answer = [0];
    server.read_exact(&mut answer).expect("an answer");
    assert_eq!(Answer::of(answer[0]), Some(Answer::Failed));
}

#[test]
fn a_name_cannot_write_lines_of_the_log() {
    let wish = |user: &str| crate::gate::Wish::of(request(user, "x"));
    assert!(wish("a\n<0>b").is_none() && wish("a\u{1b}[31m").is_none());
    let told = |user: &str| wish(user).expect("a wish").told();
    assert_eq!(told("a\": wrong name or password"), "192.0.2.7, user \"a?: wrong name or password\"");
    assert_eq!(told(&"x".repeat(100)).len(), "192.0.2.7, user \"\"".len() + 64);
}

#[test]
fn a_server_that_says_a_byte_at_a_time_is_not_waited_for() {
    let (mut server, helper) = UnixStream::pair().expect("a pair");
    let since = Instant::now();
    let bytes = request("olha", "right-olha").encode().expect("a request");
    std::thread::spawn(move || {
        for byte in bytes {
            std::thread::sleep(Duration::from_millis(20));
            if server.write_all(&[byte]).is_err() {
                break;
            }
        }
    });
    assert!(SignIn::read(&mut Until(&helper, since + Duration::from_millis(100))).is_err());
    assert!((100..400).contains(&since.elapsed().as_millis()));
}
