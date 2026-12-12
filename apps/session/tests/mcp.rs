//! An agent doing Session's jobs through `session mcp`, end to end over
//! stdio (docs/session/mcp.md), against a copy of real data: two songs of
//! the recital (Seven Nation Army, a 209-track multitrack; Fire, with its
//! written chart and lyrics), their `.session` and `.song` files copied
//! under `target/` into a library of their own, served by `session mcp
//! --library`, which starts a headless Session on it and stops it when the
//! server ends. Nothing but the copy is written; the source is checked
//! unchanged at the end of every job.
//!
//! The recital's library is the owner's: `SESSION_MCP_RECITAL` names it (a
//! folder with Songs/ and Setlists/), else the live recital's place; where
//! neither is on this machine the jobs say so and pass. The copy has no
//! media (the sources are paths on the owner's other drives): what is
//! heard is the guide and click Session synthesizes, and tracks that play
//! recorded audio measure silence.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Value, json};

const RECITAL: &str = "/run/media/Development/studio-data/recital";
const MULTITRACK: &str = "Seven Nation Army";
const CHARTED: &str = "Fire";

/// What a recital song's copy is made of: its session and its song file.
fn song_files(title: &str) -> [String; 2] {
    [format!("{title}.session"), format!("{title}.song")]
}

fn recital() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var("SESSION_MCP_RECITAL").unwrap_or_else(|_| RECITAL.to_owned()));
    path.join("Songs").join(MULTITRACK).is_dir().then_some(path)
}

/// A library copy of the recital's two songs and a setlist of them, in a
/// folder of the test's own, with a short runtime folder for the control
/// sockets (a socket's path has a limit).
struct Copy {
    root: tempfile::TempDir,
    runtime: tempfile::TempDir,
    library: PathBuf,
    source: PathBuf,
    before: Vec<(PathBuf, u64, SystemTime)>,
}

impl Copy {
    /// None (and why, on stderr) where the recital isn't on this machine.
    fn make() -> Option<Copy> {
        let Some(source) = recital() else {
            eprintln!("skipped: no recital library here (SESSION_MCP_RECITAL, else {RECITAL})");
            return None;
        };
        let root = tempfile::Builder::new()
            .prefix("session-mcp-")
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .expect("a folder under target/");
        let runtime = tempfile::Builder::new().prefix("ssm").tempdir_in("/tmp").expect("a runtime folder");
        let library = root.path().join("library");
        std::fs::create_dir_all(library.join("Setlists")).expect("made");
        let mut before = Vec::new();
        for title in [MULTITRACK, CHARTED] {
            let folder = library.join("Songs").join(title);
            std::fs::create_dir_all(&folder).expect("made");
            for file in song_files(title) {
                let from = source.join("Songs").join(title).join(&file);
                let meta = std::fs::metadata(&from).unwrap_or_else(|why| panic!("{}: {why}", from.display()));
                before.push((from.clone(), meta.len(), meta.modified().expect("a time")));
                std::fs::copy(&from, folder.join(&file)).expect("copied");
            }
        }
        std::fs::write(
            library.join("Setlists/test.setlist"),
            "// A setlist: Studio reads and writes it. Songs are named by their id.\nversion 1\nid test\nname \"Test\"\nkind show\nentries (\n    {id 1, song seven-nation-army, title \"Seven Nation Army\"}\n    {id 2, song fire, title \"Fire\"}\n)\n",
        )
        .expect("the setlist");
        Some(Copy {
            root,
            runtime,
            library,
            source,
            before,
        })
    }

    fn start(&self) -> Mcp {
        Mcp::start(
            self.root.path(),
            self.runtime.path(),
            &["--library", self.library.to_str().expect("utf-8"), "--setlist", "test"],
        )
    }

    fn session_text(&self, title: &str) -> String {
        std::fs::read_to_string(self.library.join("Songs").join(title).join(format!("{title}.session"))).expect("the session")
    }

    /// The recital's own files are as they were.
    fn source_untouched(&self) {
        for (path, len, modified) in &self.before {
            let meta = std::fs::metadata(path).expect("still there");
            assert_eq!(
                (meta.len(), meta.modified().expect("a time")),
                (*len, *modified),
                "{} was written (source {})",
                path.display(),
                self.source.display()
            );
        }
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("a port")
        .local_addr()
        .expect("bound")
        .port()
}

/// `session mcp …` and a client of it.
struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
    init: Value,
}

impl Mcp {
    fn command(root: &Path, runtime: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_session"));
        command
            .arg("mcp")
            .args(args)
            .env("OTEL_SDK_DISABLED", "true")
            .env("XDG_RUNTIME_DIR", runtime)
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("STUDIO_SHOW_PORT", free_port().to_string());
        command
    }

