// SPDX-License-Identifier: GPL-3.0-only

//! QEMU runs in a transient unit of the user's systemd manager, `qvirt-<uuid>.service`: a
//! machine outlives the window and the daemon, and QEMU's output goes to the unit's journal. A
//! machine with a TPM has its swtpm in a unit of its own, `qvirt-<uuid>-tpm.service`.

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
    let exec_start: Vec<(String, Vec<String>, bool)> = vec![(argv[0].clone(), argv.to_vec(), false)];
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

/// Stops the unit `unit`, and with it its program.
///
/// # Errors
///
/// systemd refused, or the unit is not loaded.
pub async fn stop(conn: &zbus::Connection, unit: &str) -> zbus::Result<()> {
    SystemdProxy::new(conn).await?.stop_unit(unit, "replace").await?;
    Ok(())
}
