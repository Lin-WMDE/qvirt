// SPDX-License-Identifier: GPL-3.0-only

//! What the three programs of `qvirt-web` say to each other, and the settings file.
//!
//! The server asks for a session on one of two sockets. Behind [`LOGIN_SOCKET`] is root's
//! `qvirt-web-login`, one process a sign-in: it reads a [`SignIn`], answers with an [`Answer`]
//! and, once the user is let in, gives its end of the connection to `qvirt-web-session`, which it
//! starts as that user. [`LOCAL_SOCKET`] is the server's own, for the users of this computer: by
//! the kernel's word for who is at the other end a session of theirs needs no password.
//!
//! Either way the connection then carries one thing: open sockets, from the server to the
//! session ([`give`], [`take`]). Over each comes one HTTP connection of a browser, so the session
//! is an ordinary HTTP server that nobody but the server reaches. When the connection ends, so
//! does the session.

pub mod account;
pub mod key;

use std::io::{self, IoSlice, IoSliceMut, Read};
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use rustix::io::Errno;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer, SendAncillaryMessage, SendFlags, recv, recvmsg, sendmsg};
use serde::Deserialize;

/// The settings of the server, the administrator's; none is the same as an empty one.
pub const CONFIG: &str = "/etc/qvirt/web.toml";
/// Where `qvirt-web-login` is started from, by systemd (`qvirt-web-login.socket`); only the
/// server's user may connect.
pub const LOGIN_SOCKET: &str = "/run/qvirt-web-login.sock";
/// The server's socket for the users of this computer.
pub const LOCAL_SOCKET: &str = "/run/qvirt-web/local.sock";
/// The first byte on [`LOCAL_SOCKET`] from a session that offers itself; [`Answer::Welcome`]
/// comes back.
pub const OFFER: u8 = b's';
/// The first byte on [`LOCAL_SOCKET`] from the process of a user that answers the agents with their
/// keys; [`Answer::Welcome`] comes back.
pub const AGENTS: u8 = b'a';
/// Where agents ask.
pub const AGENTS_PATH: &str = "/mcp";
/// The first byte on [`LOCAL_SOCKET`] from who wants to open the page: [`Answer::Welcome`] and the
/// page's address come back, or [`Answer::Failed`] while the user has no session there.
pub const OPEN: u8 = b'o';

/// The length of a browser's mark, in hexadecimal digits: by it `qvirt-web-login` knows a browser
/// that has signed in before from one that guesses.
pub const MARK: usize = 64;

/// The largest [`SignIn`] on the wire.
const MAX_SIGN_IN: usize = 4096;

/// `/etc/qvirt/web.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The address the server listens on.
    pub address: IpAddr,
    pub port: u16,
    /// Only members of this group sign in; empty is everybody with a password but root.
    pub group: String,
    /// The names browsers know the server by when what stands before it changes the `Host` of a
    /// request: `vm.example.com`, with a port if it is not the scheme's own.
    pub names: Vec<String>,
    /// The addresses of what stands before the server, whose word for where a browser is
    /// (`X-Forwarded-For`) is taken.
    pub proxies: Vec<IpAddr>,
}

impl Default for Config {
    fn default() -> Self {
        Self { address: IpAddr::V4(Ipv4Addr::UNSPECIFIED), port: 8420, group: String::new(), names: Vec::new(), proxies: Vec::new() }
    }
}

impl Config {
    /// The settings in the file `path`; the defaults when there is no such file.
    ///
    /// # Errors
    ///
    /// The file cannot be read or is no settings file: whoever restricts sign-ins in it must not
    /// find them open because of a typo.
    pub fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|error| io::Error::other(format!("{}: {error}", path.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(io::Error::new(error.kind(), format!("{}: {error}", path.display()))),
        }
    }
}

/// What the server asks `qvirt-web-login`.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn {
    pub user: String,
    pub password: String,
    /// Where the browser is, for PAM and the log.
    pub remote: String,
    /// The language of the page, `uk`; the user's own choice goes before it.
    pub language: String,
    /// The browser's mark, from an earlier sign-in; empty when it has none.
    pub mark: String,
}

impl SignIn {
    /// The request as it goes over the socket: its length, then the fields with a NUL between
    /// them. `None` when a field has a NUL or they are too long together: no such account.
    #[must_use]
    pub fn encode(&self) -> Option<Vec<u8>> {
        let fields = [&self.user, &self.password, &self.remote, &self.language, &self.mark];
        if fields.iter().any(|field| field.contains('\0')) {
            return None;
        }
        let body = fields.map(String::as_str).join("\0");
        let length = u32::try_from(body.len()).ok().filter(|_| body.len() <= MAX_SIGN_IN)?;
        let mut bytes = length.to_be_bytes().to_vec();
        bytes.extend_from_slice(body.as_bytes());
        Some(bytes)
    }

