//! `studio --drive`: the window headless, driven by commands on stdin, a
//! JSON line each, each answered with a JSON line on stdout. It's how the
//! gate's test drives two Studio processes and reads what each shows
//! (`tests/two_processes.rs`). The window ticks as it would on screen
//! (every few milliseconds), so what arrives from the other process is
//! taken in and drawn between commands too.
//!
//! ```text
//! {"cmd": "status"}                     what's playing and where, the device, what's shown, the lights lit
//! {"cmd": "device"}                     just the output counters, without fingerprinting waveforms
//! {"cmd": "do", "action": {…}}          the window runs an action, as a press would
//! {"cmd": "until", "shows": {…}, "within_ms": n}
//!                                       tick until the window shows it, or n ms pass
//! {"cmd": "quit"}                       close the window and the process
//! ```
//!
//! What `until` waits for (`shows`): `{"gain": [track, gain]}`, `{"item":
//! [id, track, position]}`, `{"tracks": [names]}` (in order), `{"others":
//! n}` (others in the session besides this window, at least), `{"others_are":
//! n}` (as many, no more),
//! `{"playing_past": seconds}` (the engine's playhead), `{"playing": bool}`
//! (whether it plays), `{"waveforms": n}`
//! (the peaks of at least n media files held to draw).
//!
//! A joined window whose host stops says `{"event": "host_gone"}` and the
//! process ends: the host's folder is the host's to write, so nothing
//! here is left to save.

use std::{
    io::{BufRead, Write},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use crate::screen::{App, Platform, Screen};
use dioxus::prelude::*;
use serde_json::{Value, json};
use studio_engine::Engine;
use transport::Transport as _;

/// The window's refresh while driven: a frame every few milliseconds.
const FRAME: Duration = Duration::from_millis(4);

/// A window, built and drawn.
struct Window {
    dom: VirtualDom,
    screen: Screen,
}

impl Window {
    fn tick(&mut self) {
        let screen = self.screen.clone();
        self.dom.in_runtime(|| screen.tick());
        self.dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
    }
}

/// Drive the first window until told to quit (or, joined, until the host
/// stops the session).
pub fn run(platforms: &[Platform], engine: &Arc<Engine>, host_gone: Option<&studio_assembly::HostGone>) -> Result<(), String> {
    let platform = platforms.first().ok_or("no window to drive")?;
    let mut dom = VirtualDom::new(App).with_root_context(platform.clone());
    dom.rebuild_in_place();
    let screen = platform.screen.borrow().clone().ok_or("the window didn't build")?;
    let mut window = Window { dom, screen };
    let lines = read_lines();
    let mut out = std::io::stdout().lock();
    say(&mut out, &json!({ "event": "ready" }))?;
    engine.load_remaining();
    loop {
        if host_gone.is_some_and(studio_assembly::HostGone::is_raised) {
            say(&mut out, &json!({ "event": "host_gone" }))?;
            return Ok(());
        }
        let Ok(line) = lines.recv_timeout(FRAME) else {
            window.tick();
            continue;
        };
        let Some(line) = line else { return Ok(()) };
        let command: Value = match serde_json::from_str(&line) {
            Ok(command) => command,
            Err(why) => {
                say(&mut out, &json!({ "error": format!("not a command: {why}") }))?;
                continue;
            }
        };
        let answer = match command["cmd"].as_str() {
            Some("device") => {
                let heard = engine.device_heard();
                json!({"device_frames": heard.as_ref().map(|h| h.frames()), "device_loudest": heard.as_ref().map(|h| h.loudest())})
            }
            Some("status") => status(&window, platform, engine),
            Some("do") => act(&mut window, command["action"].clone()),
            Some("until") => until(
                &mut window,
                platform,
                engine,
                &command["shows"],
                command["within_ms"].as_u64().unwrap_or(5_000),
                host_gone,
            ),
            Some("quit") => {
                say(&mut out, &json!({ "ok": true }))?;
                return Ok(());
            }
            _ => json!({ "error": "commands: status, do, until, quit" }),
        };
        say(&mut out, &answer)?;
    }
}

/// Stdin's lines, read on a thread of their own so the window keeps
/// ticking; `None` when stdin closes.
fn read_lines() -> mpsc::Receiver<Option<String>> {
    let (send, lines) = mpsc::channel();
    let _ = std::thread::Builder::new().name("drive stdin".into()).spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if send.send(Some(line)).is_err() {
                return;
            }
        }
        let _ = send.send(None);
    });
    lines
}

fn say(out: &mut impl Write, value: &Value) -> Result<(), String> {
    writeln!(out, "{value}")
        .and_then(|()| out.flush())
        .map_err(|why| format!("stdout: {why}"))
}

/// The window runs `action` as a press would; what it refused, if it did.
fn act(window: &mut Window, action: Value) -> Value {
    let action = match serde_json::from_value::<action_call::Value>(action)
        .map_err(|why| why.to_string())
        .and_then(|body| actions::Action::from_value(body).map_err(|why| why.to_string()))
    {
        Ok(action) => action,
        Err(why) => return json!({ "error": why }),
    };
    let screen = window.screen.clone();
    window.dom.in_runtime(|| {
        screen.refused.clone().set(None);
        screen.run_action(action);
    });
    window.tick();
    let refused = window.screen.refused.peek().clone();
    json!({ "ok": refused.is_none(), "refused": refused.map(|why| why.to_string()) })
}

