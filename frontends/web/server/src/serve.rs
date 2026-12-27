// SPDX-License-Identifier: GPL-3.0-only

//! The server: the sign-in, the files of the page, and everything else handed on to the session
//! of whoever is signed in.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Form, FromRequest, Path, Query, Request, State};
use axum::http::uri::PathAndQuery;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use qvirt_web_link::{AGENTS_PATH, Answer, Config, LOGIN_SOCKET, MARK, SignIn, account, key};
use serde::Deserialize;
use tokio::net::{TcpListener, TcpStream, UnixStream};

use crate::door::{Door, Place, Room};
use crate::login::{self, Problem, Welcome};
use crate::sessions::{Session, Sessions, SignedIn};
use crate::{assets, local, peer, rules};

/// The cookie that names a browser's session.
const COOKIE: &str = "qvirt-session";
/// The cookie with the browser's mark, which outlives the sign-out: by it a browser that has
/// signed in before is told from those that guess.
const KNOWN: &str = "qvirt-known";
/// For how long the browser keeps it, in seconds.
const KEPT: u32 = 90 * 24 * 60 * 60;
/// How long a browser may take to say what it wants, and as long again for the sign-in form.
const PATIENCE: Duration = Duration::from_secs(30);
/// The most that is kept of a connection at once: the headers of a request have to fit in.
const KEPT_AT_ONCE: usize = 64 * 1024;
/// The largest sign-in form.
const FORM: usize = 16 * 1024;
/// How often what is over is let go of.
const TIDY: Duration = Duration::from_secs(60);

pub struct Server {
    pub config: Config,
    pub sessions: Sessions,
    /// Where `qvirt-web-login` answers.
    pub login: PathBuf,
    door: Arc<Door>,
}

impl Server {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self { config, sessions: Sessions::default(), login: LOGIN_SOCKET.into(), door: Door::new() })
    }

    /// The session of the browser that sent `headers`.
    fn session(&self, headers: &HeaderMap) -> Option<(Arc<Session>, SignedIn)> {
        rules::cookie(headers, COOKIE).and_then(|secret| self.sessions.find(secret))
    }
}

/// The two ends of a browser's connection.
#[derive(Clone, Copy)]
pub struct Ends {
    pub far: SocketAddr,
    pub near: SocketAddr,
}

pub fn router(server: Arc<Server>) -> Router {
    Router::new()
        .route("/login", get(show_login).post(sign_in).layer(DefaultBodyLimit::max(FORM)))
        .route("/logout", post(sign_out))
        .route("/open/{ticket}", get(open))
        .route("/static/{*path}", get(assets::file))
        .route(AGENTS_PATH, any(agent))
        // An agent whose key does not do asks here for another way in: there is none.
        .route("/.well-known/{*path}", any(StatusCode::NOT_FOUND))
        .fallback(hand_on)
        .layer(middleware::from_fn_with_state(Arc::clone(&server), guard))
        .with_state(server)
}

/// Answers browsers on `listener` for as long as the program runs.
pub async fn run(server: Arc<Server>, listener: TcpListener) -> io::Result<()> {
    let tidying = Arc::clone(&server);
    tokio::spawn(async move {
        // At first there is nothing to look at.
        let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + TIDY, TIDY);
        loop {
            timer.tick().await;
            tidying.sessions.tidy(Instant::now());
            let server = Arc::clone(&tidying);
            // The accounts may be another computer's. One that does not answer changes nothing; a
            // group that is gone has nobody in it.
            let checked = tokio::task::spawn_blocking(move || {
                server.sessions.check_agents(|uid| {
                    local::is_allowed(uid, &server.config.group).unwrap_or_else(|error| {
                        eprintln!("<4>whether the user {uid} may sign in: {error}");
                        !account::is_no_group(&error)
                    })
                });
            });
            let _ = checked.await;
        }
    });
    let room = Room::new(server.config.proxies.clone());
    let router = router(server);
    loop {
        let Some(place) = room.place().await else { return Ok(()) };
        let (stream, far) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                // One connection failed, or there are no descriptors for a moment.
                eprintln!("<4>a connection was not taken: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        if let Some(place) = room.enter(place, far.ip()) {
            tokio::spawn(connection(stream, router.clone(), place));
        }
    }
}

