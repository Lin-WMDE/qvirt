# The web interface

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
  its place and sends back what was clicked. There is no npm. The one JavaScript of others is noVNC, the screen of
  a machine, whose files lie in `server/assets/novnc/` as released.

- **Agents come by MCP over HTTP**, once the user has made a key for one: "Agents" below. Without a key nothing
  answers there.

It has every section of the windows, the actions on a machine, the New dialog and the Import dialog.

What the page does not have yet:

- **writing into a shared folder.** A folder shared in the page is one of `~/.qvirt/shared`, and the guest only reads it. One of
  another place, which a window or `qvirt set --add-folder` shares, may be written in, and the page keeps it that way.

## Programs

    browser --HTTP--> qvirt-web --the connection itself--> qvirt-web-session --D-Bus--> qvirtd
                          |                                 (the user's)               (the user's)
                          +--name, password--> qvirt-web-login (root), which starts the session

| Program | Runs as | What it does |
|---|---|---|
| `/usr/bin/qvirt-web serve` | the user `qvirt-web`, without rights; `qvirt-web.service` | listens for browsers, serves the sign-in page and the files, knows whose cookie is whose, hands every other request to the session |
| `/usr/lib/qvirt/qvirt-web-login` | root, one process per sign-in; `qvirt-web-login@.service` by `qvirt-web-login.socket` | counts the attempts, checks the name and the password with PAM (the stack `qvirt-web`), opens the session of logind, starts the user's process in it, waits for its end and closes the session |
| `/usr/lib/qvirt/qvirt-web-session` | the user who signed in | draws the page, a client of `qvirtd` on the user's session bus |
| the same with `--agents` | a user who has made a key for an agent; `qvirt-web-mcp.service` of the user's own systemd | answers the agents of that user |
| `/usr/bin/qvirt-web open` | a user of the computer | prints the address of the page that needs no password, and opens it where there is a desktop |

**What browsers reach can do little.** The server neither reads the passwords of the system nor starts
processes. Who may sign in is decided by `qvirt-web-login` alone, which reads the settings itself and takes
the server for an enemy: "The helper and the server" below.

**A connection is handed on whole.** The server and a session share a Unix socket. For each request the
server makes a pair of connected sockets, sends one to the session as a descriptor (`SCM_RIGHTS`,
`link::give` and `link::take`) and speaks HTTP over the other. So the session is an ordinary HTTP server
without a port, and nobody else on the computer can reach it.

| Crate | Contents |
|---|---|
| `link/` | what the three share: the settings of the server `Config`, the words of a sign-in `SignIn` and `Answer`, the descriptors, the form of an agent's key (`key.rs`), the accounts of the system (`account.rs`: `find`, `may_sign_in`, `become_user`) |
| `login/` | `gate.rs`, who is let in; `limits.rs`, how many attempts there are; `pam.rs`, the binding to libpam with the calls a sign-in takes; `main.rs`, one sign-in and the start of the session; `tests.rs`, the helper against a server that is broken into |
| `server/` | `serve.rs` the routes, `rules.rs` what is let through, `door.rs` how many connections and sign-ins, `sessions.rs` the cookies, tickets and sessions, `login.rs` the sign-in page, `local.rs` and `peer.rs` the users of this computer, `open.rs` the command, `assets.rs` the files; `assets/` the scripts, the style and noVNC |
| `session/` | `tab.rs` and `tab/` an open page: its state, the calls of the daemon, the timers; `model.rs` the state without the bus, `view.rs` and `html.rs` the HTML of it, `form.rs` and `form_view.rs` the settings of a machine, `new.rs` and `new_view.rs` the New dialog, `import.rs` and `import_view.rs` the Import dialog, `snapshots.rs` and `snapshots_view.rs` the snapshots, `polkit.rs`, `password.rs` and `password_view.rs` the question for an administrator's password, `pick.rs` and `pick_view.rs` the choice of a disk or a folder, `store.rs`, `upload.rs` and `store_view.rs` the files of the page: what there is, what is on its way, how both look, `screen.rs` the screens of machines, `rfb.rs` the protocol noVNC speaks, `screen_view.rs` what is round a screen, `graph.rs` the load, `http.rs` the routes, `settings.rs` the user's choices and lingering, `daemon.rs` the signals, `keys.rs` and `agents_view.rs` the keys of agents, `agents.rs` the process that answers them; `examples/stand-in/` a pretended daemon |
| `mcp/` | the tools of `qvirt-mcp`, whose sources it takes as they are by `#[path]`, answering one HTTP request at a time |
| `text/` | the page's own strings and the choice of a language |

The six are one workspace of its own, `frontends/web/Cargo.toml` (in `exclude` of the root one), with its own
`Cargo.lock`; `qvirt-lib` and `qvirt-ui` come by path. It links to libpam.

## Settings

The server's are in `/etc/qvirt/web.toml`; a word it does not know keeps it from starting. The port
and the address count after `systemctl restart qvirt-web`. A new group counts for the next sign-in by password at once, for
`qvirt-web open` and the agents after the restart as well. A group that is gone from the computer is found out within a minute.

| Key | Without it | Meaning |
|---|---|---|
| `address` | `0.0.0.0` | where it listens; `127.0.0.1` is this computer alone, and its guests with NAT: what a guest sends to 10.0.2.2 comes from `127.0.0.1` |
| `port` | `8420` | the port, one under 1024 too |
| `group` | everybody but root | only members of the group sign in; with one that does not exist, nobody |
| `names` | none | names of the server besides the `Host` a request comes with |
| `proxies` | none | the addresses of what stands before the server; their `X-Forwarded-For` says where a browser is, for the log and the count of attempts. Without it all browsers behind a proxy have the proxy's address and share its attempts and its connections. With `127.0.0.1` every program of this computer passes for the proxy, whoever's it is, and so does every guest with NAT, and says what address it likes: it can use up the attempts of others, and the log names those. On a computer with users or guests who are not trusted the proxy belongs on another one |

