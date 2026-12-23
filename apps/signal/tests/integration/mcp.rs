//! An agent working the rig through `signal mcp`, end to end over stdio
//! (docs/signal/mcp.md): build a rig, make a preset, program a song's
//! changes, check a rig, and attach to a running Signal and never another
//! app. Each job runs against a copy of a real recital song's session
//! (the vault's, read only, when this machine has it: `SIGNAL_RECITAL`
//! names its folder; else the repo's copy of a recital song), copied into
//! a library under `target/`, served by `signal mcp --library`, which
//! starts a headless Signal of its own on it and stops it when the server
//! ends. The vault and the session files in it are never written.
//!
//! The children's home, data and runtime folders are the test's own.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use mcp_client::Mcp;
use serde_json::{Value, json};

/// Where the recital's songs are, unless `SIGNAL_RECITAL` says.
const VAULT: &str = "/run/media/Development/vaults/studio-demo/recital-songs";
/// The song of it the tests copy: its folder in the vault, its title.
const SONG: (&str, &str) = ("fire", "Fire");
/// When the vault isn't here: the repo's copy of a recital song.
const FIXTURE: (&str, &str) = (
    "../../features/lighting/shows/show-import/fixtures/out-of-the-black.session",
    "Out Of The Black",
);

/// A folder of the test's own under `target/`.
fn scratch() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(base).expect("target/tmp");
    tempfile::Builder::new()
        .prefix("signal-mcp-")
        .tempdir_in(base)
        .expect("a folder under target/")
}

/// The session text of a real song: the vault's (its one `.session`, read
/// only), else the repo's copy. And the title it goes by.
fn real_session() -> (PathBuf, &'static str) {
    let vault = std::env::var_os("SIGNAL_RECITAL").map_or_else(|| PathBuf::from(VAULT), PathBuf::from);
    let found = std::fs::read_dir(vault.join(SONG.0)).ok().and_then(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension == "session") && path.is_file())
    });
    match found {
        Some(path) => (path, SONG.1),
        None => {
            eprintln!(
                "signal mcp tests: the vault's {} isn't here: the repo's copy of a recital song stands in",
                SONG.0
            );
            (Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE.0), FIXTURE.1)
        }
    }
}

/// The library: the song (its session copied, nothing else of its folder)
/// and a setlist of it.
fn library(root: &Path) -> (PathBuf, &'static str) {
    let (session, title) = real_session();
    let library = root.join("library");
    let song = library.join("Songs").join(title);
    std::fs::create_dir_all(&song).expect("made");
    std::fs::create_dir_all(library.join("Setlists")).expect("made");
    std::fs::copy(&session, song.join(format!("{title}.session"))).expect("the session copied");
    std::fs::write(
        song.join(format!("{title}.song")),
        format!("// A song: Studio reads and writes it. Paths are from this file's folder.\nversion 1\nid test-song\ntitle \"{title}\"\nartist \"Test\"\nsession \".\"\n"),
    )
    .expect("the song");
    std::fs::write(
        library.join("Setlists/test.setlist"),
        format!("// A setlist: Studio reads and writes it. Songs are named by their id.\nversion 1\nid test\nname \"Test\"\nkind show\nentries (\n    {{id 1, song test-song, title \"{title}\"}}\n)\n"),
    )
    .expect("the setlist");
    (library, title)
}

/// A server's environment: its own home, data and (short) runtime folders.
fn isolate(command: &mut Command, root: &Path, runtime: &Path) {
    command
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", runtime)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"));
}

/// A short runtime folder: a socket's path has a limit (SUN_LEN).
fn runtime() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("sig").tempdir_in("/tmp").expect("a runtime folder")
}

/// `signal mcp --library <library> --setlist test` started, and a client of it.
fn start(root: &Path, runtime: &Path, library: &Path) -> Mcp {
    let mut command = Command::new(env!("CARGO_BIN_EXE_signal"));
    command.args(["mcp", "--library"]).arg(library).args(["--setlist", "test"]);
    isolate(&mut command, root, runtime);
    started(command)
}

/// `command` (a `signal mcp`) started, and a client of it.
fn started(command: Command) -> Mcp {
    let mcp = Mcp::start(command);
    assert_eq!(mcp.init["serverInfo"]["name"], "Signal", "{}", mcp.init);
    assert!(
        mcp.init["instructions"].as_str().unwrap_or_default().contains("signal_change"),
        "{}",
        mcp.init
    );
    mcp
}

/// Answering control sockets' cards left in the runtime folder.
fn cards(runtime: &Path) -> usize {
    std::fs::read_dir(runtime.join("fts-studio")).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".json"))
            .count()
    })
}

/// The first two tracks nothing is under (a rig goes on a track that plays
/// something, not on a folder), by id.
fn two_tracks(mcp: &mut Mcp) -> (u64, u64) {
    let project = mcp.must("read_get_project", json!({}));
    let tracks = project["tracks"].as_array().expect("tracks");
    let parents: Vec<&Value> = tracks
        .iter()
        .map(|track| &track["parent"])
        .filter(|parent| !parent.is_null())
        .collect();
    let mut leaves = tracks
        .iter()
        .filter(|track| !parents.contains(&&track["id"]))
        .filter_map(|track| track["id"].as_u64());
    (leaves.next().expect("a track"), leaves.next().expect("a second track"))
}

