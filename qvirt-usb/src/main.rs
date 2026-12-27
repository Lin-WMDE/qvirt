// SPDX-License-Identifier: GPL-3.0-only

//! qvirt-usb, qvirtd's helper: a system service under root. Its method `Open` gives the caller a
//! USB device of the host once the user allowed it with a password, and `Cancel` takes the
//! question back.
//!
//! It takes nothing from the caller but the name of a port. It reads the rest itself, and polkit
//! asks: neither the caller's environment nor its word about the device counts.

mod polkit;
mod take;

use std::collections::{HashMap, HashSet};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use qvirt_usb::{BUS_NAME, Device, Host, OBJECT_PATH, Port};
use tokio::sync::watch;
use zbus::fdo::DBusProxy;
use zbus::message::Header;
use zbus::{Connection, export::futures_core::Stream};

use take::{Given, Refusal};

/// How long the service stays once the last caller is gone: a restarted qvirtd is back sooner.
const LINGER: Duration = Duration::from_secs(10);
/// How many password windows wait for an answer at most, of all callers.
const MAX_QUESTIONS: usize = 16;

/// What a password was given for: a device of this kind in this port.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Grant {
    port: Port,
    vendor: u16,
    product: u16,
}

impl Grant {
    fn of(device: &Device) -> Self {
        Self { port: device.port.clone(), vendor: device.vendor, product: device.product }
    }
}

/// A connection to the bus that asked for a device. The bus never gives its name to another.
#[derive(Default)]
struct Caller {
    grants: HashSet<Grant>,
    /// Its open question, which it takes back by sending true. A caller that is forgotten ends it
    /// too.
    asking: Option<watch::Sender<bool>>,
}

#[derive(Default)]
struct Callers {
    known: Mutex<HashMap<String, Caller>>,
    /// How many are known, for `main` to end by.
    count: watch::Sender<usize>,
}

impl Callers {
    fn known(&self) -> MutexGuard<'_, HashMap<String, Caller>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the caller in; true if it is new.
    fn meet(&self, name: &str) -> bool {
        let mut known = self.known();
        let new = !known.contains_key(name);
        known.entry(name.to_owned()).or_default();
        self.count.send_replace(known.len());
        new
    }

    /// Forgets the caller, and what it was allowed.
    fn forget(&self, name: &str) {
        let mut known = self.known();
        known.remove(name);
        self.count.send_replace(known.len());
    }

    fn is_allowed(&self, name: &str, grant: &Grant) -> bool {
        self.known().get(name).is_some_and(|caller| caller.grants.contains(grant))
    }

    /// Nothing for a caller that is gone.
    fn allow(&self, name: &str, grant: Grant) {
        if let Some(caller) = self.known().get_mut(name) {
            caller.grants.insert(grant);
        }
    }

    /// The right to one question, until the result is dropped.
    fn question(self: &Arc<Self>, name: &str) -> Result<Question, Refusal> {
        let mut known = self.known();
        let open = known.values().filter(|caller| caller.asking.is_some()).count();
        match known.get_mut(name) {
            Some(caller) if caller.asking.is_none() && open < MAX_QUESTIONS => {
                let (asking, taken_back) = watch::channel(false);
                caller.asking = Some(asking);
                Ok(Question { callers: Arc::clone(self), name: name.to_owned(), taken_back })
            }
            _ => Err(Refusal::Invalid("a password is being asked for already".to_owned())),
        }
    }

    /// Takes back the caller's question, if it has one.
    fn take_back(&self, name: &str) {
        if let Some(asking) = self.known().get(name).and_then(|caller| caller.asking.as_ref()) {
            asking.send_replace(true);
        }
    }
}

struct Question {
    callers: Arc<Callers>,
    name: String,
    taken_back: watch::Receiver<bool>,
}

impl Question {
    fn is_taken_back(&self) -> bool {
        *self.taken_back.borrow()
    }

    /// Waits until the question needs no answer, and says why.
    async fn over(&self) -> Refusal {
        let taken_back = self.taken_back.clone().wait_for(|taken_back| *taken_back).await.is_ok();
        if taken_back { taken_back_by_caller() } else { gone() }
    }
}

fn taken_back_by_caller() -> Refusal {
    Refusal::Denied("whoever asked for the device does not want it any more".to_owned())
}

fn gone() -> Refusal {
    Refusal::Denied("whoever asked for the device is gone".to_owned())
}

impl Drop for Question {
    fn drop(&mut self) {
        if let Some(caller) = self.callers.known().get_mut(&self.name) {
            caller.asking = None;
        }
    }
}

struct Helper {
    host: Host,
    given: Given,
    callers: Arc<Callers>,
}