A user's are in `~/.qvirt/web.toml`: `language`, `theme` (`browser`, `light`, `dark`), `keep_running`, and
`lingering`, which the page writes for itself. They are chosen in the menu under the user's name.

**Machines go on after the sign-out.** A machine runs in the user's systemd, which ends with the last
session of the user. So the first start of a machine from a browser turns lingering on, what
`loginctl enable-linger` does; logind lets every user do it for themselves. `keep_running = false` keeps the
page from it and turns off the lingering the page turned on; one turned on by somebody else stays.

## Sign-in

By password: `POST /login` goes to `qvirt-web-login`, one at a time from an address and four in all; the
others wait in the order they came, for 30 seconds at most. The answer is one of `Welcome`, `Wrong`,
`NotAllowed` (root, the group, what PAM's account stack says), `Expired`, `Later` (too many attempts) and `Failed`. A wrong name takes as long as a wrong password and reads the same. An expired password is changed
at the computer: the page does not ask for a new one.

`/etc/pam.d/qvirt-web` is a file of the distribution's own, `frontends/web/res/pam/`:

| System | The password | The account and the session |
|---|---|---|
| Arch | the file's own `pam_systemd_home` and `pam_unix`, not `system-auth` | `system-remote-login` |
| Fedora | `password-auth`, as for SSH | the same, with `pam_selinux` round it |
| Ubuntu | `common-auth`, as for SSH | `common-account`, `common-session` |

Arch's `system-auth` has `pam_faillock`, which locks an account for the whole computer, `sudo` and the console
too: three guesses from the network would do it. So nothing an administrator adds to the `auth` of `system-auth` or
`system-login` there holds for the page; `account` and `session` do. The passwords of a directory have to be added to this file as well. **A second factor does not
protect the page on Arch**: the password alone is enough here, whatever the console and SSH ask besides.

Fedora and Ubuntu have no `pam_faillock` in these stacks, and `authselect` and `pam-auth-update` write a directory's
passwords into them. **An administrator who turns `pam_faillock` on there** (`authselect enable-feature with-faillock`, for
one) has it here too: wrong passwords from the network then lock the account for the whole computer, and the attempts
below do not prevent it, for the module locks after three by default. Over SSH it is the same, but not where SSH takes keys alone. Who
does not want that lists the modules in this file one by one, as the one for Arch does. With `with-pam-u2f` a touch of the
user's key takes the place of the password, as over SSH, whoever sent the sign-in.

In any of the three files a second factor lets nobody in by password: the helper answers one question. `qvirt-web open` does
not ask PAM. On Fedora and Ubuntu `pam_unix` has `nullok`; the helper asks PAM with
`PAM_DISALLOW_NULL_AUTHTOK`, so an account without a password does not sign in anywhere. An account
whose shell is not in `/etc/shells` does not either.

Without a password: `qvirt-web open`. The kernel names the user at the other end of
`/run/qvirt-web/local.sock` (`SO_PEERCRED`). The command starts `qvirt-web-session.service` in the user's
systemd, which offers its session to the server, and gets an address with a ticket: good once, for a
minute, and only for a connection from this computer by the same user, as `/proc/net/tcp` tells it. On a
desktop `xdg-open` opens it. The command takes nothing from the server but an address of that form: it goes to the
terminal and to a program of the user's.

A browser is known by the cookie `qvirt-session`, 256 random bits, `HttpOnly` and `SameSite=Lax`, `Secure` when
the proxy says `X-Forwarded-Proto: https`. Every sign-in by password has a session of its own; the browsers that
came by `qvirt-web open` share the user's one. A session is over two hours after the last request, with no
page open, or when its browser has signed out; an open page keeps it. The sign-out closes the pages of
that browser at once.

**A cookie knows no ports.** Browsers send `qvirt-session` to every web server of the same host name, whatever
its port, and take one from it. Another web service on the computer, one of another user for instance or one a guest has
behind a port forward, can when somebody opens a page of it:

- read the cookie of whoever is signed in, and act for them until they sign out;
- put its own user's in place of it. The next page of `qvirt-web` is then from a session of that user, whose process
  they may have replaced: it can look like the sign-in and be given the password.

Against both helps a name of its own for `qvirt-web`, behind a proxy.

### Attempts

`qvirt-web-login` counts them (`login/src/limits.rs`); the server is not asked. A wrong password takes some
two seconds, `pam_unix`'s delay.

| What | How many | Then |
|---|---|---|
| from one address, of IPv6 from one /64; the whole of 127.0.0.0/8 is one, with `::1` | 10 an hour | `Later`, with the time until the oldest is an hour old |
| at one account, from everywhere | 30 an hour | the same, whether there is such an account or not |
| in all | 1000 an hour | the same |
| in a row from a browser that has signed in to the account before | 10 | it counts as any other browser |

- **An attempt counts before the password is looked at** and is struck out when it was right. So many at
  once are no way past the count, and signing in to an account of one's own wins no guesses at another.
- **The time is read when the attempt is written down**, under the lock on the file: a helper that a server kept waiting
  has no older one, by which the attempts since would be forgotten. An attempt that seems to come from the future counts.
- **Guesses of others do not keep the owner out**, unless `pam_faillock` is on, above. A browser gets a mark at its first sign-in, 256 random
  bits in the cookie `qvirt-known` (90 days, for `/login` alone). Attempts with it count for that browser and for
  nothing else. A browser without one waits while somebody guesses at the account from many addresses;
  `qvirt-web open`, the console and SSH do not.
- **A mark is no password.** It is good for ten guesses, for its account alone, and is forgotten after them.
  An account has 16 at most.
- **Every refusal is a line of the log**, with the address first, so that a name cannot pass for one:
  `refused sign-in from 192.0.2.7, user "olha": wrong name or password`. A sign-in is `sign-in from 192.0.2.7,
  user "olha"`. What bans addresses by these lines reads `journalctl -t qvirt-web-login _UID=0`: any user of
  the computer may write to the journal under that name, though not as root. `qvirt-web-session` has a stream
  of the journal of its own, opened as the user, under its own name.
- **A "later" is not asked for twice.** `Later` says whose attempts are used up, the address's, the account's or
  everybody's, and for a minute the server gives the answer itself, without a process of root's. Only a
  browser with a mark is let through to the helper; when the mark was of no use, the next sign-in from that
  address waits for a second.

The attempts are in `/run/qvirt-web-login/attempts` and end with a restart of the computer, the marks in
`/var/lib/qvirt-web-login/browsers`; both are root's alone. A file is written beside the old one and takes its place
whole, so one that makes no sense comes from elsewhere and is not begun anew. While `attempts`
is such a file, every sign-in is refused, as the log says, until somebody removes it; while `browsers` is, every browser
counts as a new one. An attempt that cannot be written down is refused too.

An account has 24 sessions by password at most, counted by the helper with locks on the files
`/run/qvirt-web-login/session-<uid>-<n>`; the next one is `Failed`, and the log says why. The server keeps 16 browsers
of a user signed in, so only sessions that do not end come to that: their processes are the user's, who may
stop them, and without the limit they would take the places of everybody (`MaxConnections`).

### The helper and the server

What a server that somebody has broken into can do is what `qvirt-web-login` lets it. The socket
`/run/qvirt-web-login.sock` takes connections of the user `qvirt-web` and nobody else, one sign-in each.

| The server sends | The helper |
|---|---|
| a length, at most 4096, and five fields | reads those bytes and no more, for ten seconds in all; anything else is no sign-in: refused, no password looked at |
| the name | refuses one with a control character, before PAM: a module may write it into the log, where a line break makes another line. Looks the account up itself. Root is refused before the password is looked at. After it, whom PAM names counts, not whom the server named: that account is looked up anew, and root and the group of the settings are checked on it |
| the password | asks PAM, once; it answers one question, so a stack with a second factor lets nobody in. An empty one is none |
| the address | takes an IP address or refuses. Whether it is true it cannot know, so it bears only the count by address and what PAM and the log are told; the counts by account and in all hold without it. A rule of `pam_access` by address holds only as far as the server is honest |
| the language | takes two small letters or refuses: it is the one word of the server's that becomes an argument of a program |
| the mark | compares it with those of the account; one that is wrong is none |
| many sign-ins | systemd takes 20 in two seconds (`PollLimitBurst`), 32 more wait in the queue of the socket. The other limit there is, `TriggerLimitBurst`, is never reached: past it the socket would fail for good |

**No program without a password.** The start of the session takes an `Admitted`, which only `gate::decide` makes, and
only after PAM's answer was a success. The program is a constant, its user the account's, its environment PAM's
and the helper's; the server's part in it is the language and the connection, which becomes the standard input.

So a server that is broken into can:

- guess, as often as the table above says;
- read the passwords people type while it is;
- act for those who are signed in, as the requests of their pages go through it, and keep their sessions
  after they have signed out;
- act for a user who offered it a session with `qvirt-web open`: that session the user started, no password
  was needed, and the server can start none;

- use the keys of agents that come while it is, for what those keys allow, until they are revoked.

It cannot start a program for anybody else, read a password from the system, reach root, or read the marks
and the attempts. Its unit keeps it from most of the rest of the computer.

## Agents

An agent works with the machines by MCP over HTTP: the address is `/mcp` of the server, and every request has a key in
`Authorization: Bearer`. The tools and their checks are those of `qvirt-mcp` ([06-mcp.md](06-mcp.md)), the
levels too: a key without rights sees the machines, takes `screenshot`, a PNG in the answer itself, and starts and
stops them.

| In the dialog | Option of `qvirt-mcp` |
|---|---|
| Work inside the guests | `--guest` |
| Manage the machines | `--manage`, with `--allow-dir` for the four directories of "The files" and no other; with a group, for `~/.qvirt/iso` alone |
| Machines | `--group`; "No group" is an empty one |

A key for a group has the images alone because nobody knows of the other files which machines they are for: a guest of the
group that is given `~/.qvirt/disks` as a shared folder reads the disks of all others. So such an agent imports no
machine and gives none a disk that is there, nor a folder but that of the images; the user does it in the page.

"Agents (MCP)" in the menu under the user's name lists the keys, makes and revokes them. A new key is shown once,
with the settings most MCP clients take as they are:

```json
{ "mcpServers": { "qvirt": { "type": "http", "url": "http://HOST:8420/mcp", "headers": { "Authorization": "Bearer KEY" } } } }
```

- **A key names its user**: `qvirt_<number of the user>_<64 hexadecimal digits>`, 256 random bits. The server
  reads the number and hands the connection to a process of that user; it keeps no keys and cannot tell a good one
  from a wrong one. The process looks the key up (`session/src/keys.rs`).
- **On the disk there is no key**, only a file called by its SHA-256, `~/.qvirt/web-keys/<sha256>.toml`, with the name, the
  rights and the day it was made. The time of the file is when the key was last used, to a minute. The file is
  read for every request, so a key that is revoked, which deletes it, is good for nothing from the next one on.
- **Nobody has to be signed in.** `qvirt-web-mcp.service` is a unit of every user's systemd that runs only while there is
  something in `~/.qvirt/web-keys`: `ConditionDirectoryNotEmpty` at its start, and it ends by itself with the last key.
  Making the first key starts it. As with a machine, a key made from a browser turns lingering on, unless the user
  wants nothing to go on after the sign-out; then agents are answered while the user is signed in.
- **It offers itself to the server** by `/run/qvirt-web/local.sock`, as `qvirt-web open` does with a session (`link::AGENTS`). When
  the server is gone it asks for the next one, at first every second, then more rarely, up to once a minute, and starts
  itself anew when there is one: an update may have brought another program.
- **A user who may not sign in has no agents.** The group of the settings is checked when the process offers itself and
  every minute after; when there is no such group, nobody is in it.
- **A request stands by itself.** There are no sessions of MCP: `GET` and `DELETE` are 405. The answer is an event
  stream with a sign of life every 15 seconds, for tools that take their time. 4 MiB of a request are read.
- **No page is an agent.** A request with an `Origin` that is not the server's own is a 403. A cookie does not open `/mcp`,
  and a key does not open the page. Without a key, with a wrong one and with one of a user who has none the answer is
  the same 401. `/.well-known/`, where clients look for another way to sign in, is a 404.

## What the server lets through

- A request that is not `GET` or `HEAD`, and every WebSocket, unless it is an agent's, needs an `Origin` that is the request's `Host` or
  one of `names`. So the page of another server moves nothing. `Referrer-Policy` is `same-origin` for the
  same reason: with `no-referrer` browsers send the page's own forms with `Origin: null`.
- Of a session's answer only a few headers pass, and only the types `text/html`, `text/plain`, `application/json`
  and `image/png`: a session cannot set cookies for the server or give a browser a script. An agent gets
  `application/json`, `text/event-stream` and `text/plain`. The type goes to the browser in the server's words, not in the
  session's: of `text/html;a, text/javascript` a browser takes the last.
- Every answer has a `Content-Security-Policy` that allows the server's own script and style and no
  inline ones, and forbids frames.
- At most 1024 connections, open pages among them, and 128 from one address, of IPv6 from one /64 and of this computer
  from all of 127.0.0.0/8; the addresses of `proxies` have only the first limit. When all are taken, the oldest of those
  nobody has signed in on, by the page or with a key, is closed for the next one: whoever holds hundreds of them from many addresses
  keeps out nobody who is signed in. Under a stream of new ones, thousands a second, the connection of somebody who signs in
  may be closed while the password is looked at; they have to try again. Of the agents only an answer to a good key counts as a
  sign-in. 30 seconds for the headers of a request and 30 for the sign-in
  form, of which 16 KiB are read. 16 browsers of one user.
- The size of an uploaded file has no limit but the user's disk, as with any file the user writes; it is refused
  without a `Content-Length`.
- A session that takes no connections, or a server out of descriptors, is a 503 and signs nobody out: a
  browser is let go only when the process of its session is gone.

All text goes into the HTML through `Html` in `session/src/html.rs`, which escapes it.

## The page

The body is made of regions, elements with an id: `strip`, `account`, `list`, `tabs`, `page`, `screen` (the small picture in
the Overview), `load`, `lights`, `icons`, `bar`, and over the page `new`, `images`, `import`, `pick`, `agents`, `password` and `dialog`, one over the other when more than one is open. `view::regions` draws all of them from the `Model`; `Tab::update` sends those that differ
from what the browser has, as JSON over the WebSocket: `heard`, `language`, `theme`, `regions` (pairs of an id and its HTML),
`title`, `path`. `morph` in `app.js` changes the elements in place, so the focus, a selection and a scrolled
place survive. When a dialog closes, the focus is again where it was before it.

A click on an element with `data-act` sends its `data-act` and `data-arg`. `tab.rs` runs it, one action at a
time: until the daemon has answered and the list is read again, the strip is off. The address of a page is
`/m/<uuid>/<overview|screen|log|settings|hardware|snapshots>`, or `/m/<uuid>/window` for the screen alone; a link inside the page goes over the WebSocket and changes the history.
A tab leads to its section of the machine in the address bar: right after a click on another machine the tabs may
still be drawn for the one before.

| What | When |
|---|---|
| the list, the drivers, the shared folders | on the daemon's signals |
| the load | every second |
| the small picture of the screen, `/shot/<uuid>/live`, the daemon's screenshot | every two seconds |
| the screen | as it changes, 30 times a second at most, by a WebSocket of its own |
| the lights under it | four times a second while "Екран" is open |
| the guest agent | every five seconds in the Overview, once in the Settings |
| the bridges | when "Обладнання" is opened and at every choice of a device there |
| the images | then, when the New dialog or the list of the images is opened, and after an upload or a deletion |
| the files to import | when the Import dialog is opened, and after an upload or a deletion while it is open |
| the disks, the folders to share | when the choice of one is opened, and after an upload or a deletion while it is open |
| the folders in a Windows guest | while a folder's page is open and the machine runs, as `qvirt_ui::guest_folders` says, and on the daemon's signals |
| the snapshots | when "Знімки" is opened, and there on the daemon's signals |
| the USB devices of the host | when "Обладнання" or "Екран" is opened, and there on the daemon's signals |

An open page asks only for the selected machine. When the connection is lost the page says so and tries
again, at longer and longer intervals; when the session is over it goes to the sign-in. A change of the
language and an update of the package start `qvirt-web-session` anew in its place, with the same connection
to the server: `qvirt-ui` has one language for the whole program.

### The screen

    noVNC --RFB over /screen/<uuid>--> qvirt-web-session --D-Bus over a socket of its own--> QEMU

The session is one more client of `OpenDisplay`, like a window (`qvirt_lib::display`), and speaks the server's side of
RFB to the browser (`rfb.rs`). QEMU's own VNC server is not used, and the daemon knows nothing of browsers.

- **One screen for all pages of a session.** `Screens` keeps a connection to a machine's QEMU while a page shows it; each page
  has a WebSocket. A page gets a picture when it asks for one, always the newest, so a slow browser skips some and does not
  fall behind.
- **What changed is sent**, in tiles of 64 pixels, as ZRLE: the one encoding there is. A tile of up to 16 colours goes as a
  palette, the others as they are, everything through zlib at its fastest.
- **Keys go by their place on the keyboard**, by the numbers of QEMU's extension of RFB. The guest has the layout; the browser's
  plays no part. A key with no place, as those of a phone's keyboard, does not get there.
- **QEMU listens to the client that came last.** When a window opens the machine's screen, the page goes on seeing it,
  but its keyboard and mouse get nowhere: the page says so. A click or a key on the page's screen opens it anew and takes
  them back; the click counts. A window that lost them this way has to open its screen again. The Overview shows a picture
  and takes nothing.
- **"Підгонка розміру екрана" is the page's size** (`qvirt_ui::screen_size`, as in the windows): the browser tells the size of the
  place it has, the session asks the guest for it. Of several pages the one used last counts.
- **A screen of more than 7680x4320 pixels is not shown**, and the page says so: a guest may ask for any size, and every
  picture is copied for the session.
- **What a page held down is let go of** when it leaves, so no key stays pressed in the guest.
- **A window of its own** is `/m/<uuid>/window`: the screen, the windows' four menus over it and the lights under it. "Відкріпити" opens it and
  puts the page to the Overview; "Повернути в головне вікно" brings the page back to the screen. While the screen fills the display
  the menus wait behind the upper edge.
- **What a browser or the desktop under it keeps for itself**, as Ctrl+W, Alt+Tab or Win, is in the menu "Введення", which the page
  has under the screen too. Over HTTPS some browsers give a page that
  fills the display every key. The right Ctrl gives the keyboard back to the page.
- **An image for a drive** is one of `~/.qvirt/iso`, in the menu "Пристрої".

noVNC is 1.7.0, `core/` and the parts of `vendor/pako/` it imports, unchanged; `novnc/README.md` says where from. A new version is
the same files of its archive. `screen.js` is ours: it makes the connection, makes it again when it breaks while the machine
runs, and measures.

### The settings of a machine

Both sections edit one form, `qvirt_ui::settings::SettingsForm`, the one the windows have: what may be typed, what is
wrong with it and what goes to the daemon is decided there. The page adds names for the fields.

- **A field is a control with `data-edit`**, its name: `memory`, `disk-0/size`, `network-1/forward-0/host`, `boot/cd-0`.
  Every change of it sends `{"act": "edit", "arg": <the name>, "value": <what is in it>}`, a switch `on` or `off`; a small
  button does the same with `data-act="edit"` and `data-value`. `form::put` takes it into the form.
- **Whether a field is open** is `Model::open`, by the state of the machine: `form::needs`. The view draws a closed one as
  words, and `Model::edit` refuses it whatever the browser sends. A test tries every control that is drawn.
- **What is typed does not jump.** The browser counts the commands it sends, and `heard` says how many of them are in
  the HTML that came. A field changed by a later one keeps its value until its own command is in.
- **The form follows the machine** until somebody changes a field; after that only the state of the shared folders does.
  "Застосувати" sends `UpdateMachine`; the form starts over from the first facts read after it. A refusal is a message, and
  the form stays as typed. Another machine, a lost connection and a change of the language drop what was not applied.
- **An ISO image is chosen from a list**: the files in `~/.qvirt/iso` and what the machine's drives have already. A path that
  is not in the list is not taken.
- **A disk there is and a folder are chosen in a dialog** (`pick.rs`), which stands where the windows have the desktop's
  dialog of files: "Наявний образ диска" shows `~/.qvirt/disks`, "Спільна папка" and "Вибрати..." at the path of a
  folder show the directories in `~/.qvirt/shared`. The browser sends the name in the list, never a path. The machine writes to
  the disk's file itself, as with an image the windows add.
- **A folder chosen here is read-only**, and the switch is words with the reason: the daemon lets no guest write in
  `~/.qvirt` (`qvirtd/src/guard.rs`), where the machines are. Folders of other places, shared in a window or by `qvirt`, keep
  their switch.
- **"Підключити у Windows"** is `ConnectFolders`. It goes on in the daemon when the page is closed, and every
  page that shows a folder of the machine shows how it stands.

### The USB devices of the host

The page "USB" of "Обладнання" and the menu "Пристрої" of a screen are drawn from `qvirt_ui::usb::Devices`, as in the windows.
The devices are those plugged into the computer QVirt runs on, and the page says so. A click is `AttachUsb` or `DetachUsb` at
once: it is no change of the form, and the other buttons do not wait for it. A line has an `id` of its own and `data-line`:
when the device moves from one list to the other, the focus goes to its line there and not to a button, which would do the
opposite.

To give a device to a machine that runs takes an administrator's password. `qvirt-usb` has polkit ask for it, and polkit asks
the authentication agent of the desktop. Somebody at a browser has none, so the page is one.

    browser --WebSocket--> qvirt-web-session --polkit's socket--> polkit-agent-helper-1 (root, PAM)
                                  ^                                          |
                                  +---- BeginAuthentication ---- polkitd <---+
                                                                    ^
                                             qvirtd --> qvirt-usb --+

- **It is an agent only while a page waits for a device** (`polkit.rs`, `Passwords::begin` until its `Asking` is dropped): from the
  click on "Підключити" to the answer of `AttachUsb` or the end of the page, and from a start, or a return to a snapshot with memory, until no
  device of the machine is `ready` or `connecting` any more. At other times the questions of the same user's desktop go to the
  desktop. It is registered for the process of `qvirtd`, and polkit takes one agent for a process: all the pages of a session have
  one together, two sessions of one user cannot be one at the same time, and the second is told so.
- **A question goes to the page that waits for that machine.** polkit does not say which machine it is about, but the daemon
  connects one device at a time, and `MachineUsb` shows which machine has one `connecting`. The question is closed when its page is
  closed, the machine is turned off or polkit takes it back.
- **The password is neither kept nor shown.** Its field is not one of `data-edit`, which send every letter: the button, or Enter,
  sends what is in it as `password-give` with the number of the question, and `app.js` empties it. The session writes it to polkit's helper
  and overwrites its copy. It is not in the `Model`, in the HTML or in the log. The helper is a process of root's that
  systemd starts for a connection to `/run/polkit/agent-helper.socket`; it asks PAM, as for the desktop's own agent, and tells polkit.
  The field calls itself a one-time code: with `off`, as with `new-password`, Chromium offers to save the administrator's password when
  the page is next left. The key in its address bar stays, and saves the password when it is clicked on. Firefox does not offer by itself,
  but fills a sign-in it has saved into a field with `off` or with a value it does not know, and it does not know this one: there `app.js`
  keeps the field read-only until a key or a click, which Firefox neither fills nor opens its list under. `new-password` stays empty
  too, but opens a list with a password of Firefox's own making over the buttons, for everybody.
- **A password is asked for once** for a port and a kind of device, as long as `qvirtd` runs: `qvirt-usb` remembers it
  ([02-architecture.md](02-architecture.md)). Taken away and given again, plugged out and in, the device comes without a question.
- **Three attempts**, `password.rs`. An empty field is none, and nothing is sent to the helper before there is a password: a talk
  broken off may count as a wrong one. What PAM says, such as that the account is locked, is in the dialog; what it asks besides, such as a
  code, is asked there. Where `pam_faillock` is on, as it is on Arch, three wrong passwords lock the administrator's account for ten
  minutes, on the whole computer.
- **Only polkit is listened to.** The bus lets nobody else call an agent, and the page looks who the sender is besides.
- **A member of `qvirt-usb` is asked too**: the group counts at the computer itself, and a sign-in from a browser is not there.

A machine that does not run is given a device for later, without a question. When a device nobody was asked about yet is plugged into
a machine that runs, and no page waits, polkit asks the desktop of the same user, if there is one. The daemon connects nothing else
until that is answered, or "Видалити" on the page or the end of the machine takes the question back. Without a desktop the device stays out, with the reason in its line, and "Підключити" gives it.

### A new machine

The dialog is `qvirt_ui::create::Form`, the windows' one, in both modes; `new.rs` has the names of its fields, with `new/`
before them. The image is one of `~/.qvirt/iso`, and its label or name chooses the system, as in the windows. "Створити"
sends `CreateMachine`: the new machine is selected once it is in the list, a refusal stands in the dialog with everything
as typed. A dialog closed while the machine is being made does not stop it, and the machine is not selected then.

### An import

The dialog has a file of `~/.qvirt/import` to choose. The daemon reads it (`InspectImport`), and what it says becomes
`qvirt_ui::import::ImportForm`, the windows' one: the name, the group, whether the disks stay where they are, what comes along
and what does not. "Імпортувати" sends `ImportMachine`; the daemon's `ImportProgress` moves the bar. As with a new
machine, a refusal stands in the dialog, and a dialog that is closed stops nothing and selects nothing.

- **Shared folders stay behind** (`ImportOptions::folders` false), with a note that says so: a file somebody sent must not
  open a directory of the user's to a guest.
- **A machine takes what came with it** (`import::hold`): its disks have to lie in the directory of its file, the image
  in a drive there or in `~/.qvirt/iso`. A `.vbox` may name any file of the computer, and the guest would read it. With another
  one the dialog names the file and imports nothing; the windows and `qvirt import` do. The daemon gets the list
  (`ImportOptions::sources`) and holds to it, should the file be another by then.
- **A machine of several files** (`.ovf`, `.vbox`) lies in the directory or in one of its own there, put in by other means
  than the page. The page takes only an `.ova`, which is one file, and deletes nothing else.

### Snapshots

`qvirt_ui::snapshots` has the list, the questions and what is done on yes, as for the windows; `snapshots.rs` keeps them
in the `Model`. Every action on a machine waits while a snapshot is taken, gone back to or deleted. What was not
applied in the settings is dropped after going back: it was typed for the machine as it was before. A question is
closed when another machine is selected.

### The files

The page has four directories (`store.rs`, `Store`). It makes them (mode 700), lists what is in them, and shows no other file
of the computer. What is put there by other means counts as well; what is hidden does not.

| Directory | What for | Upload | Deletion |
|---|---|---|---|
| `~/.qvirt/iso` | images for the drives | yes | yes |
| `~/.qvirt/import` | machines to import | an `.ova` | an `.ova` |
| `~/.qvirt/disks` | disks for "Наявний образ диска" | yes | yes, unless a machine has it |
| `~/.qvirt/shared` | the directories in it are the folders to share | no | no |

- **An upload is a request of its own**, `PUT /image/<name>`, `/import/<name>` or `/disk/<name>` with the file as its body, sent by
  `app.js`. Nothing holds more than some pieces of it: the server passes them on, the session gives them to a thread
  that writes.
- **A file is there whole or not at all.** It is written as `.upload-<process>-<n>`, synchronised and renamed once as many
  bytes have come as `Content-Length` said. A file there is is never written over.
- **The room is taken first.** The session asks for the free space and reserves the file with `fallocate`, so a full disk is an
  error at once and not after gigabytes. Without the question ext4 would fill the disk before it refused.
- **How far an upload is, the session knows**, not the page that sends it: every page of the session shows it and may stop
  it. One that failed stays in the list with the reason until somebody closes it or sends the file again.
- **What sends the file must stay open.** Leaving the page ends the upload, so the browser asks first. A change of the language
  and a restart after an update end it too.
- **What an ended session left is deleted** when the next one starts. A file still being written is locked (`flock`), so another
  session of the user leaves it.
- **A deletion asks**, and of an image names the machines that have it in a drive: one whose image is gone does not start.
- **A machine's disk is not deleted**, nor one that only a snapshot has, nor a part of a VMware disk beside it
  (`web-flat.vmdk` of `web.vmdk`). It is looked up at the question and again at the answer, by where the paths lead. A machine that
  cannot be read stops the deletion.

A button with `data-upload` sends a file; its value is the field the file goes into once it is there: `new/image`,
`<uuid>/cd-0/iso`, `import/file`, `disk/`, or nothing. A field that begins with `import/` makes it a machine to import, one with
`disk/` a disk, any other an image.

### The look

A menu and the choice of an icon are `popover` elements; `app.js` puts them at their button.

The colours are WMDE's, light or dark as the user chose in the menu (`data-theme` of the page), and as the
browser says without a choice; on the sign-in page always so, as it does not know yet whose choice to take. The icons are the GTK window's
(`frontends/gtk/res/icons`); the symbolic ones are masks filled with the colour of the text. A browser
draws no SVG without its namespace, which some of the files lack: `assets::picture` adds it.
Under 1240 px the names of the actions go, under 860 the screen stands over the details, under 600 the list
stands over the page.

## The package

`qvirt-web` depends on `qvirt` of the same build. Its contents are in [04-build-and-verify.md](04-build-and-verify.md).

- **The installation enables and starts the server**: whoever installs it wants it. On Arch `qvirt-web.install` does,
  on Ubuntu `packaging/deb/qvirt-web.postinst`; on Fedora the package brings a preset,
  `80-qvirt-web.preset`, since that is what decides there. In a system that is being installed and does not run yet it is
  only enabled.
- **An upgrade restarts it, if it runs.** The three programs are of one build. Whoever is signed in by password signs in
  again; the machines and the keys of agents go on. A server an administrator has disabled stays so.
- **The removal stops it and the agents of all users.** The keys stay in the users' directories. The marks of browsers in
  `/var/lib/qvirt-web-login` stay as well, but for `apt purge`.
- **`/etc/qvirt/web.toml` and `/etc/pam.d/qvirt-web` are the administrator's**: an upgrade leaves a changed one alone.

The port is not opened in a firewall. Ubuntu and Arch have none running by default; that of Fedora Server lets
nothing through to 8420 until it is told to (`README.md`).

## Verification

`just test-web` runs the tests, `just check-web` clippy. They need neither the bus nor PAM: the server's
talk to it over real sockets with a pretended session, the page's look at the HTML of a `Model`.

`login/src/tests.rs` is the server that somebody has broken into. It talks to the helper over a socket, with a
pretended computer in place of PAM, and holds that a program is started for the user whose password was right and
for nobody else: with other users' passwords, root's, an account PAM makes root of, fields that are not what they
should be, random bytes, a second sign-in behind the first, many addresses, and a count that cannot be written.

The packages are tried in containers of Arch, Fedora 45, Ubuntu 26.04 and 26.10 with systemd and without a network, with the real
`qvirtd` and no machine started: the installation, sign-ins with the system's PAM (wrong, unknown, root, no shell, expired,
no password, `/etc/nologin`), the session in `loginctl`, a machine made in the shell on the page, a key; the upgrade from another build, with a
changed `web.toml` and with the service disabled; the removal, after which no process is left; the installation again,
on Ubuntu without a purge as well; an upgrade of a stopped server, which stays so; `pam_faillock` turned on, and on Arch a second factor in
`system-auth`.