/// A block of `kind` as the agent adds it.
fn block(id: u64, kind: &str, name: &str) -> Value {
    json!({ "id": id.to_string(), "kind": { "signal": kind }, "name": name })
}

/// A chain's blocks, in order, as `effects_read_get_chain` answers them (a
/// track with no chain has none: it is refused as having no effects).
fn blocks(mcp: &mut Mcp, track: u64) -> Vec<Value> {
    mcp.call("effects_read_get_chain", json!({ "owner": { "track": track } }))
        .map_or_else(
            |_| Vec::new(),
            |chain| chain["chain"]["lanes"][0]["blocks"].as_array().cloned().unwrap_or_default(),
        )
}

fn parameter(mcp: &mut Mcp, track: u64, block: u64, parameter: &str) -> Option<f64> {
    mcp.must(
        "effects_read_get_block",
        json!({ "owner": { "track": track }, "layer": "Main", "block": block.to_string() }),
    )["block"]["params"][parameter]
        .as_f64()
}

/// The tools and prompts Signal offers: the rig, never the lights or the
/// mixer's faders.
#[test]
fn signal_offers_its_tools_and_prompts_and_never_the_lights_or_the_faders() {
    let root = scratch();
    let runtime = runtime();
    let (library, _) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    let tools: Vec<String> = mcp.ask("tools/list", json!({}))["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    for needed in [
        "studio_use_song",
        "effects_add_block",
        "effects_set_block_parameter",
        "effects_read_list_chains",
        "effects_read_get_chain",
        "presets_save_chain_preset",
        "presets_load_chain_preset",
        "mix_snapshot_take_snapshot",
        "mix_snapshot_recall_snapshot",
        "routing_set_send_level",
        "project_file_save_session",
        "history_undo",
    ] {
        assert!(tools.contains(&needed.to_owned()), "{needed} isn't a tool: {tools:?}");
    }
    for never in [
        "mixer_set_volume",
        "track_add_track",
        "studio_look",
        "workspace_recall_screenset",
        "lighting_place",
        "palette_add_palette",
        "desk_add_look",
    ] {
        assert!(!tools.contains(&never.to_owned()), "{never} is a tool");
    }
    let prompts = mcp.ask("prompts/list", json!({}));
    for job in ["build-a-rig", "make-a-preset", "program-song-changes", "check-a-rig"] {
        assert!(prompts.to_string().contains(job), "{job}: {prompts}");
    }
    // On request: the rest of the chain's actions.
    mcp.must("tools", json!({ "sets": ["signal_layers"] }));
    let more: Vec<String> = mcp.ask("tools/list", json!({}))["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(
        more.contains(&"effects_add_layer".to_owned()),
        "signal_layers adds layers: {more:?}"
    );
    mcp.end();
    assert_eq!(cards(runtime.path()), 0, "the headless Signal it started is stopped");
}