    fn start(root: &Path, runtime: &Path, args: &[&str]) -> Mcp {
        let mut child = Mcp::command(root, runtime, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("session mcp starts");
        let input = child.stdin.take().expect("its stdin");
        let output = BufReader::new(child.stdout.take().expect("its stdout"));
        let mut mcp = Mcp {
            child,
            input,
            output,
            next: 0,
            init: Value::Null,
        };
        mcp.init = mcp.ask(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" }, "capabilities": {} }),
        );
        assert_eq!(mcp.init["serverInfo"]["name"], "Session", "{}", mcp.init);
        writeln!(mcp.input, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).expect("sent");
        mcp
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        writeln!(
            self.input,
            "{}",
            json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params })
        )
        .expect("sent");
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).expect("read") > 0,
                "session mcp closed while asked {method}"
            );
            let reply: Value = serde_json::from_str(&line).expect("JSON");
            if reply["id"] == json!(self.next) {
                return reply.get("result").cloned().unwrap_or_else(|| panic!("{method}: {reply}"));
            }
        }
    }

    /// A tool's answer (its text read as JSON), or what refused it.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let result = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let text = result["content"]
            .as_array()
            .and_then(|parts| parts.iter().find(|part| part["type"] == "text"))
            .and_then(|part| part["text"].as_str())
            .unwrap_or_default()
            .to_owned();
        if result["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    fn must(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone()).unwrap_or_else(|why| panic!("{tool} {args}: {why}"))
    }

    fn tools(&mut self) -> Vec<String> {
        self.ask("tools/list", json!({}))["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Offer more of the tool sets (the start list is small on purpose).
    fn offer(&mut self, sets: &[&str]) {
        self.must("tools", json!({ "sets": sets }));
    }

    /// Open the setlist's song at `entry`, as the live engine's reads need
    /// (`perform_go_to_song` is for a window to take: a headless server
    /// answers after a minute that none did).
    fn open(&mut self, entry: u64) {
        self.must("perform_open_setlist", json!({ "setlist": "test", "from": entry }));
    }

    /// The song, whole (what `read_get_project` answers).
    fn project(&mut self) -> Value {
        self.must("read_get_project", json!({}))
    }

    /// The server ends with its stdin; the headless Session it started with it.
    fn end(mut self) {
        drop(self.input);
        let status = self.child.wait().expect("it ends");
        assert!(status.success(), "session mcp ended {status}");
    }
}

/// Answering control sockets' cards left in a runtime folder.
fn cards(runtime: &Path) -> usize {
    std::fs::read_dir(runtime.join("fts-studio")).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".json"))
            .count()
    })
}

fn track<'a>(project: &'a Value, name: &str, parent: Option<u64>) -> &'a Value {
    project["tracks"]
        .as_array()
        .and_then(|tracks| {
            tracks
                .iter()
                .find(|track| track["name"] == name && track["parent"].as_u64() == parent)
        })
        .unwrap_or_else(|| panic!("no track {name} under {parent:?}"))
}

fn id(value: &Value) -> u64 {
    value["id"].as_u64().expect("an id")
}

fn db(gain: f64) -> f64 {
    20.0 * gain.log10()
}

/// The master's integrated loudness over a span (the row with no track).
fn master_lufs(mcp: &mut Mcp, from: f64, to: f64, tracks: &[u64]) -> f64 {
    let measured = mcp.must(
        "listen_measure_mix",
        json!({ "span": { "from": from, "to": to }, "tracks": tracks }),
    );
    let row = measured["rows"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["track"].is_null()))
        .unwrap_or_else(|| panic!("the master's row: {measured}"));
    row["figures"]["loudness"]["integrated_lufs"].as_f64().expect("a loudness")
}

fn prompt_text(mcp: &mut Mcp, name: &str, arguments: Value) -> String {
    let got = mcp.ask("prompts/get", json!({ "name": name, "arguments": arguments }));
    got["messages"].to_string()
}

// ---------------------------------------------------------------------------

/// Session's own server needs no library of real data: its name, its
/// instructions, a start list a client can hold, no lights, no planning,
/// and its jobs as prompts.
#[test]
fn session_mcp_is_sessions_own_server_with_its_jobs_and_never_the_lights() {
    let root = tempfile::Builder::new()
        .prefix("session-mcp-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a folder under target/");
    let runtime = tempfile::Builder::new().prefix("ssm").tempdir_in("/tmp").expect("a runtime folder");
    let library = root.path().join("library");
    std::fs::create_dir_all(library.join("Songs")).expect("made");
    std::fs::create_dir_all(library.join("Setlists")).expect("made");
    let mut mcp = Mcp::start(root.path(), runtime.path(), &["--library", library.to_str().expect("utf-8")]);
    assert!(
        mcp.init["instructions"].as_str().unwrap_or_default().contains("multitrack"),
        "{}",
        mcp.init
    );

    let reply = mcp.ask("tools/list", json!({}));
    let size = serde_json::to_string(&reply).expect("JSON").len();
    assert!(size < 36_000, "{size} characters at the start");
    let tools: Vec<String> = reply["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    for needed in [
        "read_get_setlist",
        "read_get_project",
        "studio_use_song",
        "mixer_set_volume",
        "mixer_set_trim",
        "routing_set_send_level",
        "mix_snapshot_take_snapshot",
        "listen_measure_mix",
        "listen_align_mics",
        "project_file_save_session",
        "history_undo",
        "song_notes_read",
        "song_notes_write",
    ] {
        assert!(tools.contains(&needed.to_owned()), "{needed} isn't a start tool: {tools:?}");
    }
    for never in [
        "lighting_setlist",
        "lighting_place",
        "lighting_check",
        "desk_add_look",
        "effect_library_create_effect_file",
        "setlist_put_event",
        "setlist_put_team",
        "workspace_recall_screenset",
    ] {
        assert!(!tools.contains(&never.to_owned()), "{never} is a start tool");
    }
    // The lights are Ignition's: no lighting set, and no lens even in `all`.
    let refused = mcp
        .call("tools", json!({ "sets": ["lighting"] }))
        .expect_err("not a set of Session's");
    assert!(refused.contains("lighting"), "{refused}");
    mcp.offer(&["all"]);
    let all = mcp.tools();
    assert!(
        all.contains(&"effects_add_block".to_owned()) && all.contains(&"comping_create_comp".to_owned()),
        "the rest is `tools` away"
    );
    for lens in [
        "lighting_setlist",
        "lighting_place",
        "lighting_check",
        "lighting_picture",
        "lighting_busk_looks",
    ] {
        assert!(!all.contains(&lens.to_owned()), "{lens} is in Session's tools");
    }

    // Its jobs, each a prompt that names its arguments' tools.
    let prompts = mcp.ask("prompts/list", json!({}));
    for job in [
        "mix-a-song",
        "mix-drums",
        "edit-and-comp",
        "prep-a-setlist",
        "update-chart-and-lyrics",
    ] {
        assert!(prompts.to_string().contains(job), "{job}: {prompts}");
    }
    let drums = prompt_text(&mut mcp, "mix-drums", json!({ "song": MULTITRACK }));
    assert!(
        drums.contains("drum-mixing") && drums.contains("listen_align_mics") && drums.contains("-23 LUFS"),
        "{drums}"
    );
    mcp.end();
    assert_eq!(cards(runtime.path()), 0, "the headless Session it started is stopped");
}