The rest is tried in a container with systemd of its own, never on a computer with machines: a sign-in
starts the user's real daemon. `session/examples/stand-in` goes there as `/usr/bin/qvirtd`. It has machines in
every state, one that does not start, names with `<` and `&`, and no QEMU, but a screen as QEMU's, which writes the keys and
the pointer it gets to `input.log` in the home directory. What to go through:

- a wrong password, an unknown name, root, an account without a shell, an expired one: all refused, the first
  two after the same time;
- a name with a line break: refused, and no line of the log begins with what stands after it;
- guesses: the eleventh from one address is told to wait, the owner's browser still gets in, `faillock --user` has
  nothing and `su` works; with `proxies`, `X-Forwarded-For` counts, without it does not;
- the socket of `qvirt-web-login` as the user `qvirt-web`: the same guesses at once from invented addresses, and
  what is no sign-in; a sign-in kept open and finished after the thirtieth guess, which forgives none; a full `/run`, after which
  the count is what it was; `ps` shows no program of anybody; hundreds of connections at once, after which the socket is
  still active;
- 1024 connections from many addresses that say nothing, or ask `/mcp` with a wrong key and 100 headers, while a page loads and
  somebody signs in;
- 200 connections from one address, of which 128 stay, and a sign-in form a letter a second, cut off after 30
  seconds; `/login` from another address answers meanwhile;
