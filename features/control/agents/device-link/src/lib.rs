//! A running app as a **device** an agent elsewhere can reach
//! (docs/mcp/devices.md): an iPhone, a browser tab or another desktop
//! can't run an MCP server, but each can dial out to a **relay** and answer
//! the same requests its local control socket answers (`agent-socket`'s
//! `run`, `windows`, `look`), plus whole MCP ops (`ops`, `op`, `group`).
//!
//! This module is the wire, and builds anywhere (a web page links it):
//! [`Device`] (who it is and what it allows), [`Access`], the frames, and
//! [`gate`] (what a device's consent lets through). The rest is native:
//! - [`link`] (feature `native`): a device's side, dialling a relay and
//!   answering through a function (a desktop: its own surface);
//! - [`client`] (feature `native`): an agent's side, the relay's devices
//!   listed and one reached as an `architect_surface::Surface`;
//! - [`relay`] (feature `relay`): the relay, routing an agent's request to a
//!   device of the **same user** only, with an audit line for each.
//!
//! **Frames** (WebSocket text, JSON; the token in the first frame, never a
//! URL):
//!
//! ```text
//! device → {"device": {"token", "id", "name", "platform", "app", "version", "access", "open"}}
//!        ← {"registered": {"id", "user"}} | {"refused": "…"}
//!        ← {"id": n, <request>}            → {"id": n, "ok": …} | {"id": n, "fault": {…}}
//!        → {"open": {…}}                   (what it shows, whenever that changes)
//! agent  → {"agent": {"token", "name"}}
//!        ← {"welcome": {"user"}} | {"refused": "…"}
//!        → {"id": n, "devices": {}}        ← {"id": n, "ok": [Device…]}
//!        → {"id": n, "to": "<device>", "request": {…}}   ← the device's answer, under the agent's id
//! ```
//!
//! A request is one of `{"ops": {}}`, `{"op": {"name", "args", "effect"}}`,
//! `{"group": {"begin": label} | {"end": label, "keep": bool}}`, or the
//! local socket's `run` / `windows` / `look`.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(feature = "native")]
pub mod client;
#[cfg(feature = "native")]
pub mod link;
#[cfg(feature = "native")]
pub mod queued;
#[cfg(feature = "relay")]
pub mod relay;

/// The wire's version, sent nowhere yet: a device or agent of another
/// version is told by the relay's refusal of a frame it can't read.
pub const PROTOCOL: u32 = 1;

/// The largest frame either side takes: 8 MiB. A desktop Ignition's answer
/// (its whole surface of actions) passed 1 MiB, and a frame over the limit
/// ends the link, so the relay dropped the device right after it linked.
pub const MAX_FRAME: usize = 8 << 20;

/// What a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Desktop,
    Web,
    Ios,
    Android,
}

impl Platform {
    pub fn name(self) -> &'static str {
        match self {
            Platform::Desktop => "desktop",
            Platform::Web => "web",
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }
}

/// What a device lets an agent do: its owner's consent, set on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// It never links (the default).
    #[default]
    Off,
    /// Reads only.
    Read,
    /// Reads and changes; never what destroys (a person at the device
    /// confirms those).
    Control,
}

impl Access {
    /// By its name (`off`, `read`, `control`), any case.
    pub fn named(name: &str) -> Option<Access> {
        match name.trim().to_ascii_lowercase().as_str() {
            "off" | "" => Some(Access::Off),
            "read" => Some(Access::Read),
            "control" => Some(Access::Control),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Access::Off => "off",
            Access::Read => "read",
            Access::Control => "control",
        }
    }

    /// Whether an op of `effect` (`reads`, `changes`, `destroys`) may run.
    pub fn allows(self, effect: &str) -> bool {
        match self {
            Access::Off => false,
            Access::Read => effect == "reads",
            Access::Control => effect != "destroys",
        }
    }
}

/// A device, as it says who it is and as the relay lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// Stable for the instance (a web tab's per tab, a desktop's per app
    /// and machine); unique among one user's devices.
    pub id: String,
    /// What a person calls it: "Ignition on stage-mac", "Chrome tab".
    pub name: String,
    pub platform: Platform,
    /// Which app of the family: `Ignition`, `Session`, `Signal`, `Studio`.
    pub app: String,
    #[serde(default)]
    pub version: String,
    pub access: Access,
    /// What it shows: the setlist, the song, whether it's playing.
    #[serde(default)]
    pub open: Value,
    /// Linked now (the relay's to say).
    #[serde(default)]
    pub online: bool,
    /// Seconds since 1970 it was last heard from (the relay's to say).
    #[serde(default)]
    pub seen: u64,
}

/// A device's first frame: its token beside who it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Register {
    pub token: String,
    #[serde(flatten)]
    pub device: Device,
}

/// The first frame a device sends.
pub fn register_frame(token: &str, device: &Device) -> Value {
    let mut frame = serde_json::to_value(device).unwrap_or(Value::Null);
    frame["token"] = json!(token);
    json!({ "device": frame })
}

/// A fault as the wire carries it: an `architect_surface::Fault`'s JSON.
pub fn fault(class: &str, message: impl Into<String>) -> Value {
    json!({ "class": class, "message": message.into() })
}

/// A reply to request `id`: answered, or the fault.
pub fn reply(id: &Value, answer: Result<Value, Value>) -> Value {
    match answer {
        Ok(ok) => json!({ "id": id, "ok": ok }),
        Err(fault) => json!({ "id": id, "fault": fault }),
    }
}

/// The effect a request says it has: an op's `effect`; `ops` and
/// `windows` and `look` read; a group and an action `run` change (the
/// device knows better, and checks again). A look that presses changes, and
/// so does one with anything else in the same request: the app may do that.
pub fn effect_of(request: &Value) -> &str {
    if let Some(op) = request.get("op") {
        return op["effect"].as_str().unwrap_or("changes");
    }
    let has = |kind: &str| request.get(kind).is_some();
    let is_pressing = request["look"]["press"]
        .as_array()
        .map_or_else(|| !request["look"]["press"].is_null(), |press| !press.is_empty());
    if (has("ops") || has("windows") || has("look")) && !is_pressing && !has("run") && !has("point") && !has("group") {
        return "reads";
    }
    "changes"
}

/// What `access` makes of `request` whose effect is `effect`: let through
/// (`None`), or the fault to answer.
pub fn gate(access: Access, effect: &str, name: &str) -> Option<Value> {
    if access.allows(effect) {
        return None;
    }
    let why = match (access, effect) {
        (Access::Off, _) => "this device doesn't let agents in (its owner turned it off)".to_owned(),
        (Access::Read, _) => format!("{name} {effect}, and this device lets agents read only (its owner's setting)"),
        (_, _) => format!("{name} destroys: a person at the device has to do it"),
    };
    Some(fault("not_allowed", why))
}

/// Refused unless `path` is readable by its owner alone (Unix): a token's file.
#[cfg(not(target_arch = "wasm32"))]
pub fn private_file(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(|why| format!("{}: {why}", path.display()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(format!("{} is open to others: make it 0600", path.display()));
        }
    }
    Ok(())
}

/// Seconds since 1970, now.
#[cfg(not(target_arch = "wasm32"))]
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests;
