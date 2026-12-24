use std::sync::Arc;

use architect_mcp::Session;
use architect_surface::{Class, Effect, Fault, Op, Surface};
use serde_json::{Value, json};

use crate::devices::{DEVICES, Device, Directory, Targeted, USE_DEVICE};
use crate::{IGNITION, server_as};

/// A device that answers every op with its own name, and serves only
/// `transport.*` and `lighting.setlist`.
struct Named {
    name: &'static str,
    ops: Vec<Op>,
}

impl Named {
    fn new(name: &'static str) -> Arc<Named> {
        let op = |name: &str, effect| Op::new(name, effect, "An op.", json!({ "type": "object" }));
        Arc::new(Named {
            name,
            ops: vec![
                op("transport.play", Effect::Changes),
                op("lighting.setlist", Effect::Reads),
                op("read.get_transport", Effect::Reads),
            ],
        })
    }
}

impl Surface for Named {
    fn ops(&self) -> &[Op] {
        &self.ops
    }
    fn call(&self, op: &str, _args: Value) -> Result<Value, Fault> {
        match op {
            "transport.play" | "lighting.setlist" => Ok(json!({ "on": self.name, "op": op })),
            _ => Err(Fault::new(Class::NotServed, format!("{} doesn't serve {op}", self.name))),
        }
    }
}

fn device(id: &str, name: &str, platform: &str, online: bool) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        platform: platform.into(),
        app: "Ignition".into(),
        open: json!({ "song": "Fire" }),
        online,
        access: "control".into(),
        local: platform == "desktop",
        seen: 0,
        via: (platform != "desktop").then(|| "ws://relay".to_owned()),
    }
}

struct Fake(Vec<Device>);

impl Directory for Fake {
    fn devices(&self) -> (Vec<Device>, Vec<String>) {
        (self.0.clone(), vec!["wss://down: refused".into()])
    }
    fn open(&self, device: &Device) -> Result<Arc<dyn Surface>, Fault> {
        Ok(match device.platform.as_str() {
            "web" => Named::new("the tab"),
            _ => Named::new("the other desktop"),
        })
    }
}

fn directory() -> Arc<dyn Directory> {
    Arc::new(Fake(vec![
        device("web-3f2a", "Chrome tab", "web", true),
        device("desk-1", "Ignition on stage-mac", "desktop", true),
        device("phone", "Ignition on an iPhone", "ios", false),
    ]))
}

fn targeted(local: bool) -> Targeted {
    let base = Named::new("the local app");
    let local: Option<Arc<dyn Surface>> = local.then(|| base.clone() as Arc<dyn Surface>);
    Targeted::new(&*base, local, directory())
}

#[test]
fn calls_go_to_the_local_app_until_a_device_is_chosen() -> Result<(), Fault> {
    let surface = targeted(true);
    assert_eq!(surface.call("transport.play", json!({}))?["on"], "the local app");
    let listed = surface.call(DEVICES, json!({}))?;
    assert_eq!(listed["current"], "local");
    assert_eq!(listed["devices"].as_array().map(Vec::len), Some(3));
    assert_eq!(
        listed["unreachable"][0], "wss://down: refused",
        "a relay it couldn't reach is said, not hidden"
    );
    let chosen = surface.call(USE_DEVICE, json!({ "device": "web" }))?;
    assert_eq!(chosen["device"], "web-3f2a");
    assert_eq!(surface.call("transport.play", json!({}))?["on"], "the tab");
    assert_eq!(surface.call("lighting.setlist", json!({}))?["on"], "the tab");
    assert_eq!(surface.call(DEVICES, json!({}))?["current"], "web-3f2a");
    surface.call(USE_DEVICE, json!({ "device": null }))?;
    assert_eq!(surface.call("transport.play", json!({}))?["on"], "the local app");
    Ok(())
}

#[test]
fn a_device_is_chosen_by_its_id_or_a_word_only_it_matches() -> Result<(), Fault> {
    let surface = targeted(true);
    assert_eq!(
        surface.call(USE_DEVICE, json!({ "device": "desk-1" }))?["name"],
        "Ignition on stage-mac"
    );
    assert_eq!(surface.call(USE_DEVICE, json!({ "device": "stage-mac" }))?["device"], "desk-1");
    assert_eq!(
        surface.call(USE_DEVICE, json!({ "device": "ios" }))?["device"],
        "phone",
        "an offline device can be chosen: its calls say so"
    );
    let many = surface.call(USE_DEVICE, json!({ "device": "ignition" })).unwrap_err();
    assert_eq!(many.class, Class::BadCall, "two online devices are Ignition: {}", many.message);
    assert_eq!(
        surface.call(USE_DEVICE, json!({ "device": "toaster" })).unwrap_err().class,
        Class::NotFound
    );
    Ok(())
}

#[test]
fn with_no_local_app_a_call_before_choosing_says_to_choose() -> Result<(), Fault> {
    let surface = targeted(false);
    let fault = surface.call("transport.play", json!({})).unwrap_err();
    assert_eq!(fault.class, Class::NotFound);
    assert!(fault.see.contains(&USE_DEVICE.to_owned()));
    surface.call(USE_DEVICE, json!({ "device": "web-3f2a" }))?;
    assert_eq!(
        surface.call("play", json!({}))?["on"],
        "the tab",
        "a short name resolves against the server's ops"
    );
    Ok(())
}

#[test]
fn what_a_device_does_not_serve_it_says_itself() -> Result<(), Fault> {
    let surface = targeted(true);
    surface.call(USE_DEVICE, json!({ "device": "web-3f2a" }))?;
    let fault = surface.call("read.get_transport", json!({})).unwrap_err();
    assert_eq!(fault.class, Class::NotServed);
    assert!(fault.message.contains("the tab"));
    Ok(())
}

#[test]
fn an_ignition_session_starts_with_the_device_tools() {
    let server = server_as(&IGNITION, Arc::new(targeted(true)), None);
    let mut session = Session::with_sets(IGNITION.default_sets.iter().copied());
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let names: Vec<&str> = reply[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(
        names.contains(&"studio_devices") && names.contains(&"studio_use_device"),
        "{names:?}"
    );
    let called = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "studio_use_device", "arguments": { "device": "web" } } }));
    assert_eq!(called[0]["result"]["isError"], json!(false), "{called:?}");
    let played = server.handle(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "lighting_setlist", "arguments": {} } }),
    );
    assert!(played[0]["result"].to_string().contains("the tab"), "{played:?}");
}

#[test]
fn a_server_without_devices_offers_no_device_tools() {
    let surface = Named::new("the local app");
    let server = server_as(&IGNITION, surface, None);
    let mut session = Session::with_sets(IGNITION.default_sets.iter().copied());
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    assert!(!reply[0]["result"]["tools"].to_string().contains("studio_devices"));
}

#[test]
fn an_op_only_the_chosen_device_serves_reaches_it() -> Result<(), Fault> {
    let surface = targeted(true);
    assert_eq!(
        surface.call("signal.play_patch", json!({})).expect_err("unknown here").class,
        Class::NotFound,
        "no device chosen: the server's own table"
    );
    surface.call(USE_DEVICE, json!({ "device": "web" }))?;
    let fault = surface
        .call("signal.play_patch", json!({ "patch": "Lead" }))
        .expect_err("the tab serves no patches");
    assert_eq!(fault.class, Class::NotServed);
    assert!(
        fault.message.contains("the tab"),
        "the device answered, not the server: {}",
        fault.message
    );
    Ok(())
}