- a server with `LimitNOFILE=60` and more connections than that: a signed-in page gets a 503, and the same cookie
  works afterwards;
- a stream of sign-ins from an address that has no attempts left: `NAccepted` of `qvirt-web-login.socket` stays
  where it was, and somebody at another address signs in at once;
- thirty sign-ins of one user who stops every session (`SIGSTOP`): 24 get in, another user does as well;
- `journalctl -t qvirt-web-login` has nothing a session wrote;
- with `group`, a user outside it is refused, by password and by `qvirt-web open`; with a group that does not
  exist everybody is;
- `qvirt-web open`: the ticket works once and not for another user;
- a start turns lingering on, the menu turns it off and on, `loginctl show-user` tells;
- the sign-out: the page closes, `qvirt-web-login` and `qvirt-web-session` are gone, the daemon goes on;
- `qvirtd` killed under an open page: the next action works; the session killed: the page goes to the sign-in;
- a daemon of another `QVIRT_BUILD` replaced under an open page: the page asks, and its Restart brings both up anew;
- two users at once: each has their own machines;
- the settings: a name typed quickly in the middle keeps the cursor, Cancel, Apply, a machine named `taken` (the
  stand-in refuses it: the text stays), every device added and removed, a machine that runs and a saved one, two pages at
  the same machine, a path that is not in the list of images;
