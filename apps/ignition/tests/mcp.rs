//! An agent programming lights through `ignition mcp`, end to end over
//! stdio (docs/ignition/mcp.md): a one-song library made from a recital
//! song whose lighting is in its session (show-import's Out Of The Black
//! fixture), served by `ignition mcp --library`, which starts a headless
//! Ignition of its own on it and stops it when the server ends. Through MCP
//! alone: Ignition's own server, tools and prompts; the set's songs and
//! which are lit; the song read; a Luau effect made and placed; a palette
//! made and placed as a look; a busk look for the Console made by name
//! (steps, cells at an energy step and a focus, renamed and moved, one undo
//! step); the offline check and the stage picture; the song saved; and,
//! served again, the changes still there.
//!
//! The children's home, data and runtime folders are the test's own.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serde_json::{Value, json};

const TITLE: &str = "Out Of The Black";

/// A per-frame effect, as an agent writes one: a crest across the stage
/// once a bar.
const SWEEP: &str = r#"-- a crest rolling across the stage once a bar — a test
return {
	family = "intensity",
	about = "a crest rolling across the stage once a bar — a test",
	kind = "continuous",
	weight = "light",
	tags = { "test" },
	frame = function(ctx, f, p)
		local apart = math.abs(((f.side or 0) + 1) / 2 - ctx.bar_phase)
		return { Dimmer = { rel = math.clamp(1 - apart * 3, 0, 1) - 1 } }
	end,
}
"#;

/// The library: the song (its session, the fixture's) and a setlist of it.
fn library(root: &Path) -> PathBuf {
    let library = root.join("library");
    let song = library.join("Songs").join(TITLE);
    std::fs::create_dir_all(&song).expect("made");
    std::fs::create_dir_all(library.join("Setlists")).expect("made");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/lighting/shows/show-import/fixtures/out-of-the-black.session");
    std::fs::copy(fixture, song.join(format!("{TITLE}.session"))).expect("the fixture");
    std::fs::write(
        song.join(format!("{TITLE}.song")),
        format!("// A song: Studio reads and writes it. Paths are from this file's folder.\nversion 1\nid out-of-the-black\ntitle \"{TITLE}\"\nartist \"Royal Blood\"\nsession \".\"\n"),
    )
    .expect("the song");
    std::fs::write(
        library.join("Setlists/test.setlist"),
        format!("// A setlist: Studio reads and writes it. Songs are named by their id.\nversion 1\nid test\nname \"Test\"\nkind show\nentries (\n    {{id 1, song out-of-the-black, title \"{TITLE}\"}}\n)\n"),
    )
    .expect("the setlist");
    library
}

/// `ignition mcp --library` and a client of it.
struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(root: &Path, runtime: &Path, library: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ignition"))
            .args(["mcp", "--library"])
            .arg(library)
            .args(["--setlist", "test"])
            .env("OTEL_SDK_DISABLED", "true")
            .env("XDG_RUNTIME_DIR", runtime)
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("ignition mcp starts");
        let input = child.stdin.take().expect("its stdin");
        let output = BufReader::new(child.stdout.take().expect("its stdout"));
        let mut mcp = Mcp { child, input, output, next: 0 };
        let init = mcp.ask("initialize", json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" }, "capabilities": {} }));
        assert_eq!(init["serverInfo"]["name"], "Ignition", "{init}");
        assert!(init["instructions"].as_str().unwrap_or_default().contains("lighting_check"), "{init}");
        writeln!(mcp.input, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).expect("sent");
        mcp
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params })).expect("sent");
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).expect("read") > 0, "ignition mcp closed while asked {method}");
            let reply: Value = serde_json::from_str(&line).expect("JSON");
            if reply["id"] == json!(self.next) {
                return reply.get("result").cloned().unwrap_or_else(|| panic!("{method}: {reply}"));
            }
        }
    }

    /// A tool's answer (its text read as JSON), or what refused it.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let result = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let text = result["content"].as_array().and_then(|parts| parts.iter().find(|part| part["type"] == "text")).and_then(|part| part["text"].as_str()).unwrap_or_default().to_owned();
        if result["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    fn must(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone()).unwrap_or_else(|why| panic!("{tool} {args}: {why}"))
    }

    /// The server ends with its stdin; the headless Ignition it started with it.
    fn end(mut self) {
        drop(self.input);
        let status = self.child.wait().expect("it ends");
        assert!(status.success(), "ignition mcp ended {status}");
    }
}

/// Answering control sockets' cards left in the runtime folder.
fn cards(runtime: &Path) -> usize {
    std::fs::read_dir(runtime.join("fts-studio")).map_or(0, |entries| entries.filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().ends_with(".json")).count())
}

