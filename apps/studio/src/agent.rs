//! What an agent runs from a shell to act on the Studio the owner is
//! looking at, through its control socket (`agent-socket`, served by
//! `crate::control`):
//!
//! ```text
//! studio mcp [--tools core,mix] [--socket <path> | --session <folder>] [--start] [--http 127.0.0.1:<port>]
//! studio mcp --offline [--session <folder>]   a headless engine of its own, no window
//! studio do <action> [field=value…] [--json '{…}'] [--window <n>] [song=<title|entry|folder>]
//! studio do read.describe_action name=<action>   an action's argument schema
//! studio script <file.luau | -> [--args '{…}'] [--song <title|entry|folder>]   Luau, one undo step
//! studio bounce [song]… [--set [name]] [--stems] [--to <folder>]   mixes and stems as files, each measured
//! studio plan [<plan.json>] [--cues <cues.json>] [--song <title|entry|folder>]   a song's Ignition plan and cues into its session
//! studio look [--out picture.png] [--window <n>] [--width 1440] [--height 900]
//! ```
//!
//! `studio mcp` serves MCP on stdio (or streamable HTTP with `--http`)
//! against the running Studio: every action, the window's own included, and
//! `studio.windows`, `studio.use_window`, `studio.look` (a picture of the
//! window and its anchors). `studio do` runs one action and prints its
//! answer as JSON: exit 0 done, 2 refused (the refusal printed), 3 no Studio
//! running. Nothing binds a port unless `--http` asks.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use action_surface::ActionSurface;
use agent_socket::{Client, Look, Pointing, Which};
use architect_surface::{Class, Effect, Fault, Joined, Op, Surface};
use base64::Engine as _;
use serde_json::{Value, json};

/// Exit codes the agent's commands answer with.
pub mod exit {
    pub const REFUSED: i32 = 2;
    pub const NO_STUDIO: i32 = 3;
}