/// With no Session running, `session mcp` says so, and `--help` says what it takes.
#[test]
fn session_mcp_attaches_only_to_a_running_session() {
    let root = tempfile::Builder::new()
        .prefix("session-mcp-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a folder under target/");
    let runtime = tempfile::Builder::new().prefix("ssm").tempdir_in("/tmp").expect("a runtime folder");
    let none = Mcp::command(root.path(), runtime.path(), &[])
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    assert!(!none.status.success());
    let said = String::from_utf8_lossy(&none.stderr);
    assert!(
        said.contains("no Session is running") && said.contains("session mcp --start"),
        "{said}"
    );
    let help = Mcp::command(root.path(), runtime.path(), &["--help"])
        .stdin(Stdio::null())
        .output()
        .expect("runs");
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(
        help.contains("session mcp") && help.contains("--library") && help.contains("multitrack"),
        "{help}"
    );

    // A Session running (headless, as `--start` makes one): the server attaches to it.
    let library = root.path().join("library");
    std::fs::create_dir_all(library.join("Songs")).expect("made");
    std::fs::create_dir_all(library.join("Setlists")).expect("made");
    let app = Command::new(env!("CARGO_BIN_EXE_session"))
        .args(["--headless", "--keep", "--offline"])
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("HOME", root.path().join("home"))
        .env("XDG_CONFIG_HOME", root.path().join("config"))
        .env("XDG_DATA_HOME", root.path().join("data"))
        .env("STUDIO_SONGS", library.join("Songs"))
        .env("STUDIO_SETLISTS", library.join("Setlists"))
        .env("STUDIO_SHOW_PORT", free_port().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("a Session starts");
    let _app = Running(app);
    let until = Instant::now() + Duration::from_secs(120);
    while cards(runtime.path()) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(cards(runtime.path()), 1, "the Session answers on its control socket");
    let mut mcp = Mcp::start(root.path(), runtime.path(), &[]);
    let setlists = mcp.must("read_get_setlists", json!({}));
    assert!(setlists["setlists"].is_object(), "{setlists}");
    mcp.end();
    assert_eq!(cards(runtime.path()), 1, "the Session it attached to keeps running");
}

/// A program, stopped by its pid however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: a signal to our own child's pid.
        unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill(); // It didn't stop: killed, by the same pid.
    }
}

// ---------------------------------------------------------------------------