/// One connection of a browser, to its end or until it is to make room for another; a WebSocket on
/// it lives on by itself and keeps its `place`.
async fn connection(stream: TcpStream, router: Router, place: Arc<Place>) {
    let (Ok(far), Ok(near)) = (stream.peer_addr(), stream.local_addr()) else { return };
    let _ = stream.set_nodelay(true);
    let end = place.end();
    let service = TowerToHyperService::new(router.layer(Extension(ConnectInfo(Ends { far, near }))).layer(Extension(place)));
    let served = hyper::server::conn::http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(PATIENCE).max_buf_size(KEPT_AT_ONCE).serve_connection(TokioIo::new(stream), service).with_upgrades();
    tokio::select! {
        // A browser that goes away in the middle is nothing to report.
        _ = served => {}
        () = end.notified() => {}
    }
}

/// What holds for every request: one that changes something, and a WebSocket, come from the
/// server's own page, or from an agent, which is no page; and every answer has the headers that
/// keep a page to itself.
async fn guard(State(server): State<Arc<Server>>, request: Request, next: Next) -> Response {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD) && !request.headers().contains_key(header::UPGRADE);
    let own = if request.uri().path() == AGENTS_PATH {
        rules::is_agent(request.headers(), &server.config.names)
    } else {
        reads || rules::is_own(request.headers(), &server.config.names)
    };
    let mut answer = if own {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, "The request is not from this server's page. Behind a proxy that changes Host, put its name into `names` of /etc/qvirt/web.toml.\n").into_response()
    };
    rules::protect(answer.headers_mut());
    answer
}

#[derive(Deserialize)]
struct Wanted {
    #[serde(default)]
    next: String,
}

#[derive(Deserialize)]
struct Credentials {
    user: String,
    password: String,
    #[serde(default)]
    next: String,
}

fn language(headers: &HeaderMap) -> &'static str {
    qvirt_web_text::language(headers.get(header::ACCEPT_LANGUAGE).and_then(|value| value.to_str().ok()).unwrap_or_default())
}

/// The computer's name.
fn host() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map_or_else(|_| "QVirt".to_owned(), |name| name.trim().to_owned())
}

async fn show_login(State(server): State<Arc<Server>>, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let next = rules::next(&wanted.next);
    if server.session(&headers).is_some_and(|(session, _)| session.is_there()) {
        return Redirect::to(next).into_response();
    }
    Html(login::page(language(&headers), &host(), "", next, None)).into_response()
}

