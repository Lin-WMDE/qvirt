// SPDX-License-Identifier: GPL-3.0-only

//! QEMU runs in a transient unit of the user's systemd manager, `qvirt-<uuid>.service`: a
//! machine outlives the window and the daemon, and QEMU's output goes to the unit's journal. A
//! machine with a TPM has its swtpm in a unit of its own, `qvirt-<uuid>-tpm.service`.

use std::time::Duration;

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

    fn get_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(interface = "org.freedesktop.systemd1.Unit", default_service = "org.freedesktop.systemd1")]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

/// The unit of the machine's QEMU.
pub fn name(uuid: &str) -> String {
    format!("qvirt-{uuid}.service")
}

/// The unit of the machine's swtpm.
pub fn tpm_name(uuid: &str) -> String {
    format!("qvirt-{uuid}-tpm.service")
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

/// Whether the unit `unit` is there and its program runs, starts or stops. A unit that is not
/// loaded, or a systemd that cannot be asked, counts as not running: starting it then says more.
pub async fn active(conn: &zbus::Connection, unit: &str) -> bool {
    let state = async {
        let path = SystemdProxy::new(conn).await?.get_unit(unit).await?;
        UnitProxy::builder(conn)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .active_state()
            .await
    };
    state.await.is_ok_and(|state| !matches!(state.as_str(), "inactive" | "failed"))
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

/// Stops the unit `unit`, and with it its program.
///
/// # Errors
///
/// systemd refused, or the unit is not loaded.
pub async fn stop(conn: &zbus::Connection, unit: &str) -> zbus::Result<()> {
    SystemdProxy::new(conn).await?.stop_unit(unit, "replace").await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dollar_reaches_the_program_as_it_is() {
        let argv = ["qemu-system-x86_64", "-name", "guest=a$b", "file=/home/u/w$$11/${HOME}.iso"].map(String::from);
        assert_eq!(
            super::exec_argv(&argv),
            ["qemu-system-x86_64", "-name", "guest=a$$b", "file=/home/u/w$$$$11/$${HOME}.iso"]
        );
    }
}
