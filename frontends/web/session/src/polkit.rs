// SPDX-License-Identifier: GPL-3.0-only

//! The page as polkit's authentication agent for the user's daemon. To give a machine a USB device
//! `qvirt-usb` has polkit ask an administrator's password of whoever is to be asked for `qvirtd`;
//! on a desktop that is the desktop, and for a page there is nobody else.
//!
//! The process is an agent only while a page waits for a device, from [`Passwords::begin`] until
//! its [`Asking`] goes: otherwise it would take the questions of the user's own desktop. polkit
//! takes one agent for a process, so all the pages have one together.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use qvirt_lib::usb::LinkState;
use qvirt_lib::{BUS_NAME, ManagerProxy, describe};
use qvirt_web_text::Text;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{oneshot, watch};
use zbus::fdo::DBusProxy;
use zbus::message::Header;
use zbus::{Connection, DBusError, OwnedVariant, Variant};

use crate::password::{self, HELPER, Outcome, Question, Said};

/// The one thing asked here, of `res/fun.wmde.QVirt.policy`.
const ACTION: &str = "fun.wmde.QVirt.usb";
const POLKIT: &str = "org.freedesktop.PolicyKit1";
/// The agent on the system bus.
const OBJECT: &str = "/fun/wmde/QVirt/Web/Agent";

