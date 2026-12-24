// SPDX-License-Identifier: GPL-3.0-only

//! Whether packets pass the network cards of a running machine, for the network's light under its
//! screen (`DeviceActivity`). QEMU counts no packets, so there are two ways to tell:
//!
//! - virtio: the index up to which QEMU has used the card's rings, `used-idx` of
//!   `x-query-virtio-queue-status`, moves with every packet;
//! - any other card: a `filter-mirror` on its backend writes a copy of every packet into a
//!   character device of one byte, `ringbuf`, and a byte in it is a packet since the last look.
//!   The registers of the card would tell too, but reading them is not safe: the guest may move
//!   them, and what is at their old address then may change by being read.
//!
//! The filter copies every packet, which a card at a gigabit pays with a tenth of a processor, so it
//! is there only while somebody looks, and under dense traffic on only for a moment of each look.

use std::sync::Arc;
use std::time::Duration;

use qvirt_lib::hardware::{Board, Nic};
use qvirt_lib::network::Mode;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::machine::Machine;
use crate::qemu;
use crate::qmp::Qmp;

/// How long the filters stay after the last look: a front end looks several times a second.
const WATCH: Duration = Duration::from_secs(2);
/// How long a look waits for one more packet: where one comes, the traffic is dense, and a filter that
/// is on for this long at each look sees it.
const SAMPLE: Duration = Duration::from_millis(5);
/// The queues of a virtio card: what it received and what it sent.
const QUEUES: [u16; 2] = [0, 1];

/// The network cards of a machine with a QEMU, and what passed them.
#[derive(Default)]
pub struct Traffic(Mutex<Option<Watch>>);

struct Watch {
    has_cards: bool,
    /// QEMU's paths of the virtio cards.
    virtio: Vec<String>,
    mirrored: Vec<Mirrored>,
    /// The filters of the other cards are on them, as far as QEMU took them.
    filters: bool,
    looked: Instant,
    /// The looks that found a packet of the other cards.
    passed: u64,
}

/// A card that is not virtio.
struct Mirrored {
    /// Its place in the machine.
    index: usize,
    /// Its traffic is dense: the filter is off until the next look.
    resting: bool,
}

impl Traffic {
    /// A number that moves when a packet passed a card since the look before, whoever looked;
    /// `None` for a machine without a card. A card QEMU says nothing of does not move it.
    ///
    /// # Errors
    ///
    /// The one of `machine`, which reads the machine and is called on the first look only: its
    /// cards stay the same as long as its QEMU runs.
    pub async fn look<E>(self: &Arc<Self>, qmp: &Arc<Qmp>, machine: impl FnOnce() -> Result<Machine, E>) -> Result<Option<u64>, E> {
        let mut held = self.0.lock().await;
        if held.is_none() {
            let (virtio, mirrored) = cards(&machine()?);
            let virtio = if virtio.is_empty() { None } else { Some(virtio_paths(qmp).await) };
            let mirrored: Vec<_> = mirrored.into_iter().map(|index| Mirrored { index, resting: false }).collect();
            *held = Some(Watch {
                has_cards: virtio.is_some() || !mirrored.is_empty(),
                virtio: virtio.unwrap_or_default(),
                mirrored,
                filters: false,
                looked: Instant::now(),
                passed: 0,
            });
        }
        let Some(watch) = held.as_mut().filter(|watch| watch.has_cards) else {
            return Ok(None);
        };
        watch.looked = Instant::now();
        if !watch.filters && !watch.mirrored.is_empty() {
            for card in &mut watch.mirrored {
                card.resting = false;
                if let Err(error) = mirror(qmp, card.index).await {
                    tracing::warn!("the light of network card {} stays off: {error}", card.index + 1);
                }
            }
            watch.filters = true;
            tokio::spawn(self.clone().unwatch(qmp.clone()));
        }
        watch.passed += passed(qmp, &mut watch.mirrored).await;
        let mut mark = watch.passed;
        for path in &watch.virtio {
            for queue in QUEUES {
                mark += used(qmp, path, queue).await;
            }
        }
        Ok(Some(mark))
    }