#[zbus::interface(name = "fun.wmde.QVirtUsb")]
impl Helper {
    /// The device in `port`, such as `1-6.3`, as an open descriptor of its node in
    /// `/dev/bus/usb`. The user is asked for a password, once per caller for a device of this
    /// kind in this port. The host has no driver on the device when the descriptor is given.
    async fn open(
        &self,
        port: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> Result<zbus::OwnedFd, Refusal> {
        let port: Port = port.parse().map_err(Refusal::Invalid)?;
        let caller = header.sender().ok_or_else(|| Refusal::Invalid("the caller has no name on the bus".to_owned()))?;
        let caller = caller.as_str();
        if self.callers.meet(caller) {
            let (bus, callers, caller) = (bus.clone(), Arc::clone(&self.callers), caller.to_owned());
            tokio::spawn(async move {
                left(&bus, &caller).await;
                callers.forget(&caller);
            });
        }
        let question = self.callers.question(caller)?;
        let (host, at) = (self.host.clone(), port.clone());
        let device = apart(move || host.device(&at).map_err(|error| take::lost(&at, &error))).await?;
        polkit::may_ask(bus, caller, &device).await?;
        let (host, given) = (self.host.clone(), self.given.clone());
        let opened = apart(move || take::open(host, given, &port)).await?;
        let grant = Grant::of(&opened.device);
        let what = format!("{} {:04x}:{:04x}", grant.port, grant.vendor, grant.product);
        if question.is_taken_back() {
            return Err(taken_back_by_caller());
        }
        if !self.callers.is_allowed(caller, &grant) {
            polkit::ask(bus, caller, &opened.device, question.over()).await?;
            self.callers.allow(caller, grant.clone());
        }
        // Whoever left meanwhile was forgotten, and what it was allowed with it.
        if !self.callers.is_allowed(caller, &grant) {
            return Err(gone());
        }
        let taken = apart(move || opened.take()).await?;
        if !self.callers.is_allowed(caller, &grant) {
            // Its end puts the host's drivers back, which look at the device.
            return apart(move || {
                drop(taken);
                Err(gone())
            })
            .await;
        }
        let descriptor = taken.give().ok_or_else(gone)?;
        tracing::info!("{what} is given to {caller}");
        Ok(descriptor.into())
    }

    /// Takes back the question the caller's `Open` asks the user now: the password window goes away
    /// and that `Open` is refused. Without a question there is nothing to do. What the user has
    /// allowed the caller stays allowed.
    #[allow(clippy::needless_pass_by_value)] // the macro gives the header itself
    fn cancel(&self, #[zbus(header)] header: Header<'_>) {
        if let Some(caller) = header.sender() {
            self.callers.take_back(caller.as_str());
        }
    }
}

/// Runs what may wait for a disk to spin up off the thread that serves the bus.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, Refusal> + Send + 'static) -> Result<T, Refusal> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|error| Err(Refusal::Failed(format!("the device was not taken: {error}"))))
}

