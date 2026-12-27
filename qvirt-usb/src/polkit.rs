// SPDX-License-Identifier: GPL-3.0-only

//! Asking polkit whether a caller may have a device, which asks the user for a password.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use qvirt_usb::Device;
use zbus::{Connection, Variant};

use crate::take::Refusal;

/// The action of `res/fun.wmde.QVirt.policy`.
pub const ACTION: &str = "fun.wmde.QVirt.usb";
/// `AllowUserInteraction`.
const ASK: u32 = 1;
/// polkit answers at once: yes, no, or that somebody has to be asked, the challenge.
const DO_NOT_ASK: u32 = 0;
/// Numbers the questions, for polkit to know them by. A caller's name would not do: polkit may
/// still have the question that was just taken back when the caller's next one comes.
static QUESTIONS: AtomicU64 = AtomicU64::new(1);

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

/// What the policy's message names and an administrator's rule may go by.
struct Details {
    device: String,
    id: String,
    port: String,
}

impl Details {
    fn of(device: &Device) -> Self {
        let id = format!("{:04x}:{:04x}", device.vendor, device.product);
        let name = if device.name.is_empty() { &id } else { &device.name };
        Self { device: name.clone(), port: device.port.to_string(), id }
    }

    fn map(&self) -> HashMap<&str, &str> {
        HashMap::from([("device", self.device.as_str()), ("id", self.id.as_str()), ("port", self.port.as_str())])
    }
}

/// Refuses a caller polkit would not even ask for: the policy asks everybody, so a rule of the
/// administrator forbids it. Nothing is opened for it.
pub async fn may_ask(bus: &Connection, caller: &str, device: &Device) -> Result<(), Refusal> {
    let authority = AuthorityProxy::new(bus).await?;
    let details = Details::of(device);
    let (allowed, challenge, _) =
        authority.check_authorization(&subject(caller), ACTION, &details.map(), DO_NOT_ASK, "").await?;
    if allowed || challenge {
        return Ok(());
    }
    Err(Refusal::NobodyToAsk("the administrator's rules do not let this user give the USB device to a machine".to_owned()))
}

/// Asks for `caller`, a unique name of the bus, which the bus itself vouches for. Returns once the
/// password window is closed, or `over` says why no answer is needed: the window goes away then.
pub async fn ask(bus: &Connection, caller: &str, device: &Device, over: impl Future<Output = Refusal>) -> Result<(), Refusal> {
    let authority = AuthorityProxy::new(bus).await?;
    let (subject, details) = (subject(caller), Details::of(device));
    let details = details.map();
    let question = QUESTIONS.fetch_add(1, Ordering::Relaxed).to_string();
    let check = authority.check_authorization(&subject, ACTION, &details, ASK, &question);
    let (allowed, challenge, _) = tokio::select! {
        answer = check => answer?,
        refusal = over => {
            if let Err(error) = authority.cancel_check_authorization(&question).await {
                tracing::warn!("polkit did not take back the question about {caller}: {error}");
            }
            return Err(refusal);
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