- a new machine in both modes, one named `taken`, the dialog closed while the machine is made;
- an upload: whole, stopped from another page, broken off, of a name there is, of a name that leads elsewhere, larger than the
  disk, without `Origin`, without `Content-Length`; a gigabyte, with the memory of both programs before and after; the sign-out and
  a change of the language meanwhile, after which no `.upload-` stays; the deletion of an image a machine has in a drive;
- an import: an `.ova` sent by the page, files put into the directory, a `.vbox` with its disks in a directory of its own, a
  link to a file elsewhere, a `.vbox` that names a disk and an image elsewhere, one called `broken` (the stand-in refuses it), the dialog closed while it goes;
- a disk there is: sent by the page and put into the directory, one called `broken.qcow2` (the stand-in refuses it), one
  chosen twice, the deletion of one a machine has, of a part of it, of one only a snapshot has, of a link;
- a shared folder: chosen, its path changed, a name that leads elsewhere, its switch sent by hand; in the machine `windows`
  connected with two pages open, and refused, which the stand-in does for a folder named `refused`;
- snapshots: of a machine that runs and of one that is off, one named `refused`, going back with and without a snapshot
  before it, a change of the settings that was not applied, a deletion asked for in two pages;
- the USB devices, with the real polkit and its helper, the policy of `res/` and an administrator who is not the one who signed in, on Arch, Fedora and
  Ubuntu: the stand-in asks polkit as `qvirt-usb` does, and for the name of the device to be in the question the copy of the policy there names its user
  in `org.freedesktop.policykit.owner`. A right password, a wrong one, three, an empty one, Escape; a locked account; several administrators; a machine started with
  two devices while another page asks for a third; the machine turned off and the page closed while it asks; `BeginAuthentication` called by somebody else;
  after all of it neither password is in a file of the user, in the journal or in the list of processes;