/// mix-a-song: gain stage (measured), balance, tone, a way back, saved, and
/// found again by a fresh server.
#[test]
fn an_agent_mixes_a_song_gain_stages_balances_adds_a_plug_in_and_gets_back_to_a_snapshot() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.must("studio_use_song", json!({ "song": MULTITRACK }));
    let project = mcp.project();
    let guide = track(&project, "Guide", None);
    let (guide_id, guide_gain) = (id(guide), guide["gain"].as_f64().expect("a gain"));
    let drums = track(&project, "Drums", None);
    let drums_id = id(drums);
    let kick = track(&project, "DRUMS - KICK", Some(id(track(&project, "Drum Kit", Some(drums_id)))));
    let kick_id = id(kick);
    let send = project["sends"]
        .as_array()
        .and_then(|sends| sends.iter().find(|send| send["from"] == drums_id))
        .expect("the drums' send")
        .clone();

    // A way back first: a snapshot of the mix and a mark of the document.
    mcp.must("mix_snapshot_take_snapshot", json!({ "id": 1, "name": "before-mix" }));
    mcp.must("project_history_mark_history", json!({ "name": "before-mix" }));

    // Gain stage: the guide's folder down 6 dB, measured at the master over a bar-aligned span.
    let before = master_lufs(&mut mcp, 10.0, 14.0, &[guide_id]);
    mcp.must("mixer_set_volume", json!({ "id": guide_id, "gain": guide_gain * 0.5 }));
    let after = master_lufs(&mut mcp, 10.0, 14.0, &[guide_id]);
    assert!(
        (before - after - 6.02).abs() < 0.3,
        "6 dB down moved the master {before} → {after} LUFS"
    );

    // Balance: the kick's trim and pan, the drums' folder and its send, a mute and a solo (then cleared).
    mcp.must("mixer_set_trim", json!({ "id": kick_id, "db": -3.0 }));
    mcp.must("mixer_set_pan", json!({ "id": kick_id, "pan": -0.2 }));
    mcp.must("mixer_set_volume", json!({ "id": drums_id, "gain": 0.5 }));
    mcp.must("routing_set_send_level", json!({ "id": send["id"], "gain": 0.8 }));
    mcp.must("mixer_set_mute", json!({ "id": kick_id, "muted": true }));
    mcp.must("mixer_set_mute", json!({ "id": kick_id, "muted": false }));
    // Muted, the guide is silent at the master: what a listener hears.
    mcp.must("mixer_set_mute", json!({ "id": guide_id, "muted": true }));
    assert!(master_lufs(&mut mcp, 10.0, 14.0, &[guide_id]) < -100.0, "a muted guide is silent");
    mcp.must("mixer_set_mute", json!({ "id": guide_id, "muted": false }));

    // Tone: a Signal EQ block on the kick, in a layer of its own, set and bypassed.
    mcp.offer(&["mix"]);
    let owner = json!({ "track": kick_id });
    mcp.must(
        "effects_add_layer",
        json!({ "owner": owner, "layer": { "id": "tone", "name": "Tone", "blocks": [] } }),
    );
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Tone", "block": { "id": "1", "kind": { "signal": "eq" }, "name": "EQ" } }),
    );
    mcp.must(
        "effects_set_block_parameter",
        json!({ "owner": owner, "layer": "Tone", "block": "1", "parameter": "band.1.gain", "value": 3.0 }),
    );
    mcp.must(
        "effects_bypass_block",
        json!({ "owner": owner, "layer": "Tone", "block": "1", "bypass": true }),
    );
    let block = mcp.must("effects_read_get_block", json!({ "owner": owner, "layer": "Tone", "block": "1" }));
    assert_eq!(
        (block["block"]["bypass"].clone(), block["block"]["params"]["band.1.gain"].clone()),
        (json!(true), json!(3.0)),
        "{block}"
    );
    let chains = mcp.must("effects_read_list_chains", json!({}));
    assert_eq!(chains["chains"].as_array().map(Vec::len), Some(1), "{chains}");
    // A refusal says why and what to read.
    let refused = mcp
        .call(
            "effects_add_block",
            json!({ "owner": owner, "layer": "Tone", "block": { "id": "eq", "kind": { "signal": "eq" } } }),
        )
        .expect_err("a block's id is a number");
    assert!(refused.contains("decimal number"), "{refused}");

    // What moved, as the document has it.
    let moved = mcp.project();
    let (kick_now, drums_now) = (track(&moved, "DRUMS - KICK", kick["parent"].as_u64()), track(&moved, "Drums", None));
    assert_eq!(
        (kick_now["trim"].as_f64(), kick_now["pan"].as_f64(), drums_now["gain"].as_f64()),
        (Some(-3.0), Some(-0.2), Some(0.5))
    );
    let send_now = moved["sends"]
        .as_array()
        .and_then(|sends| sends.iter().find(|s| s["id"] == send["id"]))
        .expect("the send");
    assert!((send_now["gain"].as_f64().unwrap_or(0.0) - 0.8).abs() < 1e-9, "{send_now}");
    assert!((db(drums_now["gain"].as_f64().unwrap()) + 6.02).abs() < 0.01);

    // Wrong? The snapshot puts the faders back.
    mcp.must("mix_snapshot_compare_snapshot", json!({ "id": 1 }));
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 1 }));
    let back = mcp.project();
    assert_eq!(
        track(&back, "Drums", None)["gain"],
        drums["gain"],
        "the snapshot put the drums' fader back"
    );
    assert_eq!(track(&back, "Guide", None)["gain"], guide["gain"]);
    assert_eq!(track(&back, "DRUMS - KICK", kick["parent"].as_u64())["pan"], kick["pan"]);

    // The mix again, kept: saved, and found by a fresh server.
    mcp.must("mixer_set_volume", json!({ "id": drums_id, "gain": 0.5 }));
    mcp.must("mixer_set_pan", json!({ "id": kick_id, "pan": -0.2 }));
    let saved = mcp.must("project_file_save_session", json!({}));
    assert_eq!(saved["done"], "saved", "{saved}");
    mcp.end();
    assert_eq!(cards(copy.runtime.path()), 0, "the headless Session it started is stopped");
    assert!(copy.session_text(MULTITRACK).contains("-0.2"), "saved in the session");

    let mut again = copy.start();
    again.must("studio_use_song", json!({ "song": MULTITRACK }));
    let found = again.project();
    assert_eq!(
        (
            track(&found, "Drums", None)["gain"].as_f64(),
            track(&found, "DRUMS - KICK", kick["parent"].as_u64())["pan"].as_f64()
        ),
        (Some(0.5), Some(-0.2)),
        "found again"
    );
    again.end();
    copy.source_untouched();
}

