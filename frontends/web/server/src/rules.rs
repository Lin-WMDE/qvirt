// SPDX-License-Identifier: GPL-3.0-only

//! What the server lets through: which page a request may come from, where a sign-in leads, what
//! of a session's answer reaches a browser. A session runs as its user, who may make it say
//! anything; whatever it says is shown under the server's name, to a browser another user may
//! sign in with later. So no program comes from a session, only the server's own.

use std::net::IpAddr;

use axum::http::header::{self, HeaderName};
use axum::http::{HeaderMap, HeaderValue};

/// The page and what it loads, of the server alone and with no script or style in the page
/// itself; nobody else's page shows it in a frame.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob: data:; \
                      connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// What a session may answer with, as the browser is told it. No type a browser runs is among
/// them, and with `nosniff` it runs no other.
const TYPES: [&str; 4] = ["text/html; charset=utf-8", "text/plain; charset=utf-8", "application/json", "image/png"];

/// The headers of a session's answer that go on to the browser.
const PASSED: [HeaderName; 5] = [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CACHE_CONTROL, header::CONTENT_DISPOSITION, header::ETAG];

/// What agents are answered with, and the headers of it: `WWW-Authenticate` says that a key is
/// missing, `Allow` what one may ask.
const AGENT_TYPES: [&str; 3] = ["application/json", "text/event-stream", "text/plain; charset=utf-8"];
const AGENT_PASSED: [HeaderName; 4] = [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::WWW_AUTHENTICATE, header::ALLOW];

/// The headers of a session's answer that open a WebSocket.
const UPGRADE: [HeaderName; 3] = [header::CONNECTION, header::UPGRADE, header::SEC_WEBSOCKET_ACCEPT];

/// Whether a request that changes something comes from the server's own page: the `Origin` the
/// browser names is where it sent the request to, or one of `names`. The scheme does not count:
/// what stands before the server may speak HTTPS for it.
pub fn is_own(headers: &HeaderMap, names: &[String]) -> bool {
    let word = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    let Some(origin) = word(header::ORIGIN).and_then(|origin| origin.split_once("://")).map(|(_, host)| host) else {
        return false;
    };
    let is = |host: &str| !host.is_empty() && host.eq_ignore_ascii_case(origin);
    word(header::HOST).is_some_and(is) || names.iter().any(|name| is(name))
}

/// Whether a request may be an agent's: a program names no `Origin`, and a page that does is the
/// server's own or nobody's.
pub fn is_agent(headers: &HeaderMap, names: &[String]) -> bool {
    !headers.contains_key(header::ORIGIN) || is_own(headers, names)
}

/// Whether `address` is one of `known`, IPv4 written as IPv6 too.
pub fn is_one_of(address: IpAddr, known: &[IpAddr]) -> bool {
    known.iter().any(|known| known.to_canonical() == address.to_canonical())
}

/// Where a browser is: at the other end of the connection, `far`, unless that is one of
/// `proxies`. Those say it in `X-Forwarded-For`, each at the end of what it was sent; what stands
/// before the last of them anybody may have written.
pub fn client(headers: &HeaderMap, far: IpAddr, proxies: &[IpAddr]) -> IpAddr {
    let mut nearest = far.to_canonical();
    let said: Vec<_> = headers.get_all("x-forwarded-for").iter().flat_map(|value| value.to_str().unwrap_or_default().split(',')).collect();
    for said in said.into_iter().rev() {
        if !is_one_of(nearest, proxies) {
            break;
        }
        let Ok(address) = said.trim().parse::<IpAddr>() else { break };
        nearest = address.to_canonical();
    }
    nearest
}

/// Where a sign-in leads: `wanted` when it is a page of a machine, else the first page. Never to
/// another server, however the address is written.
pub fn next(wanted: &str) -> &str {
    let plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-' || letter == '/';
    if wanted.starts_with("/m/") && !wanted.contains("//") && wanted.chars().all(plain) { wanted } else { "/" }
}

/// The value of the cookie `name`.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().split_once('=').filter(|(known, _)| *known == name).map(|(_, value)| value))
}

