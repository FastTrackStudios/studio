//! What the relay knows, and every rule it keeps, with no socket, thread or
//! clock: which devices each user has, which connection registered each one
//! last, who is online, which requests wait for an answer. The time is a
//! parameter (`now`, seconds since 1970), so a test moves it by hand
//! (`relay/tests.rs`). The relay's sockets ([`super`]) are a thin skin on it.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::{Access, Device, fault, gate};

/// One user's device as the relay holds it: `Tx` reaches its connection,
/// `W` is what waits for one request's answer.
struct Entry<Tx, W> {
    device: Device,
    tx: Option<Tx>,
    pending: HashMap<u64, W>,
    /// Which connection registered it last.
    session: u64,
}

/// Every user's devices.
pub(crate) struct Table<Tx, W> {
    users: HashMap<String, HashMap<String, Entry<Tx, W>>>,
    /// Numbers sessions and requests alike, from 1.
    next: u64,
}

impl<Tx, W> Default for Table<Tx, W> {
    fn default() -> Self {
        Table {
            users: HashMap::new(),
            next: 1,
        }
    }
}

/// What a frame from a device's connection did.
pub(crate) enum Heard<W> {
    /// The device linked again on another connection: this one ends.
    Superseded,
    /// Noted (what it shows, or nothing the relay keeps).
    Noted,
    /// The answer to a request: hand `frame` to its waiter.
    Answer(W),
}

/// Why a device can't link.
pub(crate) const ACCESS_OFF: &str = "a device whose access is off doesn't link";

impl<Tx, W> Table<Tx, W> {
    fn number(&mut self) -> u64 {
        let n = self.next;
        self.next += 1;
        n
    }

    fn entry(&mut self, user: &str, id: &str) -> Option<&mut Entry<Tx, W>> {
        self.users.get_mut(user).and_then(|devices| devices.get_mut(id))
    }

    /// `device` of `user` links on a new connection reached through `tx`:
    /// online from `now`. The same device linking again replaces its old
    /// link, whose waiting requests end. Returns the connection's session.
    ///
    /// # Errors
    /// [`ACCESS_OFF`] when its owner turned agents off.
    pub(crate) fn register(&mut self, user: &str, mut device: Device, tx: Tx, now: u64) -> Result<u64, &'static str> {
        if device.access == Access::Off {
            return Err(ACCESS_OFF);
        }
        let session = self.number();
        device.online = true;
        device.seen = now;
        let id = device.id.clone();
        self.users.entry(user.to_owned()).or_default().insert(
            id,
            Entry {
                device,
                tx: Some(tx),
                pending: HashMap::new(),
                session,
            },
        );
        Ok(session)
    }

    /// A frame from device `id`'s connection `session`, at `now`.
    pub(crate) fn heard(&mut self, user: &str, id: &str, session: u64, frame: &Value, now: u64) -> Heard<W> {
        let Some(entry) = self.entry(user, id).filter(|entry| entry.session == session) else {
            return Heard::Superseded;
        };
        entry.device.seen = now;
        if let Some(open) = frame.get("open") {
            entry.device.open = open.clone();
            return Heard::Noted;
        }
        match frame["id"].as_u64().and_then(|n| entry.pending.remove(&n)) {
            Some(waiter) => Heard::Answer(waiter),
            None => Heard::Noted,
        }
    }

    /// Device `id`'s connection `session` closed at `now`: offline, unless it
    /// has linked again since. Its waiting requests end.
    pub(crate) fn gone(&mut self, user: &str, id: &str, session: u64, now: u64) {
        if let Some(entry) = self.entry(user, id).filter(|entry| entry.session == session) {
            entry.tx = None;
            entry.device.online = false;
            entry.device.seen = now;
            entry.pending.clear();
        }
    }

    /// `user`'s devices, online first then by name; one offline longer than
    /// `keep` seconds is forgotten.
    pub(crate) fn list(&mut self, user: &str, keep: u64, now: u64) -> Vec<Device> {
        let devices = self.users.entry(user.to_owned()).or_default();
        devices.retain(|_, entry| entry.device.online || now.saturating_sub(entry.device.seen) < keep);
        let mut listed: Vec<Device> = devices.values().map(|entry| entry.device.clone()).collect();
        listed.sort_by(|a, b| b.online.cmp(&a.online).then(a.name.cmp(&b.name)));
        listed
    }

    /// Send `request` (an op of `effect`, called `what`) to `user`'s device
    /// `to` through `deliver`, `waiter` waiting for its answer. Returns the
    /// request's number, for [`forget`](Self::forget) if no answer comes.
    ///
    /// # Errors
    /// The fault to answer: no such device of this user's (another user's
    /// looks the same), not allowed by its access, offline, or gone as it
    /// was sent.
    pub(crate) fn send(
        &mut self,
        request: Outgoing<'_>,
        waiter: W,
        now: u64,
        deliver: impl FnOnce(&Tx, String) -> bool,
    ) -> Result<u64, Value> {
        let n = self.number();
        let Some(entry) = self.entry(request.user, request.to) else {
            return Err(fault("not_found", format!("no device {} (studio.devices lists them)", request.to)));
        };
        if let Some(refused) = gate(entry.device.access, request.effect, request.what) {
            return Err(refused);
        }
        let Some(tx) = entry.tx.as_ref() else {
            let mut offline = fault(
                "unavailable",
                format!(
                    "{} is offline (last heard from {} s ago)",
                    entry.device.name,
                    now.saturating_sub(entry.device.seen)
                ),
            );
            offline["retry"] = json!({ "when": "later", "after_ms": 5000 });
            return Err(offline);
        };
        let mut sent = request.request.clone();
        sent["id"] = json!(n);
        if !deliver(tx, sent.to_string()) {
            return Err(fault("unavailable", format!("{} went offline", entry.device.name)));
        }
        entry.pending.insert(n, waiter);
        Ok(n)
    }

    /// Request `n` to `user`'s device `to` will never be answered: stop
    /// waiting for it.
    pub(crate) fn forget(&mut self, user: &str, to: &str, n: u64) {
        if let Some(entry) = self.entry(user, to) {
            entry.pending.remove(&n);
        }
    }
}

/// A request an agent of `user` sends to device `to`.
pub(crate) struct Outgoing<'a> {
    pub user: &'a str,
    pub to: &'a str,
    pub request: &'a Value,
    /// `reads`, `changes` or `destroys`.
    pub effect: &'a str,
    /// The op's name, for a refusal.
    pub what: &'a str,
}