/// mix-drums: the drum-mixing workflow's calls on a real kit's tracks:
/// polarity and alignment with variants to audition, the edit group and its
/// leveling, the folder's fader, a gate in a chain, a way back at each step.
/// The copy has no kit audio, so what the renders find is silence: the calls
/// and their answers are proved, not the sound.
#[test]
fn an_agent_mixes_the_drums_alignment_leveling_the_fader_and_a_gate_with_a_way_back() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.offer(&["mix", "edit", "listen"]);
    let tools = mcp.tools();
    for needed in [
        "edit_level",
        "edit_read_events",
        "edit_mark_kinds",
        "edit_detect",
        "editing_add_edit_group",
        "listen_align_mics",
        "listen_measure_mix",
        "mix_variants_add_mix_variant",
        "effects_add_block",
        "mixer_set_polarity",
    ] {
        assert!(tools.contains(&needed.to_owned()), "{needed} isn't offered for the drums");
    }

    // 0. The song open (the edit reads need the live engine), the kit read, the ways back.
    mcp.open(1);
    let project = mcp.project();
    let drums = track(&project, "Drums", None);
    let drums_id = id(drums);
    let kit = id(track(&project, "Drum Kit", Some(drums_id)));
    let pieces: Vec<&Value> = project["tracks"]
        .as_array()
        .expect("tracks")
        .iter()
        .filter(|t| t["parent"] == kit)
        .collect();
    assert!(pieces.len() >= 3, "a kit of {} tracks", pieces.len());
    let (kick, hats) = (
        id(track(&project, "DRUMS - KICK", Some(kit))),
        id(track(&project, "DRUMS - HI HATS", Some(kit))),
    );
    mcp.must("mix_snapshot_take_snapshot", json!({ "id": 1, "name": "before-drum-mix" }));
    mcp.must("project_history_mark_history", json!({ "name": "before-drum-mix" }));

    // 1. Polarity and alignment: variants of the kick as it is and flipped; the align measure runs.
    mcp.must(
        "mix_variants_create_mix_variant_group",
        json!({ "id": 1, "name": "kick-align", "scope": [kick] }),
    );
    mcp.must("mix_variants_add_mix_variant", json!({ "id": 1, "name": "as-is" }));
    mcp.must("mixer_set_polarity", json!({ "id": kick, "inverted": true }));
    mcp.must("mix_variants_add_mix_variant", json!({ "id": 2, "name": "flipped" }));
    let aligned = mcp.must(
        "listen_align_mics",
        json!({ "sum": drums_id, "hits": [10.0, 12.0], "mics": [kick], "max_ms": 8 }),
    );
    assert!(
        aligned["predicted"].is_object() && aligned["rendered"]["answered"] == "rendered",
        "{aligned}"
    );

    // 2. Leveling: an edit group of the kit's mics, its kinds marked, hits detected, leveled.
    mcp.must(
        "editing_add_edit_group",
        json!({ "group": { "id": 1, "name": "Drums", "tracks": [{ "track": kick }, { "track": hats }] } }),
    );
    let marked = mcp.must("edit_mark_kinds", json!({ "group": 1 }));
    assert_eq!(marked["editing"].as_array().map(Vec::len), Some(2), "{marked}");
    mcp.must("edit_detect", json!({ "group": 1, "span": { "from": 10.0, "to": 30.0 } }));
    assert_eq!(
        mcp.must("edit_read_events", json!({ "group": 1 }))["events"],
        json!([]),
        "no kit audio in the copy, no hits"
    );
    let leveled = mcp.must("edit_level", json!({ "group": 1, "whole_song": true, "range_db": 6.0 }));
    assert_eq!(leveled["report"]["events"], 0, "{leveled}");
    let refused = mcp.call("edit_level", json!({ "group": 99 })).expect_err("no such group");
    assert!(!refused.is_empty());

    // 3. The kit's level: measured, the folder's fader set by the difference, the way back kept.
    let measured = mcp.must(
        "listen_measure_mix",
        json!({ "span": { "from": 10.0, "to": 14.0 }, "tracks": [drums_id, kick] }),
    );
    assert!(
        measured["rows"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["track"] == drums_id)),
        "{measured}"
    );
    mcp.must("mixer_set_volume", json!({ "id": drums_id, "gain": 0.35 }));

    // 5. A gate in the kick's chain, its parameters set (the key is the piece's trigger).
    let owner = json!({ "track": kick });
    mcp.must(
        "effects_add_layer",
        json!({ "owner": owner, "layer": { "id": "gate", "name": "Gate", "blocks": [] } }),
    );
    mcp.must(
        "effects_add_block",
        json!({ "owner": owner, "layer": "Gate", "block": { "id": "2", "kind": { "signal": "gate" }, "name": "Gate" } }),
    );
    mcp.must(
        "effects_set_block_parameter",
        json!({ "owner": owner, "layer": "Gate", "block": "2", "parameter": "threshold", "value": -40.0 }),
    );
    let chain = mcp.must("effects_read_get_chain", json!({ "owner": owner }));
    assert!(chain.to_string().contains("Gate"), "{chain}");

    // The snapshot is the way back for faders and polarity; the variants are kept; saved.
    let now = mcp.project();
    assert_eq!(
        (
            track(&now, "DRUMS - KICK", Some(kit))["inverted"].clone(),
            track(&now, "Drums", None)["gain"].clone()
        ),
        (json!(true), json!(0.35))
    );
    assert_eq!(
        now["mix_variants"]["order"].as_array().map(Vec::len),
        Some(1),
        "{}",
        now["mix_variants"]
    );
    mcp.must("mix_snapshot_recall_snapshot", json!({ "id": 1 }));
    let undone = mcp.project();
    assert_eq!(
        (
            track(&undone, "DRUMS - KICK", Some(kit))["inverted"].clone(),
            track(&undone, "Drums", None)["gain"].clone()
        ),
        (json!(false), drums["gain"].clone()),
        "before-drum-mix put back"
    );
    mcp.must("mixer_set_polarity", json!({ "id": kick, "inverted": true }));
    mcp.must("mixer_set_volume", json!({ "id": drums_id, "gain": 0.35 }));
    mcp.must("mix_snapshot_take_snapshot", json!({ "id": 2, "name": "drum-mix-v1" }));
    assert_eq!(mcp.must("project_file_save_session", json!({}))["done"], "saved");
    mcp.end();

    let mut again = copy.start();
    again.must("studio_use_song", json!({ "song": MULTITRACK }));
    let found = again.project();
    assert_eq!(
        (
            track(&found, "DRUMS - KICK", Some(kit))["inverted"].clone(),
            track(&found, "Drums", None)["gain"].clone()
        ),
        (json!(true), json!(0.35)),
        "found again"
    );
    assert!(
        found["snapshots"]["order"].as_array().is_some_and(|order| !order.is_empty()),
        "the drum-mix snapshot is kept: {}",
        found["snapshots"]
    );
    again.end();
    copy.source_untouched();
}