/// Where to find the app, from `--socket` / `--session`; else the newest
/// running of this program's own app (`ignition mcp` reaches Ignition, never
/// a Studio running beside it).
pub fn which(args: &[String]) -> Which {
    let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    match (flag("--socket"), flag("--session")) {
        (Some(socket), _) => Which::Socket(PathBuf::from(socket)),
        (None, Some(session)) => Which::Session(PathBuf::from(session)),
        (None, None) => Which::NewestOf(crate::launch::product().name().to_owned()),
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned()
}

/// Connect to the running Studio `which` names.
pub fn connect(which: &Which) -> Result<Arc<Client>, String> {
    let card = agent_socket::find(&agent_socket::runtime_path(), which)?;
    let client = Client::connect(&card)
        .map(Arc::new)
        .map_err(|why| format!("Studio (process {}) refused the connection: {why}", card.pid))?;
    // So its steps say whose they are, and a person can stop it by name.
    client.called(crate::signed::Name::of_the_environment().get());
    Ok(client)
}

/// Connect with the pass in `file`: as the agent it was made for.
fn connect_with(file: &std::path::Path) -> Result<Arc<Client>, String> {
    let card = agent_socket::Card::read(file).map_err(|why| {
        format!(
            "the pass {}: {why} (it may have been taken back, or the app closed)",
            file.display()
        )
    })?;
    Client::connect(&card)
        .map(Arc::new)
        .map_err(|why| format!("Studio (process {}) refused the pass: {why}", card.pid))
}

/// The window's own ops beside the table: the windows, which one calls go
/// to, and a look.
pub struct Windows {
    client: Arc<Client>,
    ops: Vec<Op>,
}

impl Windows {
    pub fn new(client: Arc<Client>) -> Windows {
        Windows { client, ops: window_ops() }
    }
}

/// The window's own ops, as listed (each answered by a [`Windows`]).
pub fn window_ops() -> Vec<Op> {
    {
        let object = |properties: Value| json!({ "type": "object", "properties": properties, "additionalProperties": false });
        let ops = vec![
            Op::new(
                "mix.master_history",
                Effect::Reads,
                "Render the open stereo master offline. Returns 100 ms points with seconds, musical position, integrated and short-term LUFS and local true peak in dBTP. Use transport.seek with the returned seconds.",
                object(json!({})),
            ),
            Op::new(
                "mix.align_tracks",
                Effect::Changes,
                "For whole printed sample returns against close mics use samples=true. To apply suggested polarity select explicit track ids in flip_samples and set apply=true. Otherwise measure eight seconds of selected tracks or folders against reference (default overhead). Returns signed sample corrections. Set preview_anchors to list matched phrase onsets in seconds from the passage start. Set item_offsets to slip single items and invert their polarity instead of editing track delays. Set apply to commit, override individual fixes by track id with samples and flip. Omit a track with null.",
                json!({"type":"object","required":["tracks"],"additionalProperties":false,"properties":{"tracks":{"type":"array","items":{"type":"integer"}},"reference":{"type":"integer"},"from":{"type":"number","minimum":0},"apply":{"type":"boolean"},"fixes":{"type":"object"},"samples":{"type":"boolean"},"item_offsets":{"type":"boolean"},"preview_anchors":{"type":"boolean"},"flip_samples":{"type":"array","items":{"type":"integer"}}}}),
            ),
            Op::new(
                "song.tempo_from_recording",
                Effect::Changes,
                "Take the open song's tempo map from its own drums and bass, a point a bar, with the meters its chart says. Without bar_one: only listens, and lists where bar 1 may be with what speaks for each, then the map from the first: which checks apply to this song, what they found, and where chart and recording part. Ask the owner to confirm the place by ear, then repeat with its beat as bar_one to lay the map in one undo step. SONGSTART is put on it; the recording never moves. bpm: roughly, when half or double was heard.",
                json!({"type":"object","additionalProperties":false,"properties":{"bar_one":{"type":"integer","minimum":0},"bpm":{"type":"number","minimum":20,"maximum":400}}}),
            ),
            Op::new(
                "studio.insert_media",
                Effect::Changes,
                "Copy local audio, MIDI or image (PNG, JPEG, GIF) files into the open song at seconds (default zero). Omit track for a new track. Use separate for one track per file or recorded for BWF timestamps.",
                json!({"type":"object","required":["files"],"additionalProperties":false,"properties":{"files":{"type":"array","minItems":1,"items":{"type":"string"}},"seconds":{"type":"number","minimum":0},"track":{"type":"integer"},"lane":{"type":"integer"},"separate":{"type":"boolean"},"recorded":{"type":"boolean"}}}),
            ),
            Op::new(
                "mix.transfer_items",
                Effect::Changes,
                "Copy track performances from a saved Session. Map source track IDs to destination IDs to replace items and comps without changing the mixer. Archive source IDs as new muted copies. Media stays at source. Preview first, repeat with confirm for one undo.",
                json!({"type":"object","required":["path"],"additionalProperties":false,"properties":{"path":{"type":"string"},"mapping":{"type":"object","additionalProperties":{"type":"integer"}},"archive":{"type":"array","items":{"type":"integer"}},"confirm":{"type":"string"}}}),
            ),
            Op::new(
                "mix.kit_on_hits",
                Effect::Changes,
                "Preview a sampler following an edit group's drum markers. Supply an absolute .signalpreset path and optionally one route per stereo output (1–16) to an existing track. Omit routes to suggest destinations. Optional align_ms maps note numbers to measured offsets. Only name verified print tracks in mute_prints. Set measure for per-drum timing, polarity and gain and repair for late automatic kick markers. Repeat with confirm for one undo step.",
                json!({"type":"object","additionalProperties":false,"required":["preset"],"properties":{"measure":{"type":"boolean"},"repair":{"type":"boolean"},
                    "group":{"type":"integer"},"preset":{"type":"string"},"confirm":{"type":"string"},
                    "align_ms":{"type":"object","additionalProperties":{"type":"number"}},
                    "mute_prints":{"type":"array","items":{"type":"integer"}},
                    "routes":{"type":"array","minItems":1,"items":{"type":"object","required":["output","track"],"additionalProperties":false,
                        "properties":{"output":{"type":"integer","minimum":1,"maximum":16},"track":{"type":"integer"},"gain":{"type":"number"},"invert":{"type":"boolean"}}}}
                }}),
            ),
            Op::new(
                "mix.swap_drums",
                Effect::Changes,
                "Give drums that already have samples another sound, at once and as one undo step: `preset` is an absolute .signalpreset path. `drum` is one drum by the name its hits have (\"Tom 1\"), left out for the whole kit. The sound is the preset's own on that drum's note, or `piece`, an engine id of the preset. Tracks, sends, effects and gates stay: each new mic goes to the output the old drum's same mic had. Mic levels come from the preset (faders and cables added up, its compressors and EQs not taken; for a \"… - dry returns\" file, from the kit beside it), the sends' levels made up for unless keep_levels is true. Lined up with the drum's own close mic in time (up to 50 ms) and polarity over up to 12 hits. As loud as the sound before it, measured over three strikes before the tracks' effects, up to 24 dB (match_loudness false: as the kit has it). Call it again to try another while the song plays: the sound before plays on until the new one is loaded, then fades under it. preview true only says what it would do. Needs a saved song and samples added with mix.kit_on_hits.",
                json!({"type":"object","additionalProperties":false,"required":["preset"],"properties":{"preset":{"type":"string"},"drum":{"type":"string"},"piece":{"type":"string"},"group":{"type":"integer"},"keep_levels":{"type":"boolean"},"match_loudness":{"type":"boolean"},"preview":{"type":"boolean"}}}),
            ),
            Op::new(
                "mix.suggest_drums",
                Effect::Reads,
                "The samples that sound most like a recorded drum, closest first, each with the preset mix.swap_drums takes. `drum`: by the name its hits have. `folder`: where the .signalpreset kits are (not its subfolders), else the folder the kit playing now came from. apart_db: how far the tone (40 Hz to 12 kHz, in sixths of an octave) and the ring of one strike on the close mics are from the average of up to 8 recorded hits, loudness left out. 0 is the same. A guide, not a judgement: listen to the first few. Strikes at most 120 different sounds and lists `limit` (10). Needs the recording as a WAV file played at its own speed.",
                json!({"type":"object","additionalProperties":false,"required":["drum"],"properties":{"drum":{"type":"string"},"folder":{"type":"string"},"group":{"type":"integer"},"limit":{"type":"integer","minimum":1,"maximum":120}}}),
            ),
            Op::new(
                "mix.replace_inserts",
                Effect::Changes,
                "Preview our effects in place of a song's plug-ins, their settings carried over. Alone: the inserts not running here. every: all plug-ins from other makers, running or not, bypassed ones too. Or set block and optionally matching for all with its processor ID. Restore using restore and replacement block ID. For a print use track and an absolute stereo WAV path starting at zero. Repeat with the returned confirm token to commit as one undo step. Use mix.unfreeze_track to restore a print.",
                object(
                    json!({"block":{"type":"integer"},"matching":{"type":"boolean"},"every":{"type":"boolean"},"restore":{"type":"boolean"},"track":{"type":"integer"},"print":{"type":"string"},"confirm":{"type":"string"}}),
                ),
            ),
            Op::new(
                "studio.settings",
                Effect::Changes,
                "Read machine settings and connected peer IDs. Supply one change, new_pass, or import a complete Styx string. export returns Styx without secrets. Display anchors use indices 0 to 2. effect_looks maps an effect's id to the look it opens with, null for the factory's. machines: the paired computers, and the song open on one of them. Its `do` is offer {on}, when_closed {on} (reachable while Session is closed here), quiet_here {on}, show_code, pair {code}, forget {key}, look {key}, open {project, copy}, new {name, bpm}, join, back, listen {closely} or account {ask: {sign_in: {offer, when_closed}} | sign_out | {remove: {key}}} (sign_in opens the system's browser); read again for how it went.",
                object(
                    json!({"recording":{"type":"object"},"editing":{"type":"object"},"recovery":{"type":"object"},"export_defaults":{"type":"object"},"export_presets":{"type":"array"},"open_home":{"type":"boolean"},"start_here":{"type":"boolean"},"plugin_folders":{"type":"array","items":{"type":"string"}},"effect_looks":{"type":["object","null"]},"rescan":{"type":"boolean"},"sample_rate":{"type":"integer"},"cancel_warning":{"type":"integer"},"following":{"type":"boolean"},"machines":{"type":"object","required":["do"]},"new_pass":{"type":"boolean"},"plugin_failure":{"enum":["warn","stop","report"]},"display":{"type":"object"},"stop":{"enum":["return","stay"]},"import":{"type":"string"},"export":{"type":"boolean"}}),
                ),
            ),
            Op::new(
                "listen.deliver_album",
                Effect::Changes,
                "After listen.album prepare finishes, write the prepared album with cue sheets, numbered separate tracks and reports in both native 24-bit and 16/44.1 WAV. Folder must be absolute. Ceiling defaults to -1 dBTP.",
                json!({"type":"object","required":["album","folder"],"properties":{"album":{"type":"string"},"artist":{"type":"string"},"folder":{"type":"string"},"ceiling":{"type":"number","minimum":-20,"maximum":0}},"additionalProperties":false}),
            ),
            Op::new(
                "listen.deliver_master",
                Effect::Changes,
                "Export a stereo float project-rate WAV from listen.start_bounce to 24-bit native and 16/44.1 WAV with JSON reports. Ceiling defaults to -1 dBTP.",
                json!({"type":"object","required":["input","folder","tags"],"properties":{"input":{"type":"string"},"folder":{"type":"string"},"ceiling":{"type":"number"},"tags":{"type":"object","required":["title","track"],"properties":{"title":{"type":"string"},"album":{"type":"string"},"artist":{"type":"string"},"track":{"type":"integer"},"isrc":{"type":"string"}}}},"additionalProperties":false}),
            ),
            Op::new(
                "mix.freeze_track",
                Effect::Changes,
                "Freeze an open track after inserts, before its fader, at project rate. Tail in seconds after the last item (default 0). The editable original remains.",
                json!({"type":"object","required":["track"],"properties":{"track":{"type":"integer"},"tail":{"type":"number","minimum":0}},"additionalProperties":false}),
            ),
            Op::new(
                "mix.unfreeze_track",
                Effect::Changes,
                "Reconnect the original of a frozen track in the open song. One undo step.",
                json!({"type":"object","required":["track"],"properties":{"track":{"type":"integer"}},"additionalProperties":false}),
            ),
            Op::new(
                "studio.windows",
                Effect::Reads,
                "The windows open in this Studio: each one's number, person, screenset, selection and edit cursor.",
                object(json!({})),
            ),
            Op::new(
                "studio.use_window",
                Effect::Changes,
                "Send this connection's calls to a window from now on: by its number (0 is the main one), its id (`main`, `person-1`) or its title, as studio.windows lists them; none: the main one, or the engine for what no window runs.",
                object(json!({ "window": { "type": ["integer", "string", "null"] } })),
            ),
            Op::new(
                USE_SONG,
                Effect::Changes,
                "Target a song by setlist title, id or session folder for subsequent calls on this connection. Omit song to return to the open song. Returns the previous target. Edits, undo, save and offline renders work on the selected song. Live transport stays with the open song.",
                object(json!({ "song": { "type": ["string", "null"] } })),
            ),
            Op::new(
                "studio.look",
                Effect::Reads,
                "Draw the window even when covered, minimised or locked. Includes main window menus. Pop-outs and headless windows redraw from state. Excludes GPU-only textures, video and stage viewer. Use `anchor` with [data-anchor=mixer] or [data-strip][data-track-name=Bass], `crop` in points [x,y,w,h], `scale` up to 1, `elements` for the anchor tree or `picture: false` for data alone. To see one part of the song without moving the window on screen: `view` (a screenset by name; `views: true` lists them and the themes), `span` across the arrangement, `tracks` alone, `theme`, `width` and `height`. `at` [x,y] answers what's drawn there (`under`: the items, tracks and controls with their ids, topmost first, and the second and bar).",
                object(json!({
                    "view": { "type": ["string", "null"] },
                    "span": { "description": "{\"bars\": {\"first\": 17, \"last\": 24}}, {\"seconds\": {\"from\": 8, \"to\": 12.5}} or {\"section\": {\"name\": \"Chorus\", \"nth\": 1}}", "type": ["object", "null"] },
                    "tracks": { "type": ["array", "null"], "items": { "type": ["integer", "string"] }, "minItems": 1 },
                    "theme": { "description": "pack or pack/theme", "type": ["string", "null"] },
                    "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "views": { "type": "boolean" },
                    "window": { "type": ["integer", "string"] },
                    "anchor": { "type": "string" },
                    "crop": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 },
                    "scale": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 },
                    "elements": { "type": "boolean" },
                    "picture": { "type": "boolean" },
                    "width": { "type": "integer", "minimum": 320, "maximum": 7680 },
                    "height": { "type": "integer", "minimum": 240, "maximum": 4320 },
                })),
            ),
            Op::new(
                POINT,
                Effect::Changes,
                "The pointer in a window, pressed, moved, let go, double-clicked and wheeled as a mouse does it, on the window on screen: in the arrangement, on the mixer, in the MIDI editor, and anywhere else (the title bar's tempo, position and rate, the zoom sliders, the progress bar, the dock's dividers, edges and floating windows, the bays, the browser, the inspector, Settings), where the steps are the mouse's own events given to the window's document. In the arrangement, what's in the middle of a gesture (a marquee, a razor area, an item's ghost, the ruler's loop) is drawn as it goes, and the release commits what the mouse's would. `steps` in order, each `{do: press|move|release|wheel|wait, …}`: press `at` (`button` left|middle|right, `clicks` 2 a double-click); move `to` over `ms` (200 unless said) in `steps` moves (one a frame unless said); release (`at` optional); wheel `lines` (and `across`) with `at` optional; wait `ms`. A place is `x,y` (window points), `t=8.5,track=3` (`track=Bass`, `bar=5` for a time, `ruler` for a track, `down=0.9` how far down the lane), an anchor id from the arrangement's geometry (`item:110`, `item:110@end`, `lane:3`) or `kind[field=value]` (`item[name=Kick Intro]`); on the mixer, `mixer.fader[track=Bass]` (any control: `mixer.pan`, `mixer.mute`…, or `mixer.strip`) or its anchor ids (`strip:<guid>@fader`), and a point over its strips is its; in the MIDI editor, `midi.note[pitch=60]` (`pitch=C4`, `at=bar 3`, `note=<id>`), `midi.empty[pitch=64,t=2.5]` (`t` quarter notes into the item, or `bar=3`, `beat=3.2`), `midi.velocity[note=<id>]`, `midi.key[pitch=60]` or its anchor ids (`note:7@end`, `row:60`), and a point over it is its. Anything else in the window: a point off the lanes, the strips and the editor, or an element by its attributes (`[data-title-drag=tempo]`, `[data-switch=mute]`, `[data-dock-divider]`, `dom:<selector>`; `studio.look` with `elements: true` lists them), pressed at its middle, answering `on: window`, the element `under` it and the actions the window ran (`committed`). A drag stays with what its press went to (a browser chip dragged onto a lane stays the window's). `held` keys through every step: shift, ctrl, alt, meta. Answers each step's place, what it committed, what's held and in the middle of after it, and its time.",
                object(json!({
                    "window": { "type": ["integer", "string"] },
                    "held": { "type": "array", "items": { "type": "string", "enum": ["shift", "ctrl", "alt", "meta"] } },
                    "steps": { "type": "array", "items": { "type": "object" }, "minItems": 1 },
                })),
            ),
        ];
        ops
    }
}