/// build-a-rig: blocks added in order, their settings, read back, refusals
/// that say what to read, saved, and found again by a fresh server.
#[test]
fn an_agent_builds_a_rig_reads_it_back_saves_it_and_finds_it_again() {
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));
    let (guitar, _) = two_tracks(&mut mcp);
    let owner = json!({ "track": guitar });

    // What is there: no chain on this track yet.
    let before = mcp.must("effects_read_list_chains", json!({}));
    assert!(
        before["chains"]
            .as_array()
            .is_some_and(|chains| chains.iter().all(|chain| chain["owner"] != owner)),
        "{before}"
    );

    // Refused, with what to read: a layer that isn't there, a block id that isn't a number, a track that isn't.
    let layer = mcp
        .call(
            "effects_add_block",
            json!({ "owner": owner, "layer": "Nope", "block": block(90_001, "eq", "") }),
        )
        .expect_err("refused");
    assert!(layer.contains("no layer Nope"), "{layer}");
    let id = mcp
        .call(
            "effects_add_block",
            json!({ "owner": owner, "layer": "Main", "block": { "id": "eq", "kind": { "signal": "eq" } } }),
        )
        .expect_err("refused");
    assert!(id.contains("decimal"), "{id}");
    let track = mcp
        .call(
            "effects_add_block",
            json!({ "owner": { "track": 4_000_000_000_u64 }, "layer": "Main", "block": block(90_001, "eq", "") }),
        )
        .expect_err("refused");
    assert!(track.contains("isn't there"), "{track}");
    // A kind nobody makes, named with the nearest there is.
    let kind = mcp
        .call(
            "effects_add_block",
            json!({ "owner": owner, "layer": "Main", "block": block(90_001, "compressor", "Leveller") }),
        )
        .expect_err("refused");
    assert!(kind.contains("no effect compressor") && kind.contains("comp"), "{kind}");
    assert!(blocks(&mut mcp, guitar).is_empty(), "nothing was added by a refused call");

    // Built as one undo step: an EQ, a compressor, a plate-ish reverb.
    mcp.must(
        "batch",
        json!({ "label": "Rig: acoustic", "calls": [
            { "name": "effects.add_block", "args": { "owner": owner, "layer": "Main", "block": block(90_001, "eq", "Warm EQ") } },
            { "name": "effects.add_block", "args": { "owner": owner, "layer": "Main", "block": block(90_002, "comp", "Leveller") } },
            { "name": "effects.add_block", "args": { "owner": owner, "layer": "Main", "block": block(90_003, "reverb", "Room") } },
        ] }),
    );
    mcp.must(
        "effects_set_block_parameter",
        json!({ "owner": owner, "layer": "Main", "block": "90003", "parameter": "mix", "value": 0.25 }),
    );
    mcp.must(
        "effects_set_block_wet",
        json!({ "owner": owner, "layer": "Main", "block": "90003", "wet": 0.8 }),
    );
    mcp.must(
        "effects_bypass_block",
        json!({ "owner": owner, "layer": "Main", "block": "90002", "bypass": true }),
    );
    // A parameter it hasn't, named with the ones it has.
    let parameter_refused = mcp
        .call(
            "effects_set_block_parameter",
            json!({ "owner": owner, "layer": "Main", "block": "90003", "parameter": "decya", "value": 0.5 }),
        )
        .expect_err("refused");
    assert!(
        parameter_refused.contains("no parameter decya") && parameter_refused.contains("did you mean decay"),
        "{parameter_refused}"
    );
    let chain = blocks(&mut mcp, guitar);
    let ids: Vec<&str> = chain.iter().filter_map(|block| block["id"].as_str()).collect();
    assert_eq!(ids, ["90001", "90002", "90003"], "{chain:?}");
    assert_eq!(
        (chain[1]["bypass"].clone(), chain[2]["name"].clone()),
        (json!(true), json!("Room")),
        "{chain:?}"
    );
    assert_eq!(parameter(&mut mcp, guitar, 90_003, "mix"), Some(0.25));
    // The id is the project's: another chain can't take it.
    let (_, other) = two_tracks(&mut mcp);
    let taken = mcp
        .call(
            "effects_add_block",
            json!({ "owner": { "track": other }, "layer": "Main", "block": block(90_001, "eq", "") }),
        )
        .expect_err("refused");
    assert!(taken.contains("already a block 90001 in the project"), "{taken}");

    // One undo step took back the batch whole? Not asked: the reverb is moved first, then undone.
    mcp.must(
        "effects_move_block",
        json!({ "owner": owner, "layer": "Main", "block": "90003", "to": 0 }),
    );
    assert_eq!(blocks(&mut mcp, guitar)[0]["id"], "90003");
    mcp.must("history_undo", json!({}));
    assert_eq!(blocks(&mut mcp, guitar)[0]["id"], "90001", "undo took the move back");

    // Saved, and the headless Signal gone with the server.
    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    mcp.end();
    assert_eq!(cards(runtime.path()), 0, "the headless Signal it started is stopped");

    // Served again: the rig is there, its values with it.
    let mut again = start(root.path(), runtime.path(), &library);
    again.must("studio_use_song", json!({ "song": title }));
    let chain = blocks(&mut again, guitar);
    assert_eq!(
        chain.iter().filter_map(|block| block["id"].as_str()).collect::<Vec<_>>(),
        ["90001", "90002", "90003"],
        "{chain:?}"
    );
    assert_eq!(parameter(&mut again, guitar, 90_003, "mix"), Some(0.25));
    again.end();
}

/// make-a-preset: a chain saved as a preset, put on another track, renamed,
/// and deleted.
#[test]
fn an_agent_saves_a_chain_as_a_preset_puts_it_on_another_track_renames_and_deletes_it() {
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("tools", json!({ "sets": ["signal_chain"] }));
    mcp.must("studio_use_song", json!({ "song": title }));
    let (guitar, second) = two_tracks(&mut mcp);
    let owner = json!({ "track": guitar });
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(91_001, "eq", "Warm EQ") }),
    );
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(91_002, "reverb", "Room") }),
    );
    mcp.must(
        "effects_set_block_parameter",
        json!({ "owner": owner, "layer": "Main", "block": "91002", "parameter": "mix", "value": 0.4 }),
    );

    // Saved: the answer lists every preset, this one with its blocks.
    let saved = mcp.must(
        "presets_save_chain_preset",
        json!({ "owner": owner, "id": "acoustic-wide", "name": "Acoustic Wide" }),
    );
    let preset = saved["chains"]
        .as_array()
        .and_then(|chains| chains.iter().find(|chain| chain["id"] == "acoustic-wide"))
        .unwrap_or_else(|| panic!("the preset is listed: {saved}"));
    assert_eq!(preset["name"], "Acoustic Wide");
    assert_eq!(preset["chain"]["lanes"][0]["blocks"].as_array().map(Vec::len), Some(2), "{preset}");
    // One block alone, too.
    let one = mcp.must(
        "presets_save_block_preset",
        json!({ "owner": owner, "layer": "Main", "block": "91002", "id": "room-40", "name": "Room 40" }),
    );
    assert!(
        one["blocks"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["id"] == "room-40")),
        "{one}"
    );

    // Loaded: it answers the preset's chain and (today) puts it nowhere; put on
    // another track with the blocks numbered afresh (a block's id is the project's).
    let mut chain = mcp.must(
        "presets_load_chain_preset",
        json!({ "owner": { "track": second }, "id": "acoustic-wide" }),
    );
    assert!(
        mcp.call("effects_read_get_chain", json!({ "owner": { "track": second } })).is_err(),
        "a load alone changes no chain (today)"
    );
    for (number, block) in chain["lanes"][0]["blocks"].as_array_mut().expect("blocks").iter_mut().enumerate() {
        block["id"] = json!((91_101 + number).to_string());
    }
    mcp.must("effects_replace_chain", json!({ "owner": { "track": second }, "chain": chain }));
    let there = blocks(&mut mcp, second);
    assert_eq!(
        there.iter().filter_map(|block| block["id"].as_str()).collect::<Vec<_>>(),
        ["91101", "91102"],
        "{there:?}"
    );
    let kinds = |blocks: &[Value]| {
        blocks
            .iter()
            .map(|block| block["kind"]["signal"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&there), ["eq", "reverb"], "{there:?}");
    assert_eq!(there[1]["params"]["mix"], json!(0.4));

    // Refused, naming what to read: a preset that isn't there.
    let missing = mcp
        .call(
            "presets_load_chain_preset",
            json!({ "owner": { "track": second }, "id": "no-such" }),
        )
        .expect_err("refused");
    assert!(missing.contains("no preset no-such") || missing.contains("no-such"), "{missing}");

    // Renamed, then deleted: the list follows.
    mcp.must("presets_rename_preset", json!({ "id": "acoustic-wide", "name": "Acoustic Wider" }));
    let renamed = mcp.must(
        "presets_save_chain_preset",
        json!({ "owner": owner, "id": "acoustic-keep", "name": "Keep" }),
    );
    let names: Vec<&str> = renamed["chains"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chain| chain["name"].as_str())
        .collect();
    assert!(names.contains(&"Acoustic Wider") && names.contains(&"Keep"), "{names:?}");
    mcp.must("presets_delete_preset", json!({ "id": "acoustic-wide" }));
    let gone = mcp
        .call(
            "presets_load_chain_preset",
            json!({ "owner": { "track": second }, "id": "acoustic-wide" }),
        )
        .expect_err("deleted");
    assert!(gone.contains("acoustic-wide"), "{gone}");
    mcp.end();
}