/// edit-and-comp: items split, moved, slipped and faded; takes' lanes and a
/// comp; a way back; saved and found again.
#[test]
fn an_agent_edits_items_and_comps_lanes_with_a_way_back() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.offer(&["edit", "comp"]);
    mcp.must("studio_use_song", json!({ "song": MULTITRACK }));
    let project = mcp.project();
    let items = project["items"].as_array().expect("items");
    let longest = items
        .iter()
        .filter(|item| item["kind"] == "audio")
        .max_by(|a, b| a["length"].as_f64().unwrap_or(0.0).total_cmp(&b["length"].as_f64().unwrap_or(0.0)))
        .expect("an audio item")
        .clone();
    let (item, on, at, length) = (
        id(&longest),
        longest["track"].as_u64().expect("a track"),
        longest["position"].as_f64().expect("a position"),
        longest["length"].as_f64().expect("a length"),
    );
    let fresh = items.iter().map(id).max().expect("items") + 1_000;
    mcp.must("project_history_mark_history", json!({ "name": "before-edit" }));

    // Cut it a minute in; the second part moves a second later; the first slips 12 ms and fades.
    mcp.must("item_split_item", json!({ "id": item, "at": at + 60.0, "new_id": fresh }));
    mcp.must("item_move_item", json!({ "id": fresh, "track": on, "position": at + 61.0 }));
    mcp.must("item_slip_item", json!({ "id": item, "by": 0.012 }));
    mcp.must("item_set_fades", json!({ "id": item, "fade_in": 0.01, "fade_out": 0.02 }));
    let edited = mcp.project();
    let find = |project: &Value, item: u64| {
        project["items"]
            .as_array()
            .and_then(|items| items.iter().find(|i| i["id"] == item))
            .cloned()
            .unwrap_or_else(|| panic!("no item {item}"))
    };
    let (first, second) = (find(&edited, item), find(&edited, fresh));
    assert!(
        (first["length"].as_f64().unwrap() - 60.0).abs() < 1e-6 && first["length"].as_f64().unwrap() < length,
        "{first}"
    );
    assert!((second["position"].as_f64().unwrap() - (at + 61.0)).abs() < 1e-9, "{second}");
    assert_eq!(
        (first["fade_in"]["seconds"].as_f64(), first["fade_out"]["seconds"].as_f64()),
        (Some(0.01), Some(0.02))
    );
    assert_eq!(edited["items"].as_array().map(Vec::len), Some(items.len() + 1));

    // Comping: two lanes on the track, a comp that plays the second over ten seconds.
    mcp.must(
        "comping_add_lane",
        json!({ "owner": { "track": on }, "lane": { "id": 7001, "name": "Take 1" } }),
    );
    mcp.must(
        "comping_add_lane",
        json!({ "owner": { "track": on }, "lane": { "id": 7002, "name": "Take 2" } }),
    );
    mcp.must(
        "comping_create_comp",
        json!({ "id": 8001, "name": "Verse comp", "owner": { "track": on } }),
    );
    mcp.must(
        "comping_comp_whole_lane",
        json!({ "comp": 8001, "lane": 7002, "start": 10.0, "end": 20.0, "owner": { "track": on } }),
    );
    let comped = mcp.project();
    let comping = &comped["compings"][0]["comping"];
    assert_eq!(
        (
            comping["lanes"].as_array().map(Vec::len),
            comping["comps"][0]["areas"][0]["lane"].clone(),
            comping["active"]["comp"].clone()
        ),
        (Some(2), json!(7002), json!(8001)),
        "{comping}"
    );

    // One step back takes the comp's area out and leaves the lanes; the edits stay.
    mcp.must("history_undo", json!({}));
    let undone = mcp.project();
    assert_eq!(
        undone["compings"][0]["comping"]["comps"][0]["areas"],
        json!([]),
        "{}",
        undone["compings"]
    );
    assert_eq!(undone["items"].as_array().map(Vec::len), Some(items.len() + 1));
    mcp.must("mixer_set_mute", json!({ "id": on, "muted": false }));
    mcp.must(
        "comping_comp_whole_lane",
        json!({ "comp": 8001, "lane": 7001, "start": 0.0, "end": 8.0, "owner": { "track": on } }),
    );
    assert_eq!(mcp.must("project_file_save_session", json!({}))["done"], "saved");
    mcp.end();
    assert!(copy.session_text(MULTITRACK).contains("Verse comp"), "saved in the session");

    let mut again = copy.start();
    again.must("studio_use_song", json!({ "song": MULTITRACK }));
    let found = again.project();
    assert_eq!(
        found["items"].as_array().map(Vec::len),
        Some(items.len() + 1),
        "the split is found again"
    );
    assert_eq!(find(&found, fresh)["position"], second["position"]);
    assert_eq!(
        found["compings"][0]["comping"]["comps"][0]["areas"][0]["lane"],
        json!(7001),
        "{}",
        found["compings"]
    );
    again.end();
    copy.source_untouched();
}