async fn sign_in(State(server): State<Arc<Server>>, ConnectInfo(ends): ConnectInfo<Ends>, headers: HeaderMap, request: Request) -> Response {
    let form = match tokio::time::timeout(PATIENCE, Form::<Credentials>::from_request(request, &())).await {
        Ok(Ok(Form(form))) => form,
        Ok(Err(refused)) => return refused.into_response(),
        // The rest of it is not waited for: the connection ends with the answer.
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    let next = rules::next(&form.next);
    let language = language(&headers);
    let user = form.user.trim().to_owned();
    let refuse = |status: StatusCode, problem: Problem| (status, Html(login::page(language, &host(), &user, next, Some(problem)))).into_response();
    if user.contains(char::is_control) {
        // No account has such a name, and `qvirt-web-login` takes none.
        return refuse(StatusCode::FORBIDDEN, Problem::Refused(Answer::Wrong));
    }
    let remote = rules::client(&headers, ends.far.ip(), &server.config.proxies);
    // What is no mark is not worth a word: the browser is a new one then.
    let mark = rules::cookie(&headers, KNOWN).filter(|mark| mark.len() == MARK && mark.bytes().all(|letter| letter.is_ascii_hexdigit()));
    let request = SignIn { user: user.clone(), password: form.password, remote: remote.to_string(), language: language.to_owned(), mark: mark.unwrap_or_default().to_owned() };
    let turn = match server.door.turn(remote, &user, !request.mark.is_empty()).await {
        Ok(turn) => turn,
        Err(problem) => {
            qvirt_web_link::wipe(request.password.into_bytes());
            return refuse(StatusCode::TOO_MANY_REQUESTS, problem);
        }
    };
    // By itself: a browser that goes away before the answer has its turn all the same.
    let login = server.login.clone();
    let asked = tokio::spawn(async move {
        let answer = login::ask(&login, &request).await;
        qvirt_web_link::wipe(request.password.into_bytes());
        turn.over(answer.as_ref().ok().and_then(|answer| answer.as_ref().err().copied())).await;
        answer
    });
    let welcomed = match asked.await.unwrap_or_else(|error| Err(io::Error::other(error))) {
        Ok(Ok(Welcome { uid, mark, link })) => Session::new(uid, link).and_then(|session| Ok((server.sessions.add(session)?, mark))),
        Ok(Err(problem)) => {
            let status = match problem {
                Problem::Refused(Answer::Failed) => StatusCode::INTERNAL_SERVER_ERROR,
                Problem::Refused(_) => StatusCode::FORBIDDEN,
                Problem::Later(..) | Problem::Busy => StatusCode::TOO_MANY_REQUESTS,
            };
            return refuse(status, problem);
        }
        Err(error) => Err(error),
    };
    match welcomed {
        Ok((secret, mark)) => {
            let mut answer = signed_in(&secret, &headers, next);
            // Only the sign-in is to see it.
            let known = format!("{KNOWN}={mark}; Path=/login; HttpOnly; SameSite=Strict; Max-Age={KEPT}{}", secure(&headers));
            if let Ok(known) = HeaderValue::from_str(&known) {
                answer.headers_mut().append(header::SET_COOKIE, known);
            }
            answer
        }
        Err(error) => {
            eprintln!("<3>no answer to a sign-in: {error}");
            refuse(StatusCode::INTERNAL_SERVER_ERROR, Problem::Refused(Answer::Failed))
        }
    }
}

/// A browser that reaches the server by HTTPS sends a cookie by nothing else.
fn secure(headers: &HeaderMap) -> &'static str {
    let secure = headers.get("x-forwarded-proto").is_some_and(|scheme| scheme.as_bytes().eq_ignore_ascii_case(b"https"));
    if secure { "; Secure" } else { "" }
}

/// The browser gets its cookie and goes on to `next`.
fn signed_in(secret: &str, headers: &HeaderMap, next: &str) -> Response {
    let cookie = format!("{COOKIE}={secret}; Path=/; HttpOnly; SameSite=Lax{}", secure(headers));
    ([(header::SET_COOKIE, cookie)], Redirect::to(next)).into_response()
}

async fn sign_out(State(server): State<Arc<Server>>, headers: HeaderMap) -> Response {
    if let Some(secret) = rules::cookie(&headers, COOKIE) {
        server.sessions.remove(secret);
    }
    let cookie = format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    ([(header::SET_COOKIE, cookie)], Redirect::to("/login")).into_response()
}

/// `qvirt-web open`: the ticket in the address, from a browser of its own user on this computer.
async fn open(State(server): State<Arc<Server>>, ConnectInfo(ends): ConnectInfo<Ends>, Path(ticket): Path<String>, headers: HeaderMap) -> Response {
    let session = server.sessions.redeem(&ticket, || peer::owner(ends.far, ends.near));
    match session.map(|session| server.sessions.add(session)) {
        Some(Ok(secret)) => signed_in(&secret, &headers, "/"),
        // An old ticket: the password lets in all the same.
        _ => Redirect::to("/login").into_response(),
    }
}