    /// Reads one request, and not a byte after it: what follows is the session's.
    ///
    /// # Errors
    ///
    /// The other end is gone, or what it sent is no request.
    pub fn read(from: &mut impl Read) -> io::Result<Self> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a sign-in");
        let mut length = [0; 4];
        from.read_exact(&mut length)?;
        let length = usize::try_from(u32::from_be_bytes(length)).ok().filter(|length| *length <= MAX_SIGN_IN).ok_or_else(bad)?;
        let mut body = vec![0; length];
        from.read_exact(&mut body)?;
        let request = Self::parse(&body);
        wipe(body);
        request.ok_or_else(bad)
    }

    fn parse(body: &[u8]) -> Option<Self> {
        let mut fields = body.split(|byte| *byte == 0).map(|field| std::str::from_utf8(field).ok().map(str::to_owned));
        let mut field = || fields.next().flatten();
        let request = Self { user: field()?, password: field()?, remote: field()?, language: field()?, mark: field()? };
        fields.next().is_none().then_some(request)
    }
}

/// Overwrites a password before its memory goes back.
pub fn wipe(mut bytes: Vec<u8>) {
    bytes.fill(0);
    // The compiler may not drop a write that is looked at.
    std::hint::black_box(&bytes);
}

/// What a sign-in came to, one byte on the socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The session of the user is at the other end from here on. After the byte come the user's
    /// number, four bytes, and the browser's mark, [`MARK`] of them.
    Welcome,
    /// No such user or not their password; which of the two is not told.
    Wrong,
    /// The account is not one that may sign in here. Of root that is said whatever the password,
    /// of everybody else when it is right.
    NotAllowed,
    /// The password is right and has expired.
    Expired,
    /// There were too many attempts, and this one was not looked at. After the byte come the
    /// seconds until the next one, four bytes, and one of [`Reach`].
    Later,
    /// The sign-in broke down; the log of `qvirt-web-login` says how.
    Failed,
}

impl Answer {
    pub const ALL: [Answer; 6] = [Answer::Welcome, Answer::Wrong, Answer::NotAllowed, Answer::Expired, Answer::Later, Answer::Failed];

    #[must_use]
    pub fn byte(self) -> u8 {
        match self {
            Self::Welcome => b'+',
            Self::Wrong => b'-',
            Self::NotAllowed => b'n',
            Self::Expired => b'e',
            Self::Later => b'l',
            Self::Failed => b'!',
        }
    }

    #[must_use]
    pub fn of(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|answer| answer.byte() == byte)
    }
}

/// Whose attempts are used up when the answer is [`Answer::Later`]: until the time is over the
/// server need not ask for anybody else of the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    /// Those of the browser's address, or of its [`network`].
    Address,
    /// Those at the account.
    Account,
    /// Those of all browsers.
    Everybody,
}

impl Reach {
    pub const ALL: [Reach; 3] = [Reach::Address, Reach::Account, Reach::Everybody];

    #[must_use]
    pub fn byte(self) -> u8 {
        match self {
            Self::Address => b'a',
            Self::Account => b'u',
            Self::Everybody => b'*',
        }
    }

    #[must_use]
    pub fn of(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|reach| reach.byte() == byte)
    }
}

/// What counts as one address: of IPv6 the network, as whoever has one has all of it, and so has
/// a user of this computer the whole of 127.0.0.0/8.
#[must_use]
pub fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V4(address) if address.is_loopback() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(Ipv6Addr::LOCALHOST) => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(address) => IpAddr::V6(Ipv6Addr::from_bits(address.to_bits() >> 64 << 64)),
        address @ IpAddr::V4(_) => address,
    }
}