impl Windows {
    /// A window named by its number, id or title (`studio.windows`'s).
    fn window_of(&self, named: &Value) -> Result<Option<usize>, Fault> {
        match named {
            Value::Null => Ok(None),
            Value::Number(number) => Ok(number.as_u64().map(|n| n as usize)),
            Value::String(name) => {
                let windows = self.client.windows().map_err(|why| Fault::new(Class::Failed, why.to_string()))?;
                let wanted = name.trim().to_lowercase();
                windows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|window| {
                        [&window["id"], &window["title"], &window["name"]]
                            .iter()
                            .any(|said| said.as_str().is_some_and(|said| said.to_lowercase() == wanted))
                    })
                    .and_then(|window| window["window"].as_u64())
                    .map(|n| Some(n as usize))
                    .ok_or_else(|| Fault::new(Class::NotFound, format!("no window is called {name}")).with_see(["studio.windows"]))
            }
            other => Err(Fault::bad_arguments(
                "window",
                format!("{other} isn't a window's number, id or title"),
            )),
        }
    }
}

impl Surface for Windows {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = self.op(op)?.name.clone();
        match name.as_str() {
            "studio.settings" => {
                let response = self
                    .client
                    .ask(json!({"settings":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                response
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, response["error"].as_str().unwrap_or("Settings unavailable")))
            }
            "mix.master_history" => {
                let answer = self
                    .client
                    .ask(json!({"master_history":true}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Measurement failed")))
            }
            "mix.align_tracks" => {
                let answer = self
                    .client
                    .ask(json!({"align_tracks":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Alignment failed")))
            }
            "song.tempo_from_recording" => {
                let answer = self
                    .client
                    .ask(json!({"recorded_tempo":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("No tempo found")))
            }
            "studio.insert_media" => {
                let answer = self
                    .client
                    .ask(json!({"insert_media":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Import failed")))
            }
            "listen.deliver_album" => {
                let answer = self
                    .client
                    .ask(json!({"deliver_album":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Album delivery failed")))
            }
            "listen.deliver_master" => {
                let path = |k: &str| {
                    args[k]
                        .as_str()
                        .map(std::path::Path::new)
                        .ok_or_else(|| Fault::bad_arguments(op, k))
                };
                let tags = serde_json::from_value(args["tags"].clone()).map_err(|e| Fault::bad_arguments(op, e.to_string()))?;
                let files =
                    studio_engine::delivery::deliver(path("input")?, path("folder")?, &tags, args["ceiling"].as_f64().unwrap_or(-1.))
                        .map_err(|e| Fault::new(Class::Failed, e))?;
                Ok(json!(files))
            }
            "mix.transfer_items" => {
                let answer = self
                    .client
                    .ask(json!({"transfer_items":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Transfer failed")))
            }
            "mix.kit_on_hits" | "mix.replace_inserts" | "mix.swap_drums" | "mix.suggest_drums" => {
                let args = if let Some(asked) = name.strip_prefix("mix.").filter(|name| name.ends_with("_drums")) {
                    json!({ asked: args })
                } else if name == "mix.kit_on_hits" {
                    let mut request = json!({"kit":args});
                    if let Some(confirm) = args.get("confirm") {
                        request["confirm"] = confirm.clone();
                    }
                    request
                } else {
                    args
                };
                let answer = self
                    .client
                    .ask(json!({"replace_inserts":args}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Replacement failed")))
            }
            "mix.freeze_track" | "mix.unfreeze_track" => {
                let track = args["track"]
                    .as_u64()
                    .ok_or_else(|| Fault::bad_arguments(op, "Expected track number"))?;
                let tail = args.get("tail").cloned().unwrap_or(json!(0.0));
                let answer = self
                    .client
                    .ask(json!({"freeze_track":track,"thaw":op=="mix.unfreeze_track","tail":tail}))
                    .map_err(|e| Fault::new(Class::Failed, e.to_string()))?;
                answer
                    .get("ok")
                    .cloned()
                    .ok_or_else(|| Fault::new(Class::Failed, answer["error"].as_str().unwrap_or("Freeze failed")))
            }
            "studio.windows" => self.client.windows().map_err(|why| Fault::new(Class::Failed, why.to_string())),
            "studio.use_window" => {
                let window = self.window_of(&args["window"])?;
                self.client.use_window(window);
                Ok(json!({ "window": window }))
            }
            USE_SONG => {
                let song = match &args["song"] {
                    Value::Null => None,
                    Value::String(song) if song.trim().is_empty() => None,
                    Value::String(song) => Some(song.clone()),
                    other => {
                        return Err(Fault::bad_arguments(
                            USE_SONG,
                            format!("{other} isn't a song's title, entry id or folder"),
                        ));
                    }
                };
                let before = self.client.use_song(song.clone());
                Ok(json!({ "song": song, "before": before }))
            }
            "studio.look" => {
                let before = self.client.window();
                if !args["window"].is_null() {
                    self.client.use_window(self.window_of(&args["window"])?);
                }
                let look: Look = serde_json::from_value(args.clone()).map_err(|why| Fault::bad_arguments("studio.look", why))?;
                let seen = self.client.look(look);
                self.client.use_window(before);
                let mut seen = seen.map_err(|why| Fault::new(Class::Failed, why))?;
                if let Some(png) = seen.as_object_mut().and_then(|fields| fields.remove("png_base64")) {
                    seen[architect_mcp_images()] = json!([{ "data": png, "mimeType": "image/png" }]);
                }
                Ok(seen)
            }
            POINT => {
                let before = self.client.window();
                if !args["window"].is_null() {
                    self.client.use_window(self.window_of(&args["window"])?);
                }
                let mut asked = args.clone();
                asked.as_object_mut().map(|fields| fields.remove("window"));
                let pointing: Pointing = serde_json::from_value(asked).map_err(|why| Fault::bad_arguments(POINT, why))?;
                let done = self.client.point(&pointing);
                self.client.use_window(before);
                done.map_err(|why| Fault::new(Class::Failed, why))
            }
            other => unreachable!("{other} is in the list"),
        }
    }
}

/// The op that points in a window's arrangement (`session point`).
pub const POINT: &str = "studio.point";

/// The op that points a connection's calls at another song.
pub const USE_SONG: &str = "studio.use_song";

/// `architect_mcp::IMAGES`, by its value: a look's picture goes as an image.
fn architect_mcp_images() -> &'static str {
    "_images"
}

/// The surface an agent drives the running Studio through: every action,
/// and the windows' own ops.
pub fn surface(client: Arc<Client>) -> Arc<dyn Surface> {
    let actions: Arc<dyn Surface> = Arc::new(ActionSurface::new(client.clone(), session::Author::LOCAL));
    let windows: Arc<dyn Surface> = Arc::new(Windows::new(client));
    // The song's notes (the same two tools in every app's MCP); the lens sees `studio.use_song` too, so
    // the song pointed at is the song asked about.
    let pointed: Arc<dyn Surface> = Arc::new(Joined::new(vec![actions.clone(), windows.clone()]));
    let notes: Arc<dyn Surface> = Arc::new(song_notes_lens::Notes::new(pointed));
    // The rig's lens: Signal's tools, joined everywhere so `run` reaches them from any app.
    let signal: Arc<dyn Surface> = Arc::new(signal_lens::Lens::new(actions.clone()));
    let mut surfaces = vec![actions.clone(), windows];
    surfaces.extend(lights(&actions));
    surfaces.push(signal);
    surfaces.push(notes);
    surfaces.push(Arc::new(crate::mix_transfer::Tools::new(actions.clone())));
    crate::scripting::with_scripting(Arc::new(Joined::new(surfaces)))
}

/// The lighting lens and the set's lights beside the table: every app's but
/// Session's, which has no lighting tools at all (`ignition mcp` is where
/// the lights are made).
fn lights(actions: &Arc<dyn Surface>) -> Vec<Arc<dyn Surface>> {
    if crate::launch::product() == crate::launch::Product::Session {
        return Vec::new();
    }
    let lighting: Arc<dyn Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()).with_effects(effects()));
    let set: Arc<dyn Surface> = Arc::new(SetLights::new(actions.clone()));
    vec![lighting, set]
}

/// The effect library as the app plays it: the shipped effects with the
/// user's folder (this machine's configuration's `lighting_effects`) over
/// them, read again each time the lens evaluates a show, so an effect made
/// a moment ago (`effect_library.create_effect_file`) plays in its check
/// and picture. The app's own engine plays the same folder.
fn effects() -> lighting_lens::Effects {
    let env = |name: &str| std::env::var(name).ok();
    let folder = studio_config::load(&env, &crate::library::platform(), &crate::library::read_file)
        .ok()
        .map(|config| config.lighting_effects);
    Arc::new(move || {
        let mut library = light_effect_library::Library::shipped();
        if let Some(entries) = folder.as_ref().and_then(|folder| std::fs::read_dir(folder).ok()) {
            let files: Vec<(String, String)> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|e| e == "luau"))
                .filter_map(|path| {
                    Some((
                        path.file_name()?.to_string_lossy().into_owned(),
                        std::fs::read_to_string(&path).ok()?,
                    ))
                })
                .collect();
            // A file that doesn't load is left out, as the app leaves it.
            let _ = library.load_all(files.iter().map(|(file, text)| (file.as_str(), text.as_str())));
        }
        Some(library)
    })
}

/// The op that lists a setlist's songs with their lighting.
pub const SET_LIGHTS: &str = "lighting.setlist";

/// `lighting.setlist`: each song of a setlist with its lighting, read from
/// its saved files (no song is opened): what `studio light-set` prints.
pub struct SetLights {
    actions: Arc<dyn Surface>,
    ops: Vec<Op>,
}

impl SetLights {
    pub fn new(actions: Arc<dyn Surface>) -> SetLights {
        let ops = vec![Op::new(
            SET_LIGHTS,
            Effect::Reads,
            "The setlist's songs, each with its lighting, read from its saved files (no song is opened): its place, title and entry, its folder; `show`: the light show it plays (`sidecar` with the show's name and whether its file `Ignition/<name>.ignition` is here, `in_the_session`, or `dark`); `lit`: its lighting items and clips; its sections (and where they come from), length, tempo and the rig's size. `setlist` by id (read.get_setlists lists them); none: the one open. Point calls at one with studio.use_song {song: <title>}.",
            json!({ "type": "object", "properties": { "setlist": { "type": "string" } }, "additionalProperties": false }),
        )];
        SetLights { actions, ops }
    }
}

impl Surface for SetLights {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        self.op(op)?;
        let setlist = match args["setlist"].as_str() {
            Some(setlist) => setlist.to_owned(),
            None => self.actions.call("read.get_followed_song", json!({}))?["setlist"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| Fault::new(Class::NotFound, "no setlist is open: name one (`setlist`)").with_see(["read.get_setlists"]))?,
        };
        let resolved = self.actions.call("read.get_setlist", json!({ "setlist": setlist }))?;
        let songs = set_lights(&resolved);
        let lit = songs
            .iter()
            .filter(|song| song["show"]["kind"] != "dark" && song["lit"]["clips"].as_u64().unwrap_or(0) > 0)
            .count();
        Ok(json!({ "setlist": setlist, "name": resolved["setlist"]["name"], "songs": songs, "lit": lit }))
    }
}

/// Each song of a resolved setlist (`read.get_setlist`'s answer) with its
/// lighting, read from its saved session text.
pub fn set_lights(resolved: &Value) -> Vec<Value> {
    let entries = resolved["setlist"]["entries"].as_array().cloned().unwrap_or_default();
    let here = resolved["availability"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .zip(&here)
        .filter(|(entry, _)| entry["piece"]["kind"] == "song")
        .enumerate()
        .map(|(n, (entry, available))| {
            let mut line = json!({ "n": n + 1, "entry": entry["id"], "title": entry["piece"]["title"], "song": entry["piece"]["song"] });
            match (available["state"] == "here").then_some(available) {
                Some(found) => {
                    let folder = PathBuf::from(found["folder"].as_str().unwrap_or_default());
                    line["folder"] = json!(folder);
                    match session_text_in(&folder) {
                        Ok((file, project)) => {
                            line["session"] = json!(file);
                            line["show"] = show_of(&folder, &file);
                            let facts = lighting_lens::facts(&project);
                            line["lit"] = facts["lit"].clone();
                            line["facts"] = facts;
                        }
                        Err(why) => line["problem"] = json!(why),
                    }
                }
                None => line["problem"] = json!(format!("not here: {available}")),
            }
            line
        })
        .collect()
}

/// The show a session names (its `light-show` line) and whether its file is
/// here, or lighting in the session itself, or none.
fn show_of(folder: &std::path::Path, session: &std::path::Path) -> Value {
    let text = std::fs::read_to_string(session).unwrap_or_default();
    let head: String = text.lines().take(16).collect::<Vec<_>>().join("\n");
    match session_text::light_show::chosen(&head).0 {
        Some(name) => {
            let file = session_text::light_show::file(folder, &name);
            json!({ "kind": "sidecar", "name": name, "here": file.is_file(), "file": file })
        }
        None if text.contains("kind lighting") => json!({ "kind": "in_the_session" }),
        None => json!({ "kind": "dark" }),
    }
}

/// What `ignition mcp --help` prints.
pub const IGNITION_MCP_HELP: &str = "ignition mcp: Ignition's MCP server on stdio, attached to the running Ignition

  ignition mcp [--tools ignition,lighting] [--socket <path>] [--start] [--http 127.0.0.1:<port>]
  ignition mcp --library <folder> [--setlist <id>]
  ignition mcp --offline [--session <folder>]

  --tools a,b      the tool sets offered from the start (default: ignition,lighting); every action is reachable
                   through `run` whatever the sets. Sets: ignition, lighting, lighting_rig, setlist, transport,
                   session, all
  --socket         attach to the app serving that control socket (default: the newest running Ignition; a
                   Studio or Session running beside it is never chosen)
  --start          start a headless Ignition when none is running
  --library        a headless Ignition of its own over a library folder (<folder>/Songs, <folder>/Setlists),
                   stopped when the server ends: working on songs without the app open
  --setlist        with --library: the setlist it opens (e.g. recital)
  --http           serve streamable HTTP on that address instead of stdio (nothing else binds a port)
  --offline        an engine of this process's own, no window, one session (tests)
  --relay <url>    also reach the owner's devices through this relay (repeatable; FTS_DEVICE_RELAYS): web tabs,
                   other desktops (`ignition link`), phones. studio_devices lists them, studio_use_device picks
                   one; with a relay, no Ignition on this machine is no failure
  --relay-token-file  the owner's fts-auth token for the relay, a 0600 file (FTS_DEVICE_TOKEN_FILE)

Claude Code: claude mcp add ignition -- ignition mcp
";

/// What `signal mcp --help` prints.
pub const SIGNAL_MCP_HELP: &str = "signal mcp: Signal's MCP server on stdio, attached to the running Signal

  signal mcp [--tools signal] [--socket <path>] [--start] [--http 127.0.0.1:<port>]
  signal mcp --library <folder> [--setlist <id>]
  signal mcp --offline [--session <folder>]

  --tools a,b      the tool sets offered from the start (default: signal; attached to Signal's open window,
                   signal_live); every action is reachable through `run` whatever the sets. Sets: signal,
                   signal_live, signal_chain, signal_layers, signal_routing, signal_automation, setlist,
                   transport, session, listen, all
  --socket         attach to the app serving that control socket (default: the newest running Signal; a Studio,
                   Session or Ignition running beside it is never chosen)
  --start          start a headless Signal when none is running
  --library        a headless Signal of its own over a library folder (<folder>/Songs, <folder>/Setlists),
                   stopped when the server ends: working on a copy of the songs, never the live library
  --setlist        with --library: the setlist it opens
  --http           serve streamable HTTP on that address instead of stdio (nothing else binds a port)
  --offline        an engine of this process's own, no window, one session (tests)
  --relay <url>    also reach the owner's devices through this relay (repeatable; FTS_DEVICE_RELAYS)
  --relay-token-file  the owner's fts-auth token for the relay, a 0600 file (FTS_DEVICE_TOKEN_FILE)

Claude Code: claude mcp add signal -- signal mcp
";

/// What `session mcp --help` prints.
pub const SESSION_MCP_HELP: &str = "session mcp: Session's MCP server on stdio, attached to the running Session

  session mcp [--tools multitrack] [--socket <path>] [--start] [--http 127.0.0.1:<port>]
  session mcp --library <folder> [--setlist <id>]
  session mcp --offline [--session <folder>]

  --tools a,b      the tool sets offered from the start (default: multitrack,songs); every action is reachable
                   through `run` whatever the sets. Sets: multitrack, songs, transport, mix, edit, comp, midi,
                   chart, listen, session, devices, window, all
  --socket         attach to the app serving that control socket (default: the newest running Session; a
                   Studio or Ignition running beside it is never chosen)
  --start          start a headless Session when none is running
  --library        a headless Session of its own over a library folder (<folder>/Songs, <folder>/Setlists),
                   stopped when the server ends: working on songs without the app open (use a copy)
  --setlist        with --library: the setlist it opens
  --http           serve streamable HTTP on that address instead of stdio (nothing else binds a port)
  --offline        an engine of this process's own, no window, one session (tests)
  --relay <url>    also reach the owner's devices through this relay (repeatable; FTS_DEVICE_RELAYS)
  --relay-token-file  the owner's fts-auth token for the relay, a 0600 file (FTS_DEVICE_TOKEN_FILE)

Claude Code: claude mcp add session -- session mcp
";

/// What `studio mcp --help` prints.
pub const MCP_HELP: &str = "studio mcp: Studio's MCP server on stdio, attached to the running Studio (its session and windows)

  studio mcp [--tools core,lighting] [--session <folder> | --socket <path>] [--start] [--http 127.0.0.1:<port>]
  studio mcp --offline [--session <folder>]

  --tools a,b      the tool sets offered from the start (default: core,window); every action is reachable
                   through `run` whatever the sets. Sets: core, transport, mix, edit, midi, comp, chart,
                   lighting, setlist, listen, session, window, devices, more, all, aliases
  --session        attach to the Studio hosting that session folder (default: the newest running)
  --socket         attach to the Studio serving that control socket
  --start          start a headless Studio when none is running
  --http           serve streamable HTTP on that address instead of stdio (nothing else binds a port)
  --offline        an engine of this process's own, no window (tests)
  --relay <url>    also reach the owner's devices through this relay (studio_devices, studio_use_device)
  --relay-token-file  the owner's fts-auth token for the relay, a 0600 file

An MCP client's config: {\"command\": \"studio\", \"args\": [\"mcp\", \"--tools\", \"core,lighting\"]}
From a shell: studio do <action> field=value… | studio look --out window.png
";

/// The MCP profile of the app this program is.
fn profile() -> &'static studio_mcp::Profile {
    match crate::launch::product() {
        crate::launch::Product::Ignition => &studio_mcp::IGNITION,
        crate::launch::Product::Signal => &studio_mcp::SIGNAL,
        crate::launch::Product::Session => &studio_mcp::SESSION,
        crate::launch::Product::Studio => &studio_mcp::STUDIO,
    }
}

/// `studio mcp …` (and `ignition mcp …`, with Ignition's profile).
pub fn mcp(args: &[String]) -> Result<(), String> {
    let mut profile = profile();
    let me = profile.name.to_lowercase();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!(
            "{}",
            match profile.name {
                "Ignition" => IGNITION_MCP_HELP,
                "Signal" => SIGNAL_MCP_HELP,
                "Session" => SESSION_MCP_HELP,
                _ => MCP_HELP,
            }
        );
        return Ok(());
    }
    // `--library`: a headless app of its own over that library, stopped
    // when the server ends. With a relay (`--relay`), no app on this
    // machine is no failure: the devices are reached through it.
    let relays = crate::agent_devices::Relays::from_args(args);
    let mut started = None;
    let mut reached: Option<Arc<Client>> = None;
    let local: Option<Arc<dyn Surface>> = if args.iter().any(|arg| arg == "--offline") {
        Some(offline(flag(args, "--session").map(PathBuf::from))?)
    } else {
        match attach(args) {
            Ok((client, child)) => {
                started = child;
                // Signal's window serves its live tools, a headless Signal a song's session.
                profile = studio_mcp::attached(profile, client.hello());
                reached = Some(client.clone());
                Some(surface(client))
            }
            Err(why) if !relays.is_empty() => {
                eprintln!("{me} mcp: {why}; reaching devices through {}", relays.urls.join(", "));
                None
            }
            Err(why) => return Err(why),
        }
    };
    // Studio adds its windows' set; an app of one domain starts with its own.
    let defaults: Vec<String> = profile
        .default_sets
        .iter()
        .map(|set| (*set).to_owned())
        .chain((profile.name == "Studio").then(|| "window".to_owned()))
        .collect();
    let sets: Vec<String> = flag(args, "--tools")
        .map(|sets| sets.split(',').map(str::to_owned).collect())
        .unwrap_or(defaults);
    // Every call to the device chosen (studio.use_device), else this machine's app.
    let surface = crate::agent_devices::targeted(local, &relays, &format!("{me} mcp"))?;
    let name = crate::signed::Name::of_the_environment();
    // Over HTTP one request is answered at a time, whoever asks.
    let longest = if flag(args, "--http").is_some() {
        crate::signed::ONE_REQUEST
    } else {
        crate::signed::AN_HOUR
    };
    let surface: Arc<dyn Surface> = Arc::new(crate::signed::Signed::new(surface, name.clone(), longest));
    let runtime: Arc<dyn architect_mcp::Scripts> = Arc::new(crate::scripting::scripts(surface.clone()));
    let server = studio_mcp::server_as(profile, surface, Some(runtime));
    let served = match flag(args, "--http") {
        Some(address) => http(&server, &address),
        None => {
            let mut session = studio_mcp::Session::with_sets(sets);
            // A message at a time: the first says what the client is called.
            std::io::stdin()
                .lock()
                .lines()
                .try_for_each(|line| {
                    server.serve_stdio(line?.as_bytes(), std::io::stdout().lock(), &mut session)?;
                    session.client.iter().for_each(|client| name.or_client(client));
                    reached.iter().for_each(|app| app.called(name.get()));
                    Ok(())
                })
                .map_err(|why: std::io::Error| format!("stdio: {why}"))
        }
    };
    drop(started);
    served
}

/// The app on this machine `args` name (`--socket`, `--session`, else the
/// newest of this program's app; `--start` one when none runs; `--library`
/// a headless one of its own, stopped when what's given back is dropped).
pub fn attach(args: &[String]) -> Result<(Arc<Client>, Option<Started>), String> {
    let me = profile().name.to_lowercase();
    if let Some(library) = flag(args, "--library") {
        let (client, child) = start_on(&Start {
            session: None,
            library: Some(PathBuf::from(library)),
            setlist: flag(args, "--setlist"),
        })?;
        return Ok((client, Some(Started(child))));
    }
    let reached = match flag(args, "--pass") {
        Some(file) => Ok(connect_with(&PathBuf::from(file))?),
        None => connect(&which(args)),
    };
    let client = match reached {
        Ok(client) => client,
        Err(_) if args.iter().any(|arg| arg == "--start") => start(flag(args, "--session").map(PathBuf::from))?,
        Err(why) => return Err(why),
    };
    let hello = client.hello();
    eprintln!(
        "{me}: attached to {}, process {} ({} windows)",
        hello["app"].as_str().unwrap_or("Studio"),
        hello["pid"],
        hello["windows"].as_array().map_or(0, Vec::len)
    );
    Ok((client, None))
}

/// The ops this program knows with no app to run them: what a server with
/// only devices elsewhere offers (each call goes to the device chosen).
pub fn without_app() -> Arc<dyn Surface> {
    struct NoApp;
    impl action_surface::Runner for NoApp {
        fn run(&self, request: actions::Request) -> Result<Option<Value>, actions::Refusal> {
            Err(actions::Refusal::Action(actions::ActionError::NotServed {
                name: format!(
                    "{} with no app on this machine (studio.use_device picks one)",
                    request.action.name()
                ),
            }))
        }
    }
    let actions: Arc<dyn Surface> = Arc::new(ActionSurface::new(NoApp, session::Author::LOCAL));
    // The same lenses as the app's own surface (Session has no lighting): a device is reached with
    // this program's tool list.
    let signal: Arc<dyn Surface> = Arc::new(signal_lens::Lens::new(actions.clone()));
    let notes: Arc<dyn Surface> = Arc::new(song_notes_lens::Notes::new(actions.clone()));
    // A window's ops too: a desktop reached through a relay answers them.
    struct NoWindow(Vec<Op>);
    impl Surface for NoWindow {
        fn ops(&self) -> &[Op] {
            &self.0
        }
        fn call(&self, op: &str, _: Value) -> Result<Value, Fault> {
            Err(Fault::new(
                Class::NotServed,
                format!("{op} with no app on this machine (studio.use_device picks one)"),
            ))
        }
    }
    let windows: Arc<dyn Surface> = Arc::new(NoWindow(window_ops()));
    let mut surfaces = vec![actions.clone(), windows];
    surfaces.extend(lights(&actions));
    surfaces.push(signal);
    surfaces.push(notes);
    surfaces.push(Arc::new(crate::mix_transfer::Tools::new(actions.clone())));
    crate::scripting::with_scripting(Arc::new(Joined::new(surfaces)))
}

/// A headless app this server started for itself, stopped with it.
pub struct Started(std::process::Child);

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: a signal to our own child's pid; it saves nothing on its own.
        unsafe { libc::kill(self.0.id() as i32, libc::SIGTERM) };
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // It didn't stop: killed, and once it's gone (waited for, so it's
        // no longer a process), the socket and card it couldn't take away
        // taken away for it.
        let _ = self.0.kill(); // Already gone between the look and this: nothing to kill.
        let _ = self.0.wait(); // Killed: it ends; an error is a child already reaped.
        agent_socket::clear_dead(&agent_socket::runtime_path());
    }
}

/// A headless engine of this process's own, no window: what `--offline`
/// serves (tests, a machine with no Studio open).
fn offline(session: Option<PathBuf>) -> Result<Arc<dyn Surface>, String> {
    let engine = Arc::new(
        crate::start_engine(studio_engine::Config {
            output: studio_engine::Output::Offline,
            ..studio_engine::Config::default()
        })
        .map_err(|why| why.to_string())?,
    );
    if let Some(folder) = session {
        engine.open(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    Ok(over_engine(engine))
}

/// Everything an agent reaches of `engine` with no window.
pub(crate) fn over_engine(engine: Arc<studio_engine::Engine>) -> Arc<dyn Surface> {
    struct Engined(Arc<studio_engine::Engine>);
    impl action_surface::Runner for Engined {
        fn run(&self, request: actions::Request) -> Result<Option<Value>, actions::Refusal> {
            self.0.run_from_outside(request)
        }
        fn edits_alone(&self) -> bool {
            true
        }
    }
    let actions: Arc<dyn Surface> = Arc::new(ActionSurface::new(Engined(engine), session::Author::LOCAL));
    let signal: Arc<dyn Surface> = Arc::new(signal_lens::Lens::new(actions.clone()));
    let notes: Arc<dyn Surface> = Arc::new(song_notes_lens::Notes::new(actions.clone()));
    let mut surfaces = vec![actions.clone()];
    surfaces.extend(lights(&actions));
    surfaces.push(signal);
    surfaces.push(notes);
    surfaces.push(Arc::new(crate::mix_transfer::Tools::new(actions.clone())));
    crate::scripting::with_scripting(Arc::new(Joined::new(surfaces)))
}

/// `--start`: a headless app of its own started (on `session`, if
/// given), and attached to once its control socket answers. It keeps
/// running after the server ends, for the next to attach to.
fn start(session: Option<PathBuf>) -> Result<Arc<Client>, String> {
    start_on(&Start {
        session,
        library: None,
        setlist: None,
    })
    .map(|(client, _)| client)
}

/// What a headless app is started on.
struct Start {
    session: Option<PathBuf>,
    /// A library folder: its `Songs` and `Setlists`.
    library: Option<PathBuf>,
    setlist: Option<String>,
}

fn start_on(start: &Start) -> Result<(Arc<Client>, std::process::Child), String> {
    let app = crate::launch::product().name();
    // The program itself, not the `studio-mcp` link it may have been called by.
    let me = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|why| why.to_string())?;
    let mut command = std::process::Command::new(me);
    // Signal's rigs play the song's patch changes as time passes: its headless app has a clock of its
    // own (`--null`, no sound card); the others render when asked (`--offline`).
    command.args([
        "--headless",
        "--keep",
        if crate::launch::product() == crate::launch::Product::Signal {
            "--null"
        } else {
            "--offline"
        },
    ]);
    // Ignition headless keeps its own clock: no Ableton to wait for.
    if crate::launch::product() == crate::launch::Product::Ignition {
        command.arg("--own-clock");
    }
    if let Some(library) = &start.library {
        if !library.join("Songs").is_dir() {
            return Err(format!(
                "{} isn't a library: it has no Songs folder (a library is <folder>/Songs and <folder>/Setlists)",
                library.display()
            ));
        }
        command
            .env(studio_config::ENV_SONGS, library.join("Songs"))
            .env(studio_config::ENV_SETLISTS, library.join("Setlists"));
    }
    if let Some(setlist) = &start.setlist {
        command.args(["--setlist", setlist]);
    }
    if let Some(session) = &start.session {
        command.arg(session);
    }
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(headless_log())
        .spawn()
        .map_err(|why| format!("starting a headless {app}: {why}"))?;
    let socket = agent_socket::runtime_path().join(format!("control-{}.sock", child.id()));
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        if let Ok(client) = connect(&Which::Socket(socket.clone())) {
            eprintln!("{} mcp: started a headless {app}, process {}", app.to_lowercase(), child.id());
            return Ok((client, child));
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "the headless {app} (process {}) ended before it served its control socket: {status}",
                child.id()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill(); // It never answered: not left running.
    Err(format!(
        "the headless {app} (process {}) didn't open its control socket within two minutes",
        child.id()
    ))
}

/// Where a headless app's stderr goes: a file of its own in the folder
/// `STUDIO_HEADLESS_LOG` names (a test's, to see why one was slow to
/// start), or nowhere.
fn headless_log() -> std::process::Stdio {
    let Some(folder) = std::env::var_os("STUDIO_HEADLESS_LOG").map(PathBuf::from) else {
        return std::process::Stdio::null();
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let file = folder.join(format!("headless-{}-{nanos}.log", std::process::id()));
    match std::fs::create_dir_all(&folder).and_then(|()| std::fs::File::create(&file)) {
        Ok(file) => file.into(),
        Err(_) => std::process::Stdio::null(),
    }
}

/// Streamable HTTP on `address`: each request answered by the server (the
/// same as stdio's). A small HTTP/1.1 reader: one request a connection.
fn http(server: &studio_mcp::Server, address: &str) -> Result<(), String> {
    let listener = std::net::TcpListener::bind(address).map_err(|why| format!("--http {address}: {why}"))?;
    if !listener.local_addr().is_ok_and(|bound| bound.ip().is_loopback()) {
        eprintln!("studio mcp: {address} isn't this machine's loopback: anyone who can reach it can act on Studio");
    }
    eprintln!(
        "studio mcp: MCP over streamable HTTP at http://{}/mcp",
        listener.local_addr().map_err(|why| why.to_string())?
    );
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if let Err(why) = http_one(server, stream) {
            tracing::debug!(%why, "an HTTP request went wrong");
        }
    }
    Ok(())
}

fn http_one(server: &studio_mcp::Server, mut stream: std::net::TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let method = line.split_whitespace().next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_lowercase(), value.trim().to_owned()));
        }
    }
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0)
        .min(16 * 1024 * 1024);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let reply = server.handle_http(studio_mcp::HttpRequest { method, headers, body });
    write!(
        stream,
        "HTTP/1.1 {} OK\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reply.body.len()
    )?;
    for (name, value) in &reply.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    write!(stream, "\r\n")?;
    stream.write_all(&reply.body)?;
    stream.flush()
}

/// `field=value` arguments as an object: each value JSON where it reads as
/// JSON, else text; a JSON object given whole adds its fields.
pub fn fields(args: &[String]) -> Value {
    let mut fields = serde_json::Map::new();
    for arg in args {
        // A JSON object given as it is (`studio do x '{"a": 1}'`): its fields,
        // as `--json` gives them, not dropped for having no `=`.
        if let Ok(Value::Object(given)) = serde_json::from_str::<Value>(arg) {
            fields.extend(given);
        } else if let Some((name, value)) = arg.split_once('=') {
            fields.insert(
                name.to_owned(),
                serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned())),
            );
        }
    }
    Value::Object(fields)
}

/// `studio do batch --json '{"actions": [{"action": …}, …], "label": …}'`:
/// each in turn as one undo step; one refused takes the ones before it back.
fn batch(surface: &dyn Surface, asked: &Value) -> Result<Value, architect_surface::Fault> {
    use architect_surface::{Class, Fault};
    let wrong = || {
        Fault::new(
            Class::BadCall,
            "batch takes {\"actions\": [{\"action\": \"mixer.set_volume\", …}, …], \"label\": \"…\"}".to_owned(),
        )
    };
    let actions = asked["actions"]
        .as_array()
        .filter(|actions| !actions.is_empty())
        .ok_or_else(wrong)?;
    architect_surface::grouped(surface, asked["label"].as_str().unwrap_or("Agent: batch"), || {
        let mut answers = Vec::new();
        for (step, action) in actions.iter().enumerate() {
            let mut fields = action.as_object().cloned().ok_or_else(wrong)?;
            let name = fields
                .remove("action")
                .and_then(|name| name.as_str().map(str::to_owned))
                .ok_or_else(wrong)?;
            let answer = surface.call(&name, Value::Object(fields)).map_err(|mut fault| {
                fault.message = format!("step {step} ({name}): {}", fault.message);
                fault
            })?;
            answers.push(answer);
        }
        Ok(json!({ "answers": answers }))
    })
}

/// `studio do <action> [field=value…] [--json '{…}'] [--window n]`: the
/// answer as JSON on stdout; the exit code says what happened. `batch` runs
/// several as one undo step.
pub fn act(args: &[String]) -> i32 {
    let Some(name) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!(
            "studio do <action> [field=value…] [--json '{{…}}'] [--window <n>] [song=<title | entry | folder>]   e.g. studio do mixer.set_volume id=1 gain=0.5"
        );
        return exit::REFUSED;
    };
    let reached = match flag(args, "--pass") {
        Some(file) => connect_with(&PathBuf::from(file)),
        None => connect(&which(args)),
    };
    let client = match reached {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    if let Some(window) = flag(args, "--window").and_then(|window| window.parse().ok()) {
        client.use_window(Some(window));
    }
    let surface = crate::signed::Signed::new(
        surface(client.clone()),
        crate::signed::Name::of_the_environment(),
        crate::signed::AN_HOUR,
    );
    // `song=<title | entry | folder>` names the song to run on, unless the
    // action has a `song` of its own; `--song` always does.
    let own_song = surface.op(name).is_ok_and(|op| op.input["properties"].get("song").is_some());
    let mut song = flag(args, "--song");
    let skip_flags: Vec<String> = {
        let mut kept = Vec::new();
        let mut rest = args[1..].iter();
        while let Some(arg) = rest.next() {
            if let Some(named) = arg.strip_prefix("song=").filter(|_| !own_song) {
                song.get_or_insert_with(|| named.to_owned());
            } else if matches!(arg.as_str(), "--json" | "--window" | "--socket" | "--session" | "--song" | "--pass") {
                rest.next();
            } else {
                kept.push(arg.clone());
            }
        }
        kept
    };
    let arguments = match flag(args, "--json") {
        Some(json) => match serde_json::from_str(&json) {
            Ok(value) => value,
            Err(why) => {
                eprintln!("studio do: --json isn't JSON: {why}");
                return exit::REFUSED;
            }
        },
        None => fields(&skip_flags),
    };
    client.use_song(song);
    let answer = match name.as_str() {
        "batch" => batch(&surface, &arguments),
        _ => surface.call(name, arguments),
    };
    match answer {
        Ok(answer) => {
            println!("{}", answer_without_pictures(answer));
            0
        }
        Err(fault) => {
            println!("{}", serde_json::to_value(&fault).unwrap_or(Value::Null));
            eprintln!("studio do: {fault}");
            if fault.message.contains("didn't answer") {
                exit::NO_STUDIO
            } else {
                exit::REFUSED
            }
        }
    }
}

/// `studio agent-pass --name <agent> [--may look|play|edit|all] [--for <minutes>]`:
/// a pass for one agent, in a file of its own it is started with
/// (`mcp --pass <file>`); `--list` says which hold and who is stopped;
/// `--stop <agent>` and `--let-in <agent>`.
pub fn pass(args: &[String]) -> i32 {
    let asked = match (flag(args, "--stop"), flag(args, "--let-in"), flag(args, "--name")) {
        (Some(agent), ..) => json!({"stop": agent}),
        (_, Some(agent), _) => json!({"let_in": agent}),
        (.., Some(agent)) => {
            let minutes = match flag(args, "--for").map(|minutes| minutes.parse::<u64>()) {
                None => None,
                Some(Ok(minutes)) if minutes > 0 => Some(minutes),
                Some(_) => {
                    eprintln!("studio agent-pass: --for takes minutes, 1 or more");
                    return exit::REFUSED;
                }
            };
            json!({"make": {
                "agent": agent,
                "scope": flag(args, "--may").unwrap_or_else(|| "edit".to_owned()),
                "lasts_s": minutes.map(|minutes| minutes.saturating_mul(60)),
            }})
        }
        _ if args.iter().any(|arg| arg == "--list") => json!({}),
        _ => {
            eprintln!(
                "studio agent-pass --name <agent> [--may look|play|edit|all] [--for <minutes>] | --list | --stop <agent> | --let-in <agent>"
            );
            return exit::REFUSED;
        }
    };
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    // A person's own command: never as an agent.
    client.called(None);
    match client.ask(json!({"passes": asked})) {
        Ok(answer) if answer.get("err").is_none() => {
            println!("{}", answer.get("ok").unwrap_or(&answer));
            0
        }
        Ok(answer) => {
            println!("{}", answer["err"]);
            exit::REFUSED
        }
        Err(why) => {
            eprintln!("studio agent-pass: {why}");
            exit::NO_STUDIO
        }
    }
}

/// `studio workflow list`, `studio workflow export <name> --to <folder>`: a
/// workflow as a skill for an agent's own tooling, `<folder>/<name>/SKILL.md`.
/// Run by an agent as `workflow.begin` and what follows it.
///
/// # Errors
/// No such workflow, or the file couldn't be written.
pub fn workflow(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            for workflow in workflows::shipped() {
                let waits = if workflow.waits_on.is_empty() {
                    ""
                } else {
                    " (can't be begun yet)"
                };
                println!("{}{waits}: {}", workflow.name, workflow.says);
            }
            Ok(())
        }
        Some("export") => {
            let name = args.get(1).map_or("", String::as_str);
            let workflow = workflows::shipped().iter().find(|workflow| workflow.name == name);
            let workflow = workflow.ok_or_else(|| format!("there's no workflow called {name}"))?;
            let folder = PathBuf::from(flag(args, "--to").ok_or("--to <folder>: where the skill goes")?).join(name);
            let file = folder.join("SKILL.md");
            std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&file, workflows::words::skill(workflow)))
                .map_err(|why| format!("{}: {why}", file.display()))?;
            println!("{}", file.display());
            Ok(())
        }
        _ => Err("workflow list | workflow export <name> --to <folder>".into()),
    }
}

