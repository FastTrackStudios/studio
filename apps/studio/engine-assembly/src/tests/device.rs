//! This device's settings, served: every `key_bindings.*`,
//! `transport_preferences.*`, `render_ahead.*` and `audio_output.*` name
//! runs; a change is kept in the config folder's file and read again by the
//! next engine; Stop returns where play started unless told to stay.

use super::studio_parts;
use std::path::Path;

use crate::{Config, Engine, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use serde_json::{Value, json};
use transport::{StopBehaviour, Transport as _};

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// An engine whose config folder is `dir`.
fn engine(dir: &Path) -> Engine {
    let engine = offline();
    engine.open_library(&library(dir));
    engine
}

fn library(dir: &Path) -> studio_config::Config {
    studio_config::Config {
        songs: dir.join("Songs"),
        setlists: dir.join("Setlists"),
        presets: dir.join("Presets"),
        rooms: dir.join("Rooms"),
        lighting_effects: dir.join("lighting/effects"),
        themes: dir.join("Themes"),
        keymaps: dir.join("Keymaps"),
        factory_presets: None,
        device_settings: Some(dir.join("config/device.styx")),
        person: None,
        plugin_folders: Vec::new(),
        file: None,
        reference: false,
    }
}

#[test]
fn guard_starts_on_unless_the_device_saved_off() {
    let dir = tempfile::tempdir().unwrap();
    let open = |config: &studio_config::Config| {
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            buffer_guard: Some(crate::BufferGuard::default()),
            ..Config::default()
        })
        .unwrap();
        engine.open_library(config);
        engine
    };
    let on = |engine: &Engine| engine.guard.as_ref().unwrap().shared.on.load(std::sync::atomic::Ordering::Relaxed);
    let mut config = library(dir.path());
    let first = open(&config);
    assert!(on(&first));
    run(&first, "render_ahead.set_render_ahead", json!({"on": false})).unwrap();
    assert!(!on(&first));
    drop(first);
    assert!(!on(&open(&config)));
    config.device_settings = None;
    assert!(on(&open(&config)));
}

fn sample(name: &str) -> Option<Value> {
    let keys = json!([{"key": "s", "ctrl": true}]);
    Some(match name {
        "key_bindings.set_reaper_keys" => json!({"bindings":null}),
        "key_bindings.add_profile" | "key_bindings.remove_profile" => json!({"name": "Mine"}),
        "key_bindings.use_profile" => json!({"name": "Mine"}),
        "key_bindings.bind_keys" => json!({"profile": "Mine", "binding": {"keys": keys, "run": {"action": "transport.play"}}}),
        "key_bindings.unbind_keys" => json!({"profile": "Mine", "keys": keys}),
        "key_bindings.bind" => json!({"binding": {"keys": keys, "run": {"action": "transport.play"}}}),
        "key_bindings.unbind" | "key_bindings.reset" => json!({"keys": keys}),
        "key_bindings.reset_all" => json!({}),
        "key_bindings.bind_mouse" => json!({"binding": {"place": "item", "held": {"alt": true}, "does": "drag.slip"}}),
        "key_bindings.unbind_mouse" | "key_bindings.reset_mouse" => json!({"place": "item", "held": {"alt": true}}),
        "transport_preferences.set_keep_playing" => json!({"on": true}),
        "transport_preferences.set_stop_behaviour" => json!({"behaviour": "stay"}),
        "render_ahead.set_render_ahead" => json!({"depth_ms": 400}),
        "audio_output.choose_output" => json!({"output_device": "Scarlett", "sample_rate": 48000}),
        "audio_output.choose_input" => json!({"input_device": "Studio Inputs"}),
        "audio_output.set_monitor" => json!({"level_db":-17}),
        "audio_output.play_test_sound" | "audio_output.allow_input" => json!({}),
        "audio_output.toggle_monitor" => json!({"control":"dim"}),
        "audio_output.set_reference_monitor" => json!({"on": false, "outputs": 3}),
        _ => return None,
    })
}