/// Gives `connection` to the session at the other end of `link`.
///
/// # Errors
///
/// The session is gone, or, on a socket that does not block, has not taken the ones before.
///
/// # Panics
///
/// Never: the buffer for the descriptor is of its size.
pub fn give(link: impl AsFd, connection: impl AsFd) -> io::Result<()> {
    let descriptors = [connection.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = SendAncillaryBuffer::new(&mut space);
    assert!(ancillary.push(SendAncillaryMessage::ScmRights(&descriptors)), "the buffer has room for one descriptor");
    // A descriptor travels with a byte at least.
    sendmsg(link, &[IoSlice::new(&[0])], &mut ancillary, SendFlags::NOSIGNAL)?;
    Ok(())
}

/// The next connection from the server at the other end of `link`; `None` when it let go of the
/// session.
///
/// # Errors
///
/// The socket failed, or, on one that does not block, has nothing yet.
pub fn take(link: impl AsFd) -> io::Result<Option<OwnedFd>> {
    let mut byte = [0];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);
    let received = recvmsg(link, &mut [IoSliceMut::new(&mut byte)], &mut ancillary, RecvFlags::CMSG_CLOEXEC)?;
    if received.bytes == 0 {
        return Ok(None);
    }
    let descriptor = ancillary
        .drain()
        .find_map(|message| match message {
            RecvAncillaryMessage::ScmRights(mut descriptors) => descriptors.next(),
            _ => None,
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a byte without a connection"))?;
    Ok(Some(descriptor))
}

/// Whether the session at the other end of `link` is there: it never writes, so all there is to
/// read is the end.
#[must_use]
pub fn is_there(link: impl AsFd) -> bool {
    let mut byte = [0_u8];
    matches!(recv(link, &mut byte, RecvFlags::PEEK | RecvFlags::DONTWAIT), Err(Errno::AGAIN))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use super::{Answer, Config, Reach, SignIn, give, is_there, network, take};

    fn sign_in() -> SignIn {
        SignIn { user: "olha".into(), password: "пароль with spaces".into(), remote: "192.0.2.7".into(), language: "uk".into(), mark: String::new() }
    }

    #[test]
    fn a_sign_in_is_read_and_nothing_after_it() {
        let mut bytes = sign_in().encode().expect("a sign-in");
        bytes.extend_from_slice(b"next");
        let mut from = bytes.as_slice();
        assert!(SignIn::read(&mut from).expect("a sign-in") == sign_in());
        assert_eq!(from, b"next");
    }

    #[test]
    fn what_is_no_sign_in_is_refused() {
        assert!(SignIn { password: "a\0b".into(), ..sign_in() }.encode().is_none());
        assert!(SignIn { password: "a".repeat(5000), ..sign_in() }.encode().is_none());
        for bad in [&b"\0\0\0\x03a\0b"[..], b"\0\0\0\x0ba\0b\0c\0d\0e\0f", b"\xff\xff\xff\xffa", b"\0\0\0\x09\xff\0b\0c\0d\0e", b"\0\0"] {
            assert!(SignIn::read(&mut &*bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn answers_cross_as_their_bytes() {
        for answer in Answer::ALL {
            assert_eq!(Answer::of(answer.byte()), Some(answer));
        }
        assert_eq!(Answer::of(b'x'), None);
        for reach in Reach::ALL {
            assert_eq!(Reach::of(reach.byte()), Some(reach));
        }
        assert_eq!(Reach::of(b'x'), None);
    }

    #[test]
    fn an_ipv6_network_is_one_address_and_a_mapped_one_is_ipv4() {
        let of = |address: &str| network(address.parse().expect("an address")).to_string();
        assert_eq!((of("2001:db8:1:2:ffff::1").as_str(), of("2001:db8:1:3::1").as_str()), ("2001:db8:1:2::", "2001:db8:1:3::"));
        assert_eq!((of("::ffff:192.0.2.7").as_str(), of("192.0.2.7").as_str()), ("192.0.2.7", "192.0.2.7"));
        assert!(["127.0.0.1", "127.9.8.7", "::1", "::ffff:127.0.0.2"].iter().all(|address| of(address) == "127.0.0.1"));
    }

    #[test]
    fn a_connection_given_is_the_one_taken() {
        let (server, session) = UnixStream::pair().expect("a pair");
        let (mut browser, connection) = UnixStream::pair().expect("a pair");
        give(&server, connection).expect("given");
        let taken = take(&session).expect("taken").expect("a connection");
        browser.write_all(b"GET").expect("written");
        let mut got = [0; 3];
        UnixStream::from(taken).read_exact(&mut got).expect("read");
        assert_eq!(&got, b"GET");
        (&server).write_all(b"x").expect("written");
        assert!(take(&session).is_err());
        assert!(is_there(&server));
        drop(server);
        assert!(take(&session).expect("the end").is_none());
        assert!(!is_there(&session));
    }

    #[test]
    fn the_settings_have_defaults_and_no_typos() {
        let empty: Config = toml::from_str("").expect("settings");
        assert_eq!(empty, Config::default());
        assert_eq!((empty.address.to_string().as_str(), empty.port, empty.group.as_str()), ("0.0.0.0", 8420, ""));
        let set: Config = toml::from_str("address = \"::1\"\nport = 80\ngroup = \"qvirt\"\nnames = [\"vm.example.com\"]\nproxies = [\"10.0.0.1\"]").expect("settings");
        assert_eq!((set.address.to_string().as_str(), set.port, set.group.as_str()), ("::1", 80, "qvirt"));
        assert!(toml::from_str::<Config>("groups = \"qvirt\"").is_err());
        assert!(Config::load(std::path::Path::new("/nonexistent/web.toml")).is_ok_and(|config| config == Config::default()));
    }
}