    /// Takes the filters away once nobody has looked for [`WATCH`].
    async fn unwatch(self: Arc<Self>, qmp: Arc<Qmp>) {
        let mut rest = WATCH;
        loop {
            tokio::time::sleep(rest).await;
            let mut held = self.0.lock().await;
            let Some(watch) = held.as_mut() else {
                return;
            };
            rest = WATCH.saturating_sub(watch.looked.elapsed());
            if !rest.is_zero() {
                continue;
            }
            for card in &watch.mirrored {
                if let Err(error) = unmirror(&qmp, card.index).await {
                    // The usual end: the machine stopped with its screen open.
                    tracing::debug!("the filter of network card {} stays: {error}", card.index + 1);
                }
            }
            watch.filters = false;
            return;
        }
    }
}

/// Takes away the filters a daemon before this one left in a machine's QEMU.
pub async fn clear(qmp: &Qmp, machine: &Machine) {
    for card in cards(machine).1 {
        if unmirror(qmp, card).await.is_ok() {
            tracing::debug!("a filter of network card {} was left, taken away", card + 1);
        }
    }
}

/// The machine's cards by the way their packets are told: the virtio ones and the others.
fn cards(machine: &Machine) -> (Vec<usize>, Vec<usize>) {
    machine
        .networks
        .iter()
        .enumerate()
        .filter(|(_, card)| card.mode != Mode::None)
        .map(|(index, _)| index)
        // A board other than the generic one has its cards on USB, whatever the model says.
        .partition(|index| {
            machine.hardware.board == Board::Generic && machine.networks[*index].nic.unwrap_or(machine.hardware.nic) == Nic::Virtio
        })
}

/// QEMU's paths of its virtio cards; none from a QEMU that does not know the command, which has
/// no promise to stay.
async fn virtio_paths(qmp: &Qmp) -> Vec<String> {
    match qmp.execute("x-query-virtio", None).await {
        Ok(devices) => net_paths(&devices),
        Err(error) => {
            tracing::warn!("the light of the virtio network cards stays off: {error}");
            Vec::new()
        }
    }
}

fn net_paths(devices: &Value) -> Vec<String> {
    let text = |device: &Value, key: &str| device.get(key).and_then(Value::as_str).map(str::to_owned);
    devices
        .as_array()
        .into_iter()
        .flatten()
        .filter(|device| text(device, "name").as_deref() == Some("virtio-net"))
        .filter_map(|device| text(device, "path"))
        .collect()
}

/// How far QEMU has used a queue of a virtio card, modulo 2^16.
async fn used(qmp: &Qmp, path: &str, queue: u16) -> u64 {
    let status = qmp.execute("x-query-virtio-queue-status", Some(json!({ "path": path, "queue": queue }))).await;
    status.ok().and_then(|status| status.get("used-idx")?.as_u64()).unwrap_or(0)
}

/// The id of card `index`'s filter and of the character device it writes to.
fn mirror_id(index: usize) -> String {
    format!("traffic{index}")
}

/// Puts the filter on card `index`. What is left of one put on by halves goes first.
async fn mirror(qmp: &Qmp, index: usize) -> Result<(), String> {
    let _ = unmirror(qmp, index).await;
    let id = mirror_id(index);
    qmp.execute("chardev-add", Some(json!({ "id": id, "backend": { "type": "ringbuf", "data": { "size": 1 } } }))).await?;
    let filter = json!({ "qom-type": "filter-mirror", "id": id, "netdev": qemu::netdev_id(index), "outdev": id });
    qmp.execute("object-add", Some(filter)).await.map(drop)
}

async fn unmirror(qmp: &Qmp, index: usize) -> Result<(), String> {
    let id = json!({ "id": mirror_id(index) });
    let filter = qmp.execute("object-del", Some(id.clone())).await;
    let device = qmp.execute("chardev-remove", Some(id)).await;
    filter.and(device).map(drop)
}