/// `studio script <file.luau | -> [--args '{…}'] [--song <title | entry | folder>]
/// [--socket <path>]`: the script run against the running Studio as one
/// undo step (`script.run`), on `--song` when it names one (open or not);
/// its answer as JSON, exit codes as `studio do`'s.
pub fn script(args: &[String]) -> i32 {
    let Some(file) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!("studio script <file.luau | -> [--args '{{…}}'] [--song <title | entry | folder>] [--socket <path>]   (- reads stdin)");
        return exit::REFUSED;
    };
    let source = if file == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        std::fs::read_to_string(file)
    };
    let source = match source {
        Ok(source) => source,
        Err(why) => {
            eprintln!("studio script: {file}: {why}");
            return exit::REFUSED;
        }
    };
    let given = match flag(args, "--args").map(|json| serde_json::from_str::<Value>(&json)) {
        None => json!({}),
        Some(Ok(value)) => value,
        Some(Err(why)) => {
            eprintln!("studio script: --args isn't JSON: {why}");
            return exit::REFUSED;
        }
    };
    let mut run = json!({ "source": source, "args": given, "name": file });
    if let Some(song) = flag(args, "--song") {
        run["song"] = json!(song);
    }
    let mut rest = vec!["script.run".to_owned(), "--json".to_owned(), run.to_string()];
    for name in ["--socket", "--session", "--window"] {
        if let Some(value) = flag(args, name) {
            rest.extend([name.to_owned(), value]);
        }
    }
    act(&rest)
}