/// Waits until `caller` is off the bus. What cannot be watched counts as gone.
async fn left(bus: &Connection, caller: &str) {
    let wait = async {
        let dbus = DBusProxy::new(bus).await?;
        let mut changes = dbus.receive_name_owner_changed_with_args(&[(0, caller), (2, "")]).await?;
        // The watch is on: a caller that left before it is seen here.
        if dbus.name_has_owner(caller.try_into()?).await? {
            std::future::poll_fn(|context| std::pin::Pin::new(&mut changes).poll_next(context)).await;
        }
        zbus::Result::Ok(())
    };
    if let Err(error) = wait.await {
        tracing::warn!("{caller} cannot be watched: {error}");
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // The journal has its own colours and time.
    tracing_subscriber::fmt().with_ansi(false).without_time().init();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Serves until no caller is left and the host has back what was given: a machine outlives the
/// qvirtd that asked for its device.
async fn serve() -> zbus::Result<()> {
    let callers = Arc::new(Callers::default());
    let mut count = callers.count.subscribe();
    let (host, given) = (Host::default(), Given::default());
    let helper = Helper { host: host.clone(), given: given.clone(), callers };
    let _bus = zbus::connection::Builder::system().serve_at(OBJECT_PATH, helper).name(BUS_NAME).build().await?;
    loop {
        // The sender is in the object served, so neither wait fails.
        let _ = count.wait_for(|count| *count == 0).await;
        if tokio::time::timeout(LINGER, count.wait_for(|count| *count > 0)).await.is_err() {
            let (host, given) = (host.clone(), given.clone());
            if tokio::task::spawn_blocking(move || given.is_empty(&host)).await.unwrap_or(true) {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use qvirt_usb::{BUS_NAME, OBJECT_PATH};
    use zbus::object_server::Interface;

    use super::{Callers, Grant, Helper, Question};
    use crate::take::Refusal;

    /// Whose members polkit asks no password of.
    const GROUP: &str = "qvirt-usb";

    fn grant(port: &str, product: u16) -> Grant {
        Grant { port: port.parse().unwrap(), vendor: 0x8564, product }
    }

    #[test]
    fn a_password_is_for_one_device_in_one_port_of_one_caller() {
        let callers = Arc::new(Callers::default());
        assert!(callers.meet(":1.5") && !callers.meet(":1.5") && callers.meet(":1.6"));
        callers.allow(":1.5", grant("1-6", 1));
        assert!(callers.is_allowed(":1.5", &grant("1-6", 1)));
        assert!(!callers.is_allowed(":1.5", &grant("1-7", 1)));
        assert!(!callers.is_allowed(":1.5", &grant("1-6", 2)));
        assert!(!callers.is_allowed(":1.6", &grant("1-6", 1)));
        // Off the bus: forgotten, and an answer that comes later counts for nothing.
        callers.forget(":1.5");
        callers.allow(":1.5", grant("1-6", 1));
        assert!(!callers.is_allowed(":1.5", &grant("1-6", 1)));
        assert_eq!(*callers.count.borrow(), 1);
    }

    #[test]
    fn a_caller_has_one_question_at_a_time() {
        let callers = Arc::new(Callers::default());
        assert!(callers.question(":1.5").is_err());
        callers.meet(":1.5");
        let question = callers.question(":1.5").unwrap();
        assert!(callers.question(":1.5").is_err());
        drop(question);
        assert!(callers.question(":1.5").is_ok());
        let questions: Vec<_> = (0..=super::MAX_QUESTIONS)
            .filter_map(|caller| {
                callers.meet(&format!(":2.{caller}"));
                callers.question(&format!(":2.{caller}")).ok()
            })
            .collect();
        assert_eq!(questions.len(), super::MAX_QUESTIONS);
    }

    #[tokio::test]
    async fn a_question_is_over_when_its_caller_takes_it_back_or_leaves() {
        let callers = Arc::new(Callers::default());
        let why = async |question: &Question| match tokio::time::timeout(Duration::from_millis(50), question.over()).await {
            Ok(Refusal::Denied(why)) => why,
            other => format!("{other:?}"),
        };
        callers.meet(":1.5");
        callers.meet(":1.6");
        callers.allow(":1.5", grant("1-6", 1));
        // Nothing to take back: the next question stands.
        callers.take_back(":1.5");
        callers.take_back(":1.7");
        let (question, other) = (callers.question(":1.5").unwrap(), callers.question(":1.6").unwrap());
        assert!(!question.is_taken_back() && why(&question).await.contains("Elapsed"));
        callers.take_back(":1.5");
        assert!(question.is_taken_back() && why(&question).await.contains("does not want it"));
        assert!(!other.is_taken_back() && why(&other).await.contains("Elapsed"), "somebody else's");
        drop(question);
        // A new question is not taken back, and what was allowed still is.
        let question = callers.question(":1.5").unwrap();
        assert!(!question.is_taken_back() && callers.is_allowed(":1.5", &grant("1-6", 1)));
        callers.forget(":1.5");
        assert!(why(&question).await.contains("is gone"));
    }

    #[test]
    fn what_is_installed_names_the_service_as_it_is() {
        assert_eq!(Helper::name().as_str(), BUS_NAME);
        assert_eq!(OBJECT_PATH, format!("/{}", BUS_NAME.replace('.', "/")));
        let unit = include_str!("../../res/qvirt-usb.service");
        assert!(unit.contains(&format!("\nBusName={BUS_NAME}\n")));
        let activation = include_str!("../../res/fun.wmde.QVirtUsb.service");
        assert!(activation.contains(&format!("\nName={BUS_NAME}\n")) && activation.contains("\nSystemdService=qvirt-usb.service\n"));
        let bus = include_str!("../../res/fun.wmde.QVirtUsb.conf");
        assert!(bus.contains(&format!("<allow own=\"{BUS_NAME}\"/>")) && bus.contains(&format!("send_interface=\"{BUS_NAME}\"")));
        let policy = include_str!("../../res/fun.wmde.QVirt.policy");
        assert!(policy.contains(&format!("<action id=\"{}\">", crate::polkit::ACTION)));
        // An administrator's password from everybody, at the computer or not.
        for who in ["allow_any", "allow_inactive", "allow_active"] {
            assert!(policy.contains(&format!("<{who}>auth_admin</{who}>")), "{who}");
        }
        // Without a password: this action only, this group only, at the computer only.
        let rule = include_str!("../../res/fun.wmde.QVirt.rules");
        let condition = format!(
            "if (action.id == \"{}\" && subject.isInGroup(\"{GROUP}\") && subject.local && subject.active) {{",
            crate::polkit::ACTION
        );
        assert!(rule.contains(&condition) && rule.matches("polkit.Result").count() == 1);
        let group = include_str!("../../res/qvirt-usb.sysusers");
        assert_eq!(group.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>(), [format!("g {GROUP} - -")]);
    }
}