/// prep-a-setlist: the set read, reordered, keyed, given a transition and
/// notes, a song put back, each song's click and cues read; the setlist file
/// has it, and a fresh server finds it.
#[test]
fn an_agent_prepares_a_setlist_order_keys_transitions_and_the_guide() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.offer(&["songs", "transport"]);
    let set = mcp.must("read_get_setlist", json!({ "setlist": "test" }));
    let titles = |set: &Value| {
        set["setlist"]["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|entry| entry["piece"]["title"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&set), [MULTITRACK, CHARTED]);
    assert!(
        set["availability"]
            .as_array()
            .is_some_and(|songs| songs.iter().all(|song| song["state"] == "here")),
        "{set}"
    );
    assert_eq!(mcp.must("read_get_setlist_problems", json!({})), json!([]));
    let fire_key = set["availability"][1]["key"].clone();
    assert!(fire_key["root"].is_u64(), "Fire's own key: {fire_key}");

    // Order, key, transition and a note; a song out and back in.
    mcp.must("setlist_move_entry", json!({ "setlist": "test", "entry": 2, "to": 0 }));
    mcp.must(
        "setlist_set_entry_key",
        json!({ "setlist": "test", "entry": 2, "key": { "root": 4, "minor": false, "sharps": false } }),
    );
    mcp.must(
        "setlist_set_entry_transition",
        json!({ "setlist": "test", "entry": 2, "transition": "segue" }),
    );
    mcp.must(
        "setlist_set_entry_notes",
        json!({ "setlist": "test", "entry": 2, "notes": "count in on the click" }),
    );
    mcp.must("setlist_remove_entry", json!({ "setlist": "test", "entry": 1 }));
    mcp.must(
        "setlist_add_entry",
        json!({ "setlist": "test", "piece": { "kind": "song", "song": "seven-nation-army" } }),
    );
    let after = mcp.must("read_get_setlist", json!({ "setlist": "test" }));
    assert_eq!(titles(&after), [CHARTED, MULTITRACK], "{after}");
    let first = &after["setlist"]["entries"][0];
    assert_eq!(
        (
            first["transition"].clone(),
            first["notes"].clone(),
            first["piece"]["key"]["root"].clone()
        ),
        (json!("segue"), json!("count in on the click"), json!(4)),
        "{first}"
    );
    // A refusal names what to read.
    let refused = mcp
        .call("setlist_move_entry", json!({ "setlist": "test", "entry": 99, "to": 0 }))
        .expect_err("no such entry");
    assert!(!refused.is_empty());

    // Each song's click and cues: the guide's tracks, the tempo, the markers; the click on.
    mcp.must("studio_use_song", json!({ "song": MULTITRACK }));
    let project = mcp.project();
    for name in ["Guide", "Click", "Cues"] {
        assert!(
            project["tracks"].as_array().expect("tracks").iter().any(|t| t["name"] == name),
            "a {name} track"
        );
    }
    assert_eq!(project["tempo"]["bpm"], 120.0);
    let markers: Vec<&str> = project["marks"]["markers"]
        .as_array()
        .expect("markers")
        .iter()
        .filter_map(|m| m["name"].as_str())
        .collect();
    assert!(markers.contains(&"COUNT-IN") && markers.contains(&"SONGSTART"), "{markers:?}");
    mcp.must("transport_set_metronome", json!({ "on": true }));

    // Played through: the set opens on its first song (the song pointed at is the open one again).
    mcp.must("studio_use_song", json!({ "song": null }));
    mcp.open(2);
    assert_eq!(mcp.must("read_get_followed_song", json!({}))["title"], CHARTED);
    mcp.must("perform_next_song", json!({}));
    assert_eq!(mcp.must("read_get_followed_song", json!({}))["title"], MULTITRACK);
    mcp.end();

    // The setlist file has it, and a fresh server finds it.
    let file = std::fs::read_to_string(copy.library.join("Setlists/test.setlist")).expect("the setlist");
    assert!(file.contains("segue") && file.contains("count in on the click"), "{file}");
    let mut again = copy.start();
    let found = again.must("read_get_setlist", json!({ "setlist": "test" }));
    assert_eq!(titles(&found), [CHARTED, MULTITRACK], "found again");
    again.end();
    copy.source_untouched();
}

/// update-chart-and-lyrics: Fire's written chart read, a lyric and a
/// section's name changed, one step undone, saved, and found again.
#[test]
fn an_agent_updates_a_charts_lyrics_and_section_names_and_finds_them_again() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.offer(&["chart"]);
    mcp.open(2);
    let chart = mcp.must("read_get_chart", json!({}));
    assert_eq!(chart["source"], "chart", "Fire has a written chart");
    assert_eq!(chart["sections"][0]["name"], "Intro");
    let first_bar = mcp.must("read_get_chart_at", json!({ "at": 10.0 }));
    assert_eq!(first_bar["bar"]["section"], "Intro", "{first_bar}");
    mcp.must("project_history_mark_history", json!({ "name": "before-chart" }));

    mcp.must("chart_set_lyric", json!({ "bar": 5, "words": "Agent's line for the first verse" }));
    mcp.must("chart_name_section", json!({ "section": 1, "name": "Verse One" }));
    let changed = mcp.must("read_get_chart", json!({}));
    assert_eq!(changed["sections"][0]["name"], "Verse One", "{changed}");
    assert!(
        changed["text"]
            .as_str()
            .is_some_and(|text| text.contains("Agent's line for the first verse")),
        "the lyric is in the chart's text"
    );
    assert_eq!(mcp.must("read_get_chart_at", json!({ "at": 10.0 }))["bar"]["section"], "Verse One");

    // The section's name was wrong: one step back, the lyric stays.
    mcp.must("history_undo", json!({}));
    let undone = mcp.must("read_get_chart", json!({}));
    assert_eq!(undone["sections"][0]["name"], "Intro", "{undone}");
    assert!(
        undone["text"]
            .as_str()
            .is_some_and(|text| text.contains("Agent's line for the first verse")),
        "the lyric stayed"
    );
    assert_eq!(mcp.must("project_file_save_session", json!({}))["done"], "saved");
    mcp.end();
    assert!(
        copy.session_text(CHARTED).contains("Agent's line for the first verse"),
        "saved in the session"
    );

    let mut again = copy.start();
    again.open(2);
    let found = again.must("read_get_chart", json!({}));
    assert!(
        found["text"]
            .as_str()
            .is_some_and(|text| text.contains("Agent's line for the first verse")),
        "found again"
    );
    assert_eq!(found["sections"][0]["name"], "Intro");
    again.end();
    copy.source_untouched();
}

