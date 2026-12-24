//! `signal mcp` attached to Signal's window: the window's control socket
//! (served here from a desktop with no sound card, as `signal` serves it at
//! start), its live tools listed from the start, and a call that moves the
//! set a section on.

use super::common;

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mcp_client::Turn;
use serde_json::{Value, json};
use signal_pages::{Mode, SignalHost};

/// One JSON-RPC conversation with `signal mcp`, on its own thread: each of
/// `calls` (method, params) in turn after `initialize`, every result given back.
fn converse(turn: Turn, command: Command, calls: Vec<(&'static str, Value)>) -> Vec<Value> {
    let mut mcp = turn.start(command);
    let mut results = vec![mcp.init.clone()];
    results.extend(calls.into_iter().map(|(method, params)| mcp.ask(method, params)));
    mcp.end();
    results
}

/// A tool's answer read as JSON.
fn answer(result: &Value) -> Value {
    assert_ne!(result["isError"], true, "{result}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    serde_json::from_str(text).unwrap_or(Value::String(text.to_owned()))
}

#[test]
fn signal_mcp_attaches_to_the_window_lists_its_live_tools_and_steps_a_section() {
    let root = tempfile::tempdir().expect("a folder");
    let runtime = tempfile::Builder::new()
        .prefix("sigw")
        .tempdir_in("/tmp")
        .expect("a runtime folder");
    let library = common::library(root.path());
    let (desktop, _) = common::open_desktop(root.path(), &library, Mode::Standalone, None);
    let set = desktop.opens_on().expect("a set");
    desktop.order(&set).expect("its order");
    let title = library.entries[0].1.clone();
    let served = agent_socket::serve(
        Arc::new(signal_assembly::WindowHost(desktop.agents())),
        "Signal",
        &runtime.path().join("fts-studio"),
        None,
    )
    .expect("the window's socket");

    let mut command = Command::new(env!("CARGO_BIN_EXE_signal"));
    command
        .arg("mcp")
        .arg("--socket")
        .arg(served.socket())
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("HOME", root.path().join("home"))
        .env("XDG_CONFIG_HOME", root.path().join("config"))
        .env("XDG_DATA_HOME", root.path().join("data"));
    let tool = |name: &str, arguments: Value| ("tools/call", json!({ "name": name, "arguments": arguments }));
    let calls = vec![
        ("tools/list", json!({})),
        tool("signal_live_get_profile", json!({})),
        tool(
            "signal_live_set_song_cues",
            json!({ "song": 1, "cues": [{ "section": "Intro", "patch": "Clean Verb" }, { "section": "Verse", "patch": "Crunch" }] }),
        ),
        tool("signal_live_choose_song", json!({ "song": title })),
        tool("signal_live_step_section", json!({})),
        tool("signal_live_get_state", json!({})),
        tool("signal_live_play_patch", json!({ "patch": "No Such" })),
        tool("effects_read_list_chains", json!({})),
    ];
    // The conversation on its thread; the window ticks on this one, as it does every 50 ms.
    // Its turn first: what follows is timed.
    let turn = Turn::take();
    let talking = std::thread::spawn(move || converse(turn, command, calls));
    let until = Instant::now() + Duration::from_secs(60);
    while !talking.is_finished() {
        desktop.tick();
        assert!(Instant::now() < until, "signal mcp never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    let results = talking.join().expect("the conversation");

    assert_eq!(results[0]["serverInfo"]["name"], "Signal", "{}", results[0]);
    assert!(
        results[0]["instructions"]
            .as_str()
            .unwrap_or_default()
            .contains("signal_live_get_state"),
        "the window's instructions: {}",
        results[0]
    );
    let size = serde_json::to_string(&results[1]).expect("JSON").len();
    let names: Vec<&str> = results[1]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    eprintln!("signal mcp on the window: tools/list {size} characters, {} tools", names.len());
    for name in [
        "signal_live_get_state",
        "signal_live_step_section",
        "signal_live_play_patch",
        "signal_live_edit_cues",
        "signal_live_load_rig",
    ] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    assert!(
        !names.contains(&"signal_change"),
        "a session's tools aren't started with: {names:?}"
    );
    assert!(
        answer(&results[2])["stacks"].as_array().is_some_and(|stacks| !stacks.is_empty()),
        "{}",
        results[2]
    );
    assert_eq!(answer(&results[4])["at"]["section"]["name"], "Intro", "{}", results[4]);
    let stepped = answer(&results[5]);
    assert_eq!(stepped["at"]["section"]["name"], "Verse", "{stepped}");
    assert_eq!(answer(&results[6])["at"]["section"]["number"], 2, "{}", results[6]);
    assert_eq!(results[7]["isError"], true, "no rig loaded: {}", results[7]);
    assert_eq!(results[8]["isError"], true, "a session's action isn't the window's: {}", results[8]);
    drop(served);
}
