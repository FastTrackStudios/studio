//! A device's side, natively (a desktop app beside its control socket;
//! iOS in the foreground, designed): dial the relay, register, answer each
//! request, say what's open when it changes, and dial again with backoff
//! when the relay goes away.
//!
//! [`surface_answer`] answers the requests a surface can (`ops`, `op`,
//! `group`), with the device's consent checked against each op's real
//! effect; anything else (`run`, `windows`, `look`) goes to a fallback
//! (the app's control socket).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use architect_surface::{Fault, Surface};
use serde_json::{Value, json};
use tungstenite::Message;

use crate::client::{dial, next_heard, set_timeout};
use crate::{Access, Device, fault, gate, register_frame, reply};

/// What answers a request (without its `id`).
pub type Answer = Arc<dyn Fn(&Value) -> Result<Value, Value> + Send + Sync>;

/// What the device shows now (sent when it changes).
pub type Open = Arc<dyn Fn() -> Value + Send + Sync>;

/// How often what's open is looked at.
pub const OPEN_EVERY: Duration = Duration::from_secs(2);
/// How often the relay is asked whether it's there, and how long it may say
/// nothing: a network that went without a word (a phone out of range) closes
/// no connection.
const PING_EVERY: Duration = Duration::from_secs(5);
const GONE_AFTER: Duration = Duration::from_secs(20);

/// A fault's JSON.
pub fn fault_json(fault: &Fault) -> Value {
    serde_json::to_value(fault).unwrap_or_else(|_| crate::fault("failed", fault.message.clone()))
}

/// The requests `surface` answers, with `access` checked against each
/// op's own effect; the rest to `otherwise`.
pub fn surface_answer(surface: Arc<dyn Surface>, access: Access, otherwise: Option<Answer>) -> Answer {
    Arc::new(move |request: &Value| {
        if request.get("ops").is_some() {
            let ops: Vec<Value> = surface
                .ops()
                .iter()
                .filter(|op| access.allows(&effect_name(op)))
                .map(|op| serde_json::to_value(op).unwrap_or(Value::Null))
                .collect();
            return Ok(json!(ops));
        }
        if let Some(op) = request.get("op") {
            let name = op["name"].as_str().unwrap_or_default();
            let found = surface.op(name).map_err(|fault| fault_json(&fault))?;
            if let Some(refused) = gate(access, &effect_name(found), &found.name) {
                return Err(refused);
            }
            let name = found.name.clone();
            return surface.call(&name, op["args"].clone()).map_err(|fault| fault_json(&fault));
        }
        if let Some(group) = request.get("group") {
            if let Some(refused) = gate(access, "changes", "an undo step") {
                return Err(refused);
            }
            return match (group["begin"].as_str(), group["end"].as_str()) {
                (Some(label), _) => surface.begin_group(label).map(|()| Value::Null).map_err(|fault| fault_json(&fault)),
                (_, Some(label)) => surface
                    .end_group(label, group["keep"].as_bool().unwrap_or(true))
                    .map(|()| Value::Null)
                    .map_err(|fault| fault_json(&fault)),
                _ => Err(fault("bad_call", "a group is {begin: label} or {end: label, keep}")),
            };
        }
        match &otherwise {
            Some(otherwise) => {
                if let Some(refused) = gate(access, crate::effect_of(request), "this request") {
                    return Err(refused);
                }
                otherwise(request)
            }
            None => Err(fault("not_served", "this device answers ops, op and group")),
        }
    })
}

fn effect_name(op: &architect_surface::Op) -> String {
    serde_json::to_value(op.effect)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "changes".into())
}

/// Linked to a relay: what [`run`] tells its caller as it goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Registered { user: String },
    Lost(String),
}

/// Keep `device` linked to the relay at `url` until `stop`: register,
/// answer, send what's open, and dial again (1 s doubling to 30 s) when
/// the link drops. `told` hears each registration and loss.
pub fn run(url: &str, token: &str, device: Device, answer: Answer, open: Open, stop: Arc<AtomicBool>, told: impl Fn(Event)) {
    let mut wait = Duration::from_secs(1);
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let linked = once(url, token, &device, &answer, &open, &stop, &told);
        if linked.is_ok() || began.elapsed() > GONE_AFTER {
            wait = Duration::from_secs(1);
        }
        if let Err(why) = linked {
            told(Event::Lost(why));
        }
        let until = Instant::now() + wait;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}

fn once(
    url: &str,
    token: &str,
    device: &Device,
    answer: &Answer,
    open: &Open,
    stop: &AtomicBool,
    told: &impl Fn(Event),
) -> Result<(), String> {
    let mut device = device.clone();
    device.open = open();
    let (mut socket, registered) = dial(url, &register_frame(token, &device), Duration::from_secs(10))?;
    told(Event::Registered {
        user: registered["registered"]["user"].as_str().unwrap_or_default().to_owned(),
    });
    set_timeout(&socket, Some(OPEN_EVERY));
    let mut shown = device.open.clone();
    let (mut heard, mut pinged) = (Instant::now(), Instant::now());
    while !stop.load(Ordering::Relaxed) {
        let next = next_heard(&mut socket, &mut || heard = Instant::now())?;
        if heard.elapsed() > GONE_AFTER {
            return Err("the relay isn't heard any more".into());
        }
        if pinged.elapsed() > PING_EVERY {
            pinged = Instant::now();
            socket.send(Message::Ping(Vec::new().into())).map_err(|why| why.to_string())?;
        }
        if let Some(request) = next {
            let id = request["id"].clone();
            let answered = reply(&id, answer(&request));
            socket.send(Message::text(answered.to_string())).map_err(|why| why.to_string())?;
            // Nothing was read while it was answered.
            heard = Instant::now();
        }
        let now = open();
        if now != shown {
            socket
                .send(Message::text(json!({ "open": now }).to_string()))
                .map_err(|why| why.to_string())?;
            shown = now;
        }
    }
    let _ = socket.close(None);
    Ok(())
}

/// A device kept linked on a thread of its own ([`spawn`]); dropped, it
/// stops (the thread ends on its next look, within [`OPEN_EVERY`]).
pub struct Linked {
    stop: Arc<AtomicBool>,
    state: Arc<std::sync::Mutex<Option<Event>>>,
}

impl Linked {
    /// What the link last told: registered, or lost and why (none yet).
    #[must_use]
    pub fn last(&self) -> Option<Event> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// [`run`] on a thread of its own: an app linking itself while it runs
/// (the iPad's Signal, a desktop's own setting), not a command that waits.
///
/// # Errors
/// When the thread can't be started.
pub fn spawn(url: String, token: String, device: Device, answer: Answer, open: Open) -> Result<Linked, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(std::sync::Mutex::new(None));
    let (stopped, told) = (stop.clone(), state.clone());
    std::thread::Builder::new()
        .name("device link".into())
        .spawn(move || {
            run(&url, &token, device, answer, open, stopped, |event| {
                *told.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(event);
            });
        })
        .map_err(|why| why.to_string())?;
    Ok(Linked { stop, state })
}