/// Tick until the window shows `shows`, for at most `within_ms`.
fn until(
    window: &mut Window,
    platform: &Platform,
    engine: &Engine,
    shows: &Value,
    within_ms: u64,
    host_gone: Option<&studio_assembly::HostGone>,
) -> Value {
    let until = Instant::now() + Duration::from_millis(within_ms);
    loop {
        window.tick();
        if seen(window, platform, engine, shows) {
            return json!({ "ok": true, "status": status(window, platform, engine) });
        }
        if Instant::now() >= until || host_gone.is_some_and(studio_assembly::HostGone::is_raised) {
            return json!({ "ok": false, "status": status(window, platform, engine) });
        }
        std::thread::sleep(FRAME);
    }
}

/// Whether the window shows `shows` now.
fn seen(window: &Window, platform: &Platform, engine: &Engine, shows: &Value) -> bool {
    let project = window.screen.project.peek().clone();
    if let Some([track, gain]) = shows["gain"].as_array().map(Vec::as_slice) {
        let (Some(track), Some(gain)) = (track.as_u64(), gain.as_f64()) else {
            return false;
        };
        return (project.mixer.strip(track::TrackId(track)).gain - gain).abs() < 1e-9;
    }
    if let Some([id, track, position]) = shows["item"].as_array().map(Vec::as_slice) {
        let (Some(id), Some(track), Some(position)) = (id.as_u64(), track.as_u64(), position.as_f64()) else {
            return false;
        };
        return project
            .items
            .get(item::ItemId(id))
            .is_some_and(|item| item.track == track::TrackId(track) && (item.position - position).abs() < 1e-9);
    }
    if let Some(names) = shows["tracks"].as_array() {
        let shown: Vec<&str> = project.tracks.all().iter().map(|track| track.name.as_str()).collect();
        return names
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<&str>>>()
            .is_some_and(|names| names == shown);
    }
    if let Some(count) = shows["waveforms"].as_u64() {
        return waveforms(engine, &project)
            .as_object()
            .is_some_and(|held| held.len() as u64 >= count);
    }
    if let Some(others) = shows["others"].as_u64() {
        return platform.studio.borrow().others().len() as u64 >= others;
    }
    if let Some(others) = shows["others_are"].as_u64() {
        return platform.studio.borrow().others().len() as u64 == others;
    }
    if let Some(past) = shows["playing_past"].as_f64() {
        return playhead(engine) > past;
    }
    if let Some(playing) = shows["playing"].as_bool() {
        return engine.transport.state().playing == playing;
    }
    false
}

/// Where the engine's playhead is, in seconds.
fn playhead(engine: &Engine) -> f64 {
    let state = engine.transport.state();
    state.rate.seconds(state.position_at(engine.transport.now())).0
}

/// What's playing and where, what the device has played, and what the
/// window shows of the project and the people.
fn status(window: &Window, platform: &Platform, engine: &Engine) -> Value {
    let project = window.screen.project.peek().clone();
    let heard = engine.device_heard();
    json!({
        "playing": engine.transport.state().playing,
        "seconds": playhead(engine),
        "shown_playing": window.screen.transport.peek().playing,
        // Joined, the host is what plays: its own clock is no device.
        "device": if engine.config.heard_beside { "joined".to_owned() } else { engine.device_name() },
        "device_frames": heard.as_ref().map(|heard| heard.frames()),
        "device_loudest": heard.as_ref().map(|heard| heard.loudest()),
        "tracks": project.tracks.all().iter().map(|track| track.name.clone()).collect::<Vec<_>>(),
        "items": project.items.all().len(),
        "others": platform.studio.borrow().others().len(),
        "waveforms": waveforms(engine, &project),
        // How many of universe 1's channels the engine's lights are sending above 0.
        "lit": engine.lights().and_then(|lights| lights.universe(1).map(|levels| levels.iter().filter(|level| **level > 0).count())).unwrap_or(0),
    })
}

/// Each audio item's media whose peaks this window draws from, as a
/// fingerprint of every peak at every level: two windows showing the same
/// waveforms give the same.
fn waveforms(engine: &Engine, project: &project::ProjectState) -> Value {
    let mut shown = serde_json::Map::new();
    for item in project.items.all() {
        let Some(audio) = audio_item::AudioItem::from_data(&item.data) else {
            continue;
        };
        // Split clips often share an entire recording. Fingerprint it once.
        if shown.contains_key(&audio.source.0) {
            continue;
        }
        let Some(peaks) = media::PeakStore::peaks(&*engine.peaks, audio.source.clone()) else {
            continue;
        };
        let mut print = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |word: u64| print = (print ^ word).wrapping_mul(0x0100_0000_01b3);
        mix(u64::from(peaks.rate));
        for level in &peaks.levels {
            mix(u64::from(level.samples_per_peak));
            for (low, high) in level.pairs.iter() {
                mix(u64::from(low.to_bits()));
                mix(u64::from(high.to_bits()));
            }
        }
        shown.insert(audio.source.0.clone(), json!(format!("{print:016x}")));
    }
    Value::Object(shown)
}