/// program-song-changes: a scene per section (a mix snapshot of the chains'
/// settings), recalled by number, the sections read from the song, saved,
/// and found again.
#[test]
fn an_agent_programs_a_songs_changes_as_scenes_per_section_and_finds_them_again() {
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));
    let (guitar, _) = two_tracks(&mut mcp);
    let owner = json!({ "track": guitar });

    // The sections, in order, from the song itself.
    let chart = mcp.must("read_get_chart", json!({}));
    let sections: Vec<String> = chart["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|section| section["name"].as_str())
        .map(str::to_owned)
        .collect();
    assert!(sections.len() >= 2, "a song with sections: {chart}");

    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(92_001, "reverb", "Room") }),
    );
    // A scene per section: the first two, each with its own reverb mix.
    let mix = [0.1, 0.6];
    for (scene, (section, mix)) in sections.iter().zip(mix).enumerate() {
        mcp.must(
            "effects_set_block_parameter",
            json!({ "owner": owner, "layer": "Main", "block": "92001", "parameter": "mix", "value": mix }),
        );
        mcp.must("mix_snapshot_take_snapshot", json!({ "id": scene + 1, "name": section }));
    }
    // Recalled by number, in any order: the settings follow.
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 1 }));
    assert_eq!(parameter(&mut mcp, guitar, 92_001, "mix"), Some(0.1));
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 2 }));
    assert_eq!(parameter(&mut mcp, guitar, 92_001, "mix"), Some(0.6));
    // A scene changed on purpose: updated, and recalled as it now is.
    mcp.must(
        "effects_set_block_parameter",
        json!({ "owner": owner, "layer": "Main", "block": "92001", "parameter": "mix", "value": 0.7 }),
    );
    mcp.must("mix_snapshot_update_snapshot", json!({ "id": 2 }));
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 1 }));
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 2 }));
    assert_eq!(parameter(&mut mcp, guitar, 92_001, "mix"), Some(0.7));
    // Renamed, and the one that isn't there refused.
    mcp.must(
        "mix_snapshot_rename_snapshot",
        json!({ "id": 2, "name": format!("{} (open)", sections[1]) }),
    );
    let none = mcp.call("mix_snapshot_recall_snapshot", json!({ "id": 99 })).expect_err("refused");
    assert!(!none.is_empty(), "a refusal that says why");

    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    mcp.end();

    // Served again: the scenes are the song's, and recall as they were.
    let mut again = start(root.path(), runtime.path(), &library);
    again.must("studio_use_song", json!({ "song": title }));
    let snapshots = again.must("read_get_project", json!({}))["snapshots"].clone();
    assert!(
        snapshots.to_string().contains(&format!("{} (open)", sections[1])) && snapshots.to_string().contains(&sections[0]),
        "found again: {snapshots}"
    );
    again.must("mix_snapshot_recall_snapshot", json!({ "id": 1 }));
    assert_eq!(parameter(&mut again, guitar, 92_001, "mix"), Some(0.1));
    again.end();
}

/// The song's session text with `from` written as `to`: as an older (or a
/// newer) app saved it.
fn rewritten(library: &Path, title: &str, from: &str, to: &str) {
    let path = library.join("Songs").join(title).join(format!("{title}.session"));
    let text = std::fs::read_to_string(&path).expect("the session's text");
    assert!(text.contains(from), "{from} is in {}", path.display());
    std::fs::write(&path, text.replace(from, to)).expect("written");
}

