# QVirt in a browser

`qvirt-web` shows the machines of a computer in a browser: directory `frontends/web/`, a client of the
daemon like the windows. It is for a computer without a desktop and for the machines of another one.

- **An account of the computer signs in.** The name and the password are those of Linux, checked by
  PAM. The page is a process of that user and talks to that user's `qvirtd`, so it shows the machines
  the windows and `qvirt` show, and may do what the user may. Everybody sees their own machines alone.
  Root is never let in.
- **The GTK window's layout and words.** The strip of actions, the list by groups, the sections and the
  questions are those of `qvirt-gtk` ([07-gtk.md](07-gtk.md)), the strings and the forms `qvirt-ui`'s.
  A change to the windows goes to the page as well. What only the page says is in
  `frontends/web/text/i18n/{en,uk}/qvirt_web.ftl`.
- **HTTP alone.** HTTPS is the business of what stands before the server. A proxy that keeps the `Host`
  of a request needs no setting; for one that does not, the names browsers use go into `names`.
- **The page has no logic.** The user's process draws HTML and sends what changed; `app.js` puts it in
  its place and sends back what was clicked. There is no npm and no JavaScript of others.

It has the sections "Огляд" and "Журнал" and the actions on a machine so far. The screen, the settings,
the New dialog, snapshots, shared folders and USB devices are not there yet, and neither is the package:
the PKGBUILD does not build `qvirt-web`.

## Programs

    browser --HTTP--> qvirt-web --the connection itself--> qvirt-web-session --D-Bus--> qvirtd
                          |                                 (the user's)               (the user's)
                          +--name, password--> qvirt-web-login (root), which starts the session

| Program | Runs as | What it does |
|---|---|---|
| `/usr/bin/qvirt-web serve` | the user `qvirt-web`, without rights; `qvirt-web.service` | listens for browsers, serves the sign-in page and the files, knows whose cookie is whose, hands every other request to the session |
| `/usr/lib/qvirt/qvirt-web-login` | root, one process per sign-in; `qvirt-web-login@.service` by `qvirt-web-login.socket` | checks the name and the password with PAM (the stack `qvirt-web`), opens the session of logind, starts the user's process in it, waits for its end and closes the session |
| `/usr/lib/qvirt/qvirt-web-session` | the user who signed in | draws the page, a client of `qvirtd` on the user's session bus |
| `/usr/bin/qvirt-web open` | a user of the computer | prints the address of the page that needs no password, and opens it where there is a desktop |

**What browsers reach can do nothing.** The server neither reads the passwords of the system nor starts
processes; broken into, it can guess passwords, which PAM slows down and locks, and act for those who
are signed in at the moment. Who may sign in is decided by `qvirt-web-login` alone, which reads the
settings itself.

**A connection is handed on whole.** The server and a session share a Unix socket. For each request the
server makes a pair of connected sockets, sends one to the session as a descriptor (`SCM_RIGHTS`,
`link::give` and `link::take`) and speaks HTTP over the other. So the session is an ordinary HTTP server
without a port, and nobody else on the computer can reach it.

| Crate | Contents |
|---|---|
| `link/` | what the three share: the settings of the server `Config`, the words of a sign-in `SignIn` and `Answer`, the descriptors, the accounts of the system (`account.rs`: `find`, `may_sign_in`, `become_user`) |
| `login/` | `pam.rs`, the binding to libpam with the calls a sign-in takes; `main.rs`, one sign-in |
| `server/` | `serve.rs` the routes, `rules.rs` what is let through, `sessions.rs` the cookies, tickets and sessions, `login.rs` the sign-in page, `local.rs` and `peer.rs` the users of this computer, `open.rs` the command, `assets.rs` the files; `assets/` the script and the style |
| `session/` | `tab.rs` an open page: its state, the calls of the daemon, the timers; `model.rs` the state without the bus, `view.rs` and `html.rs` the HTML of it, `graph.rs` the load, `http.rs` the routes, `settings.rs` the user's choices and lingering, `daemon.rs` the signals; `examples/stand-in.rs` a pretended daemon |
| `text/` | the page's own strings and the choice of a language |

The five are one workspace of its own, `frontends/web/Cargo.toml` (in `exclude` of the root one), with its own
`Cargo.lock`; `qvirt-lib` and `qvirt-ui` come by path. It links to libpam.

## Settings

The server's are in `/etc/qvirt/web.toml`; a word it does not know keeps it from starting. The port
and the address count after `systemctl restart qvirt-web`, the group for the next sign-in by password.

| Key | Without it | Meaning |
|---|---|---|
| `address` | `0.0.0.0` | where it listens; `127.0.0.1` is this computer alone |
| `port` | `8420` | the port, one under 1024 too |
| `group` | everybody but root | only members of the group sign in; with one that does not exist, nobody |
| `names` | none | names of the server besides the `Host` a request comes with |

A user's are in `~/.qvirt/web.toml`: `language`, `keep_running`, and `lingering`, which the page writes for
itself. They are chosen in the menu under the user's name.

**Machines go on after the sign-out.** A machine runs in the user's systemd, which ends with the last
session of the user. So the first start of a machine from a browser turns lingering on, what
`loginctl enable-linger` does; logind lets every user do it for themselves. `keep_running = false` keeps the
page from it and turns off the lingering the page turned on; one turned on by somebody else stays.

