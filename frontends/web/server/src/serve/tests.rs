// SPDX-License-Identifier: GPL-3.0-only

//! The server with a session behind it, over real sockets.

use std::io::{Read, Write};
use std::net::TcpStream as StdTcpStream;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use qvirt_web_link::{Answer, Config, Reach, SignIn, take};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixStream};

use super::{Server, connection, own_address, router, run};
use crate::door::Room;
use crate::sessions::Session;

/// A session that answers every request with `answer` and hands over what it was asked.
fn session(link: StdUnixStream, answer: &'static str, asked: std::sync::mpsc::Sender<String>) {
    std::thread::spawn(move || {
        while let Ok(Some(connection)) = take(&link) {
            let mut connection = StdUnixStream::from(connection);
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") && connection.read(&mut byte).is_ok_and(|read| read == 1) {
                request.push(byte[0]);
            }
            let _ = asked.send(String::from_utf8_lossy(&request).into_owned());
            let _ = connection.write_all(answer.as_bytes());
            if answer.starts_with("HTTP/1.1 101") {
                let mut words = [0; 5];
                if connection.read_exact(&mut words).is_ok() {
                    words.reverse();
                    let _ = connection.write_all(&words);
                }
            }
        }
    });
}

/// The process of the agents at the other end of `link`, which knows no key.
fn agents(link: StdUnixStream) {
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        while let Ok(Some(connection)) = take(&link) {
            let connection = StdUnixStream::from(connection);
            connection.set_nonblocking(true).expect("a socket");
            runtime.spawn(async {
                let stream = TokioIo::new(UnixStream::from_std(connection).expect("a socket"));
                let nobody = TowerToHyperService::new(Router::new().fallback(async || StatusCode::UNAUTHORIZED));
                let _ = hyper::server::conn::http1::Builder::new().serve_connection(stream, nobody).await;
            });
        }
    });
}

/// Runs `server` on a port of its own; its address.
async fn listening(server: &Arc<Server>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = own_address(listener.local_addr().expect("an address")).replace("http://", "");
    tokio::spawn(run(Arc::clone(server), listener));
    address
}

/// A server and the secret of a browser signed in to a session that answers `answer`.
async fn server(answer: &'static str) -> (String, String, std::sync::mpsc::Receiver<String>) {
    let server = Server::new(Config::default());
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    let (asked, requests) = std::sync::mpsc::channel();
    session(theirs, answer, asked);
    let secret = server.sessions.add(Session::new(1000, ours).expect("a session")).expect("signed in");
    (listening(&server).await, secret, requests)
}

/// Sends `request`, with `{host}` in it filled in, and reads the answer to its end.
async fn send(address: &str, request: &str) -> String {
    let (address, request) = (address.to_owned(), request.replace("{host}", address));
    tokio::task::spawn_blocking(move || {
        let mut stream = StdTcpStream::connect(address).expect("connected");
        stream.write_all(request.as_bytes()).expect("asked");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("answered");
        answer
    })
    .await
    .expect("sent")
}

const PAGE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nSet-Cookie: a=b\r\nContent-Length: 4\r\n\r\npage";

#[tokio::test]
async fn a_page_comes_from_the_session_of_who_is_signed_in() {
    let (address, secret, requests) = server(PAGE).await;
    let answer = send(&address, &format!("GET /m/1/log HTTP/1.1\r\nHost: {{host}}\r\nCookie: qvirt-session={secret}\r\nConnection: close\r\n\r\n")).await;
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("page"), "{answer}");
    assert!(!answer.contains("a=b") && answer.contains("content-security-policy:"), "{answer}");
    let asked = requests.recv().expect("asked");
    assert!(asked.starts_with("GET /m/1/log HTTP/1.1") && !asked.contains(&secret), "{asked}");
}

