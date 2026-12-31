//! Which actions the engine serves: for every name in `actions::CATALOG`,
//! what `Engine::run` does with it today, found by running it. Writes
//! `reference/6985ad98f/ACTION-SERVED.md`; fails when that's stale
//! (`UPDATE_COVERAGE=1` rewrites it), and when an action can't be made from
//! its own schema, or a refusal "not served" names no engine.
//!
//! - **document**: applied to the project, stored and undone (the dispatch
//!   ran it; `Action::is_document_edit`, or undo and redo);
//! - **heard or seen**: a document action an engine or player also acts on,
//!   with the test that proves it ([`HEARD`], kept by hand);
//! - **engine**: served by an engine part that isn't the document (the
//!   transport) or a read answered;
//! - **not served**: refused as not served, with the engine it waits on
//!   ([`WAITS_ON`], kept by hand; checked against what the dispatch did).

use super::studio_parts;
use std::{collections::BTreeMap, fmt::Write as _, path::PathBuf};

use crate::{Config, Engine, Output};
use actions::{Action, ActionError, CATALOG, Effect, Refusal, Request};
use serde_json::{Value, json};

/// An offline engine as the app starts one: songs and setlists in folders
/// (here an empty library in a folder of its own, gone with the engine),
/// who one is from the local account.
fn offline() -> (Engine, tempfile::TempDir) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    // The chart part, as Studio's window registers it (desktop-assembly).
    engine.register(std::sync::Arc::new(chart_part::ChartPart));
    let library = tempfile::tempdir().expect("a folder");
    engine.open_setlists(setlist_files::Folders {
        songs: library.path().join("Songs"),
        setlists: library.path().join("Setlists"),
    });
    engine.open_accounts(std::sync::Arc::new(account_local::LocalAccount::new(None)));
    engine.open_rooms(&library.path().join("Rooms"));
    engine.open_effect_library(&library.path().join("lighting/effects"));
    // A CLAP host with no folders: the plug-in host's actions are served,
    // and refused by its own rules.
    engine.host_plugins(Vec::new());
    (engine, library)
}

/// Contracts whose document actions an engine or player also acts on, with
/// the test that proves it (in `apps/studio/engine-assembly/src/tests`).
const HEARD: &[(&str, &str)] = &[
    (
        "track",
        "project.rs: a_folder_s_fader_applies_to_what_is_inside_it_and_a_parent_send_off_is_silent",
    ),
    (
        "routing",
        "project.rs: a_folder_s_fader_applies_to_what_is_inside_it_and_a_parent_send_off_is_silent",
    ),
    ("mixer", "project.rs: undoing_each_action_restores_the_render_from_before_it"),
    ("history", "project.rs: undoing_each_action_restores_the_render_from_before_it"),
    ("item", "project.rs: a_project_renders_to_exactly_the_samples_worked_out_by_hand"),
    (
        "audio_item",
        "project.rs: a_project_renders_to_exactly_the_samples_worked_out_by_hand",
    ),
    ("comping", "project.rs: a_two_lane_comp_renders_to_hand_worked_samples"),
    ("effects", "chains.rs: a_reverb_added_and_bypassed_as_a_chain_is_heard_and_then_not"),
    ("midi_item", "instruments.rs: an_edit_to_a_note_is_heard_from_the_next_block"),
    // Seen: what goes out to the lights (#1151).
    (
        "lighting_item",
        "lighting.rs: a_lighting_item_reaches_the_lighting_outlet_as_its_contributions_predict",
    ),
    (
        "show",
        "lighting.rs: a_lighting_item_reaches_the_lighting_outlet_as_its_contributions_predict",
    ),
    ("patch", "lighting.rs: the_lighting_reaches_the_dmx_output_a_universe_is_patched_to"),
    ("light_safety", "lighting.rs: a_strobe_over_the_ceiling_is_held_to_it_in_the_bytes"),
    ("palette", "lighting.rs: a_scheme_in_use_colours_what_names_its_slot"),
    (
        "desk",
        "lighting.rs: a_desk_column_colours_its_target_from_the_next_frame_and_lets_go",
    ),
];

/// Whether the test a [`HEARD`] line names is there.
fn proved(by: &str) -> bool {
    let Some((file, test)) = by.split_once(": ") else { return false };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/tests").join(file);
    std::fs::read_to_string(path).is_ok_and(|text| text.contains(&format!("fn {test}(")))
}