/// Everything that is a session's to answer.
async fn hand_on(State(server): State<Arc<Server>>, Extension(place): Extension<Arc<Place>>, mut request: Request) -> Response {
    let upgrade = request.headers().contains_key(header::UPGRADE);
    let Some((session, signed_in)) = server.session(request.headers()) else {
        return nobody(&request, upgrade);
    };
    place.known();
    let (stream, in_use) = match session.connect() {
        Ok(connected) => connected,
        // It takes no more for now, or the server has no descriptors: no reason to sign anybody out.
        Err(error) if session.is_there() => {
            if error.kind() != io::ErrorKind::WouldBlock {
                eprintln!("<4>a session was not asked: {error}");
            }
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        // The process is gone: the browser signs in anew.
        Err(_) => {
            if let Some(secret) = rules::cookie(request.headers(), COOKIE) {
                server.sessions.remove(secret);
            }
            return nobody(&request, upgrade);
        }
    };
    let browser = upgrade.then(|| hyper::upgrade::on(&mut request));
    let mut answer = match ask(stream, request, upgrade).await {
        Ok(answer) => answer,
        Err(error) => {
            eprintln!("<4>a session did not answer: {error}");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    let opened = answer.status() == StatusCode::SWITCHING_PROTOCOLS;
    let Some(headers) = rules::passed(answer.headers(), opened) else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let status = answer.status();
    if let Some(browser) = browser.filter(|_| opened) {
        let far = hyper::upgrade::on(&mut answer);
        tokio::spawn(async move {
            if let (Ok(browser), Ok(far)) = tokio::join!(browser, far) {
                let (mut browser, mut far) = (TokioIo::new(browser), TokioIo::new(far));
                // Either side going away ends both, and so does the sign-out.
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut browser, &mut far) => {}
                    () = signed_in.ended() => {}
                }
            }
            drop((in_use, place));
        });
        return (status, headers).into_response();
    }
    (status, headers, Body::new(answer.into_body())).into_response()
}

/// A request of an agent: its key says whose machines it is for, and a process of that user
/// whether there is such a key. To a wrong one the answer is the same, whoever it names.
async fn agent(State(server): State<Arc<Server>>, Extension(place): Extension<Arc<Place>>, request: Request) -> Response {
    let key = request.headers().get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(key::read);
    let refused = || (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")]).into_response();
    let Some(session) = key.and_then(|(_, uid)| server.sessions.agents_of(uid)) else { return refused() };
    let (stream, _in_use) = match session.connect() {
        Ok(connected) => connected,
        Err(error) if session.is_there() => {
            if error.kind() != io::ErrorKind::WouldBlock {
                eprintln!("<4>the agents of a user were not asked: {error}");
            }
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        Err(_) => return refused(),
    };
    let answer = match ask(stream, request, false).await {
        Ok(answer) => answer,
        Err(error) => {
            eprintln!("<4>an agent got no answer: {error}");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    match rules::passed_to_agent(answer.headers()) {
        Some(_) if answer.status() == StatusCode::UNAUTHORIZED => refused(),
        Some(headers) => {
            place.known();
            (answer.status(), headers, Body::new(answer.into_body())).into_response()
        }
        None => StatusCode::BAD_GATEWAY.into_response(),
    }
}

/// The answer to who is not signed in: a page asks for the password and comes back.
fn nobody(request: &Request, upgrade: bool) -> Response {
    let html = request.headers().get(header::ACCEPT).and_then(|value| value.to_str().ok()).is_some_and(|accept| accept.contains("text/html"));
    if upgrade || !html {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match rules::next(request.uri().path()) {
        "/" => Redirect::to("/login").into_response(),
        next => Redirect::to(&format!("/login?next={next}")).into_response(),
    }
}

/// Sends `request` to the session at the other end of `stream`.
async fn ask(stream: std::os::unix::net::UnixStream, mut request: Request, upgrade: bool) -> Result<hyper::Response<hyper::body::Incoming>, Box<dyn std::error::Error + Send + Sync>> {
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(UnixStream::from_std(stream)?)).await?;
    tokio::spawn(connection.with_upgrades());
    // The browser's secret is between it and the server; the connection is another one.
    let headers = request.headers_mut();
    headers.remove(header::COOKIE);
    if !upgrade {
        headers.remove(header::CONNECTION);
        headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    let path = request.uri().path_and_query().cloned().unwrap_or_else(|| PathAndQuery::from_static("/"));
    *request.uri_mut() = Uri::from(path);
    Ok(sender.send_request(request).await?)
}

/// The address of the page for a browser on this computer.
pub fn own_address(near: SocketAddr) -> String {
    let ip = match near.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, near.port()))
}

#[cfg(test)]
mod tests;