#[tokio::test]
async fn who_is_not_signed_in_gets_the_sign_in() {
    let (address, _, requests) = server(PAGE).await;
    let ask = |rest: &str| format!("GET /m/1/log HTTP/1.1\r\nHost: {{host}}\r\nConnection: close\r\n{rest}\r\n");
    let answer = send(&address, &ask("Accept: text/html\r\n")).await;
    assert!(answer.starts_with("HTTP/1.1 303") && answer.contains("location: /login?next=/m/1/log"), "{answer}");
    let answer = send(&address, &ask("Cookie: qvirt-session=0000\r\n")).await;
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    let answer = send(&address, "GET /login HTTP/1.1\r\nHost: {host}\r\nAccept-Language: uk\r\nConnection: close\r\n\r\n").await;
    assert!(answer.contains("name=\"password\"") && answer.contains("lang=\"uk\""), "{answer}");
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn another_page_changes_nothing() {
    let (address, secret, requests) = server(PAGE).await;
    let post = |path: &str, origin: &str| {
        format!("POST {path} HTTP/1.1\r\nHost: {{host}}\r\nOrigin: {origin}\r\nCookie: qvirt-session={secret}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    };
    for path in ["/logout", "/login", "/m/1"] {
        assert!(send(&address, &post(path, "http://evil.example")).await.starts_with("HTTP/1.1 403"), "{path}");
    }
    let socket = format!("GET /ws HTTP/1.1\r\nHost: {{host}}\r\nOrigin: http://evil.example\r\nCookie: qvirt-session={secret}\r\nConnection: close, Upgrade\r\nUpgrade: websocket\r\n\r\n");
    assert!(send(&address, &socket).await.starts_with("HTTP/1.1 403"));
    assert!(requests.try_recv().is_err());
    // The server's own page does: the browser is signed out.
    let answer = send(&address, &post("/logout", "http://{host}")).await;
    assert!(answer.starts_with("HTTP/1.1 303") && answer.contains("Max-Age=0"), "{answer}");
    assert!(send(&address, &post("/m/1", "http://{host}")).await.starts_with("HTTP/1.1 401"));
}

#[tokio::test]
async fn a_websocket_goes_through_both_ways() {
    let (address, secret, _requests) = server("HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: x\r\n\r\n").await;
    let request = format!("GET /ws HTTP/1.1\r\nHost: {{host}}\r\nOrigin: http://{{host}}\r\nCookie: qvirt-session={secret}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\nabcde");
    let answer = send(&address, &request).await;
    assert!(answer.starts_with("HTTP/1.1 101") && answer.ends_with("edcba"), "{answer}");
}

#[tokio::test]
async fn a_sign_out_closes_the_pages_that_are_open() {
    let (address, secret, _requests) = server("HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: x\r\n\r\n").await;
    let mut page = tokio::net::TcpStream::connect(&address).await.expect("connected");
    let open = format!("GET /ws HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nCookie: qvirt-session={secret}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n");
    page.write_all(open.as_bytes()).await.expect("asked");
    assert!(page.read(&mut [0; 1024]).await.expect("opened") > 0);
    let post = format!("POST /logout HTTP/1.1\r\nHost: {{host}}\r\nOrigin: http://{{host}}\r\nCookie: qvirt-session={secret}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    assert!(send(&address, &post).await.starts_with("HTTP/1.1 303"));
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), page.read(&mut [0; 1024])).await.expect("closed in time");
    assert!(end.is_err() || end.is_ok_and(|read| read == 0));
}

#[tokio::test]
async fn a_session_that_takes_nothing_signs_nobody_out() {
    let server = Server::new(Config::default());
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    let session = Session::new(1000, ours).expect("a session");
    let mut held = Vec::new();
    while let Ok(connection) = session.connect() {
        held.push(connection);
    }
    let secret = server.sessions.add(session).expect("signed in");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    tokio::spawn(run(Arc::clone(&server), listener));
    let page = format!("GET / HTTP/1.1\r\nHost: {{host}}\r\nAccept: text/html\r\nCookie: qvirt-session={secret}\r\nConnection: close\r\n\r\n");
    assert!(send(&address, &page).await.starts_with("HTTP/1.1 503"));
    assert!(server.sessions.find(&secret).is_some());
    // The process is gone.
    drop(theirs);
    assert!(send(&address, &page).await.starts_with("HTTP/1.1 303"));
    assert!(server.sessions.find(&secret).is_none());
}

/// A server whose `qvirt-web-login` says "later" to everybody, and how often it was asked.
async fn later(name: &str) -> (String, Arc<AtomicUsize>, PathBuf) {
    let path = std::env::temp_dir().join(format!("qvirt-web-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let helper = std::os::unix::net::UnixListener::bind(&path).expect("a socket");
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in helper.incoming() {
            let mut stream = stream.expect("asked");
            let Ok(_) = SignIn::read(&mut stream) else { return };
            count.fetch_add(1, Ordering::SeqCst);
            // A browser that does not wait is gone by now.
            std::thread::sleep(Duration::from_millis(200));
            stream.write_all(&[Answer::Later.byte(), 0, 0, 2, 88, Reach::Address.byte()]).expect("answered");
        }
    });
    let mut server = Arc::into_inner(Server::new(Config::default())).expect("the only one");
    server.login = path.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    tokio::spawn(run(Arc::new(server), listener));
    (address, asked, path)
}

fn form(user: &str, rest: &str) -> String {
    let form = format!("user={user}&password=x");
    format!("POST /login HTTP/1.1\r\nHost: {{host}}\r\nOrigin: http://{{host}}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n{rest}Connection: close\r\n\r\n{form}", form.len())
}

#[tokio::test]
async fn who_was_told_to_wait_starts_no_program_of_root_s() {
    let (address, asked, path) = later("later").await;
    // The first goes away without waiting for the answer: it counts all the same.
    let mut gone = tokio::net::TcpStream::connect(&address).await.expect("connected");
    gone.write_all(form("olha", "").replace("{host}", &address).as_bytes()).await.expect("asked");
    while asked.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    drop(gone);
    let flood: Vec<_> = (0..30)
        .map(|at| {
            let (address, form) = (address.clone(), form(&format!("user{at}"), ""));
            tokio::spawn(async move { send(&address, &form).await })
        })
        .collect();
    for answer in flood {
        let answer = answer.await.expect("answered");
        assert!(answer.starts_with("HTTP/1.1 429") && answer.contains("in 10 min"), "{answer}");
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // Nobody is asked about a name no account has.
    let answer = send(&address, &form("-x%0Arefused+sign-in+from+192.0.2.1", "")).await;
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // The mark is for qvirt-web-login to judge.
    let known = form("olha", &format!("Cookie: qvirt-known={}\r\n", "a".repeat(64)));
    assert!(send(&address, &known).await.starts_with("HTTP/1.1 429"));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    std::fs::remove_file(path).expect("removed");
}

#[tokio::test(start_paused = true)]
async fn a_form_that_does_not_end_is_not_waited_for() {
    let (address, asked, path) = later("form").await;
    let mut slow = tokio::net::TcpStream::connect(&address).await.expect("connected");
    let whole = form("olha", "").replace("{host}", &address);
    slow.write_all(&whole.as_bytes()[..whole.len() - 1]).await.expect("begun");
    let mut answer = String::new();
    slow.read_to_string(&mut answer).await.expect("an answer and the end");
    assert!(answer.starts_with("HTTP/1.1 408"), "{answer}");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    std::fs::remove_file(path).expect("removed");
}

#[tokio::test]
async fn an_address_has_so_many_connections() {
    let (address, secret, _requests) = server("HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: x\r\n\r\n").await;
    // An open page keeps its place.
    let mut page = tokio::net::TcpStream::connect(&address).await.expect("connected");
    let open = format!("GET /ws HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nCookie: qvirt-session={secret}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n");
    page.write_all(open.as_bytes()).await.expect("asked");
    assert!(page.read(&mut [0; 1024]).await.expect("opened") > 0);
    let mut held = Vec::new();
    let refused = async |stream: &mut tokio::net::TcpStream| tokio::time::timeout(Duration::from_millis(100), stream.read(&mut [0])).await.is_ok();
    for _ in 1..128 {
        held.push(tokio::net::TcpStream::connect(&address).await.expect("connected"));
    }
    assert!(!refused(held.last_mut().expect("the last")).await);
    let mut one_more = tokio::net::TcpStream::connect(&address).await.expect("connected");
    assert!(refused(&mut one_more).await);
    drop(page);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut instead = tokio::net::TcpStream::connect(&address).await.expect("connected");
    assert!(!refused(&mut instead).await);
}

#[tokio::test]
async fn a_connection_ends_when_it_is_to_make_room() {
    let server = Server::new(Config::default());
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    session(theirs, PAGE, std::sync::mpsc::channel().0);
    let secret = server.sessions.add(Session::new(1000, ours).expect("a session")).expect("signed in");
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    agents(theirs);
    server.sessions.offer_agents(Session::new(1000, ours).expect("a session"));
    let room = Room::new(Vec::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address");
    let open = async || {
        let browser = tokio::net::TcpStream::connect(address).await.expect("connected");
        let (stream, far) = listener.accept().await.expect("accepted");
        let place = room.enter(room.place().await.expect("a place"), far.ip()).expect("a place");
        tokio::spawn(connection(stream, router(Arc::clone(&server)), place));
        browser
    };
    let (mut known, mut stranger, mut wordy) = (open().await, open().await, open().await);
    let ask = async |browser: &mut tokio::net::TcpStream, cookie: &str| {
        browser.write_all(format!("GET / HTTP/1.1\r\nHost: {address}\r\nCookie: qvirt-session={cookie}\r\n\r\n").as_bytes()).await.expect("asked");
        let mut answer = [0; 1024];
        let read = browser.read(&mut answer).await.expect("answered");
        String::from_utf8_lossy(&answer[..read]).into_owned()
    };
    assert!(ask(&mut known, &secret).await.starts_with("HTTP/1.1 200"));
    assert!(ask(&mut stranger, "x").await.starts_with("HTTP/1.1 401"));
    // A key nobody made and as many headers as there may be: with the one the server adds they are
    // too many for the process of the agents, which says so before it looks at the key.
    let more = "X: x\r\n".repeat(98);
    let key = qvirt_web_link::key::of(1000, [7; 32]);
    wordy.write_all(format!("POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {key}\r\n{more}\r\n").as_bytes()).await.expect("asked");
    let mut answer = [0; 1024];
    let read = wordy.read(&mut answer).await.expect("answered");
    assert!(answer[..read].starts_with(b"HTTP/1.1 431"), "{}", String::from_utf8_lossy(&answer[..read]));
    // Every other place is taken by somebody who is signed in.
    let mut others = Vec::new();
    while let Ok(Some(place)) = tokio::time::timeout(Duration::from_millis(50), room.place()).await {
        let far = format!("198.51.{}.{}", others.len() / 100, others.len() % 100);
        let other = room.enter(place, far.parse().expect("an address")).expect("a place");
        other.known();
        others.push(other);
    }
    // Two more came than there was room for, in place of those with no key.
    assert_eq!(others.len(), 1023);
    let ended = async |browser: &mut tokio::net::TcpStream| matches!(tokio::time::timeout(Duration::from_millis(50), browser.read(&mut [0])).await, Ok(Ok(0) | Err(_)));
    assert!(ended(&mut stranger).await && ended(&mut wordy).await && !ended(&mut known).await);
    assert!(ask(&mut known, &secret).await.starts_with("HTTP/1.1 200"));
}

#[tokio::test]
async fn a_program_of_a_session_goes_nowhere() {
    let (address, secret, _requests) = server("HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nContent-Length: 7\r\n\r\nalert()").await;
    let answer = send(&address, &format!("GET /m/x HTTP/1.1\r\nHost: {{host}}\r\nCookie: qvirt-session={secret}\r\nConnection: close\r\n\r\n")).await;
    assert!(answer.starts_with("HTTP/1.1 502") && !answer.contains("alert"), "{answer}");
}

/// A request of an agent of the user 1000 with `rest` among its headers.
fn agent(method: &str, rest: &str) -> String {
    format!("{method} /mcp HTTP/1.1\r\nHost: {{host}}\r\n{rest}Content-Length: 0\r\nConnection: close\r\n\r\n")
}

#[tokio::test]
async fn an_agent_gets_to_the_user_its_key_names() {
    let server = Server::new(Config::default());
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    let (asked, requests) = std::sync::mpsc::channel();
    session(theirs, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nSet-Cookie: a=b\r\nContent-Length: 6\r\n\r\ndata:x", asked);
    server.sessions.offer_agents(Session::new(1000, ours).expect("a session"));
    let address = listening(&server).await;
    let key = |uid: u32| format!("Authorization: Bearer {}\r\n", qvirt_web_link::key::of(uid, [7; 32]));

    let answer = send(&address, &agent("POST", &key(1000))).await;
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("data:x") && !answer.contains("a=b"), "{answer}");
    let request = requests.recv().expect("asked");
    assert!(request.starts_with("POST /mcp HTTP/1.1") && request.contains("Bearer qvirt_1000_0707"), "{request}");
    // The cookie of a browser stays here.
    send(&address, &agent("POST", &format!("Cookie: qvirt-session=x\r\n{}", key(1000)))).await;
    assert!(!requests.recv().expect("asked").contains("qvirt-session"));

    // Nobody is asked about these, and all of them are told the same.
    for rest in [String::new(), key(1001), "Authorization: Bearer x\r\n".into(), "Cookie: qvirt-session=x\r\n".into()] {
        let answer = send(&address, &agent("POST", &rest)).await;
        assert!(answer.starts_with("HTTP/1.1 401") && answer.contains("www-authenticate: Bearer"), "{answer}");
    }
    for method in ["POST", "GET", "DELETE"] {
        let answer = send(&address, &agent(method, &format!("Origin: http://evil.example\r\n{}", key(1000)))).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{method}: {answer}");
    }
    let found = send(&address, "GET /.well-known/oauth-protected-resource/mcp HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").await;
    assert!(found.starts_with("HTTP/1.1 404"), "{found}");
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn a_process_that_refuses_a_key_says_no_more_than_the_server() {
    let server = Server::new(Config::default());
    let (ours, theirs) = StdUnixStream::pair().expect("a pair");
    session(theirs, "HTTP/1.1 401 Unauthorized\r\nContent-Type: text/plain\r\nContent-Length: 7\r\n\r\nrevoked", std::sync::mpsc::channel().0);
    server.sessions.offer_agents(Session::new(1000, ours).expect("a session"));
    let address = listening(&server).await;
    let ask = async |uid| {
        let answer = send(&address, &agent("POST", &format!("Authorization: Bearer {}\r\n", qvirt_web_link::key::of(uid, [7; 32])))).await;
        answer.lines().filter(|line| !line.starts_with("date:")).collect::<Vec<_>>().join("\n")
    };
    let refused = ask(1000).await;
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    assert_eq!(refused, ask(1001).await);
}

#[test]
fn a_server_for_everybody_is_at_localhost_too() {
    assert_eq!(own_address("0.0.0.0:8420".parse().expect("an address")), "http://127.0.0.1:8420");
    assert_eq!(own_address("[::]:8420".parse().expect("an address")), "http://[::1]:8420");
    assert_eq!(own_address("192.0.2.1:80".parse().expect("an address")), "http://192.0.2.1:80");
}

#[tokio::test]
async fn a_browser_that_signed_in_before_says_so_the_next_time() {
    let path = std::env::temp_dir().join(format!("qvirt-web-known-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let helper = std::os::unix::net::UnixListener::bind(&path).expect("a socket");
    let mark = "0a".repeat(32);
    let given = mark.clone();
    let helper = std::thread::spawn(move || {
        let mut told = Vec::new();
        for turn in 0..3 {
            let (mut stream, _) = helper.accept().expect("asked");
            let request = qvirt_web_link::SignIn::read(&mut stream).expect("a sign-in");
            told.push((request.remote, request.mark));
            if turn == 0 {
                stream.write_all(b"+\0\0\x03\xe8").expect("answered");
                stream.write_all(given.as_bytes()).expect("answered");
            } else {
                stream.write_all(b"l\0\0\x0b\xb8a").expect("answered");
            }
        }
        told
    });
    let mut server = Server::new(Config { proxies: vec!["127.0.0.1".parse().expect("an address")], ..Config::default() });
    Arc::get_mut(&mut server).expect("the only one").login = path.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = own_address(listener.local_addr().expect("an address")).replace("http://", "");
    tokio::spawn(run(server, listener));

    let first = send(&address, &form("olha", "X-Forwarded-For: 192.0.2.7\r\nX-Forwarded-Proto: https\r\n")).await;
    assert!(first.starts_with("HTTP/1.1 303"));
    let known = format!("set-cookie: qvirt-known={mark}; Path=/login; HttpOnly; SameSite=Strict; Max-Age=7776000; Secure\r\n");
    assert!(first.contains(&known) && first.contains("set-cookie: qvirt-session="), "{first}");
    let second = send(&address, &form("olha", &format!("Cookie: qvirt-known={mark}\r\n"))).await;
    assert!(second.starts_with("HTTP/1.1 429") && second.contains("in 50 min") && !second.contains("set-cookie"), "{second}");
    send(&address, &form("olha", "X-Forwarded-For: 192.0.2.8\r\nCookie: qvirt-known=no-mark\r\n")).await;
    let told = helper.join().expect("the helper");
    std::fs::remove_file(&path).expect("removed");
    let none = String::new();
    assert_eq!(told, [("192.0.2.7".into(), none.clone()), ("127.0.0.1".into(), mark), ("192.0.2.8".into(), none)]);
}