/// How many of the cards a packet passed since the look before. A card whose packets come one upon
/// another has its filter turned off until the next look, which turns it on for [`SAMPLE`]; the first
/// look that catches nothing then leaves it on, for packets that come seldom.
async fn passed(qmp: &Qmp, cards: &mut [Mirrored]) -> u64 {
    let mut passed = 0;
    let mut sampled = Vec::new();
    for card in cards {
        if card.resting {
            if turn(qmp, card.index, true).await {
                sampled.push(card);
            }
        } else if caught(qmp, card.index).await {
            passed += 1;
            sampled.push(card);
        }
    }
    if !sampled.is_empty() {
        tokio::time::sleep(SAMPLE).await;
    }
    for card in sampled {
        let dense = caught(qmp, card.index).await;
        if card.resting && dense {
            passed += 1;
        }
        card.resting = dense && turn(qmp, card.index, false).await;
        if card.resting {
            // What passed before the filter was off is no packet of the next look.
            caught(qmp, card.index).await;
        }
    }
    passed
}

/// Turns the filter of card `index` on or off; false when QEMU did not.
async fn turn(qmp: &Qmp, index: usize, on: bool) -> bool {
    let path = format!("/objects/{}", mirror_id(index));
    let status = if on { "on" } else { "off" };
    qmp.execute("qom-set", Some(json!({ "path": path, "property": "status", "value": status }))).await.is_ok()
}

