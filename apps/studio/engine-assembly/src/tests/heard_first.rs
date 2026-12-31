//! What the browser plays before it's kept (`listen.audition`): a loop at the
//! song's tempo, an instrument's phrase, an effect on a track's own sound;
//! and the song, with its history, as it was after all of it.

use actions::{Action, Request};
use project::Project as _;
use render::{AuditionCommand, AuditionSource, Auditioned, ListenAction};
use serde_json::json;
use track::TrackId;

use super::old_support::Song;
use crate::Engine;

const RATE: usize = 48_000;

fn heard(engine: &Engine, source: AuditionSource, at: f64) -> Result<Auditioned, String> {
    let command = AuditionCommand::Play {
        source,
        at,
        match_song: true,
    };
    let answer = engine
        .run(Request {
            by: session::Author::LOCAL,
            action: Action::Listen(ListenAction::Audition { command }),
        })
        .map_err(|why| why.to_string())?;
    Ok(serde_json::from_value(answer.expect("it says what plays")).unwrap())
}

/// A second of the engine's own output: what's auditioned is in it.
fn loudest(engine: &Engine) -> f32 {
    let mut samples = Vec::new();
    engine.render_into(RATE as u64, &mut samples).unwrap();
    samples.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

fn tone(seconds: f64) -> Vec<f32> {
    let step = std::f32::consts::TAU * 220.0 / RATE as f32;
    (0..(seconds * RATE as f64) as usize)
        .map(|at| (step * at as f32).sin() * 0.25)
        .collect()
}

/// A tone from 0 to 3 s on track 1, at 120.
fn song(name: &str) -> Song {
    let song = Song::new(name, 512, None);
    song.track(1, "Guitar", None);
    song.audio(1, 1, 0.0, &tone(3.0));
    song
}

#[test]
fn everything_is_heard_and_the_song_stays_as_it_was() {
    let song = song("audition-all");
    let engine = song.engine();
    let before = (engine.project.state(), engine.changes().revision());
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Pluck 96bpm.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(&file, spec).unwrap();
    // A bar at 96.
    tone(2.5).into_iter().for_each(|sample| wav.write_sample(sample).unwrap());
    wav.finalize().unwrap();

    let path = file.to_string_lossy().into_owned();
    let played = heard(engine, AuditionSource::File { path }, 0.0).unwrap();
    assert_eq!(played.rate, 120.0 / 96.0, "at the song's tempo");
    assert!(
        (played.seconds / 2.0).fract() < 1e-6 && played.seconds > 10.0,
        "a bar at 120, over and over"
    );
    assert!(loudest(engine) > 0.1);

    let synth = AuditionSource::Plugin {
        id: "fts:synth".into(),
        track: None,
    };
    assert!(heard(engine, synth, 0.0).unwrap().seconds > 2.0);
    assert!(loudest(engine) > 0.01, "a phrase, with no track picked");

    let on = |track| AuditionSource::Plugin {
        id: "fts:comp".into(),
        track,
    };
    assert_eq!(heard(engine, on(Some(TrackId(1))), 1.0).unwrap().seconds, 8.0);
    assert!(loudest(engine) > 0.01, "the track, through it");
    assert!(heard(engine, on(None), 1.0).unwrap_err().contains("Select a track"));
    assert!(heard(engine, on(Some(TrackId(1))), 60.0).unwrap_err().contains("Move the cursor"));

    assert_eq!(engine.project.state(), before.0, "the song is as it was");
    assert_eq!(engine.changes().revision(), before.1, "and so is its history");
}

#[test]
fn a_presets_block_is_heard_in_the_tracks_own_and_stopping_ends_it() {
    let song = song("audition-preset");
    let engine = song.engine();
    let act = |value| {
        let action = Action::from_value(serde_json::from_value(value).unwrap()).unwrap();
        engine
            .run(Request {
                by: session::Author::LOCAL,
                action,
            })
            .unwrap()
    };
    let block = json!({ "id": "7", "kind": { "signal": "eq" } });
    act(json!({ "action": "effects.add_block", "owner": { "track": 1 }, "layer": "Main", "block": block }));
    act(
        json!({ "action": "presets.save_block_preset", "id": "mine.1", "name": "Air", "owner": { "track": 1 }, "layer": "Main", "block": "7" }),
    );
    let before = engine.project.state();
    let preset = |id: &str| AuditionSource::Preset {
        id: id.into(),
        track: Some(TrackId(1)),
    };
    heard(engine, preset("mine.1"), 0.0).unwrap();
    assert!(loudest(engine) > 0.05);
    engine.run_audition(&AuditionCommand::Stop).unwrap();
    // The fade is in the first of these.
    loudest(engine);
    assert_eq!(loudest(engine), 0.0);
    assert!(heard(engine, preset("nobody's"), 0.0).unwrap_err().contains("No preset"));
    assert_eq!(engine.project.state(), before);
}
