// SPDX-License-Identifier: GPL-3.0-only

//! Asking polkit whether a caller may have a device, which asks the user for a password.

use std::collections::HashMap;

use qvirt_usb::Device;
use zbus::{Connection, Variant};

use crate::take::Refusal;

/// The action of `res/fun.wmde.QVirt.policy`.
pub const ACTION: &str = "fun.wmde.QVirt.usb";
/// `AllowUserInteraction`.
const ASK: u32 = 1;
/// polkit answers at once: yes, no, or that somebody has to be asked, the challenge.
const DO_NOT_ASK: u32 = 0;

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Variant<'_>>),
        action_id: &str,
        details: &HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;

    fn cancel_check_authorization(&self, cancellation_id: &str) -> zbus::Result<()>;
}

fn subject(caller: &str) -> (&'static str, HashMap<&'static str, Variant<'_>>) {
    ("system-bus-name", HashMap::from([("name", Variant::from(caller))]))
}

/// Refuses a caller polkit would not even ask for, one outside the active session among them.
/// Nothing is opened for it.
pub async fn may_ask(bus: &Connection, caller: &str) -> Result<(), Refusal> {
    let authority = AuthorityProxy::new(bus).await?;
    let (allowed, challenge, _) =
        authority.check_authorization(&subject(caller), ACTION, &HashMap::new(), DO_NOT_ASK, "").await?;
    if allowed || challenge {
        return Ok(());
    }
    Err(Refusal::NobodyToAsk("a USB device is given only in the active graphical session".to_owned()))
}

/// Asks for `caller`, a unique name of the bus, which the bus itself vouches for. Returns once the
/// password window is closed, or `left` is done: the window goes away then.
pub async fn ask(bus: &Connection, caller: &str, device: &Device, left: impl Future<Output = ()>) -> Result<(), Refusal> {
    let authority = AuthorityProxy::new(bus).await?;
    let id = format!("{:04x}:{:04x}", device.vendor, device.product);
    let port = device.port.to_string();
    let name = if device.name.is_empty() { &id } else { &device.name };
    // The policy's message names the device by `device` and `id`.
    let details = HashMap::from([("device", name.as_str()), ("id", id.as_str()), ("port", port.as_str())]);
    let subject = subject(caller);
    // One question of a caller at a time, so its name tells the question.
    let check = authority.check_authorization(&subject, ACTION, &details, ASK, caller);
    let (allowed, challenge, _) = tokio::select! {
        answer = check => answer?,
        () = left => {
            if let Err(error) = authority.cancel_check_authorization(caller).await {
                tracing::warn!("the password window of {caller} stays: {error}");
            }
            return Err(Refusal::Denied("whoever asked for the device is gone".to_owned()));
        }
    };
    if allowed {
        Ok(())
    } else if challenge {
        // It wanted to ask and found no agent, the program that shows the password window.
        Err(Refusal::NobodyToAsk("there is no program in the session to ask for the password".to_owned()))
    } else {
        Err(Refusal::Denied("the device was not allowed: no password was given, or a wrong one".to_owned()))
    }
}