/// What the dispatch refuses as not served (a contract, or one action by
/// its full name where its contract's others are served), and the engine
/// each waits on.
const WAITS_ON: &[(&str, &str)] = &[
    // A block's analysis reads the audio arriving at it, and nothing taps a
    // block inside Signal yet (mixdown.rs: "a block inside Signal isn't
    // tapped yet"); signal-dsp's level and align analyses are there.
    (
        "analysis",
        "the audio arriving at a block inside Signal, rendered offline (a block tap), for a block's offline analysis",
    ),
    // Served once a DMX output is set (Config::dmx, or Engine::set_dmx_out);
    // the engine here has none (tests/lighting.rs serves them with one).
    ("dmx_output", "a DMX output (sACN, Art-Net or a USB port) set for the engine"),
    ("dmx_output_read", "a DMX output (sACN, Art-Net or a USB port) set for the engine"),
    // Signal's window's own: its live rig, set and cue sheet (lib.rs:
    // `Action::SignalLive`), served by Signal's desktop host.
    (
        "signal_live",
        "Signal's window: its live rig, set and cue sheet (signal-assembly's host)",
    ),
];

/// Actions served where their contract's others wait ([`WAITS_ON`]): blind
/// holds the show dark with or without a DMX output set (#1191).
const SERVED_ANYWAY: &[&str] = &["dmx_output.set_blind"];

/// The engine an action waits on: its own name's entry, else its contract's.
fn waits_on(name: &actions::ActionName) -> Option<&'static str> {
    let full = name.to_string();
    if SERVED_ANYWAY.contains(&full.as_str()) {
        return None;
    }
    WAITS_ON
        .iter()
        .find(|(key, _)| *key == full)
        .or_else(|| WAITS_ON.iter().find(|(key, _)| *key == name.contract))
        .map(|(_, engine)| *engine)
}

/// An example of what `schema` describes: the variant whose `action` is
/// `want` where there's a choice, each required field, the simplest value
/// of each type.
fn example(schema: &Value, root: &Value, want: &str, depth: usize) -> Value {
    if depth > 24 {
        return Value::Null;
    }
    // Text with a shape of its own says so (a step's identity).
    if let Some(given) = schema.get("examples").and_then(|given| given.get(0)) {
        return given.clone();
    }
    let recurse = |schema: &Value| example(schema, root, want, depth + 1);
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().unwrap_or_default();
        let mut value = recurse(&root["$defs"][name]);
        // Fields beside the reference (an internally tagged variant's tag
        // beside the type it holds).
        if let (Some(fields), Value::Object(own)) = (schema.get("properties"), &mut value) {
            for name in required(schema) {
                own.entry(name.clone()).or_insert_with(|| recurse(&fields[&name]));
            }
        }
        return value;
    }
    if let Some(value) = schema.get("const") {
        return value.clone();
    }
    if let Some(first) = schema.get("enum").and_then(|e| e.get(0)) {
        return first.clone();
    }
    for choice in ["oneOf", "anyOf"] {
        if let Some(variants) = schema.get(choice).and_then(Value::as_array) {
            let named = variants.iter().find(|v| names_action(v, root, want));
            let plain = variants.iter().find(|v| v.get("type") != Some(&json!("null")));
            let picked = named.or(plain).or(variants.first()).cloned().unwrap_or(Value::Null);
            let mut value = recurse(&picked);
            // Fields beside the choice (a flattened enum's siblings).
            if let (Some(fields), Value::Object(own)) = (schema.get("properties"), &mut value) {
                for name in required(schema) {
                    own.entry(name.clone()).or_insert_with(|| recurse(&fields[&name]));
                }
            }
            return value;
        }
    }
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = serde_json::Map::new();
        for part in parts {
            if let Value::Object(fields) = recurse(part) {
                merged.extend(fields);
            }
        }
        return Value::Object(merged);
    }
    let kind = match schema.get("type") {
        Some(Value::Array(kinds)) => kinds.iter().find(|k| *k != "null").cloned().unwrap_or(Value::Null),
        Some(kind) => kind.clone(),
        None if schema.get("properties").is_some() => json!("object"),
        None => return Value::Null,
    };
    match kind.as_str().unwrap_or_default() {
        "object" => {
            let mut fields = serde_json::Map::new();
            for name in required(schema) {
                fields.insert(name.clone(), recurse(&schema["properties"][&name]));
            }
            Value::Object(fields)
        }
        "array" => {
            let at_least = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0);
            match schema.get("prefixItems").and_then(Value::as_array) {
                Some(items) => Value::Array(items.iter().map(recurse).collect()),
                None => Value::Array((0..at_least).map(|_| recurse(&schema["items"])).collect()),
            }
        }
        "string" => json!("x"),
        "integer" => json!(schema.get("minimum").and_then(Value::as_f64).map_or(1, |m| m.max(1.0) as u64)),
        "number" => json!(schema.get("minimum").and_then(Value::as_f64).map_or(0.5, |m| m.max(0.5))),
        "boolean" => json!(false),
        _ => Value::Null,
    }
}