/// check-a-rig: what an agent reads to find what's wrong, without a
/// refusal telling it: a kind that doesn't exist (in a session saved with
/// it), a plug-in, a block that's off, a send that goes nowhere; the one
/// send it may change.
#[test]
fn an_agent_checks_a_rig_for_kinds_that_do_not_exist_plugins_blocks_off_and_routing() {
    const OWN: [&str; 17] = [
        "reverb",
        "delay",
        "eq",
        "comp",
        "gate",
        "limiter",
        "saturation",
        "modulation",
        "pitch",
        "unison",
        "transient",
        "mic-modeling",
        "drum-trigger",
        "nam",
        "amp-sim",
        "synth",
        "sampler",
    ];
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));
    let (first, second) = two_tracks(&mut mcp);
    let owner = json!({ "track": first });
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(93_001, "eq", "Fine") }),
    );
    // A kind nobody makes: refused of an agent now, and opened as it is in a session that has it.
    let refused = mcp
        .call(
            "effects_add_block",
            json!({ "owner": owner, "layer": "Main", "block": block(93_002, "flanger-9000", "Typo") }),
        )
        .expect_err("refused");
    assert!(
        refused.contains("no effect flanger-9000") && refused.contains("modulation"),
        "{refused}"
    );
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(93_002, "de-esser", "Typo") }),
    );
    mcp.must("project_file_save_session", json!({}));
    mcp.end();
    rewritten(&library, title, "fts:de-esser", "fts:flanger-9000");
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));
    mcp.must("effects_add_block", json!({ "owner": owner, "layer": "Main", "block": { "id": "93003", "kind": { "plugin": { "format": "vst3", "id": "no-such-plugin", "name": "Ghost Amp" } } } }));
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Main", "block": block(93_004, "limiter", "Off") }),
    );
    mcp.must(
        "effects_bypass_block",
        json!({ "owner": owner, "layer": "Main", "block": "93004", "bypass": true }),
    );
    mcp.must(
        "effects_add_block",
        json!({ "owner": { "track": second }, "layer": "Main", "block": block(93_005, "delay", "Echo") }),
    );

    // The check, as the prompt says to make it: every chain, every block.
    let all = mcp.must("effects_read_list_chains", json!({}));
    let mut problems: Vec<(String, &str)> = Vec::new();
    for chain in all["chains"].as_array().expect("chains") {
        for block in chain["chain"]["lanes"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|lane| lane["blocks"].as_array().into_iter().flatten())
        {
            let id = block["id"].as_str().unwrap_or_default().to_owned();
            if let Some(kind) = block["kind"]["signal"].as_str()
                && !OWN.contains(&kind)
            {
                problems.push((id.clone(), "no such kind"));
            }
            if block["kind"]["plugin"].is_object() && block["unloaded"] != true {
                problems.push((id.clone(), "a plug-in this machine may not have"));
            }
            if block["bypass"] == true {
                problems.push((id, "off"));
            }
        }
    }
    assert_eq!(
        problems,
        [
            ("93002".to_owned(), "no such kind"),
            ("93003".to_owned(), "a plug-in this machine may not have"),
            ("93004".to_owned(), "off")
        ],
        "{all}"
    );
    // A plug-in marked unloaded is known to be off: it leaves the list.
    mcp.must(
        "effects_set_block_unloaded",
        json!({ "owner": owner, "layer": "Main", "block": "93003", "unloaded": true }),
    );
    let ghost = mcp.must(
        "effects_read_get_block",
        json!({ "owner": owner, "layer": "Main", "block": "93003" }),
    );
    assert_eq!(ghost["block"]["unloaded"], true, "{ghost}");
    // Levels: a block's analysis is read (none yet: said so, not refused).
    let analysis = mcp.must(
        "effects_read_get_block_analysis",
        json!({ "owner": owner, "layer": "Main", "block": "93001" }),
    );
    assert!(analysis["analysis"].is_null(), "{analysis}");

    // Routing: each send reaches a track there is; one's level changed and read back.
    let project = mcp.must("read_get_project", json!({}));
    let tracks: Vec<u64> = project["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|track| track["id"].as_u64())
        .collect();
    let sends = project["sends"].as_array().cloned().unwrap_or_default();
    for send in &sends {
        let to = &send["to"]["track"]["track"];
        assert!(
            to.is_null() || to.as_u64().is_some_and(|to| tracks.contains(&to)),
            "a send to a track that isn't there: {send}"
        );
    }
    match sends.first() {
        Some(send) => {
            let id = send["id"].clone();
            mcp.must("routing_set_send_level", json!({ "id": id, "gain": 0.5 }));
            let after = mcp.must("read_get_project", json!({}));
            let level = after["sends"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|send| send["id"] == id)
                .map(|send| send["gain"].clone());
            assert_eq!(level, Some(json!(0.5)), "the send's level read back");
        }
        None => eprintln!("signal mcp tests: this song has no sends: routing's change isn't exercised"),
    }
    mcp.end();
}