/// Whether the filter of card `index` caught a packet since the look before. The byte itself is
/// read in Base64, as it need not be a character.
async fn caught(qmp: &Qmp, index: usize) -> bool {
    let byte = qmp.execute("ringbuf-read", Some(json!({ "device": mirror_id(index), "size": 1, "format": "base64" }))).await;
    byte.is_ok_and(|byte| byte.as_str().is_some_and(|byte| !byte.is_empty()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use qvirt_lib::hardware::{Board, Nic};
    use qvirt_lib::network::{Mode, Network};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixListener;

    use super::{Traffic, WATCH, cards, net_paths};
    use crate::machine::Machine;
    use crate::machine::tests::machine;
    use crate::qmp::Qmp;

    fn with_cards(cards: &[(Mode, Option<Nic>)]) -> Machine {
        let networks = cards.iter().map(|(mode, nic)| Network { mode: *mode, nic: *nic, ..Network::default() }).collect();
        Machine { networks, ..machine(None) }
    }

    #[test]
    fn a_card_is_told_by_its_model() {
        let mut three = with_cards(&[(Mode::Nat, None), (Mode::None, None), (Mode::Internal, Some(Nic::E1000e))]);
        assert_eq!(cards(&three), (vec![0], vec![2]));
        three.hardware.nic = Nic::Rtl8139;
        assert_eq!(cards(&three), (vec![], vec![0, 2]));
        // A Raspberry Pi has its cards on USB.
        three.hardware = qvirt_lib::hardware::Hardware { board: Board::Raspi3b, nic: Nic::Virtio, ..three.hardware };
        assert_eq!(cards(&three), (vec![], vec![0, 2]));

        let devices = json!([
            {"name": "virtio-gpu", "path": "/machine/peripheral-anon/device[7]/virtio-backend"},
            {"name": "virtio-net", "path": "/machine/peripheral-anon/device[3]/virtio-backend"},
        ]);
        assert_eq!(net_paths(&devices), ["/machine/peripheral-anon/device[3]/virtio-backend"]);
        assert_eq!(net_paths(&json!({})), Vec::<String>::new());
    }

    /// What the QEMU of the test has: a used index of the virtio card, the byte the filter
    /// caught, the filter and its device.
    #[derive(Default)]
    struct Guest {
        used: u64,
        byte: bool,
        /// Packets come one upon another.
        dense: bool,
        /// The filter is turned off.
        off: bool,
        ids: Vec<&'static str>,
    }

    fn answer(guest: &mut Guest, command: &str, arguments: &Value) -> Value {
        let missing = json!({"error": {"class": "GenericError", "desc": "not found"}});
        let take = |guest: &mut Guest, id: &str| match guest.ids.iter().position(|each| *each == id) {
            Some(at) => {
                guest.ids.remove(at);
                json!({"return": {}})
            }
            None => missing.clone(),
        };
        match command {
            "x-query-virtio" => json!({"return": [{"name": "virtio-net", "path": "/card"}]}),
            "x-query-virtio-queue-status" => json!({"return": {"used-idx": if arguments["queue"] == 1 { guest.used } else { 7 }}}),
            "chardev-add" => {
                assert_eq!((&arguments["id"], &arguments["backend"]["data"]["size"]), (&json!("traffic1"), &json!(1)));
                guest.ids.push("device");
                json!({"return": {}})
            }
            "object-add" => {
                assert_eq!((&arguments["netdev"], &arguments["outdev"]), (&json!("net1"), &json!("traffic1")));
                guest.ids.push("filter");
                json!({"return": {}})
            }
            "object-del" => take(guest, "filter"),
            "chardev-remove" => take(guest, "device"),
            "ringbuf-read" => {
                let packet = std::mem::take(&mut guest.byte) || guest.dense && !guest.off;
                json!({"return": if packet { "AA==" } else { "" }})
            }
            "qom-set" => {
                assert_eq!((&arguments["path"], &arguments["property"]), (&json!("/objects/traffic1"), &json!("status")));
                guest.off = arguments["value"] == "off";
                // The last packet before the filter was off.
                guest.byte = guest.off;
                json!({"return": {}})
            }
            _ => json!({"return": {}}),
        }
    }

    #[tokio::test]
    async fn the_mark_moves_with_a_packet_and_the_filter_goes_when_nobody_looks() {
        let path = std::env::temp_dir().join(format!("qvirt-traffic-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("a socket");
        let guest = Arc::new(Mutex::new(Guest::default()));
        let qemu = guest.clone();
        tokio::spawn(async move {
            let (reader, mut writer) = listener.accept().await.expect("the daemon").0.into_split();
            writer.write_all(b"{\"QMP\": {}}\r\n").await.expect("the greeting");
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let asked: Value = serde_json::from_str(&line).expect("a command");
                let mut said = answer(&mut qemu.lock().expect("the guest"), asked["execute"].as_str().unwrap_or_default(), &asked["arguments"]);
                said["id"] = asked["id"].clone();
                writer.write_all(format!("{said}\r\n").as_bytes()).await.expect("the answer");
            }
        });
        let qmp = Qmp::connect(&path).await.expect("a monitor");
        std::fs::remove_file(&path).expect("the socket's name");
        let traffic = Arc::new(Traffic::default());
        let look = || async {
            let machine = || Ok::<_, String>(with_cards(&[(Mode::Nat, Some(Nic::Virtio)), (Mode::Nat, Some(Nic::E1000e))]));
            traffic.look(&qmp, machine).await.expect("a machine").expect("cards")
        };

        let first = look().await;
        assert_eq!(guest.lock().expect("the guest").ids, ["device", "filter"]);
        assert_eq!(look().await, first);
        guest.lock().expect("the guest").used += 1;
        let sent = look().await;
        assert_ne!(sent, first);
        guest.lock().expect("the guest").byte = true;
        let caught = look().await;
        assert_ne!(caught, sent);
        assert_eq!(look().await, caught);
        assert!(!guest.lock().expect("the guest").off);

        // Dense traffic moves it at every look, with the filter off in between; the end of it is
        // seen at once, and the filter is on again for the next packet.
        guest.lock().expect("the guest").dense = true;
        let mut before = caught;
        for _ in 0..3 {
            let now = look().await;
            assert_ne!(now, before);
            assert!(guest.lock().expect("the guest").off);
            before = now;
        }
        guest.lock().expect("the guest").dense = false;
        let caught = look().await;
        assert_eq!(caught, before);
        assert!(!guest.lock().expect("the guest").off);

        tokio::time::sleep(WATCH + WATCH / 4).await;
        assert_eq!(guest.lock().expect("the guest").ids, Vec::<&str>::new());
        // Somebody looks again: the filter is back, and the mark did not move meanwhile.
        assert_eq!(look().await, caught);
        assert_eq!(guest.lock().expect("the guest").ids.len(), 2);

        // A machine without a card has no light.
        let bare = Arc::new(Traffic::default());
        assert_eq!(bare.look(&qmp, || Ok::<_, String>(with_cards(&[(Mode::None, None)]))).await, Ok(None));
    }
}
