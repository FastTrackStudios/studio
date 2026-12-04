//! An agent on the Studio the owner is looking at, end to end: a Studio
//! hosting the R1 fixture, its window drawn headless and kept running
//! (`--headless --keep`), and a real MCP client (the protocol's Rust SDK,
//! `rmcp`, nothing of ours) starting `studio mcp`, which finds that Studio by
//! its control socket and its pass. Through MCP alone: list the tools, read
//! the project and the window, switch the window's screenset, select a track,
//! move an item, undo it (the window's own person's undo), and look at the
//! window (a PNG and its anchors). Nothing binds a port; the children's
//! home and runtime folders are the test's own.

use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
};

use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, CallToolResult},
    transport::{ConfigureCommandExt, TokioChildProcess},
};
use serde_json::{Value, json};

use super::{ANSWER, Places, r1_session};

/// The JSON a tool answered (its structured content), or what refused it.
fn answer(result: &CallToolResult) -> Result<Value, Value> {
    let structured = result.structured_content.clone().unwrap_or(Value::Null);
    if result.is_error == Some(true) { Err(structured) } else { Ok(structured) }
}

#[test]
fn an_mcp_client_acts_on_a_running_studio_its_window_and_sees_it() {
    let root = tempfile::tempdir().expect("a folder");
    let places = Places::under(root.path());
    let folder = root.path().join("R1");
    r1_session(&folder);
    let mut studio = Command::new(env!("CARGO_BIN_EXE_studio"))
        .arg(&folder)
        .args(["--headless", "--keep", "--offline"])
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", &places.runtime)
        .env("HOME", &places.home)
        .env("XDG_CONFIG_HOME", places.home.join("config"))
        .env("XDG_DATA_HOME", places.home.join("data"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("studio starts");
    // Ready when it says agents can reach it; its stderr read on a thread.
    let (said, lines) = mpsc::channel();
    let stderr = BufReader::new(studio.stderr.take().expect("its stderr"));
    std::thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            eprintln!("studio: {line}");
            let _ = said.send(line);
        }
    });
    loop {
        let line = lines.recv_timeout(ANSWER).expect("studio says its control socket is open");
        if line.contains("agents reach this Studio") {
            break;
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let outcome = runtime.block_on(async {
        let command = tokio::process::Command::new(env!("CARGO_BIN_EXE_studio")).configure(|command| {
            command
                .arg("mcp")
                .arg("--session")
                .arg(&folder)
                .env("OTEL_SDK_DISABLED", "true")
                .env("XDG_RUNTIME_DIR", &places.runtime)
                .env("HOME", &places.home);
        });
        let client = ().serve(TokioChildProcess::new(command).expect("studio mcp starts")).await.expect("the client connects");
        let call = |name: &'static str, args: Value| {
            let client = &client;
            async move {
                let params = CallToolRequestParams::new(name).with_arguments(args.as_object().cloned().unwrap_or_default());
                client.call_tool(params).await.expect("the call is answered")
            }
        };

        // The tools: the generic ones, the default sets, the window's own.
        let tools: Vec<String> = client.list_all_tools().await.expect("tools").into_iter().map(|tool| tool.name.to_string()).collect();
        for name in ["actions", "describe", "run", "batch", "studio_look", "studio_windows", "workspace_recall_screenset", "timeline_select_tracks", "history_undo"] {
            assert!(tools.contains(&name.to_owned()), "{name} is a tool: {tools:?}");
        }

        // State read back: the project the window holds.
        let project = answer(&call("read_get_project", json!({})).await).expect("the project");
        let tracks = project["tracks"].as_array().cloned().unwrap_or_default();
        assert!(!tracks.is_empty(), "R1 has tracks: {project}");
        let item = project["items"].as_array().and_then(|items| items.first()).cloned().or_else(|| project["items"]["all"].as_array().and_then(|items| items.first()).cloned()).unwrap_or(Value::Null);

        // The window's own: its screenset.
        let before = answer(&call("studio_windows", json!({})).await).expect("the windows");
        let switched = call("workspace_recall_screenset", json!({ "screenset": { "slot": 4 } })).await;
        let after = answer(&call("studio_windows", json!({})).await).expect("the windows");
        match answer(&switched) {
            Ok(_) => assert_ne!(before["result"][0]["screenset"], after["result"][0]["screenset"], "the window switched: {before} → {after}"),
            Err(refused) => panic!("the window refused its screenset: {refused}"),
        }

        // A selection, in the window, as its person.
        let track = tracks[0]["id"].clone();
        answer(&call("timeline_select_tracks", json!({ "tracks": [track] })).await).expect("selected");
        let windows = answer(&call("studio_windows", json!({})).await).expect("the windows");
        assert_eq!(windows["result"][0]["selected_tracks"], json!([track]), "{windows}");

        // An item moved, seen, then undone by the window's undo.
        let (id, on) = (item["id"].clone(), item["track"].clone());
        let moved_to = item["position"].as_f64().unwrap_or(0.0) + 1.0;
        answer(&call("item_move_item", json!({ "id": id, "track": on, "position": moved_to })).await).expect("moved");
        let position_of = |project: &Value| {
            let items = project["items"].as_array().cloned().or_else(|| project["items"]["all"].as_array().cloned()).unwrap_or_default();
            items.into_iter().find(|it| it["id"] == id).and_then(|it| it["position"].as_f64())
        };
        let moved = answer(&call("read_get_project", json!({})).await).expect("the project");
        assert_eq!(position_of(&moved), Some(moved_to), "the move shows in the window's copy");
        answer(&call("history_undo", json!({})).await).expect("undone");
        let undone = answer(&call("read_get_project", json!({})).await).expect("the project");
        assert_eq!(position_of(&undone), item["position"].as_f64(), "undo takes it back");

        // A look: what the window shows, as a picture and its anchors.
        let look = call("studio_look", json!({ "picture": true })).await;
        let seen = answer(&look).expect("a look");
        assert!(seen["elements"].as_array().is_some_and(|elements| !elements.is_empty()), "elements: {seen}");
        let image = look.content.iter().find_map(|block| serde_json::to_value(block).ok().filter(|block| block["type"] == "image")).expect("an image block");
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, image["data"].as_str().unwrap_or_default()).expect("base64");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "a PNG");

        client.cancel().await.expect("the client closes");
        Ok::<(), String>(())
    });
    // Ours, by its handle.
    let _ = studio.kill();
    let _ = studio.wait();
    outcome.expect("the run");
}