/// `studio plan [<plan.json>] [--cues <cues.json>] [--song <title | entry
/// | folder>] [--socket <path>]`: a song's Ignition plan and intent cues
/// (docs/ignition/layers.md) written into its session's desk
/// (`desk.set_ignition_plan`, `desk.set_ignition_cues`), each read as the library's format
/// first (a file that doesn't read is refused, nothing written). With
/// `--song` the song named, open or not: an open song elsewhere is left as
/// it is. `-` for a file reads stdin; an empty file clears it.
pub fn plan(args: &[String]) -> i32 {
    let usage = "studio plan [<plan.json | ->] [--cues <cues.json | ->] [--song <title | entry | folder>] [--socket <path>]";
    let read = |file: &str| -> Result<String, String> {
        if file == "-" {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map(|_| text)
                .map_err(|why| format!("stdin: {why}"))
        } else {
            std::fs::read_to_string(file).map_err(|why| format!("{file}: {why}"))
        }
    };
    let plan_file = args.first().filter(|name| !name.starts_with("--")).cloned();
    let cues_file = flag(args, "--cues");
    if plan_file.is_none() && cues_file.is_none() {
        eprintln!("{usage}");
        return exit::REFUSED;
    }
    // Each file read as its format, and written compact (or cleared).
    let mut writes: Vec<(&str, &str, String)> = Vec::new();
    for (file, action, field) in [
        (plan_file, "desk.set_ignition_plan", "plan"),
        (cues_file, "desk.set_ignition_cues", "cues"),
    ] {
        let Some(file) = file else { continue };
        let text = match read(&file) {
            Ok(text) => text,
            Err(why) => {
                eprintln!("studio plan: {why}");
                return exit::REFUSED;
            }
        };
        let compact = if text.trim().is_empty() {
            Ok(String::new())
        } else if field == "plan" {
            serde_json::from_str::<ignition_library::Plan>(&text)
                .map_err(|e| e.to_string())
                .and_then(|p| serde_json::to_string(&p).map_err(|e| e.to_string()))
        } else {
            serde_json::from_str::<ignition_library::Cues>(&text)
                .map_err(|e| e.to_string())
                .and_then(|c| serde_json::to_string(&c).map_err(|e| e.to_string()))
        };
        match compact {
            Ok(json) => writes.push((action, field, json)),
            Err(why) => {
                eprintln!("studio plan: {file} isn't a {field} file (docs/ignition/layers.md): {why}");
                return exit::REFUSED;
            }
        }
    }
    for (action, field, json) in writes {
        let mut rest = vec![action.to_owned(), "--json".to_owned(), json!({ field: json }).to_string()];
        for name in ["--song", "--socket", "--session", "--window"] {
            if let Some(value) = flag(args, name) {
                rest.extend([name.to_owned(), value]);
            }
        }
        let code = act(&rest);
        if code != 0 {
            return code;
        }
    }
    0
}

