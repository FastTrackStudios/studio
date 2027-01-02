//! `listen.listen_hits` in an open song: a drum's hits by its name and
//! section, and read again after a change that is only tried.

use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId};
use serde_json::{Value, json};

use super::studio_parts;
use crate::*;
use project::Project as _;

const RATE: u32 = 48_000;
const HITS: [f64; 5] = [0.5, 1.5, 3.0, 4.5, 5.5];
/// How long its tone takes to fall 20 dB, ms.
const FADE_MS: f64 = 500.0;

/// A song of one tom, `Tom 1`, in a folder: a 100 Hz tone struck at [`HITS`],
/// two in `Verse`, then one in a `Chorus`, and two in another.
fn song(dir: &std::path::Path) -> Engine {
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(dir.join("Media/tom.wav"), spec).unwrap();
    for k in 0..7 * RATE {
        let t = f64::from(k) / f64::from(RATE);
        let since = HITS.iter().rev().find(|at| **at <= t).map(|at| t - at);
        let s = since.map_or(0.0, |t| {
            0.3 * (t * 100.0 * std::f64::consts::TAU).sin() * 10_f64.powf(-t * 1000.0 / FADE_MS)
        });
        writer.write_sample(s as f32).unwrap();
    }
    writer.finalize().unwrap();
    let description = dir.join("song.json");
    let text = json!({
        "tracks": [{"id": 1, "name": "Tom 1"}, {"id": 2, "name": "Tom 1 In", "parent": 1}],
        "items": [{"id": 1, "track": 2, "kind": "audio", "position": 0, "length": 7, "data": {"source": "Media/tom.wav"}}],
    });
    std::fs::write(&description, text.to_string()).unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: time::SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine.open(&description).unwrap();
    for (id, name, from, to) in [(1, "Verse", 0.0, 2.0), (2, "Chorus", 2.0, 4.0), (3, "Chorus", 4.0, 7.0)] {
        let region = json!({"id": id, "name": name, "start": from, "end": to});
        call(&engine, json!({"action": "marker.add_region", "region": region}));
    }
    engine
}

fn ask(engine: &Engine, body: Value) -> Result<Value, actions::Refusal> {
    let request = actions::Request::from_value(serde_json::from_value(body).unwrap()).unwrap();
    engine.run(request).map(Option::unwrap_or_default)
}

fn call(engine: &Engine, body: Value) -> Value {
    ask(engine, body).unwrap()
}

/// What the drum edit found: every stroke of the tom, and one of a snare.
fn found(engine: &Engine) {
    let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
    group.events = HITS
        .iter()
        .enumerate()
        .map(|(n, at)| Event::new(EventId((n + 1).to_string()), ClassLabel::new("Tom 1"), *at))
        .collect();
    group.events.push(Event::new(EventId("9".into()), ClassLabel::new("Snare"), 6.0));
    engine
        .execute(EngineAction::Project(project::ProjectAction::Editing(
            EditingAction::AddEditGroup { group },
        )))
        .unwrap();
}

fn hits(heard: &Value) -> Vec<f64> {
    heard["hits"].as_array().unwrap().iter().map(|at| at.as_f64().unwrap()).collect()
}

fn fade(fades: &Value, range: &str) -> f64 {
    let fades = fades.as_array().unwrap();
    let fade = fades.iter().find(|fade| fade["range"] == range).unwrap();
    fade["fade_20db_ms"].as_f64().unwrap()
}

#[test]
fn a_drums_hits_are_asked_for_by_its_name_and_section() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let nothing = ask(&engine, json!({"action": "listen.listen_hits", "sum": 1, "of": {}})).unwrap_err();
    assert!(nothing.to_string().contains("no drum hits"), "{nothing}");
    found(&engine);
    // The sum's own drum, in every chorus.
    let heard = call(
        &engine,
        json!({"action": "listen.listen_hits", "sum": 1, "of": {"section": "Chorus"}}),
    );
    assert_eq!(hits(&heard), [3.0, 4.5, 5.5]);
    assert!((fade(&heard["fades"], "note") - FADE_MS).abs() < 25.0, "{}", heard["fades"]);
    assert!((heard["note_hz"].as_f64().unwrap() - 100.0).abs() < 2.0);
    // Named, and between two places.
    let named = call(
        &engine,
        json!({"action": "listen.listen_hits", "sum": 1, "of": {"drum": "toms", "range": {"from": {"seconds": 1.0}, "to": {"section": "Verse"}}}}),
    );
    assert_eq!(hits(&named), [1.5]);
    for (of, says) in [
        (json!({"drum": "Tom 2"}), "Snare, Tom 1"),
        (json!({"section": "Bridge"}), "Bridge"),
        (json!({"drum": "Snare", "section": "Verse"}), "plays there"),
    ] {
        let refused = ask(&engine, json!({"action": "listen.listen_hits", "sum": 1, "of": of})).unwrap_err();
        assert!(refused.to_string().contains(says), "{refused}");
    }
}

#[test]
fn a_change_to_a_drum_is_tried_and_both_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    found(&engine);
    let before = engine.project.state();
    let heard = call(
        &engine,
        json!({"action": "listen.listen_hits", "sum": 1, "of": {}, "change": [{"action": "mixer.set_volume", "id": 2, "gain": 0.5}]}),
    );
    let change = &heard["change"];
    assert!((change["level_db"].as_f64().unwrap() + 6.02).abs() < 0.05, "{change}");
    for fade in change["fades"].as_array().unwrap() {
        assert!(fade["level_db"].as_f64().unwrap().abs() < 0.05, "only the level moved: {fade}");
    }
    assert_eq!(hits(&change["after"]), hits(&heard));
    assert!(engine.project.state() == before, "the song is as it was");
    // What isn't an edit of the mix isn't tried.
    let refused = ask(
        &engine,
        json!({"action": "listen.listen_hits", "sum": 1, "of": {}, "change": [{"action": "track.rename_track", "id": 2, "name": "x"}]}),
    )
    .unwrap_err();
    assert!(refused.to_string().contains("cannot compare"), "{refused}");
}