- the USB devices with the real daemon, `qvirt-usb` and a guest, in a virtual machine: a stick made by `dummy_hcd` and
  `g_mass_storage`, on which the guest leaves a file. Given, taken back, the machine turned off and started with it, gone back to a snapshot with memory,
  `qvirtd` ended meanwhile, the stick plugged out and in; for a user who has only the page, and for one who sits at the desktop too: the
  desktop's own mount is taken off and put back, a page closed while the desktop asks leaves the next page free to, and the
  desktop's window goes away when the device is taken away on the page and when the machine ends: turned off, from inside too, saved, gone back
  to a snapshot, its QEMU killed;
- the screen: the picture, the pointer, the keys, each chord; two pages at one machine, one of them closed with a key held down;
  a second client of `OpenDisplay` while a page is open, then a click on the page; the size of the guest's screen after the window's, with
  two pages of different sizes and with the switch off; a machine stopped, started and gone back to a snapshot with its screen open; bytes that
  are no RFB; with a real guest the same, the whole display and a window of its own;
- agents: no key, a wrong one, one of another user, one revoked, the last one revoked and a new one made at once; each right
  and the group; `screenshot` of a machine that runs, twice, and of one that is off; an image from outside the four directories; an
  `Origin` of another server; after the sign-out, a restart of the server, of the user's systemd and the end of the process by
  `SIGKILL` the same key works; no key in the journal;
- a sign-in and the actions in a real browser, not only with a client that sets `Origin` by itself; light and
  dark, wide and narrow, both languages.