fn answer_without_pictures(mut answer: Value) -> Value {
    answer.as_object_mut().map(|fields| fields.remove(architect_mcp_images()));
    answer
}

/// `studio look [--out picture.png] [--window <n|id|title>] [--anchor <selector>]
/// [--crop x,y,w,h] [--scale 0.5] [--density 2] [--elements] [--press <selector[@ms]>]… [--size WxH]`:
/// what a window shows: the
/// answer as JSON on stdout (the elements with `--elements`), its picture
/// to `--out`.
pub fn look(args: &[String]) -> i32 {
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    let windows = Windows::new(client);
    let mut asked = serde_json::Map::new();
    if let Some(window) = flag(args, "--window") {
        asked.insert("window".into(), window.parse::<u64>().map_or_else(|_| json!(window), |n| json!(n)));
    }
    if let Some(anchor) = flag(args, "--anchor") {
        asked.insert("anchor".into(), json!(anchor));
    }
    if let Some(crop) = flag(args, "--crop") {
        let numbers: Vec<f64> = crop.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        asked.insert("crop".into(), json!(numbers));
    }
    if let Some(scale) = flag(args, "--scale").and_then(|s| s.parse::<f64>().ok()) {
        asked.insert("scale".into(), json!(scale));
    }
    // `--density 2`: drawn from its state at 2 pixels a point (a retina display's).
    if let Some(density) = flag(args, "--density").and_then(|d| d.parse::<f64>().ok()) {
        asked.insert("density".into(), json!(density));
    }
    // `--size WxH`: drawn from its state at that size, not the presented frame.
    if let Some((width, height)) = flag(args, "--size").and_then(|size| {
        size.split_once('x')
            .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
    }) {
        asked.insert("width".into(), json!(width));
        asked.insert("height".into(), json!(height));
    }
    for (name, value) in [("view", flag(args, "--view")), ("theme", flag(args, "--theme"))] {
        if let Some(value) = value {
            asked.insert(name.into(), json!(value));
        }
    }
    // `--bars 17-24`, `--seconds 8-12.5`, `--section Chorus`: this much of
    // the song; `--tracks "Bass,Kick In"`: these alone.
    let pair = |name: &str| flag(args, name).and_then(|span| span.split_once('-').map(|(a, b)| (a.trim().to_owned(), b.trim().to_owned())));
    let number = |text: &str| serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
    if let Some((first, last)) = pair("--bars") {
        asked.insert("span".into(), json!({ "bars": { "first": number(&first), "last": number(&last) } }));
    } else if let Some((from, to)) = pair("--seconds") {
        asked.insert("span".into(), json!({ "seconds": { "from": number(&from), "to": number(&to) } }));
    } else if let Some(name) = flag(args, "--section") {
        asked.insert("span".into(), json!({ "section": { "name": name, "nth": 1 } }));
    }
    if let Some(tracks) = flag(args, "--tracks") {
        let tracks: Vec<&str> = tracks.split(',').map(str::trim).collect();
        asked.insert("tracks".into(), json!(tracks));
    }
    // `--at 640,200`: what's drawn there.
    if let Some(at) = flag(args, "--at") {
        asked.insert("at".into(), json!(at.split(',').map(|n| number(n.trim())).collect::<Vec<_>>()));
    }
    if args.iter().any(|arg| arg == "--views") {
        asked.insert("views".into(), json!(true));
    }
    let presses: Vec<&String> = args.windows(2).filter(|pair| pair[0] == "--press").map(|pair| &pair[1]).collect();
    if !presses.is_empty() {
        asked.insert("press".into(), json!(presses));
    }
    asked.insert("elements".into(), json!(args.iter().any(|arg| arg == "--elements")));
    let out = flag(args, "--out");
    asked.insert("picture".into(), json!(out.is_some()));
    match windows.call("studio.look", Value::Object(asked)) {
        Ok(mut seen) => {
            let image = seen.as_object_mut().and_then(|fields| fields.remove(architect_mcp_images()));
            if let (Some(out), Some(image)) = (&out, image) {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(image[0]["data"].as_str().unwrap_or_default())
                    .unwrap_or_default();
                if let Err(why) = std::fs::write(out, bytes) {
                    eprintln!("studio look: {out}: {why}");
                    return exit::REFUSED;
                }
            }
            println!("{seen}");
            0
        }
        Err(fault) => {
            eprintln!("studio look: {fault}");
            exit::REFUSED
        }
    }
}