#[test]
fn an_agent_programs_a_song_makes_an_effect_and_a_look_checks_saves_and_finds_it_again() {
    let root = tempfile::tempdir().expect("a folder");
    // A short runtime folder: a socket's path has a limit (SUN_LEN).
    let runtime = tempfile::Builder::new().prefix("ign").tempdir_in("/tmp").expect("a runtime folder");
    let library = library(root.path());
    let mut mcp = Mcp::start(root.path(), runtime.path(), &library);

    // Ignition's tools and prompts: the lights, never the mixer or a window.
    let tools: Vec<String> = mcp.ask("tools/list", json!({}))["tools"].as_array().expect("tools").iter().map(|tool| tool["name"].as_str().unwrap_or_default().to_owned()).collect();
    for needed in ["lighting_setlist", "studio_use_song", "lighting_place", "lighting_change", "lighting_check", "lighting_picture", "effect_library_create_effect_file", "project_file_save_session", "transport_play", "lighting_busk_look", "lighting_busk_looks"] {
        assert!(tools.contains(&needed.to_owned()), "{needed} isn't a tool: {tools:?}");
    }
    for never in ["mixer_set_volume", "track_add_track", "studio_look", "workspace_recall_screenset"] {
        assert!(!tools.contains(&never.to_owned()), "{never} is a tool");
    }
    let prompts = mcp.ask("prompts/list", json!({}));
    for job in ["program-a-song", "make-an-effect", "make-a-look", "make-a-busk-look", "update-a-song"] {
        assert!(prompts.to_string().contains(job), "{job}: {prompts}");
    }

    // The set's songs, and which are lit: this one, in its session.
    let set = mcp.must("lighting_setlist", json!({}));
    assert_eq!(set["songs"].as_array().map(Vec::len), Some(1), "{set}");
    assert_eq!(set["songs"][0]["title"], TITLE);
    assert_eq!(set["songs"][0]["show"]["kind"], "in_the_session", "{set}");
    assert!(set["songs"][0]["lit"]["clips"].as_u64().unwrap_or(0) > 0, "{set}");
    assert_eq!(set["lit"], 1);

    // Read it.
    mcp.must("studio_use_song", json!({ "song": TITLE }));
    let song = mcp.must("lighting_song", json!({}));
    // An RGB group: it makes any colour (a wheel's renders its nearest).
    let rig = mcp.must("lighting_rig", json!({}));
    let group = rig["groups"].as_array().and_then(|groups| groups.iter().find(|g| g["name"] == "Wall Bars").or(groups.first())).and_then(|g| g["name"].as_str()).expect("a group").to_owned();
    // The longest lighting item, and the first section of 4 s or more in it.
    let shows = mcp.must("lighting_shows", json!({}));
    let span = |item: &Value| (item["from"].as_f64().unwrap_or(0.0), item["to"].as_f64().unwrap_or(0.0));
    let longest = shows["items"].as_array().and_then(|items| items.iter().max_by(|a, b| (span(a).1 - span(a).0).total_cmp(&(span(b).1 - span(b).0)))).expect("a lighting item").clone();
    let (item, (item_from, item_to)) = (longest["item"].as_u64().expect("its id"), span(&longest));
    let seconds = |section: &Value| (section["start"]["seconds"].as_f64().unwrap_or(0.0), section["end"]["seconds"].as_f64().unwrap_or(0.0));
    let section = song["sections"].as_array().into_iter().flatten().find(|s| seconds(s).0 >= item_from && seconds(s).1 <= item_to && seconds(s).1 - seconds(s).0 >= 4.0).expect("a section in it").clone();
    let (from, to) = seconds(&section);
    let bar = section["start"]["bar"].as_u64().expect("a bar") + 1;

    // An effect: one that doesn't load is refused with its line; then made.
    let broken = mcp.call("effect_library_create_effect_file", json!({ "name": "test sweep", "source": SWEEP.replace("math.abs(", "math.abs(/") })).expect_err("refused");
    assert!(broken.contains("didn't load"), "{broken}");
    mcp.must("effect_library_create_effect_file", json!({ "name": "test sweep", "source": SWEEP }));

    // A palette, and a look and the effect over the section, each on a lane of its own.
    mcp.must("palette_add_palette", json!({ "palette": { "name": "Test Teal", "body": { "kind": "colour", "red": 0.0, "green": 0.75, "blue": 0.65 } } }));
    let lanes = mcp.must("lighting_add_lane", json!({ "item": item, "lanes": [{ "name": "Agent look", "target": { "group": group } }, { "name": "Agent fx", "target": { "group": group } }] }));
    let (look, fx) = (lanes["lanes"][0]["lane"].clone(), lanes["lanes"][1]["lane"].clone());
    // The library's effect is placed on a song that isn't open (the library is the app's).
    mcp.must(
        "lighting_place",
        json!({ "item": item, "placements": [
            { "lane": look, "at": { "seconds": [from, to] }, "look": { "colour": "Test Teal", "level": 1.0 }, "priority": 4 },
            { "lane": fx, "at": { "seconds": [from, to] }, "effect": { "effect": "test sweep", "bars": 1 }, "priority": 4 },
        ] }),
    );

    // Checked with no rig: the colour renders as pressed; the stage pictured.
    let check = mcp.must("lighting_check", json!({ "from": from, "to": to }));
    let teal = check["colours"].as_array().into_iter().flatten().find(|c| c["pressed"] == "Test Teal" && c["group"] == group.as_str());
    assert!(teal.is_some_and(|c| c["as_pressed"].as_f64().unwrap_or(0.0) > 0.5), "{}", check["colours"]);
    let picture = mcp.ask("tools/call", json!({ "name": "lighting_picture", "arguments": { "bar": bar, "width": 64, "height": 64 } }));
    assert!(picture["content"].as_array().into_iter().flatten().any(|part| part["type"] == "image"), "a picture: {picture}");

    // A busk look for the Console, by name: a desk made from the rig (the
    // song has none), the group's columns read, a look made with two steps
    // and recorded at each, another made, the first renamed and moved
    // ahead of it, which one undo takes back whole.
    if mcp.must("lighting_palettes", json!({ "columns_only": true }))["columns"] == 0 {
        mcp.must("lighting_desk_from_rig", json!({ "without_scheme": true }));
    }
    let desk = mcp.must("lighting_palettes", json!({ "group": group, "columns_only": true }));
    let column = |family: &str| desk["desk"].as_array().into_iter().flatten().find(|c| c["family"] == family).map(|c| (c["name"].as_str().unwrap_or_default().to_owned(), c["entries"][0].as_str().unwrap_or_default().to_owned())).unwrap_or_else(|| panic!("a {family} column on {group}: {desk}"));
    let ((colour, hue), (level, step)) = (column("colour"), column("intensity"));
    let made = mcp.must(
        "lighting_busk_look",
        json!({ "look": "Agent Wall", "steps": [{ "name": "Glow", "at": 0.2 }, { "name": "Peak", "at": 1.0 }], "cells": [
            { "step": "Glow", "focus": "all", "columns": [{ "column": colour, "entries": [hue] }, { "column": level, "entries": [step], "level": 0.4 }] },
            { "step": "Peak", "focus": "lead", "columns": [{ "column": colour, "entries": [hue] }, { "column": level, "entries": [step] }] },
        ] }),
    );
    assert_eq!((made["made"].clone(), made["cells"].as_array().map(Vec::len)), (json!(true), Some(2)), "{made}");
    let wrong = mcp.call("lighting_busk_look", json!({ "look": "Agent Wall", "cells": [{ "columns": [{ "column": colour, "entries": ["No Such Colour"] }] }] })).expect_err("refused");
    assert!(wrong.contains(&hue), "the refusal names the column's entries: {wrong}");
    mcp.must("lighting_busk_look", json!({ "look": "Agent Walk-in", "cells": [{ "columns": [{ "column": level, "entries": [step], "level": 0.2 }] }] }));
    let at = |mcp: &mut Mcp, name: &str| mcp.must("lighting_busk_looks", json!({}))["looks"].as_array().into_iter().flatten().position(|l| l["name"] == name);
    let wall = at(&mut mcp, "Agent Wall").expect("made");
    let moved = mcp.must("lighting_busk_look", json!({ "look": "Agent Walk-in", "index": wall, "rename": "Agent Walk In" }));
    assert_eq!(moved["index"], json!(wall), "{moved}");
    assert_eq!(at(&mut mcp, "Agent Wall"), Some(wall + 1));
    mcp.must("history_undo", json!({}));
    assert_eq!((at(&mut mcp, "Agent Walk-in"), at(&mut mcp, "Agent Wall")), (Some(wall + 1), Some(wall)), "one undo took the rename and the move back");

    // Saved, and the server's headless Ignition gone with it.
    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    mcp.end();
    assert_eq!(cards(runtime.path()), 0, "the headless Ignition it started is stopped");
    let text = std::fs::read_to_string(library.join("Songs").join(TITLE).join(format!("{TITLE}.session"))).expect("the session");
    assert!(text.contains("test sweep") && text.contains("Test Teal"), "saved in the session");

    // Served again: the change is there.
    let mut again = Mcp::start(root.path(), runtime.path(), &library);
    again.must("studio_use_song", json!({ "song": TITLE }));
    let shows = again.must("lighting_shows", json!({})).to_string();
    assert!(shows.contains("test sweep") && shows.contains("Test Teal"), "found again: {}", &shows[..shows.len().min(600)]);
    let looks = again.must("lighting_busk_looks", json!({}));
    let wall = looks["looks"].as_array().into_iter().flatten().find(|l| l["name"] == "Agent Wall").unwrap_or_else(|| panic!("the busk look found again: {looks}"));
    assert_eq!((wall["steps"][1]["name"].clone(), wall["cells"].as_array().map(Vec::len)), (json!("Peak"), Some(2)), "{wall}");
    again.end();
}
