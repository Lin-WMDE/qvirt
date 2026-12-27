// SPDX-License-Identifier: GPL-3.0-only

//! QEMU runs in a transient unit of the user's systemd manager, `qvirt-<uuid>.service`: a
//! machine outlives the window and the daemon, and QEMU's output goes to the unit's journal. A
//! machine with a TPM has its swtpm in a unit of its own, `qvirt-<uuid>-tpm.service`, and each
//! shared folder its virtiofsd in `qvirt-<uuid>-folder-<n>.service`.

use std::pin::Pin;
use std::time::Duration;

use zbus::export::futures_core::Stream;
use zbus::proxy::CacheProperties;
use zbus::{OwnedObjectPath, Variant};

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Systemd {
    fn start_transient_unit(
        &self,
        name: &str,
        mode: &str,
        properties: &[(&str, Variant<'_>)],
        aux: &[(&str, &[(&str, Variant<'_>)])],
    ) -> zbus::Result<OwnedObjectPath>;

    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    /// `whom` is the unit's processes the signal goes to.
    fn kill_unit(&self, name: &str, whom: &str, signal: i32) -> zbus::Result<()>;

    fn get_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;

    /// systemd sends its signals once a client asked for them.
    fn subscribe(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn unit_removed(&self, id: &str, unit: OwnedObjectPath) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.freedesktop.systemd1.Unit", default_service = "org.freedesktop.systemd1")]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

/// systemd's error for a unit that is not loaded; any other one says nothing about the unit.
const NO_SUCH_UNIT: &str = "org.freedesktop.systemd1.NoSuchUnit";
/// How soon a systemd that did not answer is asked again, unless it is back before.
const ASK_AGAIN: Duration = Duration::from_millis(500);

/// The unit of the machine's QEMU.
pub fn name(uuid: &str) -> String {
    format!("qvirt-{uuid}.service")
}

/// The unit of the machine's swtpm.
pub fn tpm_name(uuid: &str) -> String {
    format!("qvirt-{uuid}-tpm.service")
}

/// The unit of the virtiofsd of the machine's shared folder `index`.
pub fn folder_name(uuid: &str, index: usize) -> String {
    format!("qvirt-{uuid}-folder-{index}.service")
}

/// Starts `argv` (an absolute path first) as the unit `unit`. Fails if the unit already runs.
///
/// # Errors
///
/// systemd refused the unit.
pub async fn start(
    conn: &zbus::Connection,
    unit: &str,
    description: &str,
    argv: &[String],
) -> zbus::Result<()> {
    let exec_start: Vec<(String, Vec<String>, bool)> = vec![(argv[0].clone(), exec_argv(argv), false)];
    let properties = [
        ("Description", Variant::from(description)),
        ("ExecStart", Variant::from(exec_start)),
        // A failed machine leaves no unit behind to block the next start.
        ("CollectMode", Variant::from("inactive-or-failed")),
    ];
    SystemdProxy::new(conn)
        .await?
        .start_transient_unit(unit, "fail", &properties, &[])
        .await?;
    Ok(())
}

/// `argv` as `ExecStart` takes it: systemd puts the environment in for `$NAME` and `${NAME}`
/// and makes `$$` one `$`, so every `$` of a path or a name is doubled to reach the program.
fn exec_argv(argv: &[String]) -> Vec<String> {
    argv.iter().map(|arg| arg.replace('$', "$$")).collect()
}

/// Whether the unit `unit` is there and its program runs, starts or stops, by systemd's word: one
/// that is not loaded does not.
///
/// # Errors
///
/// systemd does not answer: it is gone, or restarts.
async fn runs(conn: &zbus::Connection, unit: &str) -> zbus::Result<bool> {
    let path = match SystemdProxy::new(conn).await?.get_unit(unit).await {
        Err(zbus::Error::MethodError(name, ..)) if name.as_str() == NO_SUCH_UNIT => return Ok(false),
        answer => answer?,
    };
    let state = UnitProxy::builder(conn)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await?
        .active_state()
        .await?;
    Ok(!matches!(state.as_str(), "inactive" | "failed"))
}

/// Whether the unit `unit` is there and its program runs, starts or stops. A unit that is not
/// loaded, or a systemd that cannot be asked, counts as not running: starting it then says more.
pub async fn active(conn: &zbus::Connection, unit: &str) -> bool {
    runs(conn, unit).await.unwrap_or(false)
}

/// Whether the unit `unit` stops running within `wait`: a QEMU that has just quit leaves its unit a
/// moment after its monitor.
pub async fn ended_within(conn: &zbus::Connection, unit: &str, wait: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        if !active(conn, unit).await {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Waits until the unit `unit` is gone, however its program ended: systemd lets go of a unit
/// started by [`start`] as soon as it does. It says so of every unit when it reads its
/// configuration anew too, and has them all again a moment later: the unit is asked about each
/// time. When it restarts itself, as each update of a package with a user's unit has it do, it
/// does not answer meanwhile. That says nothing about the unit, and it is asked again.
///
/// # Errors
///
/// The connection to the bus ended.
pub async fn gone(conn: &zbus::Connection, unit: &str) -> zbus::Result<()> {
    let systemd = SystemdProxy::new(conn).await?;
    let mut removed = systemd.receive_unit_removed_with_args(&[(0, unit)]).await?;
    let mut owner = systemd.inner().receive_owner_changed().await?;
    loop {
        // A systemd that restarted may not know who listens. A connection that asked before is
        // refused, which changes nothing.
        if let Err(error) = systemd.subscribe().await {
            tracing::trace!("systemd's signals: {error}");
        }
        // Asked after the signals are awaited, so that an end in between is not missed.
        let silent = match runs(conn, unit).await {
            Ok(false) => return Ok(()),
            Ok(true) => false,
            Err(error) => {
                tracing::debug!("systemd does not say whether {unit} runs: {error}");
                true
            }
        };
        let heard = tokio::select! {
            heard = next(&mut removed) => heard,
            heard = next(&mut owner) => heard,
            () = tokio::time::sleep(ASK_AGAIN), if silent => Some(()),
        };
        if heard.is_none() {
            return Err(zbus::Error::InputOutput(std::sync::Arc::new(std::io::ErrorKind::ConnectionAborted.into())));
        }
    }
}

/// Waits for the next item of `stream`; none once it ended.
pub async fn next(stream: &mut (impl Stream + Unpin)) -> Option<()> {
    std::future::poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await.map(drop)
}

/// Stops the unit `unit`, and with it its program.
///
/// # Errors
///
/// systemd refused, or the unit is not loaded.
pub async fn stop(conn: &zbus::Connection, unit: &str) -> zbus::Result<()> {
    SystemdProxy::new(conn).await?.stop_unit(unit, "replace").await?;
    Ok(())
}

/// Ends the program of the unit `unit` at once, and the unit with it: [`stop`] asks it first, and
/// systemd gives one that does not listen a minute and a half.
///
/// # Errors
///
/// As [`stop`].
pub async fn kill(conn: &zbus::Connection, unit: &str) -> zbus::Result<()> {
    SystemdProxy::new(conn).await?.kill_unit(unit, "all", rustix::process::Signal::KILL.as_raw()).await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use zbus::OwnedObjectPath;
    use zbus::object_server::SignalEmitter;

    const UNIT: &str = "qvirt-0f4c-folder-0.service";
    const PATH: &str = "/org/freedesktop/systemd1/unit/one";
    const SYSTEMD: &str = "/org/freedesktop/systemd1";

    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.freedesktop.systemd1")]
    enum Refusal {
        #[zbus(error)]
        ZBus(zbus::Error),
        NoSuchUnit(String),
        NoReply(String),
    }

    #[derive(Clone, Copy)]
    enum Says {
        There,
        Gone,
        Nothing,
    }

    /// What a systemd with one unit says of it, and how often it was asked for its signals.
    struct Told {
        says: Says,
        subscribed: usize,
    }

    struct Systemd(Arc<Mutex<Told>>);

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl Systemd {
        fn subscribe(&self) {
            self.0.lock().unwrap().subscribed += 1;
        }

        fn get_unit(&self, name: &str) -> Result<OwnedObjectPath, Refusal> {
            assert_eq!(name, UNIT);
            match self.0.lock().unwrap().says {
                Says::There => Ok(OwnedObjectPath::try_from(PATH).unwrap()),
                Says::Gone => Err(Refusal::NoSuchUnit(format!("Unit {name} not loaded."))),
                Says::Nothing => Err(Refusal::NoReply("Remote peer disconnected".into())),
            }
        }

        #[zbus(signal)]
        async fn unit_removed(emitter: &SignalEmitter<'_>, id: &str, unit: OwnedObjectPath) -> zbus::Result<()>;
    }

    struct Unit;

    #[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
    impl Unit {
        #[allow(clippy::unused_self)] // a method of the bus
        #[zbus(property)]
        fn active_state(&self) -> &'static str {
            "active"
        }
    }

    /// The connection that waits, the one systemd answers on and what it says.
    async fn stand_in() -> (zbus::Connection, zbus::Connection, Arc<Mutex<Told>>) {
        let told = Arc::new(Mutex::new(Told { says: Says::There, subscribed: 0 }));
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let systemd = zbus::connection::Builder::unix_stream(theirs).server(zbus::Guid::generate()).p2p();
        let systemd = systemd.serve_at(SYSTEMD, Systemd(told.clone())).serve_at(PATH, Unit);
        let (systemd, ours) = tokio::try_join!(systemd.build(), zbus::connection::Builder::unix_stream(ours).p2p().build()).unwrap();
        (ours, systemd, told)
    }

    async fn say_removed(systemd: &zbus::Connection) {
        let emitter = SignalEmitter::new(systemd, SYSTEMD).unwrap();
        Systemd::unit_removed(&emitter, UNIT, OwnedObjectPath::try_from(PATH).unwrap()).await.unwrap();
    }

    #[tokio::test]
    async fn a_unit_is_not_gone_when_systemd_reads_its_configuration_anew() {
        let (ours, systemd, told) = stand_in().await;
        let mut gone = std::pin::pin!(super::gone(&ours, UNIT));
        assert!(tokio::time::timeout(Duration::from_millis(200), &mut gone).await.is_err());
        // Read anew: it is said to be removed, and is there.
        say_removed(&systemd).await;
        assert!(tokio::time::timeout(Duration::from_millis(200), &mut gone).await.is_err());
        told.lock().unwrap().says = Says::Gone;
        say_removed(&systemd).await;
        tokio::time::timeout(Duration::from_secs(5), gone).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_unit_is_not_gone_while_systemd_does_not_answer() {
        let (ours, systemd, told) = stand_in().await;
        let mut gone = std::pin::pin!(super::gone(&ours, UNIT));
        assert!(tokio::time::timeout(Duration::from_millis(200), &mut gone).await.is_err());
        // It restarts: every unit is said to be removed, and nobody answers for a while.
        told.lock().unwrap().says = Says::Nothing;
        say_removed(&systemd).await;
        assert!(tokio::time::timeout(super::ASK_AGAIN * 3, &mut gone).await.is_err());
        let before = std::mem::replace(&mut *told.lock().unwrap(), Told { says: Says::There, subscribed: 0 }).subscribed;
        assert!(before > 1, "asked for its signals {before} times");
        assert!(tokio::time::timeout(super::ASK_AGAIN * 2, &mut gone).await.is_err());
        // The systemd that is back was asked for its signals, and an end is heard of.
        assert!(told.lock().unwrap().subscribed > 0);
        told.lock().unwrap().says = Says::Gone;
        say_removed(&systemd).await;
        tokio::time::timeout(super::ASK_AGAIN, gone).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_unit_that_ended_while_systemd_did_not_answer_is_gone() {
        let (ours, systemd, told) = stand_in().await;
        let mut gone = std::pin::pin!(super::gone(&ours, UNIT));
        assert!(tokio::time::timeout(Duration::from_millis(200), &mut gone).await.is_err());
        told.lock().unwrap().says = Says::Nothing;
        say_removed(&systemd).await;
        assert!(tokio::time::timeout(super::ASK_AGAIN, &mut gone).await.is_err());
        // No signal of it.
        told.lock().unwrap().says = Says::Gone;
        tokio::time::timeout(super::ASK_AGAIN * 4, gone).await.unwrap().unwrap();
    }

    #[test]
    fn a_dollar_reaches_the_program_as_it_is() {
        let argv = ["qemu-system-x86_64", "-name", "guest=a$b", "file=/home/u/w$$11/${HOME}.iso"].map(String::from);
        assert_eq!(
            super::exec_argv(&argv),
            ["qemu-system-x86_64", "-name", "guest=a$$b", "file=/home/u/w$$$$11/$${HOME}.iso"]
        );
    }
}