/// `studio point …` ([`agent_socket::POINT_USAGE`]): the pointer in a
/// window's arrangement, pressed, moved, let go and wheeled as the mouse
/// does it there, on the window on screen; what each step did (its place,
/// what it committed, what's in the middle of after it, its time) as JSON
/// on stdout. `studio point --press "t=2,track=Bass" --move "t=5,track=Bass"
/// --ms 400 --release`, `studio point --held ctrl --drag "t=1,track=3"
/// "t=4,track=5"` (a razor area), `studio point --drag "bar=3,ruler" "bar=7,ruler"`
/// (the loop), `studio point --held ctrl --wheel -2 --over "t=30,track=1"`.
pub fn point(args: &[String]) -> i32 {
    let pointing = match Pointing::from_args(args) {
        Ok(pointing) => pointing,
        Err(why) => {
            eprintln!("studio point: {why}");
            return exit::REFUSED;
        }
    };
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    let windows = Windows::new(client);
    let mut asked = serde_json::to_value(&pointing).unwrap_or(Value::Null);
    if let Some(window) = flag(args, "--window") {
        asked["window"] = window.parse::<u64>().map_or_else(|_| json!(window), |n| json!(n));
    }
    match windows.call(POINT, asked) {
        Ok(done) => {
            println!("{done}");
            0
        }
        Err(fault) => {
            eprintln!("studio point: {fault}");
            exit::REFUSED
        }
    }
}