/// The headers of every answer.
pub fn protect(headers: &mut HeaderMap) {
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        // Not `no-referrer`: with it a browser names no `Origin` for the page's own forms.
        (header::REFERRER_POLICY, "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
}

/// What of a session's `answer` goes to the browser; `None` when it is of a type no session
/// sends. `upgrade` is the answer that opens a WebSocket.
pub fn passed(answer: &HeaderMap, upgrade: bool) -> Option<HeaderMap> {
    of_types(answer, if upgrade { &UPGRADE } else { &PASSED }, &TYPES)
}

/// What of the `answer` to an agent goes to it, as [`passed`]. A browser that was made to ask
/// shows none of these types as a page.
pub fn passed_to_agent(answer: &HeaderMap) -> Option<HeaderMap> {
    of_types(answer, &AGENT_PASSED, &AGENT_TYPES)
}

/// The headers of `names`, with the type written as in `types`: in the session's own words there
/// may be another one after a comma, and that is the one a browser would take.
fn of_types(answer: &HeaderMap, names: &[HeaderName], types: &[&'static str]) -> Option<HeaderMap> {
    let mut headers = HeaderMap::new();
    for name in names {
        if let Some(value) = answer.get(name) {
            headers.insert(name.clone(), value.clone());
        }
    }
    if let Some(value) = headers.get_mut(header::CONTENT_TYPE) {
        let kind = |text: &str| text.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let said = kind(value.to_str().unwrap_or_default());
        *value = HeaderValue::from_static(types.iter().find(|known| kind(known) == said)?);
    }
    Some(headers)
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderName, HeaderValue};

    use super::{client, cookie, is_agent, is_own, next, passed, passed_to_agent, protect};

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs.iter().map(|(name, value)| (HeaderName::from_static(name), HeaderValue::from_static(value))).collect()
    }

    #[test]
    fn only_the_server_s_own_page_changes_anything() {
        let own = |host, origin| is_own(&headers(&[("host", host), ("origin", origin)]), &["vm.example.com".to_owned()]);
        assert!(own("192.0.2.1:8420", "http://192.0.2.1:8420"));
        assert!(own("Server.lan:8420", "http://server.lan:8420"));
        // Behind something that speaks HTTPS, with the browser's name for it kept or in the settings.
        assert!(own("qvirt.lan", "https://qvirt.lan"));
        assert!(own("127.0.0.1:8420", "https://vm.example.com"));
        for foreign in ["http://192.0.2.1:3000", "http://evil.example", "null", "", "http://", "https://vm.example.com.evil.example"] {
            assert!(!own("192.0.2.1:8420", foreign), "{foreign}");
        }
        assert!(!is_own(&headers(&[("host", "a")]), &[]));
        assert!(!is_own(&headers(&[("origin", "http://a")]), &[String::new()]));
    }

    #[test]
    fn a_sign_in_leads_nowhere_else() {
        assert_eq!(next("/m/5f0c/log"), "/m/5f0c/log");
        for elsewhere in ["", "//evil.example", "/m//evil.example", "https://evil.example", "/m/\\evil", "/login", "/m/a?b", "/m/a\r\nb"] {
            assert_eq!(next(elsewhere), "/", "{elsewhere}");
        }
    }

    #[test]
    fn a_cookie_is_found_by_its_whole_name() {
        let headers = headers(&[("cookie", "a=1; qvirt-session=abc; xqvirt-session=no")]);
        assert_eq!(cookie(&headers, "qvirt-session"), Some("abc"));
        assert_eq!(cookie(&headers, "session"), None);
    }

    #[test]
    fn only_a_proxy_of_the_settings_says_where_a_browser_is() {
        let far = |headers: &HeaderMap, far: &str, proxies: &[&str]| {
            let proxies: Vec<_> = proxies.iter().map(|proxy| proxy.parse().expect("an address")).collect();
            client(headers, far.parse().expect("an address"), &proxies).to_string()
        };
        let said = headers(&[("x-forwarded-for", "192.0.2.66, 198.51.100.7")]);
        assert_eq!(far(&said, "::ffff:203.0.113.5", &[]), "203.0.113.5");
        assert_eq!(far(&said, "203.0.113.5", &["10.0.0.1"]), "203.0.113.5");
        assert_eq!(far(&said, "::ffff:10.0.0.1", &["10.0.0.1"]), "198.51.100.7");
        assert_eq!(far(&said, "10.0.0.1", &["10.0.0.1", "198.51.100.7"]), "192.0.2.66");
        assert_eq!(far(&headers(&[]), "10.0.0.1", &["10.0.0.1"]), "10.0.0.1");
        assert_eq!(far(&headers(&[("x-forwarded-for", "198.51.100.7, unknown")]), "10.0.0.1", &["10.0.0.1"]), "10.0.0.1");
    }

    #[test]
    fn an_agent_is_a_program_and_no_page_of_another_server() {
        let agent = |list: &[(&'static str, &'static str)]| is_agent(&headers(list), &[]);
        assert!(agent(&[("host", "vm.example")]));
        assert!(agent(&[("host", "vm.example"), ("origin", "http://vm.example")]));
        assert!(!agent(&[("host", "vm.example"), ("origin", "http://evil.example")]));
        assert!(!agent(&[("host", "vm.example"), ("origin", "null")]));
        let answer = [("content-type", "text/event-stream"), ("set-cookie", "a=b"), ("www-authenticate", "Bearer"), ("mcp-session-id", "1")];
        assert_eq!(passed_to_agent(&headers(&answer)).expect("an answer").len(), 2);
        assert!(passed_to_agent(&headers(&[("content-type", "text/html")])).is_none());
        // A page gets no such stream.
        assert!(passed(&headers(&answer), false).is_none());
    }

    #[test]
    fn a_session_sends_no_program_and_sets_no_cookie() {
        assert!(passed(&headers(&[("content-type", "text/javascript")]), false).is_none());
        assert!(passed(&headers(&[("content-type", "image/svg+xml")]), false).is_none());
        let page = [("content-type", "text/html; charset=utf-8"), ("set-cookie", "qvirt-session=x"), ("content-security-policy", "none")];
        let page = passed(&headers(&page), false).expect("a page");
        assert_eq!(page.len(), 1);
        // A browser takes the last of several types.
        for said in ["text/html;a, text/javascript", "TEXT/HTML", "text/html; charset=utf-7"] {
            assert_eq!(passed(&headers(&[("content-type", said)]), false).expect("a page")["content-type"], "text/html; charset=utf-8", "{said}");
        }
        for said in ["text/html, text/javascript", "", ";text/html"] {
            assert!(passed(&headers(&[("content-type", said)]), false).is_none(), "{said}");
        }
        let mut page = page;
        protect(&mut page);
        assert!(page["content-security-policy"].to_str().is_ok_and(|policy| policy.contains("script-src 'self';")));
        assert_eq!(page["cache-control"], "no-store");
        // A browser told `no-referrer` hides where its forms come from, and `is_own` refuses them.
        assert_eq!(page["referrer-policy"], "same-origin");
        let socket = [("connection", "upgrade"), ("upgrade", "websocket"), ("sec-websocket-accept", "x"), ("set-cookie", "a=b")];
        assert_eq!(passed(&headers(&socket), true).expect("a socket").len(), 3);
    }
}