/// A control socket that answers as another app of the family.
struct Fake;
impl agent_socket::Host for Fake {
    fn run(&self, _: Option<usize>, _: actions::Request) -> Result<Option<Value>, actions::Refusal> {
        Ok(None)
    }
    fn windows(&self) -> Value {
        json!([])
    }
    fn look(&self, _: Option<usize>, _: agent_socket::Look) -> Result<Value, String> {
        Err("a fake".into())
    }
}

/// Attach: the newest running *Signal*, never a Studio or another app
/// beside it, a newer one included; none running says which are; `--start` starts one.
#[test]
fn signal_mcp_attaches_to_a_running_signal_and_never_to_another_app() {
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let folder = runtime.path().join("fts-studio");
    let fake = |app: &str| agent_socket::serve(std::sync::Arc::new(Fake), app, &folder, None).expect("a card");
    let attach = |extra: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_signal"));
        command.arg("mcp").args(extra);
        isolate(&mut command, root.path(), runtime.path());
        command
            .env("STUDIO_SONGS", library.join("Songs"))
            .env("STUDIO_SETLISTS", library.join("Setlists"));
        command
    };

    // Only another app running: no Signal, and it says which is running.
    let studio = fake("Studio");
    let refused = attach(&[]).stdin(Stdio::null()).output().expect("runs");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("no Signal is running") && said.contains("Studio") && said.contains("signal mcp --start"),
        "{said}"
    );
    drop(studio);

    // `--start`: a headless Signal started and attached to; it keeps running.
    let mut signal = started(attach(&["--start"]));
    assert!(signal.tools().contains(&"effects_add_block".to_owned()));
    let stderr = signal.end();
    let pid: u32 = stderr
        .split("started a headless Signal, process ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|pid| pid.trim_end_matches(',').parse().ok())
        .unwrap_or_else(|| panic!("it says which process it started: {stderr}"));

    // A Studio newer than the Signal is on the machine now: the next server still attaches to the Signal.
    let newer = fake("Studio");
    let mut again = started(attach(&[]));
    again.must("studio_use_song", json!({ "song": title }));
    let project = again.must("read_get_project", json!({}));
    assert!(
        project["tracks"].as_array().is_some_and(|tracks| !tracks.is_empty()),
        "the Signal's song is open to it"
    );
    let said = again.end();
    assert!(said.contains(&format!("attached to Signal, process {pid}")), "{said}");
    drop(newer);

    // The headless Signal it started stays up until stopped; stop it.
    // SAFETY: a signal to the child this test's server started, by the pid it printed.
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
}

/// A section of the song as `signal_song` gives it: its name, which of
/// that name, its bar and where it starts in seconds.
struct Section {
    name: String,
    nth: u64,
    bar: u64,
    seconds: f64,
}

fn sections(mcp: &mut Mcp) -> Vec<Section> {
    let song = mcp.must("signal_song", json!({}));
    song["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|section| Section {
            name: section["start"]["section"].as_str().expect("a name").to_owned(),
            nth: section["start"]["nth"].as_u64().expect("its nth"),
            bar: section["start"]["bar"].as_u64().expect("its bar"),
            seconds: section["start"]["seconds"].as_f64().expect("its seconds"),
        })
        .collect()
}

/// The patch the engine is playing on the rig's track now, by its id.
fn playing(mcp: &mut Mcp) -> String {
    mcp.must("read_get_rigs", json!({}))["rigs"][0]["playing"]
        .as_str()
        .expect("a rig is running")
        .to_owned()
}