#[zbus::proxy(interface = "org.freedesktop.PolicyKit1.Authority", default_service = "org.freedesktop.PolicyKit1", default_path = "/org/freedesktop/PolicyKit1/Authority")]
trait Authority {
    fn register_authentication_agent(&self, subject: &(&str, HashMap<&str, Variant<'_>>), locale: &str, object_path: &str) -> zbus::Result<()>;

    fn unregister_authentication_agent(&self, subject: &(&str, HashMap<&str, Variant<'_>>), object_path: &str) -> zbus::Result<()>;
}

/// A process and no later one of the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    /// In ticks since the computer started.
    start_time: u64,
}

impl Process {
    async fn daemon(manager: &ManagerProxy<'static>) -> zbus::Result<Self> {
        // The bus starts it if it is not there.
        manager.version().await?;
        let bus = DBusProxy::new(manager.inner().connection()).await?;
        let pid = bus.get_connection_unix_process_id(BUS_NAME.try_into()?).await?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
        let start_time = start_time(&stat).ok_or_else(|| zbus::Error::Failure(format!("/proc/{pid}/stat has no start time")))?;
        Ok(Self { pid, start_time })
    }

    fn subject(self) -> (&'static str, HashMap<&'static str, Variant<'static>>) {
        ("unix-process", HashMap::from([("pid", Variant::from(self.pid)), ("start-time", Variant::from(self.start_time))]))
    }
}

/// The 22nd field of `/proc/<pid>/stat`. The second, the program's name, may have anything in it.
fn start_time(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// A page that waits for a device of a machine.
#[derive(Clone)]
struct Asker {
    number: u64,
    machine: String,
    page: UnboundedSender<Said>,
    /// Closes with its [`Asking`].
    waits: watch::Receiver<()>,
}

struct Inner {
    /// polkit's words come in it.
    locale: &'static str,
    numbers: AtomicU64,
    askers: Mutex<Vec<Asker>>,
    registered: tokio::sync::Mutex<Option<Registered>>,
}

/// The questions for passwords of all the pages.
pub struct Passwords(Arc<Inner>);

/// While it is there, a question about its machine comes to its page.
pub struct Asking {
    inner: Arc<Inner>,
    number: u64,
    _waits: watch::Sender<()>,
}

impl Passwords {
    pub fn new(locale: &'static str) -> Self {
        Self(Arc::new(Inner { locale, numbers: AtomicU64::new(1), askers: Mutex::default(), registered: tokio::sync::Mutex::default() }))
    }

    /// Has `page` asked for the password a device for `machine` may take.
    pub async fn begin(&self, manager: &ManagerProxy<'static>, machine: &str, page: &UnboundedSender<Said>) -> zbus::Result<Asking> {
        let inner = &self.0;
        let (sender, waits) = watch::channel(());
        let number = inner.number();
        inner.askers().push(Asker { number, machine: machine.to_owned(), page: page.clone(), waits });
        // From here on it goes by itself, also when polkit refuses.
        let asking = Asking { inner: Arc::clone(inner), number, _waits: sender };
        let mut registered = inner.registered.lock().await;
        let daemon = Process::daemon(manager).await?;
        if registered.as_ref().is_none_or(|agent| agent.daemon != daemon) {
            if let Some(old) = registered.take() {
                old.unregister().await;
            }
            *registered = Some(Registered::new(inner, manager, daemon).await?);
        }
        Ok(asking)
    }
}

/// Why the page cannot ask, in its words.
pub fn unavailable(error: &zbus::Error, words: &Text) -> String {
    // polkit has no name of its own for that, and its text is always English.
    let taken = matches!(error, zbus::Error::MethodError(name, Some(text), _) if name.starts_with(POLKIT) && text.contains("already exists"));
    if taken { words.password_elsewhere() } else { words.password_unavailable(&describe(error)) }
}

impl Inner {
    fn number(&self) -> u64 {
        self.numbers.fetch_add(1, Ordering::Relaxed)
    }

    fn askers(&self) -> MutexGuard<'_, Vec<Asker>> {
        self.askers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Is no agent any more when nobody waits.
    async fn rest(self: Arc<Self>) {
        let mut registered = self.registered.lock().await;
        if self.askers().is_empty()
            && let Some(agent) = registered.take()
        {
            agent.unregister().await;
        }
    }

    /// Whose question it is that polkit asks now. It does not say of which machine it is, but the
    /// daemon connects one device at a time. A question of none of them, for a window asked
    /// meanwhile, is of the same user: the first gets it.
    async fn whose(&self, manager: &ManagerProxy<'static>) -> Option<Asker> {
        let mut open: Vec<Asker> = self.askers().iter().filter(|asker| !asker.page.is_closed()).cloned().collect();
        if open.len() > 1 {
            for place in 0..open.len() {
                let devices = manager.machine_usb(&open[place].machine).await;
                if devices.is_ok_and(|devices| devices.iter().any(|device| device.state() == Some(LinkState::Connecting))) {
                    return Some(open.swap_remove(place));
                }
            }
        }
        open.into_iter().next()
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut askers = self.inner.askers();
        askers.retain(|asker| asker.number != self.number);
        // Without a runtime the program ends, and polkit sees that itself.
        if askers.is_empty()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(Arc::clone(&self.inner).rest());
        }
    }
}

/// The agent as polkit has it, on a connection of its own.
struct Registered {
    daemon: Process,
    authority: AuthorityProxy<'static>,
}

impl Registered {
    async fn new(inner: &Arc<Inner>, manager: &ManagerProxy<'static>, daemon: Process) -> zbus::Result<Self> {
        let agent = Agent { inner: Arc::clone(inner), manager: manager.clone(), asked: Mutex::default() };
        let connection = zbus::connection::Builder::system().serve_at(OBJECT, agent).build().await?;
        let authority = AuthorityProxy::new(&connection).await?;
        authority.register_authentication_agent(&daemon.subject(), inner.locale, OBJECT).await?;
        Ok(Self { daemon, authority })
    }

    async fn unregister(self) {
        // Of a daemon that is gone polkit has forgotten it already.
        if let Err(error) = self.authority.unregister_authentication_agent(&self.daemon.subject(), OBJECT).await {
            tracing::debug!("polkit did not let go of the agent: {error}");
        }
        let connection = self.authority.inner().connection().clone();
        drop(self);
        if let Err(error) = connection.close().await {
            tracing::debug!("the agent's connection did not close: {error}");
        }
    }
}

/// What polkit is told instead of that the question was answered.
#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    /// The person did not want to answer.
    Cancelled(String),
}

/// A person who may answer, as polkit names one: `unix-user` and their `uid`.
type Identity = (String, HashMap<String, OwnedVariant>);

struct Agent {
    inner: Arc<Inner>,
    manager: ManagerProxy<'static>,
    /// The questions being asked, by their cookies: polkit may take one back.
    asked: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl Agent {
    fn asked(&self) -> MutexGuard<'_, HashMap<String, oneshot::Sender<()>>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn ask(&self, message: String, cookie: String, identities: &[Identity]) -> Result<(), Refusal> {
        let people = administrators(identities).await?;
        let mut asker = self.inner.whose(&self.manager).await.ok_or_else(|| Refusal::Cancelled("the page is closed".to_owned()))?;
        let (cancel, cancelled) = oneshot::channel();
        self.asked().insert(cookie.clone(), cancel);
        let question = Question { number: self.inner.number(), message, people, cookie: cookie.clone() };
        let outcome = tokio::select! {
            outcome = password::ask(question, Path::new(HELPER), &asker.page) => outcome,
            _ = cancelled => Ok(Outcome::Closed),
            // Whoever waited has an answer without it.
            _ = asker.waits.changed() => Ok(Outcome::Closed),
        };
        self.asked().remove(&cookie);
        let (said, answer) = match outcome {
            Ok(Outcome::Right) => (Said::Over, Ok(())),
            Ok(Outcome::Closed) => (Said::Over, Err(Refusal::Cancelled("no password was given".to_owned()))),
            // It was answered, and polkit knows how.
            Ok(Outcome::Refused(notes)) => (Said::Refused(notes), Ok(())),
            Err(error) => {
                tracing::error!("polkit's helper did not check the password: {error}");
                (Said::Failed(error.to_string()), Err(Refusal::Failed(error.to_string())))
            }
        };
        // The page may be closed by now.
        let _ = asker.page.send(said);
        answer
    }

    /// Lets nobody but polkit ask for a password.
    async fn is_polkit(header: &Header<'_>, connection: &Connection) -> Result<(), Refusal> {
        let polkit = DBusProxy::new(connection).await?.get_name_owner(POLKIT.try_into()?).await.map_err(zbus::Error::from)?;
        if header.sender() == Some(&*polkit) { Ok(()) } else { Err(Refusal::Failed("only polkit asks here".to_owned())) }
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    // reason: the arguments are polkit's.
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        action_id: &str,
        message: String,
        icon_name: &str,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(), Refusal> {
        // The page has no use for these; of the details none says which device it is.
        let _ = (icon_name, details);
        Self::is_polkit(&header, connection).await?;
        if action_id != ACTION {
            return Err(Refusal::Failed(format!("a page is not asked about {action_id}")));
        }
        self.ask(message, cookie, &identities).await
    }

    async fn cancel_authentication(&self, cookie: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] connection: &Connection) -> Result<(), Refusal> {
        Self::is_polkit(&header, connection).await?;
        if let Some(cancel) = self.asked().remove(cookie) {
            // It may have been answered this moment.
            let _ = cancel.send(());
        }
        Ok(())
    }
}

/// The names of `identities`, the user's own first.
async fn administrators(identities: &[Identity]) -> Result<Vec<String>, Refusal> {
    let numbers = numbers(identities, rustix::process::getuid().as_raw());
    // The accounts may be a directory's, on another computer.
    let names = tokio::task::spawn_blocking(move || numbers.into_iter().filter_map(name).collect::<Vec<_>>()).await;
    let names = names.map_err(|error| Refusal::Failed(error.to_string()))?;
    if names.is_empty() { Err(Refusal::Failed("polkit named no administrator of this computer".to_owned())) } else { Ok(names) }
}

fn numbers(identities: &[Identity], own: u32) -> Vec<u32> {
    let number = |(kind, details): &Identity| details.get("uid").filter(|_| kind == "unix-user").and_then(|uid| u32::try_from(uid.clone()).ok());
    let mut numbers: Vec<u32> = identities.iter().filter_map(number).collect();
    // Stable: the others stay as the administrator's rules have them.
    numbers.sort_by_key(|uid| *uid != own);
    numbers
}

/// The helper takes a line, so a name with an end of one in it is nobody's.
fn name(uid: u32) -> Option<String> {
    match qvirt_web_link::account::find_uid(uid) {
        Ok(account) => account.and_then(|account| account.name.into_string().ok()).filter(|name| !name.contains('\n')),
        Err(error) => {
            tracing::warn!("the account {uid} is not known: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use zbus::Variant;

    use super::{Identity, numbers, start_time};

    #[test]
    fn a_process_is_known_by_when_it_started() {
        let stat = "4242 (qvirtd) 1) S 1 4242 4242 0 -1 4194560 900 0 0 0 10 5 0 0 20 0 9 0 123456 1000 200";
        assert_eq!(start_time(stat), Some(123_456));
        assert_eq!(start_time("4242 (qvirtd) S 1"), None);
        assert!(start_time(&std::fs::read_to_string("/proc/self/stat").expect("this process")).is_some());
    }

    #[test]
    fn who_is_signed_in_is_the_first_of_the_administrators() {
        let identity = |kind: &str, field: &str, number: u32| -> Identity { (kind.to_owned(), HashMap::from([(field.to_owned(), Variant::from(number).try_into().expect("a number"))])) };
        let identities = [identity("unix-user", "uid", 1002), identity("unix-group", "gid", 10), identity("unix-user", "uid", 1000), identity("unix-user", "uid", 1001)];
        assert_eq!(numbers(&identities, 1001), [1001, 1002, 1000]);
        assert_eq!(numbers(&identities, 5), [1002, 1000, 1001]);
    }
}