fn required(schema: &Value) -> Vec<String> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Whether a variant is (or holds, through a reference) the one whose
/// `action` is `want`.
fn names_action(variant: &Value, root: &Value, want: &str) -> bool {
    if variant["properties"]["action"]["const"] == want {
        return true;
    }
    if let Some(reference) = variant.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().unwrap_or_default();
        return names_action(&root["$defs"][name], root, want);
    }
    ["oneOf", "anyOf", "allOf"].iter().any(|choice| {
        variant
            .get(choice)
            .and_then(Value::as_array)
            .is_some_and(|variants| variants.iter().any(|v| names_action(v, root, want)))
    })
}

/// Hand-written arguments for the few an example can't make (a value read
/// by its own rule, not its schema's shape).
fn by_hand(name: &str) -> Option<Value> {
    Some(match name {
        // A part is tagged by its kind (`part`), which its schema leaves to the variant.
        "show.add_part" => json!({"list": 1, "cue": 1, "part": {"part": "look", "look": "warm"}}),
        "show.replace_part" => json!({"list": 1, "cue": 1, "index": 0, "part": {"part": "look", "look": "warm"}}),
        // Its schema says only "a mixer action".
        "grouped.gang" => json!({"grouped": {"action": "set_volume", "id": 1, "gain": 0.5}}),
        // Its schema says only "another of these".
        "midi_item.edit_items" => json!({"first": 1, "edit": {"action": "remove_notes", "id": 1, "notes": [1]}}),
        _ => return None,
    })
}

/// The action named `name`, made from its schema (or by hand).
fn make(entry: &actions::Entry) -> Result<Action, String> {
    let name = entry.name.to_string();
    let schema = serde_json::to_value((entry.schema)()).expect("a schema serializes");
    let mut value = by_hand(&name).unwrap_or_else(|| example(&schema, &schema, entry.name.action, 0));
    if !value.is_object() {
        value = json!({});
    }
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).map_err(|why| format!("{why}"))?;
    Action::from_value(body).map_err(|why| format!("{why}: {value}"))
}

#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::enum_variant_names, reason = "NotServed is what the table says of an action")]
enum Served {
    Document,
    Engine,
    NotServed,
    /// A window's own: run there, never sent (its view, docks, screensets).
    WindowsOwn,
}

fn served(engine: &Engine, action: Action) -> Served {
    let document = action.is_document_edit() || matches!(action, Action::History(_));
    match engine.run(Request {
        by: session::Author::LOCAL,
        action,
    }) {
        Err(Refusal::Action(ActionError::NotServed { .. })) => Served::NotServed,
        Err(Refusal::Action(ActionError::WindowsOwn { .. })) => Served::WindowsOwn,
        _ if document => Served::Document,
        _ => Served::Engine,
    }
}

fn reference(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../reference/6985ad98f")
        .join(file)
}

/// `ask` of every action, in the table's order. Each wants a fresh engine,
/// half a second to start, so a few are asked at once.
fn of_every_action<T: Send>(ask: impl Fn(&'static actions::Entry) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2)).min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut answers: Vec<(usize, T)> = std::thread::scope(|scope| {
        let asking: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut answers = Vec::new();
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(entry) = CATALOG.get(at) else { return answers };
                        answers.push((at, ask(entry)));
                    }
                })
            })
            .collect();
        asking.into_iter().flat_map(|thread| thread.join().expect("asked")).collect()
    });
    answers.sort_by_key(|(at, _)| *at);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[test]