/// Waits (real time: the song is playing) until the rig plays `wanted`:
/// under a second and a half of the song, a minute at most on a busy machine.
fn wait_for_patch(mcp: &mut Mcp, wanted: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        if playing(mcp) == wanted {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The song going round `from` to `to`, seconds, from its start. How fast a
/// busy machine asks then decides nothing: whatever is seen was played in
/// there.
fn round(mcp: &mut Mcp, from: f64, to: f64) {
    mcp.must("transport_set_loop_range", json!({ "start": from, "end": to }));
    mcp.must("transport_set_looping", json!({ "on": true }));
    mcp.must("transport_seek", json!({ "seconds": from }));
    mcp.must("transport_play", json!({}));
}

/// Automated patch changes, the owner's bar for done: programmed against a
/// section and a bar, checked, saved, and then, with the song played by
/// the transport in a fresh server, the rig's patch switches by itself at
/// those places (read back from the engine's own rig, not worked out).
#[test]
fn patch_changes_programmed_at_a_section_and_a_bar_are_saved_and_fire_by_themselves_as_the_song_plays() {
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));

    // The song's structure, and no rig yet.
    let before = sections(&mut mcp);
    assert!(before.len() >= 4, "a song with sections: {}", before.len());
    assert_eq!(mcp.must("signal_rigs", json!({}))["rigs"].as_array().map(Vec::len), Some(0));
    let refused = mcp
        .call("signal_change", json!({ "at": { "section": before[1].name }, "sound": "Lead" }))
        .expect_err("no rig yet");
    assert!(refused.contains("signal.set_rig"), "{refused}");

    // A rig of two patches, on a live instrument track of its own.
    let made = mcp.must(
        "signal_set_rig",
        json!({ "name": "Guitar", "stacks": [
            { "name": "Clean", "patches": [{ "name": "Clean", "blocks": [{ "kind": "eq" }, { "kind": "comp" }] }] },
            { "name": "Lead", "patches": [{ "name": "Lead", "blocks": [{ "kind": "saturation", "params": { "drive": 0.6 } }, { "kind": "delay" }] }] },
        ] }),
    );
    assert_eq!(made["patches"], json!(["Clean", "Lead"]), "{made}");
    let track = made["track"].as_u64().expect("its track");
    let rigs = mcp.must("signal_rigs", json!({}));
    assert_eq!(
        (rigs["rigs"][0]["track"].as_u64(), rigs["rigs"][0]["opens_on"].as_str()),
        (Some(track), Some("clean/clean")),
        "{rigs}"
    );
    assert_eq!(
        rigs["rigs"][0]["stacks"][1]["patches"][0]["blocks"].as_array().map(Vec::len),
        Some(2),
        "{rigs}"
    );

    // Refused, naming what to read: a patch the rig lacks, a section the song lacks.
    let lacks = mcp
        .call(
            "signal_change",
            json!({ "at": { "section": before[1].name, "nth": before[1].nth }, "sound": "Screamer" }),
        )
        .expect_err("refused");
    assert!(lacks.contains("its patches are: Clean, Lead"), "{lacks}");
    let none = mcp
        .call("signal_change", json!({ "at": { "section": "No Such Section" }, "sound": "Lead" }))
        .expect_err("refused");
    assert!(none.contains("the sections are:") && none.contains(&before[1].name), "{none}");

    // Programmed: Lead from a section (by name and which), Clean again from a bar.
    let (first, second) = (&before[1], &before[3]);
    let made = mcp.must(
        "signal_change",
        json!({ "changes": [
            { "at": { "section": first.name, "nth": first.nth }, "sound": "Lead" },
            { "at": { "bar": second.bar, "beat": 1 }, "sound": "Clean" },
        ] }),
    );
    let at = |n: usize| {
        (
            made["changed"][n]["at"]["bar"].as_u64(),
            made["changed"][n]["at"]["seconds"].as_f64(),
            made["changed"][n]["was"].clone(),
        )
    };
    assert_eq!(at(0), (Some(first.bar), Some(first.seconds), Value::Null), "{made}");
    assert_eq!(
        at(1),
        (Some(second.bar), Some(second.seconds), Value::Null),
        "a bar is the same place as its section: {made}"
    );
    assert_eq!(made["changed"][1]["at"]["section"], json!(second.name));
    // A change already there is changed, and says what it was.
    let again = mcp.must(
        "signal_change",
        json!({ "at": { "section": first.name, "nth": first.nth }, "sound": "Lead" }),
    );
    assert_eq!(again["was"], "Lead", "{again}");

    // What is programmed, and what plays where (worked out, no playing).
    let listed = mcp.must("signal_changes", json!({}));
    let sounds: Vec<&str> = listed["rigs"][0]["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .filter_map(|change| change["sound"].as_str())
        .collect();
    assert_eq!(sounds, ["Lead", "Clean"], "{listed}");
    let during = mcp.must("signal_song", json!({ "at": { "seconds": first.seconds + 0.5 } }));
    assert_eq!(
        (during["rigs"][0]["sound"].as_str(), during["rigs"][0]["next"]["sound"].as_str()),
        (Some("Lead"), Some("Clean")),
        "{during}"
    );
    assert_eq!(during["rigs"][0]["next"]["at"]["bar"].as_u64(), Some(second.bar));
    let sooner = mcp.must("signal_song", json!({ "at": { "seconds": first.seconds - 0.5 } }));
    assert_eq!(
        (sooner["rigs"][0]["sound"].as_str(), sooner["rigs"][0]["next"]["sound"].as_str()),
        (Some("Clean"), Some("Lead")),
        "{sooner}"
    );

    // Checked against the rig and the chart: nothing is wrong with them.
    let check = mcp.must("signal_check", json!({}));
    assert!(
        check["ok"] == true && !check["findings"].to_string().contains("unknown_sound"),
        "{check}"
    );
    // A change that is wrong is found: off a bar line.
    let off = mcp.must(
        "signal_change",
        json!({ "at": { "bar": first.bar + 1, "beat": 2.5 }, "sound": "Lead" }),
    );
    let found = mcp.must("signal_check", json!({}));
    assert!(found["findings"].to_string().contains("off_the_bar_line"), "{found}");
    mcp.must("signal_clear", json!({ "at": { "seconds": off["at"]["seconds"] } }));
    assert_eq!(
        mcp.must("signal_changes", json!({}))["rigs"][0]["changes"].as_array().map(Vec::len),
        Some(2)
    );

    // Saved, and the first server gone.
    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    mcp.end();

    // A fresh server finds them, and the song played by its transport fires them.
    let mut again = start(root.path(), runtime.path(), &library);
    again.must("studio_use_song", json!({ "song": title }));
    let found = again.must("signal_changes", json!({}));
    assert_eq!(
        found["rigs"][0]["changes"].as_array().map(Vec::len),
        Some(2),
        "found again: {found}"
    );
    again.must("studio_use_song", json!({ "song": null }));
    assert_eq!(playing(&mut again), "clean/clean", "the rig opens on its first patch");

    // Each change by itself as the song plays: not before its place, and
    // within a second of the song after it.
    for (due, was, to) in [
        (first.seconds, "clean/clean", "lead/lead"),
        (second.seconds, "lead/lead", "clean/clean"),
    ] {
        round(&mut again, due - 0.6, due - 0.1);
        assert!(wait_for_patch(&mut again, was), "the rig never went to {was} before {due} s");
        for _ in 0..20 {
            assert_eq!(playing(&mut again), was, "nothing changes before {due} s");
            std::thread::sleep(Duration::from_millis(50));
        }
        again.must("transport_stop", json!({}));
        round(&mut again, due - 0.6, due + 1.0);
        assert!(
            wait_for_patch(&mut again, to),
            "the change at {due} s was never made within a second of the song"
        );
        again.must("transport_stop", json!({}));
    }
    again.end();
}

/// Notes for a song, the owner's second bar: written (on a section, on a
/// bar, the song's own), read back, saved in the files every app reads,
/// and found again by a fresh server.
#[test]
fn an_agent_saves_notes_for_a_song_and_reads_them_back_from_the_shared_files() {
    const VERSE_NOTE: &str = "switch to the lead patch early, tone is too bright";
    const SONG_NOTE: &str = "Capo 2 for the acoustic.";
    let root = scratch();
    let runtime = runtime();
    let (library, title) = library(root.path());
    let mut mcp = start(root.path(), runtime.path(), &library);
    mcp.must("studio_use_song", json!({ "song": title }));
    let all = sections(&mut mcp);
    let verse = &all[3];

    // Nothing yet.
    let empty = mcp.must("song_notes_read", json!({}));
    assert_eq!(
        (empty["anchored"].as_array().map(Vec::len), empty["song"]["text"].as_str()),
        (Some(0), Some("")),
        "{empty}"
    );

    // On a section: it lands on the section's first bar, and says so.
    let on_section = mcp.must(
        "song_notes_write",
        json!({ "text": VERSE_NOTE, "at": { "section": verse.name, "nth": verse.nth } }),
    );
    assert_eq!(on_section["text"], VERSE_NOTE);
    assert_eq!(
        (on_section["at"]["bar"].as_u64(), on_section["at"]["section"].as_str()),
        (Some(verse.bar), Some(verse.name.as_str())),
        "{on_section}"
    );
    // On a bar inside a section; and the song's own, a line at a time.
    let on_bar = mcp.must(
        "song_notes_write",
        json!({ "text": "kick the delay in here", "at": { "bar": verse.bar + 2, "beat": 1 } }),
    );
    assert_eq!(
        (on_bar["at"]["bar"].as_u64(), on_bar["at"]["section"].as_str()),
        (Some(verse.bar + 2), Some(verse.name.as_str()))
    );
    mcp.must("song_notes_write", json!({ "text": SONG_NOTE }));
    let own = mcp.must("song_notes_write", json!({ "text": "Break after the bridge." }));
    assert_eq!(own["text"], format!("{SONG_NOTE}\nBreak after the bridge."), "{own}");

    // Read back in time order; one ticked off, one changed, one taken away.
    let notes = mcp.must("song_notes_read", json!({}));
    let texts: Vec<&str> = notes["anchored"]
        .as_array()
        .expect("anchored")
        .iter()
        .filter_map(|note| note["text"].as_str())
        .collect();
    assert_eq!(texts, [VERSE_NOTE, "kick the delay in here"], "{notes}");
    assert_eq!(notes["song"]["text"], format!("{SONG_NOTE}\nBreak after the bridge."));
    mcp.must("song_notes_write", json!({ "id": on_section["id"], "done": true }));
    mcp.must(
        "song_notes_write",
        json!({ "id": on_bar["id"], "text": "kick the delay in at the second bar of the verse" }),
    );
    mcp.must("song_notes_write", json!({ "id": on_bar["id"], "remove": true }));
    let missing = mcp
        .call("song_notes_write", json!({ "id": on_bar["id"], "text": "gone" }))
        .expect_err("refused");
    assert!(missing.contains("no anchored note"), "{missing}");
    let notes = mcp.must("song_notes_read", json!({}));
    assert_eq!(
        (notes["anchored"].as_array().map(Vec::len), notes["anchored"][0]["done"].clone()),
        (Some(1), json!(true)),
        "{notes}"
    );

    // The song's own are in its song file at once; the anchored one is saved with the session.
    let song_file = library.join("Songs").join(title).join(format!("{title}.song"));
    let text = std::fs::read_to_string(&song_file).expect("the song file");
    assert!(
        text.contains(SONG_NOTE) && text.contains("Break after the bridge."),
        "the song file holds the song's own notes:\n{text}"
    );
    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    let session = std::fs::read_to_string(library.join("Songs").join(title).join(format!("{title}.session"))).expect("the session");
    assert!(session.contains(VERSE_NOTE), "the session file holds the anchored note");
    mcp.end();

    // A fresh server, and no one's memory but the files'.
    let mut again = start(root.path(), runtime.path(), &library);
    again.must("studio_use_song", json!({ "song": title }));
    let notes = again.must("song_notes_read", json!({}));
    assert_eq!(notes["anchored"][0]["text"], VERSE_NOTE, "{notes}");
    assert_eq!(notes["anchored"][0]["at"]["section"], json!(verse.name));
    assert_eq!(notes["song"]["text"], format!("{SONG_NOTE}\nBreak after the bridge."), "{notes}");
    again.end();
}
