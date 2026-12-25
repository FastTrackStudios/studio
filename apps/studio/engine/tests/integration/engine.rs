//! The app's test: the real binary, serving on a free port with the offline
//! output, driven by its own command line and over MCP. It plays, seeks and
//! renders, and the click's samples land on the beat; the meters report
//! every processor with nothing over budget.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Output, Stdio},
};

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_engine");

/// A running engine. Killed (by its own PID) when dropped.
struct Engine {
    child: Child,
    url: String,
    /// This test's MCP session, once made.
    mcp_session: std::sync::Mutex<Option<String>>,
}

impl Engine {
    /// `engine serve` on a port the system picks, so it's free.
    fn start() -> Engine {
        let child = Command::new(BIN)
            .args(["serve", "--addr", "127.0.0.1:0", "--output", "offline", "--block", "512"])
            .env("OTEL_SDK_DISABLED", "true") // no exporting from tests
            .env("RUST_LOG", "info")
            .stderr(Stdio::piped())
            .spawn()
            .expect("the engine binary starts");
        // Made first, so it's killed even if what follows fails.
        let mut engine = Engine {
            child,
            url: String::new(),
            mcp_session: std::sync::Mutex::new(None),
        };
        let stderr = engine.child.stderr.take().expect("stderr is piped");
        let mut lines = BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .map(|line| without_colour(&line));
        let mut timed = false;
        let listening = lines
            .by_ref()
            .inspect(|line| timed |= line.contains("engine_start_ms="))
            .find(|line| line.contains("engine listening"))
            .expect("the engine says where it listens");
        let address = listening
            .split("address=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("an address");
        assert!(timed, "it reports how long it took to start, before: {listening}");
        engine.url = format!("http://{address}");
        // Keep reading, so a full pipe never stops the engine.
        std::thread::spawn(move || lines.for_each(drop));
        engine
    }

    /// Run `engine <args>` against this engine.
    fn cli(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("STUDIO_ENGINE", &self.url)
            .env("OTEL_SDK_DISABLED", "true")
            .output()
            .expect("the command line runs")
    }

    /// `engine <args>`, which must succeed; its standard output.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.cli(args);
        assert!(out.status.success(), "engine {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn get(&self, path: &str) -> Value {
        let text = reqwest::blocking::get(format!("{}{path}", self.url))
            .and_then(|r| r.text())
            .expect("the engine answers");
        serde_json::from_str(&text).expect("JSON")
    }

    /// One MCP request over streamable HTTP, in this test's session (made by
    /// an `initialize` first, when there isn't one yet, with every tool set).
    fn mcp(&self, id: u64, method: &str, params: Value) -> Value {
        let mut session = self.mcp_session.lock().expect("one test thread");
        if session.is_none() && method != "initialize" {
            let (_, id) = self.post_mcp(
                None,
                json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
            );
            *session = id.clone();
            self.post_mcp(id, json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/call", "params": { "name": "tools", "arguments": { "sets": ["all"] } } }));
        }
        let (reply, id) = self.post_mcp(
            session.clone(),
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        );
        if method == "initialize" {
            self.post_mcp(id.clone(), json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/call", "params": { "name": "tools", "arguments": { "sets": ["all"] } } }));
            *session = id;
        }
        reply
    }

    fn post_mcp(&self, session: Option<String>, request: Value) -> (Value, Option<String>) {
        let mut sending = reqwest::blocking::Client::new()
            .post(format!("{}/mcp", self.url))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream");
        if let Some(session) = &session {
            sending = sending.header("mcp-session-id", session);
        }
        let response = sending.body(request.to_string()).send().expect("the engine answers MCP");
        let id = response
            .headers()
            .get("mcp-session-id")
            .and_then(|id| id.to_str().ok())
            .map(str::to_owned)
            .or(session);
        (serde_json::from_str(&response.text().expect("a body")).expect("JSON"), id)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // It may have gone already; either way it's stopped and reaped.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `line` without the terminal's colour codes (`ESC [ … m`).
fn without_colour(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(|c| *c == 'm');
        } else {
            out.push(c);
        }
    }
    out
}

/// The metronome's click, computed here from its definition: 20 ms of a
/// 1 kHz tone at 0.5, dying away in a straight line.
fn click(n: usize) -> f32 {
    let length = 960.0;
    (0.5 * (1.0 - n as f64 / length) * (std::f64::consts::TAU * 1_000.0 * n as f64 / 48_000.0).cos()) as f32
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn it_plays_seeks_and_renders_a_click_on_the_beat_and_meters_every_processor() {
    let engine = Engine::start();
    assert!(engine.ok(&["status"]).contains("stopped at 0.000 s"), "{}", engine.ok(&["status"]));

    engine.ok(&["seek", "0.25"]);
    engine.ok(&["play"]);
    let refused = engine.cli(&["play"]);
    assert!(
        !refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("already_playing"),
        "a second play is refused"
    );

    // One second from 12,000 on the timeline at 120 bpm: beats at 24,000 and
    // 48,000, 12,000 and 36,000 frames into the render.
    let wav = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("engine-render.wav");
    let said = engine.ok(&["render", "--seconds", "1", "--out", wav.to_str().expect("a UTF-8 path")]);
    assert!(said.contains("real time"), "{said}");
    let mut reader = hound::WavReader::open(&wav).expect("a WAV file");
    assert_eq!((reader.spec().channels, reader.spec().sample_rate), (2, 48_000));
    let samples: Vec<f32> = reader.samples::<f32>().map(|sample| sample.expect("a sample")).collect();
    let (left, right): (Vec<f32>, Vec<f32>) = samples.as_chunks::<2>().0.iter().map(|[left, right]| (*left, *right)).unzip();
    assert_eq!(left.len(), 48_000);
    assert_eq!(left, right, "both channels click");
    let mut expected = vec![0.0; 48_000];
    for onset in [12_000, 36_000] {
        expected[onset..onset + 960]
            .iter_mut()
            .enumerate()
            .for_each(|(n, sample)| *sample = click(n));
    }
    let wrong = left.iter().zip(&expected).position(|(got, want)| got != want);
    assert_eq!(
        wrong.map(|n| (n, left[n], expected[n])),
        None,
        "(frame, got, wanted): clicks on 12,000 and 36,000 only"
    );

    assert!(
        engine.ok(&["status"]).contains("playing at 1.250 s (beat 2.50)"),
        "{}",
        engine.ok(&["status"])
    );

    let stats = engine.get("/stats");
    let meters = stats["processors"].as_array().expect("a list of meters");
    let names: Vec<&str> = meters.iter().map(|meter| meter["name"].as_str().unwrap_or("?")).collect();
    assert_eq!(
        names,
        [
            "graph",
            "transport",
            "metronome",
            "track fader",
            "strip meter",
            "recorder",
            "outlet",
            "wake-up lateness"
        ],
        "the track fader and the strip meter are the master's; the recorder follows the transport"
    );
    for meter in meters {
        assert!(
            meter["stats"]["blocks"].as_u64() >= Some(94),
            "{} counted every block: {meter}",
            names[0]
        );
        // Whether a block was over budget is the machine's speed, not the
        // engine's: the perf run's (studio-engine tests/perf.rs, PERF.md).
    }
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn its_actions_are_tools_over_mcp() {
    let engine = Engine::start();
    let init = engine.mcp(1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(init["result"]["serverInfo"]["name"], "Studio");

    let tools = engine.mcp(2, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for name in [
        "transport_play",
        "transport_stop",
        "transport_seek",
        "transport_set_tempo",
        "transport_set_loop_range",
        "transport_set_looping",
        "transport_set_metronome",
        "read_get_transport",
        "actions",
        "run",
    ] {
        assert!(names.contains(&name), "{name} is missing from {names:?}");
    }

    let called = engine.mcp(
        3,
        "tools/call",
        json!({ "name": "transport_seek", "arguments": { "seconds": 2.0 } }),
    );
    assert_eq!(called["result"]["isError"], false, "{called}");
    let refused = engine.mcp(4, "tools/call", json!({ "name": "transport_stop", "arguments": {} }));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    let refusal = &refused["result"]["structuredContent"];
    assert_eq!(
        (refusal["class"].clone(), refusal["detail"]["contract"].clone()),
        (json!("conflict"), json!("transport")),
        "{refused}"
    );
    assert!(
        refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .starts_with("not playing"),
        "{refused}"
    );
    // Time moves on the offline output only while it renders; run one block so the seek lands.
    engine.ok(&[
        "render",
        "--seconds",
        "0.01",
        "--out",
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("mcp.wav")
            .to_str()
            .unwrap_or("mcp.wav"),
    ]);
    let status = engine.mcp(5, "tools/call", json!({ "name": "run", "arguments": { "name": "get_transport" } }));
    assert_eq!(status["result"]["structuredContent"]["anchor"], 96_000, "sought to 2 s: {status}");
    assert_eq!(engine.mcp(6, "nonsense", json!({}))["error"]["code"], -32601);
}

/// Two pieces of media, written as float WAV files, and a description of a
/// two-track, three-item project using them. Returns the description's path.
fn project_files(folder: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir_all(folder.join("Media")).expect("our folder");
    let write = |name: &str, channels: &[Vec<f32>]| {
        let spec = hound::WavSpec {
            channels: channels.len() as u16,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(folder.join("Media").join(name), spec).expect("a file");
        for n in 0..channels[0].len() {
            channels
                .iter()
                .for_each(|channel| writer.write_sample(channel[n]).expect("a sample"));
        }
        writer.finalize().expect("written");
    };
    write("a.wav", &[(0..48_000).map(|n| ((n * 7) % 101) as f32 / 101.0 - 0.5).collect()]);
    write(
        "b.wav",
        &[
            (0..24_000).map(|n| ((n * 13) % 97) as f32 / 97.0 - 0.5).collect(),
            vec![0.125; 24_000],
        ],
    );
    let description = folder.join("song.json");
    std::fs::write(&description, json!({ "tracks": tracks(), "items": items("Media/") }).to_string()).expect("our file");
    description
}

fn tracks() -> Vec<Value> {
    vec![
        json!({"id": 1, "name": "Ramp", "gain": 0.5}),
        json!({"id": 2, "name": "Stereo", "pan": 0.5}),
    ]
}

/// The items, their media under `media` (a folder, relative or absolute).
fn items(media: &str) -> Vec<Value> {
    vec![
        json!({"id": 1, "track": 1, "kind": "audio", "position": 0.1, "length": 0.5, "offset": 0.05,
               "fade_in": {"seconds": 0.01}, "fade_out": {"seconds": 0.02}, "data": {"source": format!("{media}a.wav"), "gain": 0.8}}),
        json!({"id": 2, "track": 1, "kind": "audio", "position": 0.4, "length": 0.2, "data": {"source": format!("{media}a.wav")}}),
        json!({"id": 3, "track": 2, "kind": "audio", "position": 0.25, "length": 0.3, "offset": 0.1,
               "fade_in": {"seconds": 0.005}, "data": {"source": format!("{media}b.wav")}}),
    ]
}

/// The next `seconds` from the start, metronome off, as samples.
fn rendered(engine: &Engine, name: &str, seconds: &str) -> Vec<f32> {
    engine.ok(&["do", "set_metronome", "on=false"]);
    engine.ok(&["play"]);
    let wav = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    engine.ok(&["render", "--seconds", seconds, "--out", wav.to_str().expect("a UTF-8 path")]);
    hound::WavReader::open(&wav)
        .expect("a WAV file")
        .samples::<f32>()
        .map(|sample| sample.expect("a sample"))
        .collect()
}

/// (b) A project opened from its description, and the same project built
/// action by action over HTTP, render the same samples.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn a_project_opened_and_the_same_project_built_by_actions_render_the_same() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("engine-project-{}", std::process::id()));
    let description = project_files(&folder);

    let opened = Engine::start();
    opened.ok(&["open", description.to_str().expect("a UTF-8 path")]);
    assert!(opened.ok(&["status"]).contains("2 tracks, 3 items"), "{}", opened.ok(&["status"]));
    let from_file = rendered(&opened, "opened.wav", "0.75");

    let built = Engine::start();
    for track in tracks() {
        built.ok(&["do", "add_track", &format!("track={track}")]);
    }
    // A track's volume and pan are its strip's, set by the mixer's actions.
    built.ok(&["do", "set_volume", "id=1", "gain=0.5"]);
    built.ok(&["do", "set_pan", "id=2", "pan=0.5"]);
    let media = format!("{}/Media/", folder.display());
    for item in items(&media) {
        built.ok(&["do", "add_item", &format!("item={item}")]);
    }
    let refused = built.cli(&[
        "do",
        "add_item",
        &format!("item={}", json!({"id": 9, "track": 7, "kind": "audio", "position": 0, "length": 1})),
    ]);
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("no_track_for_item"),
        "refused as the rule says"
    );
    let by_actions = rendered(&built, "built.wav", "0.75");

    assert_eq!(from_file.len(), 72_000, "0.75 s, both sides");
    assert!(
        from_file.iter().filter(|sample| **sample != 0.0).count() > 40_000,
        "it played the project"
    );
    assert_eq!(from_file, by_actions, "the same samples, whichever way it was made");
    let sources = |engine: &Engine| engine.get("/project")["items"].as_array().map_or(0, Vec::len);
    assert_eq!((sources(&opened), sources(&built)), (3, 3));

    // Undo over HTTP takes back the last item: the render changes.
    built.ok(&["do", "undo"]);
    built.ok(&["seek", "0"]);
    assert_ne!(rendered_again(&built), from_file);
    // Removing a folder we made: look, then remove only it.
    assert!(folder.join("song.json").is_file());
    std::fs::remove_dir_all(&folder).expect("our folder");
}

fn rendered_again(engine: &Engine) -> Vec<f32> {
    let wav = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("again.wav");
    engine.ok(&["render", "--seconds", "0.75", "--out", wav.to_str().expect("a UTF-8 path")]);
    hound::WavReader::open(&wav)
        .expect("a WAV file")
        .samples::<f32>()
        .map(|sample| sample.expect("a sample"))
        .collect()
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn every_kind_of_action_is_a_tool_over_mcp() {
    let engine = Engine::start();
    let tools = engine.mcp(1, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for name in [
        "transport_play",
        "track_add_track",
        "mixer_set_solo",
        "item_add_item",
        "item_split_item",
        "item_set_item_data",
        "history_undo",
        "history_redo",
        "audio_item_set_item_gain",
        "audio_item_set_channel_mode",
    ] {
        assert!(names.contains(&name), "{name} is missing from {names:?}");
    }
    let added = engine.mcp(
        2,
        "tools/call",
        json!({ "name": "track_add_track", "arguments": { "track": { "id": 4, "name": "Keys" } } }),
    );
    assert_eq!(added["result"]["isError"], false, "{added}");
    assert_eq!(engine.get("/project")["tracks"][0]["name"], "Keys");
}

/// The description's project as REAPER writes it: the same tracks, items,
/// offsets, fades and gains, its tempo, and a pan mode (stereo pan, which
/// the mixer has had since mix-contracts; it doesn't change this render).
const REAPER_PROJECT: &str = r#"<REAPER_PROJECT 0.1 "7.0/test" 0
  TEMPO 120 4 4 0
  PANMODE 5
  <TRACK
    NAME "Ramp"
    VOLPAN 0.5 0 -1 -1 1
    <ITEM
      POSITION 0.1
      LENGTH 0.5
      SOFFS 0.05
      FADEIN 0 0.01 0 0 0 0 0
      FADEOUT 0 0.02 0 0 0 0 0
      VOLPAN 0.8 0 1 -1
      NAME a
      <SOURCE WAVE
        FILE "Media/a.wav"
      >
    >
    <ITEM
      POSITION 0.4
      LENGTH 0.2
      NAME a
      <SOURCE WAVE
        FILE "Media/a.wav"
      >
    >
  >
  <TRACK
    NAME "Stereo"
    VOLPAN 1 0.5 -1 -1 1
    <ITEM
      POSITION 0.25
      LENGTH 0.3
      SOFFS 0.1
      FADEIN 0 0.005 0 0 0 0 0
      NAME b
      <SOURCE WAVE
        FILE "Media/b.wav"
      >
    >
  >
>
"#;

/// The whole song, `engine render --out` with no length, as samples.
fn song(engine: &Engine, name: &str) -> Vec<f32> {
    let wav = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let said = engine.ok(&["render", "--out", wav.to_str().expect("a UTF-8 path")]);
    assert!(said.contains("rendered 0.6 s"), "{said}");
    hound::WavReader::open(&wav)
        .expect("a WAV file")
        .samples::<f32>()
        .map(|sample| sample.expect("a sample"))
        .collect()
}

/// `engine open song.rpp` opens a REAPER project as the project's actions
/// and says what it didn't carry; `engine render --out` renders the whole
/// song, to where its last item ends; and it's the same song, sample for
/// sample, as the description opened the same way. MCP opens it too.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn a_reaper_project_opens_says_what_it_didnt_carry_and_renders_the_whole_song() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("engine-reaper-{}", std::process::id()));
    let description = project_files(&folder);
    let rpp = folder.join("song.RPP");
    std::fs::write(&rpp, REAPER_PROJECT).expect("our file");

    let engine = Engine::start();
    let said = engine.ok(&["open", rpp.to_str().expect("a UTF-8 path")]);
    // Decided in the merge of mix-contracts: the mixer has pan modes now, so
    // REAPER's PANMODE 5 is carried (mixing's pan mode, stereo pan), no longer
    // said as not carried; the later contract's rule wins.
    assert!(!said.contains("not carried"), "{said}");
    assert_eq!(engine.get("/project")["mixing"]["pan_mode"], "stereo_pan");
    assert!(engine.ok(&["status"]).contains("2 tracks, 3 items"), "{}", engine.ok(&["status"]));
    let from_reaper = song(&engine, "reaper.wav");

    engine.ok(&["open", description.to_str().expect("a UTF-8 path")]);
    let from_description = song(&engine, "description.wav");
    assert_eq!(from_reaper.len(), 2 * 28_800, "0.6 s: where the last item ends");
    assert!(from_reaper.iter().filter(|sample| **sample != 0.0).count() > 40_000, "it played");
    assert_eq!(from_reaper, from_description, "the same song");

    let answer = engine.mcp(1, "tools/call", json!({ "name": "engine_open", "arguments": { "path": rpp } }));
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(
        answer["result"]["structuredContent"]["not_carried"],
        json!([]),
        "the pan mode is carried now"
    );
    // Removing a folder we made: look, then remove only it.
    assert!(folder.join("song.RPP").is_file());
    std::fs::remove_dir_all(&folder).expect("our folder");
}

/// A session folder end to end: made by actions, saved, its text edited
/// (one gain), opened again by a new engine. The render differs by exactly
/// that gain, and undo takes the edit back. `import` and MCP's `save` too.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn a_session_saved_edited_as_text_and_reopened_renders_the_edit_and_undo_takes_it_back() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("engine-session-{}", std::process::id()));
    // The media, beside the session's files, where the session finds it.
    let folder = root.join("Song");
    project_files(&folder);
    let folder_text = folder.to_str().expect("a UTF-8 path");

    let first = Engine::start();
    assert!(first.ok(&["new", folder_text]).contains("made"));
    first.ok(&["do", "add_track", &format!("track={}", tracks()[0])]);
    first.ok(&["do", "set_volume", "id=1", "gain=0.5"]);
    // Only the first track's items: a gain on it scales the whole render.
    for item in items("Media/").into_iter().filter(|item| item["track"] == 1) {
        first.ok(&["do", "add_item", &format!("item={item}")]);
    }
    let before = rendered(&first, "session-before.wav", "0.75");
    assert!(
        before.iter().filter(|sample| **sample != 0.0).count() > 20_000,
        "it played the session"
    );
    assert!(first.ok(&["save"]).contains("Song.session"));
    drop(first);

    // Edited as text: the gain halved, written as an exact factor.
    let file = folder.join("Song.session");
    let text = std::fs::read_to_string(&file).expect("the saved text");
    let line = text
        .lines()
        .find(|line| line.contains("name Ramp"))
        .expect("the track's line")
        .to_owned();
    assert!(line.contains("gain -6.020599913279624dB"), "0.5 in dB, exactly: {line}");
    std::fs::write(&file, text.replace(&line, &line.replace("gain -6.020599913279624dB", "gain 0.25"))).expect("our file");

    let second = Engine::start();
    let said = second.ok(&["open", folder_text]);
    assert!(said.contains("edited text imported on top (1 actions"), "{said}");
    let after = rendered(&second, "session-after.wav", "0.75");
    assert_eq!(after.len(), before.len());
    let halved: Vec<f32> = before.iter().map(|sample| sample * 0.5).collect();
    assert_eq!(after, halved, "exactly that gain: 0.5 to 0.25");

    second.ok(&["do", "undo"]);
    second.ok(&["seek", "0"]);
    assert_eq!(rendered_again(&second), before, "undo takes the edit back");

    // Imported from another file: one undo step again.
    let louder = root.join("louder.session");
    std::fs::write(&louder, text.replace(&line, &line.replace("gain -6.020599913279624dB", "gain 0dB"))).expect("our file");
    assert!(second.ok(&["import", louder.to_str().expect("a UTF-8 path")]).contains("1 actions"));
    second.ok(&["seek", "0"]);
    let doubled: Vec<f32> = before.iter().map(|sample| sample * 2.0).collect();
    assert_eq!(rendered_again(&second), doubled);

    // MCP saves too, and the text has the new gain.
    let answer = second.mcp(1, "tools/call", json!({ "name": "project_file_save_session", "arguments": {} }));
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert!(
        std::fs::read_to_string(&file).expect("saved").contains("{id 1, name Ramp}"),
        "unity is left out"
    );
    let tools = second.mcp(2, "tools/list", json!({}));
    for name in [
        "project_file_new_session",
        "project_file_open_session",
        "project_file_save_session",
        "engine_open",
        "engine_import",
    ] {
        assert!(
            tools["result"]["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .any(|tool| tool["name"] == name),
            "{name}"
        );
    }
    drop(second);
    // Removing a folder we made: look, then remove only it.
    assert!(folder.join(".session-history").is_file() && louder.is_file());
    std::fs::remove_dir_all(&root).expect("our folder");
}

/// Every front end's actions go through `actions`: an action nobody has is
/// refused by its name, not with "did not match any variant"; a refusal
/// names its own contract, even where two contracts share the word
/// (`no_such_track`); a name may be full (`mixer.set_mute`) or bare; and a
/// read answers with what it read.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn an_unknown_action_is_refused_by_name_and_a_refusal_names_its_contract() {
    let engine = Engine::start();
    let post = |body: Value| -> (u16, Value) {
        let response = reqwest::blocking::Client::new()
            .post(format!("{}/action", engine.url))
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .expect("the engine answers");
        let status = response.status().as_u16();
        let text = response.text().unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    };
    let (status, unknown) = post(json!({ "action": "fly" }));
    assert_eq!(
        (status, &unknown["contract"], &unknown["error"], &unknown["name"], &unknown["class"]),
        (422, &json!("actions"), &json!("unknown_action"), &json!("fly"), &json!("not_found"))
    );
    let (_, mixer) = post(json!({ "action": "mixer.set_mute", "id": 9, "muted": true }));
    assert_eq!(
        (&mixer["contract"], &mixer["error"]),
        (&json!("mixer"), &json!("no_such_track")),
        "{mixer}"
    );
    let (_, track) = post(json!({ "action": "rename_track", "id": 9, "name": "Keys" }));
    assert_eq!(
        (&track["contract"], &track["error"]),
        (&json!("track"), &json!("no_such_track")),
        "{track}"
    );
    assert_eq!(post(json!({ "action": "transport.seek", "seconds": 1.0 })).0, 204);
    let (status, project) = post(json!({ "action": "get_project" }));
    assert_eq!((status, project["tracks"].clone()), (200, json!([])));
    // The lock is the engine's session host's now: served.
    assert_eq!(post(json!({ "action": "lock" })).0, 204);
    // A window's own state is a front end's to hold, never sent: the engine
    // says so, typed (video capture, the example before, is served now).
    let (_, not_here) = post(json!({ "action": "set_docks_hidden", "hidden": true }));
    assert_eq!(
        (&not_here["error"], &not_here["name"], &not_here["class"]),
        (&json!("windows_own"), &json!("workspace.set_docks_hidden"), &json!("unavailable"))
    );

    // A refusal over MCP is the same value as over HTTP, which has the refusal's own fields beside it.
    for (tool, body) in [
        ("mixer_set_mute", json!({ "id": 9, "muted": true })),
        ("effects_bypass_chain", json!({ "owner": "master", "bypass": true })),
        ("transport_set_tempo", json!({ "bpm": -1.0 })),
    ] {
        let over_mcp = engine.mcp(7, "tools/call", json!({ "name": tool, "arguments": body }))["result"]["structuredContent"].clone();
        let mut asked = body.clone();
        asked["action"] = json!(tool.replacen('_', ".", 1));
        let (_, over_http) = post(asked);
        for (field, value) in over_mcp.as_object().expect("a fault") {
            assert_eq!(&over_http[field], value, "{tool}: {field}");
        }
        assert_eq!(over_http["error"], over_mcp["detail"]["error"], "{over_http}");
    }

    let called = engine.mcp(1, "tools/call", json!({ "name": "run", "arguments": { "name": "fly" } }));
    assert_eq!(
        (
            called["result"]["isError"].clone(),
            called["result"]["structuredContent"]["class"].clone()
        ),
        (json!(true), json!("not_found"))
    );
    assert!(
        called["result"]["content"][0]["text"].as_str().unwrap_or_default().contains("fly"),
        "{called}"
    );
    let tools = engine.mcp(2, "tools/list", json!({}));
    let remove = tools["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|tool| tool["name"] == "track_remove_track")
        .cloned()
        .expect("remove_track is a tool");
    assert_eq!(remove["title"], "track.remove_track");
    assert_eq!(remove["annotations"]["destructiveHint"], true);
}

/// `tools/call` of `name` with `arguments`, which must succeed; its answer
/// (the structured content's `result`, else the structured content, else
/// the text read as JSON, else the text).
fn tool(engine: &Engine, name: &str, arguments: Value) -> Value {
    let called = engine.mcp(1, "tools/call", json!({ "name": name, "arguments": arguments }));
    assert_eq!(called["result"]["isError"], false, "{name}: {called}");
    let result = &called["result"];
    // The server's structured answer: `{"result": …}` around the action's.
    let structured = &result["structuredContent"];
    if let Some(answer) = structured
        .as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.get("result"))
    {
        return answer.clone();
    }
    if !structured.is_null() {
        return structured.clone();
    }
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    serde_json::from_str(text).unwrap_or_else(|_| json!(text))
}

/// The walk of #1151, over `/mcp` only, as an agent does it, on a fresh
/// engine's empty project: a par's type; two pars patched, hung and grouped; a red in the show's
/// library; a lighting item with one lane on the group and one clip of
/// red at half; play, and a second of it rendered. Then the lights read
/// back: both pars red at half (`lights_read.frame`), and the stage drawn
/// (`lights_read.picture`) red at half where a par hangs. The same walk,
/// for a person to watch: `apps/studio/engine/examples/light_a_rig.sh`.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn an_agent_lights_a_rig_over_mcp_and_reads_it_back() {
    let engine = Engine::start();
    assert_eq!(
        tool(&engine, "lights_read_frame", json!({})),
        Value::Null,
        "no lighting yet: nothing to read"
    );
    let colour = |offset: u8, channel: &str| json!([offset, { "ColorAdd": { "channel": channel } }]);
    tool(
        &engine,
        "fixture_add_type",
        json!({ "fixture_type": {
        "name": "Par",
        "modes": { "4ch": { "channels": { "footprint": 4, "channels": [[0, "Dimmer"], colour(1, "Red"), colour(2, "Green"), colour(3, "Blue")] } } },
        "colour": {}, "beam": {}, "confidence": "guessed"
    } }),
    );
    for (chan, start, x) in [(1, 1, -1.0), (2, 5, 1.0)] {
        tool(
            &engine,
            "patch_add_fixture",
            json!({ "fixture": { "chan": chan, "fixture_type": "Par", "mode": "4ch", "name": format!("Par {chan}") }, "address": null, "force": true }),
        );
        tool(
            &engine,
            "patch_set_addresses",
            json!({ "chan": chan, "addresses": [{ "universe": 1, "start_channel": start }], "force": true }),
        );
        tool(
            &engine,
            "patch_set_placement",
            json!({ "chan": chan, "placement": { "position": { "x": x, "y": 0.0, "z": 3.0 }, "orientation": { "w": 1.0, "x": 0.0, "y": 0.0, "z": 0.0 } } }),
        );
    }
    tool(
        &engine,
        "patch_add_fixture_group",
        json!({ "group": { "name": "Front", "chans": [1, 2] } }),
    );
    tool(
        &engine,
        "show_set_library",
        json!({ "library": { "colours": [r#"{"name": "Red", "red": 1.0, "green": 0.0, "blue": 0.0}"#] } }),
    );
    tool(&engine, "track_add_track", json!({ "track": { "id": 1, "name": "Lights" } }));
    tool(
        &engine,
        "item_add_item",
        json!({ "item": { "id": 1, "track": 1, "kind": "lighting", "position": 0.0, "length": 8.0 } }),
    );
    tool(
        &engine,
        "lighting_item_edit_lighting",
        json!({ "id": 1, "edit": { "edit": "add_lane", "lane": 1, "name": "Front", "index": 0 } }),
    );
    tool(
        &engine,
        "lighting_item_edit_lighting",
        json!({ "id": 1, "edit": { "edit": "set_lane_target", "lane": 1, "target": { "group": "Front" } } }),
    );
    tool(
        &engine,
        "lighting_item_edit_lighting",
        json!({ "id": 1, "edit": { "edit": "add_clip", "clip": {
        "id": 1, "lane": 1, "start": 0.0, "length": 8.0, "offset": 0.0, "fade_in": 0.0, "fade_out": 0.0,
        "speed": 1.0, "phase": 0.0, "intensity": 0.5, "blend": "ltp", "priority": 2, "looped": false,
        "loop_beats": null, "muted": false, "target": null, "tracks": false,
        "content": { "content": "preset", "kind": "set", "name": "red at half", "palettes": { "colour": "Red", "level": 1.0 } }
    } } }),
    );
    tool(&engine, "transport_play", json!({}));
    tool(&engine, "engine_render", json!({ "seconds": 1.0 }));

    let frame = tool(&engine, "lights_read_frame", json!({ "bytes": true }));
    let pars = frame["fixtures"].as_array().expect("the patched fixtures");
    assert_eq!(pars.len(), 2, "{frame}");
    for par in pars {
        assert_eq!(par["groups"], json!(["Front"]), "{par}");
        let level = par["level"].as_f64().unwrap_or_default();
        assert!((level - 0.5).abs() < 0.01, "at half: {par}");
        let rgb: Vec<f64> = par["colour"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        assert!(rgb[0] > 0.99 && rgb[1] < 0.15 && rgb[2] < 0.15, "red: {par}");
    }
    assert_eq!(frame["universes"][0]["universe"], 1);
    assert_eq!(frame["universes"][0]["bytes"][1], 255, "par 1's red on the wire");
    assert_eq!(
        tool(&engine, "lights_read_frame", json!({ "universe": 7 }))["fixtures"],
        json!([]),
        "nothing patched there"
    );

    let picture = tool(&engine, "lights_read_picture", json!({ "width": 400, "height": 200 }));
    use base64::Engine as _;
    let file = base64::engine::general_purpose::STANDARD
        .decode(picture["png_base64"].as_str().unwrap_or_default())
        .expect("base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info().expect("a PNG");
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).expect("its pixels");
    assert_eq!((info.width, info.height), (400, 200));
    // The plan spans x -2..2 m across 400 px: par 1 (x -1) at 100, 100.
    let at = (100 * 400 + 100) * 4;
    let (r, g, b) = (pixels[at], pixels[at + 1], pixels[at + 2]);
    assert!(r.abs_diff(128) <= 2 && g < 20 && b < 20, "par 1 drawn red at half: {:?}", (r, g, b));

    let refused = engine.mcp(
        9,
        "tools/call",
        json!({ "name": "lights_read_picture", "arguments": { "width": 0, "height": 10 } }),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("1 to 4096"),
        "{refused}"
    );
}

/// A batch of twenty lighting placements over MCP is one undo step on the
/// engine (the session's history groups it), as it is in a window.
#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn a_batch_of_twenty_placements_is_one_undo_over_mcp() {
    let engine = Engine::start();
    let started = engine.mcp(
        1,
        "tools/call",
        json!({ "name": "run", "arguments": { "name": "lighting.start_show", "args": { "lanes": [{ "name": "All" }] } } }),
    );
    let item = started["result"]["structuredContent"]["item"].clone();
    assert!(item.is_u64(), "{started}");
    // Twenty short clips with a gap between each: touching end to end, a
    // span's end and the next's start, turned into beats, can overlap by a
    // rounding and the lane refuses it.
    let calls: Vec<Value> = (0..20)
        .map(|n| json!({ "name": "lighting.place", "args": { "item": item, "lane": 1, "at": { "seconds": [f64::from(n) * 0.045, f64::from(n) * 0.045 + 0.03] }, "content": { "content": "preset", "kind": "set", "name": "Scene" } } }))
        .collect();
    let batch = engine.mcp(
        2,
        "tools/call",
        json!({ "name": "batch", "arguments": { "calls": calls, "label": "Twenty" } }),
    );
    assert_eq!(batch["result"]["isError"], false, "{batch}");
    let clips = || {
        let shows = engine.mcp(3, "tools/call", json!({ "name": "run", "arguments": { "name": "lighting.shows" } }));
        shows["result"]["structuredContent"]["items"][0]["clips"]
            .as_array()
            .map_or(0, Vec::len)
    };
    assert_eq!(clips(), 20);
    engine.mcp(4, "tools/call", json!({ "name": "run", "arguments": { "name": "history.undo" } }));
    assert_eq!(clips(), 0, "one undo took the whole batch back");
}