## Sign-in

By password: `POST /login` goes to `qvirt-web-login`, four at a time, the others wait. The answer is one
of `Welcome`, `Wrong`, `NotAllowed` (root, the group, what PAM's account stack says), `Expired` and
`Failed`. A wrong name takes as long as a wrong password and reads the same. An expired password is changed
at the computer: the page does not ask for a new one. `/etc/pam.d/qvirt-web` includes
`system-remote-login`, the name Arch has for it; the stacks of other distributions are called otherwise.

Without a password: `qvirt-web open`. The kernel names the user at the other end of
`/run/qvirt-web/local.sock` (`SO_PEERCRED`). The command starts `qvirt-web-session.service` in the user's
systemd, which offers its session to the server, and gets an address with a ticket: good once, for a
minute, and only for a connection from this computer by the same user, as `/proc/net/tcp` tells it. On a
desktop `xdg-open` opens it.

A browser is known by the cookie `qvirt-session`, 256 random bits, `HttpOnly` and `SameSite=Lax`, `Secure` when
the proxy says `X-Forwarded-Proto: https`. Every sign-in by password has a session of its own; the browsers that
came by `qvirt-web open` share the user's one. A session is over two hours after the last request, with no
page open, or when its browser has signed out; an open page keeps it. The sign-out closes the pages of
that browser at once.

## What the server lets through

- A request that is not `GET` or `HEAD`, and every WebSocket, needs an `Origin` that is the request's `Host` or
  one of `names`. So the page of another server moves nothing. `Referrer-Policy` is `same-origin` for the
  same reason: with `no-referrer` browsers send the page's own forms with `Origin: null`.
- Of a session's answer only a few headers pass, and only the types `text/html`, `text/plain`, `application/json`
  and `image/png`: a session cannot set cookies for the server or give a browser a script.
- Every answer has a `Content-Security-Policy` that allows the server's own script and style and no
  inline ones, and forbids frames.
- At most 1024 connections, 30 seconds for the headers of a request, 16 KiB for the sign-in form, 32 browsers
  of one user.

All text goes into the HTML through `Html` in `session/src/html.rs`, which escapes it.

## The page

The body is made of regions, elements with an id: `strip`, `account`, `list`, `tabs`, `page`, `screen`,
`load`, `dialog`. `view::regions` draws all of them from the `Model`; `Tab::update` sends those that differ
from what the browser has, as JSON over the WebSocket: `language`, `regions` (pairs of an id and its HTML),
`title`, `path`. `morph` in `app.js` changes the elements in place, so the focus, a selection and a scrolled
place survive.

A click on an element with `data-act` sends its `data-act` and `data-arg`. `tab.rs` runs it, one action at a
time: until the daemon has answered and the list is read again, the strip is off. The address of a page is
`/m/<uuid>/<overview|log>`; a link inside the page goes over the WebSocket and changes the history.

| What | When |
|---|---|
| the list, the drivers, the shared folders | on the daemon's signals |
| the load | every second |
| the picture of the screen, `/shot/<uuid>/live`, the daemon's screenshot | every two seconds |
| the guest agent | every five seconds |

An open page asks only for the selected machine. When the connection is lost the page says so and tries
again, at longer and longer intervals; when the session is over it goes to the sign-in. A change of the
language and an update of the package start `qvirt-web-session` anew in its place, with the same connection
to the server: `qvirt-ui` has one language for the whole program.

The colours are WMDE's, light or dark as the browser says. The icons are the GTK window's
(`frontends/gtk/res/icons`); the symbolic ones are masks filled with the colour of the text. A browser
draws no SVG without its namespace, which some of the files lack: `assets::picture` adds it.
Under 1000 px the names of the actions go, under 860 the screen stands over the details, under 600 the list
stands over the page.

## Verification

`just test-web` runs the tests, `just check-web` clippy. They need neither the bus nor PAM: the server's
talk to it over real sockets with a pretended session, the page's look at the HTML of a `Model`.

The rest is tried in a container with systemd of its own, never on a computer with machines: a sign-in
starts the user's real daemon. `session/examples/stand-in.rs` goes there as `/usr/bin/qvirtd`. It has machines in
every state, one that does not start, names with `<` and `&`, and no QEMU. What to go through:

- a wrong password, an unknown name, root, an account without a shell, an expired one: all refused, the first
  two after the same time;
- with `group`, a user outside it is refused, by password and by `qvirt-web open`; with a group that does not
  exist everybody is;
- `qvirt-web open`: the ticket works once and not for another user;
- a start turns lingering on, the menu turns it off and on, `loginctl show-user` tells;
- the sign-out: the page closes, `qvirt-web-login` and `qvirt-web-session` are gone, the daemon goes on;
- `qvirtd` killed under an open page: the next action works; the session killed: the page goes to the sign-in;
- a daemon of another `QVIRT_BUILD` replaced under an open page: the page asks, and its Restart brings both up anew;
- two users at once: each has their own machines;
- a sign-in and the actions in a real browser, not only with a client that sets `Origin` by itself; light and
  dark, wide and narrow, both languages.
