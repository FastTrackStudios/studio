//! Live pitch correction on a track of a song: it takes the track's voice to
//! the key, and to the chord the song is on when it's asked to.

use std::path::Path;

use super::studio_parts;
use crate::{Config, Engine, Output};
use actions::{Action, Request};
use audio_item::AudioItem;
use item::ItemId;
use serde_json::{Value, json};
use session::Author;
use track::{Track, TrackId};
use transport::Transport as _;
use vocal_tuning_dsp::Heard;

const RATE: u32 = 48_000;
/// Four seconds of a C sung 40 cents sharp.
const FRAMES: u32 = 192_000;
const SHARP: f64 = 60.4;

fn run(engine: &Engine, name: &str, mut value: Value) {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine
        .run(Request { by: Author::LOCAL, action })
        .unwrap_or_else(|why| panic!("{name}: {why}"));
}

fn sung(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let hz = vocal_tuning_dsp::to_hz(SHARP);
    for n in 0..FRAMES {
        let t = f64::from(n) / f64::from(RATE);
        let sample: f64 = (1..12)
            .map(|h| (std::f64::consts::TAU * f64::from(h) * hz * t).sin() / f64::from(h))
            .sum();
        writer.write_sample((0.1 * sample) as f32).unwrap();
    }
    writer.finalize().unwrap();
}

/// The pitch heard in the song's first bar and its second.
fn bars(engine: &Engine) -> [f64; 2] {
    if engine.transport.state().playing {
        run(engine, "transport.stop", json!({}));
    }
    run(engine, "transport.seek_now", json!({ "seconds": 0.0 }));
    run(engine, "transport.play", json!({}));
    let wav = engine.render_wav(u64::from(FRAMES)).expect("it renders");
    let left: Vec<f32> = hound::WavReader::new(&wav[..])
        .unwrap()
        .into_samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    let heard = Heard::listen(&left, f64::from(RATE));
    [(0.4, 1.6), (2.4, 3.6)].map(|(from, to)| heard.centre(from, to).expect("it's sung"))
}

#[test]
fn a_voice_goes_to_the_key_and_to_the_songs_chords() {
    let dir = tempfile::tempdir().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.new_session(&dir.path().join("Song")).expect("a session");
    let path = dir.path().join("Lead.wav");
    sung(&path);
    run(&engine, "track.add_track", json!({ "track": Track::new(TrackId(1), "Lead") }));
    run(
        &engine,
        "item.add_item",
        json!({ "item": AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 4.0) }),
    );
    run(
        &engine,
        "song_chart.set_chart",
        json!({ "text": "Song - Artist\n120bpm 4/4 #C\n\nVS 2\nC | A\n" }),
    );
    let block = signal::Block::signal("7", "pitch-correction");
    run(
        &engine,
        "effects.add_block",
        json!({ "owner": { "track": 1 }, "layer": "Main", "block": block }),
    );
    let set = |parameter: &str, value: f64| {
        let position = pitch_correction::parameters()
            .iter()
            .find(|p| p.id == parameter.into())
            .unwrap()
            .normalize(value)
            .get();
        run(
            &engine,
            "effects.set_block_parameter",
            json!({ "owner": { "track": 1 }, "layer": "Main", "block": "7", "parameter": parameter, "value": position }),
        );
    };
    set("speed", 0.0);
    set("scale", 1.0);
    let near = |[first, second]: [f64; 2], notes: [f64; 2]| {
        assert!(
            (first - notes[0]).abs() < 0.05 && (second - notes[1]).abs() < 0.05,
            "{first:.2}, {second:.2}"
        )
    };
    near(bars(&engine), [60.0, 60.0]);
    // Over the A chord of the second bar, C sharp.
    set("target", 2.0);
    near(bars(&engine), [60.0, 61.0]);
    // A new chart is followed as it's written.
    run(
        &engine,
        "song_chart.set_chart",
        json!({ "text": "Song - Artist\n120bpm 4/4 #C\n\nVS 2\nA | C\n" }),
    );
    near(bars(&engine), [61.0, 60.0]);
}
