//! The mix against its reference, offline: a drum track and a louder,
//! muted reference. The reference is heard alone from where the song is,
//! at the level that matches it to the mix, then the mix again, with
//! nothing of the song changed.

use super::studio_parts;
use project::Project as _;

use reference_compare::{Compared, ReferenceAction};
use serde_json::json;
use time::SampleRate;
use track::TrackId;
use transport::TransportAction;

use crate::{Config, Engine, EngineAction, Output};

const RATE: u32 = 48_000;

/// Four seconds of a 1 kHz sine at `amplitude` in `Media/<name>.wav`.
fn sine(dir: &std::path::Path, name: &str, amplitude: f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    let mut writer = hound::WavWriter::create(dir.join(format!("Media/{name}.wav")), spec).unwrap();
    for n in 0..4 * RATE {
        writer
            .write_sample(((f64::from(n) / 48.0 * std::f64::consts::TAU).sin() * amplitude) as f32)
            .unwrap();
    }
    writer.finalize().unwrap();
}

/// Drums at 0.1, and a muted reference at 0.4: 12.04 dB louder.
fn song(dir: &std::path::Path) -> Engine {
    sine(dir, "drums", 0.1);
    sine(dir, "reference", 0.4);
    let description = dir.join("song.json");
    let text = json!({
        "tracks": [{"id": 1, "name": "Drums"}, {"id": 2, "name": "Reference"}],
        "items": [
            {"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 4.0, "data": {"source": "Media/drums.wav"}},
            {"id": 2, "track": 2, "kind": "audio", "position": 0, "length": 4.0, "data": {"source": "Media/reference.wav"}}
        ]
    });
    std::fs::write(&description, text.to_string()).unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine.open(&description).unwrap();
    engine
        .execute(EngineAction::Project(
            mixer::MixerAction::SetMute {
                id: TrackId(2).into(),
                muted: true,
            }
            .into(),
        ))
        .unwrap();
    engine
}

fn run(engine: &Engine, action: ReferenceAction) -> Result<Compared, actions::Refusal> {
    let request = actions::Request {
        by: session::Author::LOCAL,
        action: actions::Action::Reference(action),
    };
    engine
        .run(request)
        .map(|answer| serde_json::from_value(answer.expect("what it's set to")).expect("reads"))
}

/// The loudest sample of the next tenth of a second, past the faders' glide.
fn heard(engine: &Engine) -> f32 {
    let mut samples = Vec::new();
    engine.render_into(4_096, &mut samples).unwrap();
    samples.clear();
    engine.render_into(4_800, &mut samples).unwrap();
    samples.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

#[test]
fn the_reference_is_heard_at_the_mixs_loudness_then_the_mix_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let before = engine.project.state();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let mix = heard(&engine);
    assert!((mix - 0.1).abs() < 1e-3, "the drums alone: {mix}");

    assert!(run(&engine, ReferenceAction::Swap).unwrap().on);
    let reference = heard(&engine);
    assert!((reference - 0.4).abs() < 1e-3, "the reference alone, its mute aside: {reference}");

    let matched = run(
        &engine,
        ReferenceAction::Match {
            from: None,
            to: None,
            mix_lufs: None,
        },
    )
    .unwrap();
    assert!((matched.db + 12.04).abs() < 0.1, "{matched:?}");
    assert_eq!(engine.compared(), matched);
    let reference = heard(&engine);
    assert!((reference - mix).abs() < 2e-3, "as loud as the mix: {reference}");

    // The mix's loudness as it was measured playing, 3 dB louder.
    let measured = ReferenceAction::Match {
        from: Some(0.0),
        to: Some(2.0),
        mix_lufs: Some(-17.0),
    };
    assert!((run(&engine, measured).unwrap().db + 9.04).abs() < 0.1);

    assert!(!run(&engine, ReferenceAction::HearReference { reference: false }).unwrap().on);
    let mix = heard(&engine);
    assert!((mix - 0.1).abs() < 1e-3, "the drums again: {mix}");
    assert_eq!(engine.project.state(), before, "nothing of the song changed");
}

/// An import's pan law turns a track down at every strip it goes through;
/// the reference is matched all the same.
#[test]
fn a_pan_law_doesnt_part_the_reference_from_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let mode = engine.project.state().mixer.pan_mode;
    let law = mixer::MixerAction::SetDefaultPanning { mode, law: 0.5 };
    engine.execute(EngineAction::Project(law.into())).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let mix = heard(&engine);
    let asked = ReferenceAction::Match {
        from: None,
        to: None,
        mix_lufs: None,
    };
    run(&engine, asked).unwrap();
    run(&engine, ReferenceAction::HearReference { reference: true }).unwrap();
    let reference = heard(&engine);
    assert!((reference / mix - 1.0).abs() < 0.03, "{reference} against {mix}");
}

/// Any track can be the reference; which one it is stays with the song.
#[test]
fn a_track_chosen_as_the_reference_is_kept_with_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let choose = |track| run(&engine, ReferenceAction::Choose { track }).unwrap();
    run(&engine, ReferenceAction::SetLevel { db: -3.0 }).unwrap();
    let chosen = Compared {
        track: Some(TrackId(1)),
        ..Compared::default()
    };
    assert_eq!(choose(Some(TrackId(1))), chosen, "not at the other one's level");
    assert_eq!(engine.project.state().mixer.reference, Some(TrackId(1)));
    let folder = dir.path().join("Kept");
    engine.new_session(&folder).unwrap();
    engine.open(&dir.path().join("song.json")).unwrap();
    choose(Some(TrackId(1)));
    let kept = engine.save().unwrap();
    engine.new_session(&dir.path().join("Another")).unwrap();
    assert_eq!(engine.compared(), Compared::default());
    engine.open(&kept).unwrap();
    assert_eq!(engine.compared(), chosen, "the song says which");
}

#[test]
fn a_song_without_a_reference_says_so_and_plays_its_mix() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    run(&engine, ReferenceAction::Swap).unwrap();
    engine
        .execute(EngineAction::Project(track::TrackAction::RemoveTrack { id: TrackId(2) }.into()))
        .unwrap();
    assert!(!engine.compared().on, "its reference gone, the mix is heard");
    let refused = run(&engine, ReferenceAction::Swap).unwrap_err();
    assert!(refused.to_string().contains("no reference"), "{refused}");
}

/// The next song opened is heard as its mix, at its own reference's level,
/// and its loudness is measured from nothing.
#[test]
fn a_song_opened_is_heard_as_its_mix_and_measured_from_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    run(&engine, ReferenceAction::SetLevel { db: -6.0 }).unwrap();
    assert!(run(&engine, ReferenceAction::Swap).unwrap().on);
    let measured = engine.levels().measured_afresh();
    engine.open(&dir.path().join("song.json")).unwrap();
    let now = engine.compared();
    assert_eq!((now.on, now.db), (false, 0.0), "{now:?}");
    assert!(engine.levels().measured_afresh() > measured);
}