/// `studio light-set <setlist> [--start] [--session … | --socket …]`: each
/// song of a setlist with what an agent needs to start lighting it, a JSON
/// line each: its place in the set, the entry, its session folder and
/// `.session` file, and the song's facts (`lighting_lens::facts`: sections
/// and where they come from, whether it's lit, its length, the rig's size)
/// read from that saved text, so no song is opened in Studio to list it. A
/// song not here, or never saved, says so. The setlist is the running
/// Studio's (`read.get_setlist`); `--start` starts a headless one.
pub fn light_set(args: &[String]) -> i32 {
    let Some(setlist) = args.first().filter(|name| !name.starts_with("--")) else {
        eprintln!("studio light-set <setlist id> [--start]   (studio do read.get_setlists lists them)");
        return exit::REFUSED;
    };
    let client = match connect(&which(args)) {
        Ok(client) => client,
        Err(_) if args.iter().any(|arg| arg == "--start") => match start(None) {
            Ok(client) => client,
            Err(why) => {
                eprintln!("studio: {why}");
                return exit::NO_STUDIO;
            }
        },
        Err(why) => {
            eprintln!("studio: {why}");
            return exit::NO_STUDIO;
        }
    };
    let resolved = match surface(client).call("read.get_setlist", json!({ "setlist": setlist })) {
        Ok(resolved) => resolved,
        Err(fault) => {
            eprintln!("studio light-set: {fault}");
            return exit::REFUSED;
        }
    };
    for line in set_lights(&resolved) {
        println!("{line}");
    }
    0
}

/// The song's `.session` text in `folder` ([`studio_engine::song_file`]),
/// read as a project.
fn session_text_in(folder: &std::path::Path) -> Result<(PathBuf, project::ProjectState), String> {
    let file = studio_engine::song_file(folder);
    if !file.is_file() {
        let texts = std::fs::read_dir(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let texts = texts
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|e| e == "session"))
            .count();
        return Err(match texts {
            0 => format!(
                "{} has no .session text (never saved: open it in Studio and save)",
                folder.display()
            ),
            _ => format!("{} has {texts} .session files; which is the song's isn't clear", folder.display()),
        });
    }
    let text = session_text::light_show::read_whole(&file).map_err(|why| why.to_string())?;
    let project = session_text::from_text(&text).map_err(|why| format!("{}: {why}", file.display()))?;
    Ok((file, project))
}

#[test]
fn the_mixer_offers_kit_on_hits() {
    for name in ["mix.kit_on_hits", "mix.swap_drums", "mix.suggest_drums"] {
        assert!(window_ops().iter().any(|op| op.name == name), "{name}");
    }
}
