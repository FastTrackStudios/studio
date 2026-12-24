//! Signal's window as a device of its owner's (docs/mcp/devices.md): the
//! iPad's Signal reached by an agent on the stage computer, with no
//! internet. The link and the hub are `device-link`'s; what's here is only
//! which requests the window answers: `signal_live.*` (the same actions its
//! control socket runs), each through [`Agents`] (answered on the window's
//! tick), each checked against the access its owner gave on the device.

use std::sync::Arc;

use device_link::link::{Answer, Linked, Open};
use device_link::{Access, Device, Platform, fault, gate};
use serde_json::{Value, json};

use crate::Agents;

/// The port the stage computer's hub listens on unless told another.
pub const HUB_PORT: u16 = 4719;

/// Where the window links to, and who it says it is.
pub struct Linking {
    /// The hub (`ws://<stage computer>:4719`).
    pub relay: String,
    /// The pass the hub lets in (the show's).
    pub pass: String,
    /// What an agent may do here: the owner's choice on this device.
    pub access: Access,
    /// What agents see it as ("Signal on Cody's iPad").
    pub name: String,
}

/// `relay` given as a host (`stage.local`), a host and port, or a URL.
#[must_use]
pub fn relay_url(relay: &str) -> String {
    let relay = relay.trim();
    if relay.contains("://") {
        relay.to_owned()
    } else if relay.contains(':') {
        format!("ws://{relay}")
    } else {
        format!("ws://{relay}:{HUB_PORT}")
    }
}

/// The window linked as `linking` says, until what's given back is dropped.
///
/// # Errors
/// Access off (nothing links), or the link's thread wouldn't start.
pub fn link(agents: Agents, linking: Linking) -> Result<Linked, String> {
    if linking.access == Access::Off {
        return Err("agents are off on this device".to_owned());
    }
    let device = Device {
        id: device_id(&linking.name),
        name: linking.name.clone(),
        platform: if cfg!(target_os = "ios") {
            Platform::Ios
        } else {
            Platform::Desktop
        },
        app: "Signal".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        access: linking.access,
        open: Value::Null,
        online: false,
        seen: 0,
    };
    tracing::info!(relay = %linking.relay, id = %device.id, access = linking.access.name(), "signal: agents reach this window through the hub");
    let open: Open = Arc::new(|| json!({ "app": "Signal" }));
    device_link::link::spawn(
        relay_url(&linking.relay),
        linking.pass,
        device,
        answer(agents, linking.access),
        open,
    )
}

/// A device's id from its name: the same every start, so an agent's choice
/// survives the iPad's app being reopened.
fn device_id(name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    format!("signal-{slug}")
}

/// The requests the window answers: `ops` (its `signal_live.*` actions,
/// those `access` allows), `op` and `run` (one of them, done by the window).
#[must_use]
pub fn answer(agents: Agents, access: Access) -> Answer {
    Arc::new(move |request: &Value| {
        if request.get("ops").is_some() {
            return Ok(json!(ops(access)));
        }
        let (name, args) = match (request.get("op"), request.get("run")) {
            (Some(op), _) => (op["name"].as_str().unwrap_or_default().to_owned(), op["args"].clone()),
            (None, Some(run)) => (run["action"].as_str().unwrap_or_default().to_owned(), run.clone()),
            (None, None) => return Err(fault("not_served", "Signal's window answers ops, op and run (signal_live.*)")),
        };
        let mut call = if args.is_object() { args } else { json!({}) };
        call["action"] = json!(name);
        let action = serde_json::from_value::<action_call::Value>(call)
            .map_err(|why| why.to_string())
            .and_then(|call| actions::Action::from_value(call).map_err(|why| why.to_string()))
            .map_err(|why| fault("bad_call", format!("{name}: {why}")))?;
        if let Some(refused) = gate(access, effect_name(action.effect()), &name) {
            return Err(refused);
        }
        match action {
            actions::Action::SignalLive(live) => agents.ask(live).map_err(|why| fault("refused", why.to_string())),
            _ => Err(fault(
                "not_served",
                format!("{name} isn't Signal's window's (it runs signal_live.*)"),
            )),
        }
    })
}

fn effect_name(effect: actions::Effect) -> &'static str {
    match effect {
        actions::Effect::Reads => "reads",
        actions::Effect::Changes => "changes",
        actions::Effect::Destroys => "destroys",
    }
}

/// The window's actions an agent with `access` may run, as ops.
fn ops(access: Access) -> Vec<Value> {
    actions::CATALOG
        .iter()
        .filter(|entry| entry.name.to_string().starts_with("signal_live."))
        .filter(|entry| access.allows(effect_name(entry.effect)))
        .map(|entry| json!({ "name": entry.name.to_string(), "effect": effect_name(entry.effect), "description": format!("Signal's window: {}", entry.name), "input": { "type": "object" } }))
        .collect()
}

/// The hub on this computer (the stage computer's Signal, `--hub`): the
/// owner's devices on this network link to it behind `pass`, and
/// `signal mcp --relay ws://127.0.0.1:4719` reaches them. Dropped, it stops.
///
/// # Errors
/// No pass, or the port won't open.
#[cfg(not(target_os = "ios"))]
pub fn hub(listen: &str, pass: &str) -> Result<device_link::relay::Running, String> {
    let running = device_link::relay::hub(listen, pass)?;
    tracing::info!(addr = %running.addr, "signal: the hub for the owner's devices");
    Ok(running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_is_a_host_a_host_and_port_or_a_url() {
        assert_eq!(relay_url("voyager.local"), "ws://voyager.local:4719");
        assert_eq!(relay_url(" 10.0.0.2:5000 "), "ws://10.0.0.2:5000");
        assert_eq!(relay_url("wss://devices.example/devices"), "wss://devices.example/devices");
        assert_eq!(device_id("Signal on the iPad!"), "signal-signal-on-the-ipad");
    }

    #[test]
    fn read_access_lists_and_runs_reads_only_and_nothing_else_is_served() {
        let (agents, _window) = Agents::new();
        let answer = answer(agents, Access::Read);
        let listed = answer(&json!({ "ops": {} })).expect("listed");
        let names: Vec<&str> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|op| op["name"].as_str())
            .collect();
        assert!(names.contains(&"signal_live.get_state"), "{names:?}");
        assert!(
            !names.contains(&"signal_live.play_patch"),
            "a change isn't offered to read access: {names:?}"
        );
        let refused = answer(&json!({ "op": { "name": "signal_live.play_patch", "args": { "patch": "Lead" } } })).expect_err("read only");
        assert_eq!(refused["class"], "not_allowed");
        let refused = answer(&json!({ "op": { "name": "transport.play", "args": {} } })).expect_err("not the window's");
        assert_eq!(refused["class"], "not_allowed", "a change is refused before it's asked whose it is");
        let refused = answer(&json!({ "windows": {} })).expect_err("not served");
        assert_eq!(refused["class"], "not_served");
    }
}