fn every_action_says_whether_the_engine_serves_it() {
    let mut unmade = Vec::new();
    let mut rows: Vec<(&actions::Entry, Served)> = Vec::new();
    let asked = of_every_action(|entry| {
        make(entry).map(|action| {
            let (engine, _library) = offline();
            served(&engine, action)
        })
    });
    for (entry, answer) in CATALOG.iter().zip(asked) {
        match answer {
            Ok(served) => rows.push((entry, served)),
            Err(why) => unmade.push(format!("{}: {why}", entry.name)),
        }
    }
    assert!(
        unmade.is_empty(),
        "{} actions not made from their schema:\n{}",
        unmade.len(),
        unmade.join("\n")
    );
    let heard: BTreeMap<&str, &str> = HEARD.iter().copied().collect();
    let mut problems = Vec::new();
    for (entry, served) in &rows {
        let contract = entry.name.contract;
        let _ = contract;
        match served {
            Served::NotServed if waits_on(&entry.name).is_none() => {
                problems.push(format!("{}: not served, waits on no named engine", entry.name))
            }
            Served::Document | Served::Engine if waits_on(&entry.name).is_some() => {
                problems.push(format!("{}: served, yet WAITS_ON names it", entry.name));
            }
            _ => {}
        }
    }
    for (contract, by) in HEARD {
        if !proved(by) {
            problems.push(format!("HEARD's test for {contract} isn't there: {by}"));
        }
    }
    for contract in heard.keys() {
        if !rows
            .iter()
            .any(|(entry, served)| entry.name.contract == *contract && *served == Served::Document)
        {
            problems.push(format!("HEARD names {contract}, which has no document action served"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    // The page.
    let count = |want: &dyn Fn(&(&actions::Entry, Served)) -> bool| rows.iter().filter(|row| want(row)).count();
    let document = count(&|(_, s)| *s == Served::Document);
    let heard_n = count(&|(e, s)| *s == Served::Document && heard.contains_key(e.name.contract));
    let engine = count(&|(_, s)| *s == Served::Engine);
    let not = count(&|(_, s)| *s == Served::NotServed);
    let own = count(&|(_, s)| *s == Served::WindowsOwn);
    let mut page = String::new();
    let _ = writeln!(page, "# Which actions the engine serves\n");
    let _ = writeln!(
        page,
        "Generated by `apps/studio/engine-assembly/src/tests/served.rs` (`UPDATE_COVERAGE=1 cargo test -p studio-engine --lib served::`): every name in `actions::CATALOG`, made from its own schema and run through `Engine::run` on a fresh engine. \"Not served\" and \"a window's own\" are what the dispatch answers, not a judgment (a person's presence in the arrangement is served: kept for whoever asks and sent to everyone); the engine each waits on and the tests proving what's heard or seen are kept by hand in that file, and checked against what ran.\n"
    );
    let _ = writeln!(page, "| | actions |\n|---|---|");
    let _ = writeln!(page, "| applied to the document (stored, undone) | {document} |");
    let _ = writeln!(page, "| … of which an engine or player also acts on (heard or seen) | {heard_n} |");
    let _ = writeln!(
        page,
        "| served by an engine part that isn't the document, or a read answered | {engine} |"
    );
    let _ = writeln!(
        page,
        "| a window's own: run in the window, never sent (its view, docks, screensets) | {own} |"
    );
    let _ = writeln!(page, "| not served: waits on an engine that doesn't exist | {not} |");
    let _ = writeln!(page, "| **all** | {} |\n", rows.len());
    let mut waiting: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (entry, served) in &rows {
        if *served == Served::NotServed {
            waiting
                .entry(waits_on(&entry.name).expect("checked above"))
                .or_default()
                .push(entry.name.to_string());
        }
    }
    let mut order: Vec<(&str, Vec<String>)> = waiting.into_iter().collect();
    order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    let _ = writeln!(page, "## What waits on which engine (the implementation work order)\n");
    let _ = writeln!(page, "| engine to build | actions waiting | contracts |\n|---|---|---|");
    for (engine, names) in &order {
        let mut contracts: Vec<&str> = names.iter().map(|n| n.split('.').next().unwrap_or_default()).collect();
        contracts.dedup();
        let _ = writeln!(page, "| {engine} | {} | {} |", names.len(), contracts.join(", "));
    }
    let _ = writeln!(page, "\n## Heard or seen, and the test that proves it\n");
    let _ = writeln!(page, "| contract | test |\n|---|---|");
    for (contract, test) in HEARD {
        let _ = writeln!(page, "| {contract} | `{test}` |");
    }
    let _ = writeln!(
        page,
        "\nThe transport (not the document) is heard too: `engine.rs: it_plays_a_click_on_every_beat_from_where_it_was_sought_to`, `turning_the_metronome_off_silences_it`."
    );
    let _ = writeln!(page, "\n## Every action\n");
    let _ = writeln!(page, "| action | effect | served |\n|---|---|---|");
    for (entry, served) in &rows {
        let effect = match entry.effect {
            Effect::Reads => "reads",
            Effect::Changes => "changes",
            Effect::Destroys => "destroys",
        };
        let says = match served {
            Served::Document if heard.contains_key(entry.name.contract) => "document, heard or seen".to_owned(),
            Served::Document => "document".to_owned(),
            Served::Engine => "engine".to_owned(),
            Served::NotServed => format!("not served: {}", waits_on(&entry.name).expect("checked above")),
            Served::WindowsOwn => "a window's own (never leaves it)".to_owned(),
        };
        let _ = writeln!(page, "| `{}` | {effect} | {says} |", entry.name);
    }
    let path = reference("ACTION-SERVED.md");
    if std::env::var_os("UPDATE_COVERAGE").is_some() {
        std::fs::write(&path, &page).expect("the page writes");
    }
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        written == page,
        "ACTION-SERVED.md is stale: run `UPDATE_COVERAGE=1 cargo test -p studio-engine --lib served::`"
    );
}

/// The #1017 sweep: every action called as an MCP tool (`studio-mcp` over
/// the action surface) on a fresh engine, with the arguments its schema
/// makes; its answer must be what `ACTION-SERVED.md` says the engine does
/// with it: a document or engine action answers, or is refused by its own
/// rule (it was served); "not served" answers `not_served`; a window's own
/// answers `unavailable` (no window is attached). Then every resource is
/// read and every prompt rendered. `action_surface::WINDOWS_OWN` is checked
/// against the table too.
#[test]
fn every_action_answers_over_mcp_as_the_engine_serves_it() {
    use std::sync::Arc;

    struct Engined(Engine);
    impl action_surface::Runner for Engined {
        fn run(&self, request: Request) -> Result<Option<Value>, Refusal> {
            self.0.run(request)
        }
    }
    let table = std::fs::read_to_string(reference("ACTION-SERVED.md")).expect("the served table");
    let says = |name: &str| -> Option<String> {
        let row = format!("| `{name}` |");
        table
            .lines()
            .find(|line| line.starts_with(&row))
            .and_then(|line| line.rsplit('|').nth(1))
            .map(|cell| cell.trim().to_owned())
    };
    let call = |server: &studio_mcp::Server, tool: &str, args: Value| -> Value {
        let mut session = studio_mcp::Session::with_sets(["all"]);
        let mut replies = server.handle(
            &mut session,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } }),
        );
        replies.remove(0)
    };
    let (mut answered, mut refused, mut not_served, mut windows) = (0, BTreeMap::<String, usize>::new(), 0, 0);
    let mut problems = Vec::new();
    let replies = of_every_action(|entry| {
        let mut args = serde_json::to_value(make(entry).ok()?).expect("an action serializes");
        if let Some(fields) = args.as_object_mut() {
            fields.remove("action");
            fields.remove("contract");
        }
        let (engine, _library) = offline();
        let surface = action_surface::ActionSurface::new(Engined(engine), session::Author::LOCAL);
        let server = studio_mcp::server(Arc::new(surface), None);
        let reply = call(&server, &architect_mcp_tool(&entry.name.to_string()), args.clone());
        Some((args, reply))
    });
    for (entry, reply) in CATALOG.iter().zip(replies) {
        let Some((args, reply)) = reply else { continue };
        let name = entry.name.to_string();
        let result = &reply["result"];
        if result.is_null() {
            problems.push(format!("{name}: no result: {reply}"));
            continue;
        }
        let class = result["structuredContent"]["class"].as_str().unwrap_or_default().to_owned();
        let error = result["isError"] == json!(true);
        let expected = says(&name).unwrap_or_default();
        let fits = match (error, class.as_str()) {
            (false, _) => {
                answered += 1;
                expected.starts_with("document") || expected == "engine"
            }
            (true, "not_served") => {
                not_served += 1;
                expected.starts_with("not served")
            }
            (true, "unavailable") => {
                windows += 1;
                expected.starts_with("a window's own")
            }
            (true, "bad_call") => false,
            (true, other) => {
                *refused.entry(other.to_owned()).or_default() += 1;
                expected.starts_with("document") || expected == "engine"
            }
        };
        if !fits {
            problems.push(format!(
                "{name}: the table says {expected:?}, MCP answered {}: {args}",
                result["content"][0]["text"]
            ));
        }
        let own = action_surface::is_windows_own(entry);
        if own != expected.starts_with("a window's own") {
            problems.push(format!("{name}: WINDOWS_OWN says {own}, the table says {expected:?}"));
        }
    }

    // Resources and prompts, on one engine.
    let (engine, _library) = offline();
    let server = studio_mcp::server(
        Arc::new(action_surface::ActionSurface::new(Engined(engine), session::Author::LOCAL)),
        None,
    );
    let mut session = studio_mcp::Session::default();
    let ask = |session: &mut studio_mcp::Session, method: &str, params: Value| {
        server
            .handle(session, json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .remove(0)
    };
    let resources = ask(&mut session, "resources/list", json!({}));
    let uris: Vec<String> = resources["result"]["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .filter_map(|r| r["uri"].as_str().map(str::to_owned))
        .collect();
    let (mut read, mut refused_reads) = (0, 0);
    for uri in &uris {
        let got = ask(&mut session, "resources/read", json!({ "uri": uri }));
        match got["result"]["contents"][0]["text"].as_str() {
            Some(_) => read += 1,
            // Refused by the read's own rule in this engine's state (no one
            // signed in, no DMX output set): an answer, typed. Not a missing
            // argument (a read that takes any isn't a resource).
            None if matches!(
                got["error"]["data"]["class"].as_str(),
                Some("not_served" | "refused" | "not_allowed" | "conflict")
            ) =>
            {
                refused_reads += 1;
            }
            None => problems.push(format!("resource {uri}: {got}")),
        }
    }
    let prompts = ask(&mut session, "prompts/list", json!({}));
    let mut rendered = 0;
    for prompt in prompts["result"]["prompts"].as_array().expect("prompts") {
        let args: serde_json::Map<String, Value> = prompt["arguments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| (a["name"].as_str().unwrap_or_default().to_owned(), json!("x")))
            .collect();
        let got = ask(&mut session, "prompts/get", json!({ "name": prompt["name"], "arguments": args }));
        if got["result"]["messages"][0]["content"]["text"].is_string() {
            rendered += 1;
        } else {
            problems.push(format!("prompt {}: {got}", prompt["name"]));
        }
    }
    eprintln!(
        "MCP sweep: {} tools called; {answered} answered, {} refused by their own rule {refused:?}, {not_served} not served, {windows} a window's own; {read} of {} resources read ({refused_reads} refused by their own rule), {rendered} prompts rendered",
        CATALOG.len(),
        refused.values().sum::<usize>(),
        uris.len()
    );
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

/// A tool's name for an action: `mixer.set_volume` is `mixer_set_volume`.
fn architect_mcp_tool(name: &str) -> String {
    name.replace('.', "_")
}

/// A made-up venue folder in the venue format: four pars (`36 LED Par
/// Can`) in the group Pars, two moving heads (`Mini Gobo Moving Head
/// Light`) in Heads, one focus point, Centre.
#[expect(clippy::approx_constant, reason = "a quaternion as the venue file writes it, to five digits")]
fn made_up_venue(dir: &std::path::Path) {
    let fixture = |chan: u32, address: u32, model: &str, name: &str, x: f64, z: f64, tags: &[&str]| {
        json!({
            "chan": chan, "address": address, "universe": 1, "global_address": address, "patched": true,
            "manufacturer": "", "model": model, "name": name,
            "position": { "x": x, "y": -2.0, "z": z }, "quat": { "w": 0.70711, "x": 0.70711, "y": 0.0, "z": 0.0 },
            "tags": tags,
        })
    };
    let mut fixtures: Vec<Value> = (0..4)
        .map(|n| {
            fixture(
                n + 1,
                1 + 7 * n,
                "36 LED Par Can",
                &format!("Par {}", n + 1),
                f64::from(n) - 1.5,
                2.5,
                &["Luminaire_LED_Wash", "Pars"],
            )
        })
        .collect();
    fixtures.extend((0..2).map(|n| {
        fixture(
            n + 5,
            101 + 11 * n,
            "Mini Gobo Moving Head Light",
            &format!("Head {}", n + 1),
            f64::from(n) * 2.0 - 1.0,
            3.0,
            &["Luminaire_Beam", "Heads"],
        )
    }));
    let groups = json!([{ "channels": ["1", "2", "3", "4"], "label": "Pars", "target": "1" }, { "channels": ["5", "6"], "label": "Heads", "target": "2" }]);
    let palettes = json!({ "colors": [], "focus": [{ "name": "Centre", "target": { "x": 0.0, "y": 0.6, "z": 1.5 } }] });
    let venue = json!({ "name": "Made-up Hall", "profile": "Ignition", "version": 1 });
    std::fs::create_dir_all(dir).expect("the venue's folder");
    for (file, value) in [
        ("fixtures.json", json!(fixtures)),
        ("groups.json", groups),
        ("palettes.json", palettes),
        ("venue.ig-venue", venue),
    ] {
        std::fs::write(dir.join(file), serde_json::to_string_pretty(&value).unwrap()).expect("a venue file");
    }
}

/// A fresh song lit end to end over MCP, offline, in the recipe's order
/// (#1149) and with only its tool sets (`core,lighting`): Paper Lanterns'
/// form at 120 with its drums as markers; a made-up venue imported by its
/// folder's path; a desk from that rig; the song, the desk and the hits
/// read; a show with a lane per column; every section's presses in one
/// call and the hits on the picks in one more; the check clean and the
/// review passing every rule that applies, the drums' among them.
#[test]
fn a_fresh_song_is_lit_end_to_end_over_mcp() {
    use std::sync::Arc;

    struct Engined(Engine);
    impl action_surface::Runner for Engined {
        fn run(&self, request: Request) -> Result<Option<Value>, Refusal> {
            self.0.run(request)
        }
    }
    let (engine, library) = offline();
    let actions: Arc<dyn architect_surface::Surface> =
        Arc::new(action_surface::ActionSurface::new(Engined(engine), session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()));
    let server = studio_mcp::server(Arc::new(architect_surface::Joined::new(vec![actions, lens])), None);
    let session = std::sync::Mutex::new(studio_mcp::Session::with_sets(["core", "lighting"]));
    let call = |tool: &str, args: Value| -> Value {
        let mut replies = server.handle(
            &mut session.lock().unwrap(),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } }),
        );
        let reply = replies.remove(0);
        assert_eq!(reply["result"]["isError"], false, "{tool} {args}: {reply:#}");
        reply["result"]["structuredContent"].clone()
    };

    // The song: its form, and its drums as a drum track's onsets come in.
    let form = [
        ("Intro", 4),
        ("Verse", 8),
        ("Chorus", 8),
        ("Verse", 8),
        ("Chorus", 8),
        ("Bridge", 4),
        ("Chorus", 8),
        ("Outro", 4),
    ];
    let (mut bar, mut id) = (0, 1);
    for (name, bars) in form {
        call(
            "marker_add_region",
            json!({ "region": { "id": id, "start": f64::from(bar) * 2.0, "end": f64::from(bar + bars) * 2.0, "name": name } }),
        );
        id += 1;
        for n in 0..bars {
            let at = |beat: u32| f64::from(bar + n) * 2.0 + f64::from(beat - 1) * 0.5;
            let (kicks, snare): (&[u32], Option<&str>) = match name {
                "Intro" => (&[1], None),
                "Chorus" => (&[1, 2, 3, 4], Some("snare 90%")),
                "Bridge" => (&[1, 3], None),
                _ => (&[1, 3], Some("snare 60%")),
            };
            let mut marks: Vec<(f64, &str)> = kicks.iter().map(|beat| (at(*beat), "kick")).collect();
            marks.extend(snare.into_iter().flat_map(|snare| [(at(2), snare), (at(4), snare)]));
            if n == 0 && matches!(name, "Chorus" | "Bridge") {
                marks.push((at(1), "crash"));
            }
            for (at, name) in marks {
                call(
                    "marker_add_marker",
                    json!({ "marker": { "id": 1000 + id, "at": at, "name": name } }),
                );
                id += 1;
            }
        }
        bar += bars;
    }

    // 1. The venue, by its folder's path.
    let folder = library.path().join("Made-up Hall");
    made_up_venue(&folder);
    let venue = call("lighting_import_venue", json!({ "venue": folder }));
    assert_eq!(
        (venue["fixtures"].clone(), venue["left_out"].clone()),
        (json!(6), json!([])),
        "{venue:#}"
    );
    // 2. The scheme, then the desk from that rig (refused with no scheme).
    call(
        "palette_add_scheme",
        json!({ "scheme": { "name": "Song", "slots": { "Primary": "Blue", "Accent": "Red" } } }),
    );
    call("palette_set_scheme", json!({ "scheme": "Song" }));
    let made = call("lighting_desk_from_rig", json!({}));
    assert!(
        made["groups"].as_array().is_some_and(|g| g.len() == 2),
        "a line per group: {made:#}"
    );
    let desk = call("lighting_palettes", json!({ "columns_only": true, "full": true }))["desk"]
        .as_array()
        .expect("the desk")
        .clone();
    let column = |group: &str, family: &str| -> (u64, Vec<String>) {
        let found = desk
            .iter()
            .find(|c| c["target"]["group"] == group && c["family"] == family)
            .unwrap_or_else(|| panic!("a {family} column on {group}: {desk:#?}"));
        (
            found["column"].as_u64().unwrap(),
            found["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|e| e["name"].as_str().map(str::to_owned))
                .filter(|n| n != "OFF")
                .collect(),
        )
    };
    let (pars_level, levels) = column("Pars", "intensity");
    let (pars_colour, colours) = column("Pars", "colour");
    let (heads_level, _) = column("Heads", "intensity");
    let (heads_position, positions) = column("Heads", "position");
    let (pars_hits, hit_entries) = column("Pars", "hit");
    assert!(
        levels.contains(&"Full".to_owned())
            && levels.contains(&"Half".to_owned())
            && colours.len() >= 3
            && positions.contains(&"Centre".to_owned()),
        "{desk:#?}"
    );
    // 3. Read: the song and its hits.
    let song = call("lighting_song", json!({}));
    assert_eq!(song["sections"].as_array().map(Vec::len), Some(8));
    let hits = call("lighting_hits", json!({}));
    assert_eq!(hits["counts"]["crash"], 4, "{}", hits["counts"]);
    // 4. A show with a lane per column.
    let lanes = [
        ("Pars level", pars_level),
        ("Pars colour", pars_colour),
        ("Heads level", heads_level),
        ("Heads position", heads_position),
        ("Pars hits", pars_hits),
    ];
    let show = call(
        "lighting_start_show",
        json!({ "lanes": lanes.iter().map(|(name, column)| json!({ "name": name, "column": column })).collect::<Vec<_>>() }),
    );
    let item = show["item"].clone();
    // 5. Every section's presses, in one call: calm verses, full choruses
    // with the heads on Centre, each section its own colour from the one
    // before.
    let press = |lane: u32, section: &str, nth: u32, column: u64, entry: &str| json!({ "lane": lane, "at": { "section": section, "nth": nth }, "press": { "column": column, "entry": entry } });
    let (a, b, c) = (colours[0].as_str(), colours[1].as_str(), colours[2].as_str());
    let mut presses = Vec::new();
    for (section, nth, level, colour, heads) in [
        ("Intro", 1, "Half", c, true),
        ("Verse", 1, "Half", a, false),
        ("Chorus", 1, "Full", b, true),
        ("Verse", 2, "Half", a, false),
        ("Chorus", 2, "Full", b, true),
        ("Bridge", 1, "Full", c, true),
        ("Chorus", 3, "Full", b, true),
        ("Outro", 1, "Half", c, false),
    ] {
        presses.push(press(1, section, nth, pars_level, level));
        presses.push(press(2, section, nth, pars_colour, colour));
        if heads {
            presses.push(press(3, section, nth, heads_level, "Full"));
            presses.push(press(4, section, nth, heads_position, "Centre"));
        }
    }
    call("lighting_place", json!({ "item": item, "placements": presses }));
    // 6. The hits on the picks, in one more.
    let hit = hit_entries.iter().find(|e| *e == "Full").unwrap_or(&hit_entries[0]).clone();
    let picks: Vec<Value> = hits["picks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["onsets"].as_array().unwrap().clone())
        .map(|onset| {
            let at = onset["seconds"].as_f64().unwrap();
            json!({ "lane": 5, "at": { "seconds": [at, at + 0.25] }, "press": { "column": pars_hits, "entry": hit } })
        })
        .collect();
    assert!(
        picks.len() > 20 && picks.len() < 60,
        "the big ones, not every kick: {}",
        picks.len()
    );
    call("lighting_place", json!({ "item": item, "placements": picks }));
    // 7. Checked and reviewed.
    let check = call("lighting_check", json!({ "per_second": 4 }));
    assert_eq!(check["ok"], true, "{:#}", check["findings"]);
    let review = call("lighting_review", json!({}));
    assert_eq!(review["ok"], true, "{review:#}");
    let drums = review["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule"] == "hits_follow_the_drums")
        .unwrap();
    assert_eq!((drums["applies"].clone(), drums["passed"].clone()), (json!(true), json!(true)));
    let unreachable = call("lighting_item_read_unreachable", json!({ "item": item }));
    let unreachable = if unreachable.is_array() {
        unreachable
    } else {
        unreachable["result"].clone()
    };
    assert_eq!(unreachable, json!([]), "every clip a press");
}