/// Notes for a song, through the two tools every app's MCP shares
/// (`song_notes_*`, the notes lens): written on a section, on a bar and as
/// the song's own, read back, one ticked off, changed and removed, saved in
/// the files every app reads, and found again by a fresh server. The song is
/// open: for a song only pointed at (`studio_use_song`) the song's own text
/// answers `unavailable`, its library read needing the live engine.
#[test]
fn an_agent_saves_notes_for_a_song_and_reads_them_back() {
    let Some(copy) = Copy::make() else { return };
    let mut mcp = copy.start();
    mcp.open(2);
    // The song opens as the setlist's call returns, or a moment after under load: wait for its sections.
    let until = Instant::now() + Duration::from_secs(60);
    let section = loop {
        let project = mcp.project();
        let first = project["marks"]["regions"].as_array().and_then(|regions| regions.iter().find_map(|region| region["name"].as_str())).map(str::to_owned);
        match first {
            Some(section) => break section,
            None if Instant::now() < until => std::thread::sleep(Duration::from_millis(200)),
            None => panic!("no sections after a minute: {}", project["marks"]),
        }
    };

    let empty = mcp.must("song_notes_read", json!({ "song": CHARTED }));
    assert_eq!((empty["anchored"].as_array().map(Vec::len), empty["song"]["text"].as_str()), (Some(0), Some("")), "Fire has no notes yet: {empty}");

    let on_section = mcp.must("song_notes_write", json!({ "text": "drums too loud in the monitors", "at": { "section": section } }));
    assert_eq!((on_section["text"].as_str(), on_section["at"]["section"].as_str()), (Some("drums too loud in the monitors"), Some(section.as_str())), "{on_section}");
    let bar = on_section["at"]["bar"].as_u64().expect("the section's bar");
    let on_bar = mcp.must("song_notes_write", json!({ "text": "cut on the 1", "at": { "bar": bar + 1, "beat": 1 } }));
    assert_eq!(on_bar["at"]["bar"].as_u64(), Some(bar + 1), "{on_bar}");
    mcp.must("song_notes_write", json!({ "text": "Bring the capo.", "song": CHARTED }));
    let own = mcp.must("song_notes_write", json!({ "text": "Break after the bridge.", "song": CHARTED }));
    assert_eq!(own["text"], "Bring the capo.\nBreak after the bridge.", "{own}");

    // Read back in time order; one ticked off, one changed, one taken away.
    let notes = mcp.must("song_notes_read", json!({ "song": CHARTED }));
    let texts: Vec<&str> = notes["anchored"].as_array().expect("anchored").iter().filter_map(|note| note["text"].as_str()).collect();
    assert_eq!(texts, ["drums too loud in the monitors", "cut on the 1"], "{notes}");
    assert_eq!(notes["song"]["text"], "Bring the capo.\nBreak after the bridge.");
    mcp.must("song_notes_write", json!({ "id": on_section["id"], "done": true }));
    mcp.must("song_notes_write", json!({ "id": on_bar["id"], "text": "cut on the 1, hard" }));
    mcp.must("song_notes_write", json!({ "id": on_bar["id"], "remove": true }));
    assert!(mcp.call("song_notes_write", json!({ "id": on_bar["id"], "text": "gone" })).expect_err("refused").contains("no anchored note"));
    let notes = mcp.must("song_notes_read", json!({ "song": CHARTED }));
    assert_eq!((notes["anchored"].as_array().map(Vec::len), notes["anchored"][0]["done"].clone()), (Some(1), json!(true)), "{notes}");
    // Another song's notes are its own.
    let other = mcp.must("song_notes_read", json!({ "song": MULTITRACK }));
    assert_eq!(other["song"]["text"], "", "{other}");

    // The song's own are in its song file at once; the anchored one is saved with the session.
    let song_file = std::fs::read_to_string(copy.library.join("Songs").join(CHARTED).join(format!("{CHARTED}.song"))).expect("the song file");
    assert!(song_file.contains("Bring the capo.") && song_file.contains("Break after the bridge."), "{song_file}");
    assert_eq!(mcp.must("project_file_save_session", json!({}))["done"], "saved");
    mcp.end();
    assert!(copy.session_text(CHARTED).contains("drums too loud in the monitors"), "the session holds the anchored note");

    let mut again = copy.start();
    again.open(2);
    let found = again.must("song_notes_read", json!({ "song": CHARTED }));
    assert_eq!(found["anchored"][0]["text"], "drums too loud in the monitors", "{found}");
    assert_eq!(found["anchored"][0]["at"]["section"], json!(section));
    assert_eq!(found["song"]["text"], "Bring the capo.\nBreak after the bridge.");
    again.end();
    copy.source_untouched();
}
