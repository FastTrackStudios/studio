//! The iPad's Signal reached by an agent on the stage computer, over the
//! venue's network alone (docs/mcp/devices.md): the stage computer's
//! Signal hosts the hub behind the show's pass, the iPad's Signal links
//! itself to it (`--agents control`), and `signal mcp --relay` on the stage
//! computer lists it, picks it and changes its patches. Run on loopback
//! only (no internet is needed; `unshare -rn` proves it).

use super::common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use device_link::Access;
use serde_json::{Value, json};
use signal_pages::{Mode, SignalHost};

const PASS: &str = "J71D-ZD9M-CTB7";

fn converse(mut child: std::process::Child, calls: Vec<(&'static str, Value)>) -> Vec<Value> {
    let mut input = child.stdin.take().expect("its stdin");
    let mut output = BufReader::new(child.stdout.take().expect("its stdout"));
    let mut results = Vec::new();
    for (id, (method, params)) in calls.into_iter().enumerate() {
        writeln!(input, "{}", json!({ "jsonrpc": "2.0", "id": id + 1, "method": method, "params": params })).expect("sent");
        if method == "initialize" {
            writeln!(input, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).expect("sent");
        }
        loop {
            let mut line = String::new();
            assert!(output.read_line(&mut line).expect("read") > 0, "signal mcp closed while asked {method}");
            let reply: Value = serde_json::from_str(&line).expect("JSON");
            if reply["id"] == json!(id + 1) {
                results.push(reply.get("result").cloned().unwrap_or_else(|| panic!("{method}: {reply}")));
                break;
            }
        }
    }
    drop(input);
    let _ = child.wait();
    results
}

fn answer(result: &Value) -> Value {
    assert_ne!(result["isError"], true, "{result}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    serde_json::from_str(text).unwrap_or(Value::String(text.to_owned()))
}

#[test]
fn an_agent_on_the_stage_computer_lists_the_ipads_signal_picks_it_and_changes_its_patches() {
    let root = tempfile::tempdir().expect("a folder");
    let runtime = tempfile::Builder::new().prefix("sigi").tempdir_in("/tmp").expect("a runtime folder");

    // The stage computer's Signal: the hub, behind the show's pass.
    let hub = signal_assembly::device::hub("127.0.0.1:0", PASS).expect("the hub");

    // The iPad's Signal: its own library and home, linked with control.
    let library = common::library(root.path());
    let (ipad, _) = common::open_desktop(root.path(), &library, Mode::Standalone, None);
    let set = ipad.opens_on().expect("a set");
    ipad.order(&set).expect("its order");
    let title = library.entries[0].1.clone();
    let linked = signal_assembly::device::link(
        ipad.agents(),
        signal_assembly::device::Linking { relay: format!("127.0.0.1:{}", hub.addr.port()), pass: PASS.into(), access: Access::Control, name: "Signal on the iPad".into() },
    )
    .expect("linked");

    // The agent: signal mcp on the stage computer, no window of its own.
    let token = root.path().join("relay-token");
    std::fs::write(&token, PASS).expect("written");
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).expect("private");
    let child = Command::new(env!("CARGO_BIN_EXE_signal"))
        .args(["mcp", "--relay", &format!("ws://127.0.0.1:{}", hub.addr.port()), "--relay-token-file"])
        .arg(&token)
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("HOME", root.path().join("stage-home"))
        .env("XDG_CONFIG_HOME", root.path().join("stage-config"))
        .env("XDG_DATA_HOME", root.path().join("stage-data"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("signal mcp starts");
    let tool = |name: &str, arguments: Value| ("tools/call", json!({ "name": name, "arguments": arguments }));
    let calls = vec![
        ("initialize", json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" }, "capabilities": {} })),
        tool("studio_devices", json!({})),
        tool("studio_use_device", json!({ "device": "ipad" })),
        tool("signal_live_set_song_cues", json!({ "song": 1, "cues": [{ "section": "Intro", "patch": "Clean Verb" }, { "section": "Verse", "patch": "Crunch" }] })),
        tool("signal_live_choose_song", json!({ "song": title })),
        tool("signal_live_edit_cues", json!({ "song": 1, "edit": { "edit": "set_patch", "section": 2, "patch": "Lead" } })),
        tool("signal_live_step_section", json!({})),
        tool("signal_live_get_state", json!({})),
    ];
    // Wait for the iPad to register before the agent asks.
    let until = Instant::now() + Duration::from_secs(10);
    while !matches!(linked.last(), Some(device_link::link::Event::Registered { .. })) {
        assert!(Instant::now() < until, "the iPad never linked: {:?}", linked.last());
        std::thread::sleep(Duration::from_millis(20));
    }
    let started = Instant::now();
    let talking = std::thread::spawn(move || converse(child, calls));
    let until = Instant::now() + Duration::from_secs(60);
    while !talking.is_finished() {
        ipad.tick();
        assert!(Instant::now() < until, "signal mcp never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    let results = talking.join().expect("the conversation");
    eprintln!("the agent's whole conversation with the iPad: {:?}", started.elapsed());

    let devices = answer(&results[1]);
    eprintln!("studio_devices: {devices}");
    let listed = devices["devices"].as_array().expect("devices");
    let ipad_listed = listed.iter().find(|device| device["app"] == "Signal").unwrap_or_else(|| panic!("the iPad isn't listed: {devices}"));
    assert_eq!(ipad_listed["online"], true, "{devices}");
    assert_eq!(ipad_listed["access"], "control", "{devices}");
    let chosen = answer(&results[2]);
    eprintln!("studio_use_device: {chosen}");
    assert_eq!(chosen["name"], "Signal on the iPad", "{chosen}");
    answer(&results[3]);
    assert_eq!(answer(&results[4])["at"]["section"]["name"], "Intro", "{}", results[4]);
    answer(&results[5]);
    let stepped = answer(&results[6]);
    eprintln!("the iPad stepped to: {stepped}");
    assert_eq!(stepped["at"]["section"]["name"], "Verse", "{stepped}");
    let state = answer(&results[7]);
    assert_eq!(state["at"]["section"]["patch"], "Lead", "the patch change the agent made plays on the iPad: {state}");
    // On the iPad itself: its own cue sheet holds it, and its screen shows it.
    assert_eq!(ipad.sections(library.entries[0].0)[1].patch, "Lead");
    drop(linked);
}