#[test]
fn every_device_setting_name_is_served() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| {
            matches!(
                e.name.contract,
                "key_bindings" | "transport_preferences" | "render_ahead" | "audio_output"
            )
        })
        // What's bound is read in the window (a window's own).
        .filter(|e| e.effect != actions::Effect::Reads)
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 23, "{names:?}");
    let mut problems = Vec::new();
    for name in &names {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        if name != "key_bindings.add_profile" {
            run(&engine, "key_bindings.add_profile", json!({"name": "Mine"})).unwrap();
        }
        if name == "key_bindings.unbind_keys" {
            run(&engine, "key_bindings.bind_keys", sample("key_bindings.bind_keys").unwrap()).unwrap();
        }
        if name == "key_bindings.reset_mouse" {
            run(&engine, "key_bindings.bind_mouse", sample("key_bindings.bind_mouse").unwrap()).unwrap();
        }
        if name == "key_bindings.reset" {
            run(&engine, "key_bindings.bind", sample("key_bindings.bind").unwrap()).unwrap();
        }
        let Some(value) = sample(name) else {
            problems.push(format!("{name}: no sample: serve it and give it one"));
            continue;
        };
        match run(&engine, name, value) {
            Ok(Some(_)) => {}
            Err(Refusal::Action(ActionError::NotServed { .. })) => problems.push(format!("{name}: not served")),
            other => problems.push(format!("{name}: {other:?}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_setting_is_kept_in_the_config_folder_and_read_by_the_next_engine() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    let answered = run(&first, "render_ahead.set_render_ahead", json!({"on": false, "depth_ms": 400}))
        .unwrap()
        .unwrap();
    assert_eq!(
        answered,
        json!({"on": false, "depth_ms": 400, "block_frames": 1024}),
        "the group after the change"
    );
    run(&first, "key_bindings.add_profile", json!({"name": "Mine"})).unwrap();
    let refused = run(
        &first,
        "key_bindings.bind_keys",
        json!({"profile": "Mine", "binding": {"keys": [{"key": "s"}], "run": {"action": "no.such"}}}),
    );
    assert!(
        matches!(refused, Err(Refusal::KeyBindings(key_bindings::KeyError::UnknownAction { .. }))),
        "{refused:?}"
    );
    assert!(dir.path().join("config/device.styx").is_file());
    let next = engine(dir.path());
    assert_eq!(next.device_settings(), first.device_settings());
    assert_eq!(next.device_settings().render_ahead.depth_ms, 400);
    assert_eq!(next.device_settings().key_bindings.profiles().len(), 1);
}

/// A key you rebind is kept on this device: the next engine has it, for
/// the window to put over the keymap's files.
#[test]
fn a_key_you_rebind_is_kept_on_this_device() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    run(
        &first,
        "key_bindings.bind",
        json!({"binding": {"keys": [{"key": "m", "ctrl": true}], "run": {"action": "command.toggle_mixer"}}}),
    )
    .unwrap();
    run(&first, "key_bindings.unbind", json!({"keys": [{"key": "x"}]})).unwrap();
    let next = engine(dir.path());
    let yours = next.device_settings().key_bindings.yours().cloned().expect("your changes");
    assert_eq!(yours.bindings.len(), 2);
    assert_eq!(yours.bindings[1].run.name, key_bindings::UNBOUND);
    run(
        &next,
        "key_bindings.bind_mouse",
        json!({"binding": {"place": "empty_lane", "does": "drag.select_time"}}),
    )
    .unwrap();
    let after = engine(dir.path());
    assert_eq!(
        after.device_settings().key_bindings.mouse()[0].does,
        "drag.select_time",
        "a mouse change is kept too"
    );
}

/// Seconds where the playhead is, once what was sent is applied.
fn here(engine: &Engine) -> f64 {
    let state = engine.transport.sent();
    state.rate.seconds(state.position_at(engine.transport.now())).0
}

/// Play from 2 s for a second of audio, then stop: where the playhead ends.
fn play_a_second_and_stop(engine: &Engine) -> f64 {
    run(engine, "transport.seek", json!({"seconds": 2.0})).unwrap();
    run(engine, "transport.play", json!({})).unwrap();
    let mut samples = Vec::new();
    engine.render_into(48_000, &mut samples).unwrap();
    run(engine, "transport.stop", json!({})).unwrap();
    here(engine)
}

#[test]
fn stop_returns_where_play_started_unless_this_device_says_stay() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    assert_eq!(engine.device_settings().transport.stop, StopBehaviour::Return);
    assert_eq!(play_a_second_and_stop(&engine), 2.0, "back where play started");
    run(&engine, "transport_preferences.set_stop_behaviour", json!({"behaviour": "stay"})).unwrap();
    let stayed = play_a_second_and_stop(&engine);
    assert!((stayed - 3.0).abs() < 0.05, "where it stopped: {stayed}");
}

fn short_song(engine: &Engine) {
    run(engine, "marker.add_marker", json!({"marker":{"id":1,"at":0.5,"name":"=END"}})).unwrap();
}

fn pass_end(engine: &Engine) {
    engine.render_into(72_000, &mut Vec::new()).unwrap();
    engine.link_tick(1_500_000);
}

#[test]
fn song_end_returns_or_stays_and_the_device_can_keep_playing() {
    let dir = tempfile::tempdir().unwrap();
    {
        let engine = engine(dir.path());
        short_song(&engine);
        run(&engine, "transport.seek", json!({"seconds":0.25})).unwrap();
        run(&engine, "transport.play", json!({})).unwrap();
        pass_end(&engine);
        assert!(!engine.transport.sent().playing);
        assert_eq!(here(&engine), 0.25);
        engine.render_into(240_000, &mut Vec::new()).unwrap();
        assert_eq!(run(&engine, "read.get_transport", json!({})).unwrap().unwrap()["playing"], false);
        assert!(engine.wake.rested.load(std::sync::atomic::Ordering::Relaxed) > 0);
        run(&engine, "transport_preferences.set_stop_behaviour", json!({"behaviour":"stay"})).unwrap();
        run(&engine, "transport.play", json!({})).unwrap();
        pass_end(&engine);
        assert!(!engine.transport.sent().playing);
        assert!(here(&engine) > 1.5);
        run(&engine, "transport_preferences.set_keep_playing", json!({"on":true})).unwrap();
    }
    let engine = engine(dir.path());
    short_song(&engine);
    run(&engine, "transport.play", json!({})).unwrap();
    pass_end(&engine);
    assert!(engine.transport.sent().playing);
}

#[test]
fn song_end_leaves_late_starts_loops_and_followers_alone() {
    for start in [0.5, 1.0] {
        let engine = offline();
        short_song(&engine);
        run(&engine, "transport.seek", json!({"seconds":start})).unwrap();
        run(&engine, "transport.play", json!({})).unwrap();
        pass_end(&engine);
        assert!(engine.transport.sent().playing);
    }
    let engine = offline();
    short_song(&engine);
    run(&engine, "transport.set_loop_range", json!({"start":0.0,"end":2.0})).unwrap();
    run(&engine, "transport.set_looping", json!({"on":true})).unwrap();
    run(&engine, "transport.play", json!({})).unwrap();
    pass_end(&engine);
    assert!(engine.transport.sent().playing);
    run(&engine, "transport.set_looping", json!({"on":false})).unwrap();
    run(
        &engine,
        "transport_link.follow_clock",
        json!({"source":{"kind":"midi_clock","port":"in:Clock"}}),
    )
    .unwrap();
    pass_end(&engine);
    assert!(engine.transport.sent().playing);
}

#[test]
fn song_end_does_not_finish_a_take() {
    let dir = tempfile::tempdir().unwrap();
    let engine = super::recording::engine(dir.path());
    super::recording::click_and_mic(&engine);
    short_song(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    pass_end(&engine);
    assert!(engine.recorder_state().recording());
    assert!(engine.transport.sent().playing);
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
}

/// A block of the null device here: 256 frames at 48 kHz.
const BLOCK_NS: u64 = 5_333_333;

/// Whether the engine kept time. A late block alone doesn't say: the
/// device's clock sleeps until each is due, and a computer that gives it no
/// real-time scheduling can wake it late with the engine idle. (A bare loop
/// of such sleeps, no engine, woke up to 78 ms late in a virtual machine,
/// 15 to 19 times in 50 s; one such stall is counted as up to 16 late
/// blocks, each about 0.2 ms of work.) So every block is to be on time
/// where the clock is real-time, and elsewhere it's the engine's work that
/// is asked, in processor time: 99 blocks in 100 done in half of what they
/// last. A single slow block there can be the computer's too, and waiting
/// for a lock isn't work: only a real-time clock tells of those.
fn kept_time(realtime: bool, late: u64, p99_ns: u64) -> Result<(), String> {
    if realtime && late > 0 {
        return Err(format!("{late} blocks came more than a block late"));
    }
    if p99_ns > BLOCK_NS / 2 {
        return Err(format!("the engine took {p99_ns} ns of a block's {BLOCK_NS}"));
    }
    Ok(())
}

#[test]
fn a_late_clock_is_told_from_a_slow_engine() {
    const QUICK: u64 = 200_000;
    assert_eq!(kept_time(true, 0, QUICK), Ok(()));
    assert!(kept_time(true, 1, QUICK).is_err(), "real-time, the clock owes no late block");
    assert_eq!(kept_time(false, 16, QUICK), Ok(()), "one stall of the computer");
    assert!(kept_time(false, 0, 3_000_000).is_err(), "slow, though none was late yet");
    assert!(kept_time(true, 0, 3_000_000).is_err());
}

/// The gate's "null device 2 s, no xruns", through the whole engine: two
/// seconds played in real time to the null device, the graph's every block
/// on time ([`kept_time`]), the playhead where the clock says. The test waits the two
/// seconds it measures.
#[test]
fn the_engine_plays_two_seconds_to_the_null_device_with_no_dropout() {
    let engine = studio_parts::start(Config {
        output: Output::Null,
        ..Config::default()
    })
    .expect("the null device opens");
    let heard = engine.device_heard().expect("the null device");
    run(&engine, "transport.play", json!({})).unwrap();
    let from = heard.frames();
    let two_seconds = from + 96_000;
    while heard.frames() < two_seconds {
        let due = std::time::Duration::from_secs_f64((two_seconds - heard.frames()) as f64 / 48_000.0);
        std::thread::sleep(due.max(std::time::Duration::from_millis(1)));
    }
    let played = here(&engine);
    let status = engine.device_status();
    assert_eq!(
        engine.worker_reading().audio_priority,
        heard.granted().expect("clock started").to_string()
    );
    let granted = heard.granted().expect("clock started");
    kept_time(granted.is_realtime(), status.xruns, heard.work().summary().p99_ns).unwrap_or_else(|why| panic!("{why} ({granted})"));
    assert!(played >= 1.9, "the playhead kept time with the device: {played} s");
    run(&engine, "transport.stop", json!({})).unwrap();
}

/// `choose_output` is taken up while the engine runs (a sound card opened
/// again, `SoundCard::reopen`) and kept for the next engine. A buffer is
/// kept; a rate other than the engine's, which only a restart can take, is
/// refused, saying why, and nothing is kept.
#[test]
fn an_output_choice_is_kept_and_a_rate_the_engine_cannot_take_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    let answered = run(&first, "audio_output.choose_output", json!({"buffer_size": 512}))
        .unwrap()
        .unwrap();
    assert_eq!(answered["buffer_size"], 512);
    let refused = run(&first, "audio_output.choose_output", json!({"sample_rate": 44_100})).unwrap_err();
    assert!(refused.to_string().contains("48000 Hz"), "{refused}");
    assert_eq!(first.device_settings().output.sample_rate, 0, "a refused choice isn't kept");
    drop(first);
    let next = engine(dir.path());
    assert_eq!(
        next.device_settings().output.buffer_size,
        512,
        "the next engine opens what was chosen"
    );
}

/// The reference monitor is this device's: turned off, moved to outputs
/// 3-4 and back, kept for the next engine, and a device choice keeps it.
#[test]
fn the_reference_monitor_is_kept_and_a_device_choice_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    assert_eq!(
        first.device_settings().output.reference_monitor,
        audio_device::ReferenceMonitor { on: true, outputs: None },
        "on, on the master, unless set"
    );
    let answered = run(&first, "audio_output.set_reference_monitor", json!({"on": false, "outputs": 3}))
        .unwrap()
        .unwrap();
    assert_eq!(answered["reference_monitor"], json!({"on": false, "outputs": 3}));
    run(&first, "audio_output.choose_output", json!({"buffer_size": 512})).unwrap();
    drop(first);
    let next = engine(dir.path());
    assert_eq!(
        next.device_settings().output.reference_monitor,
        audio_device::ReferenceMonitor {
            on: false,
            outputs: Some(3)
        }
    );
    run(&next, "audio_output.set_reference_monitor", json!({"on": true, "master": true})).unwrap();
    assert_eq!(
        next.device_settings().output.reference_monitor,
        audio_device::ReferenceMonitor { on: true, outputs: None }
    );
}

/// The device tracks record from is this device's setting: kept, and the
/// next engine reads it (a sound card's opens it).
#[test]
fn the_input_chosen_is_kept_for_the_next_engine() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    let answered = run(&first, "audio_output.choose_input", json!({"input_device": "Studio Inputs"}))
        .unwrap()
        .unwrap();
    assert_eq!(answered["input_device"], json!("Studio Inputs"), "{answered}");
    let next = engine(dir.path());
    assert_eq!(next.device_settings().output.input_device, "Studio Inputs");
}

#[test]
fn monitor_preferences_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let first = engine(dir.path());
    run(
        &first,
        "audio_output.set_monitor",
        json!({"mode":"mono","level_db":-12,"reference_db":-17,"dim_db":-25}),
    )
    .unwrap();
    run(&first, "audio_output.toggle_monitor", json!({"control":"dim"})).unwrap();
    let saved = first.device_settings().output.monitor;
    drop(first);
    assert_eq!(engine(dir.path()).device_settings().output.monitor, saved);
}
