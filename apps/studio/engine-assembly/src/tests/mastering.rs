//! The mastering section: saved with the song, in an export that asks for
//! it and in no other, and heard while the song plays without it ever
//! being louder than the mix.

use std::path::Path;

use changes::Changes as _;
use project::Project as _;
use serde_json::{Value, json};
use time::SampleRate;

use super::{render::samples, studio_parts};
use crate::{Config, Engine, Output};

const RATE: u32 = 48_000;

fn start() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap()
}

fn call(engine: &Engine, body: Value) -> Result<Value, actions::Refusal> {
    let request = actions::Request::from_value(serde_json::from_value(body).unwrap())?;
    engine.run(request).map(Option::unwrap_or_default)
}

/// A session of eight seconds of a 1 kHz sine at 0.1, its click off.
fn song(dir: &Path) -> Engine {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let tone = dir.join("tone.wav");
    let mut writer = hound::WavWriter::create(&tone, spec).unwrap();
    for n in 0..8 * RATE {
        let phase = f64::from(n) / 48.0 * std::f64::consts::TAU;
        writer.write_sample((phase.sin() * 0.1) as f32).unwrap();
    }
    writer.finalize().unwrap();
    let engine = start();
    engine.new_session(&dir.join("Song")).expect("a session");
    for body in [
        json!({ "action": "transport.set_metronome", "on": false }),
        json!({ "action": "track.add_track", "track": { "id": 1, "name": "Tone" } }),
        json!({ "action": "item.add_item", "item": {
            "id": 1, "track": 1, "kind": "audio", "position": 0.0, "length": 8.0, "data": { "source": tone },
        } }),
    ] {
        call(&engine, body).unwrap();
    }
    engine
}

/// 12 dB into a limiter that never has to hold it: four times as loud.
fn add_limiter(engine: &Engine) {
    call(
        engine,
        json!({
            "action": "effects.add_block", "owner": "mastering", "layer": "Main",
            "block": { "id": "90", "kind": { "signal": "master-limiter" }, "params": { "in_gain": 12.0, "ceiling": -1.0 } },
        }),
    )
    .expect("added to the section");
}

/// The loudest sample of each hundredth of the next `seconds`.
fn heard(engine: &Engine, seconds: f64) -> Vec<f32> {
    let mut samples = Vec::new();
    engine.render_into((seconds * f64::from(RATE)) as u64, &mut samples).unwrap();
    samples
        .chunks(960)
        .map(|part| part.iter().fold(0.0, |most: f32, sample| most.max(sample.abs())))
        .collect()
}

fn most(peaks: &[f32]) -> f32 {
    peaks.iter().copied().fold(0.0, f32::max)
}

#[test]
fn one_press_plays_it_with_mastering_or_without_and_never_louder() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let hear = |on: bool| call(&engine, json!({ "action": "mastering.hear_mastering", "mastering": on }));
    assert!(hear(true).is_err(), "nothing in the section yet: said, not silently the mix");
    add_limiter(&engine);
    let before = engine.project.state();
    let revision = engine.since(None).next;
    call(&engine, json!({ "action": "transport.play" })).unwrap();
    let mix = heard(&engine, 1.0);
    assert!((most(&mix) - 0.1).abs() < 1e-3, "the mix is without it: {}", most(&mix));

    // Switched on for the first time while it plays: the section comes in.
    hear(true).unwrap();
    let mastered = heard(&engine, 2.5);
    assert!(most(&mastered) < 0.101, "never above the mix: {}", most(&mastered));
    assert!(
        mastered[150..].iter().all(|peak| (peak - 0.1).abs() < 2e-3),
        "matched: {mastered:?}"
    );
    let now = engine.mastering_heard().unwrap();
    assert!(now.on && (now.louder_db.unwrap() - 12.04).abs() < 0.3, "{now:?}");

    // And from then on with a press either way.
    for on in [false, true, false] {
        assert_eq!(
            call(&engine, json!({ "action": "mastering.swap_mastering" })).unwrap()["on"],
            json!(on)
        );
        let peaks = heard(&engine, 0.5);
        assert!(peaks.iter().all(|peak| (peak - 0.1).abs() < 2e-3), "{on}: {peaks:?}");
    }
    assert_eq!(engine.project.state(), before, "nothing of the song changed");
    assert_eq!(engine.since(None).next, revision, "no new step");
}

#[test]
fn an_export_has_it_when_asked_and_says_which_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let export = |folder: &str, mastering: bool| {
        let folder = dir.path().join(folder);
        let body = json!({
            "action": "listen.start_bounce", "sample": "float32", "tail_ms": 0, "tail_until_db": null,
            "mastering": mastering, "folder": folder,
        });
        call(&engine, body).map(|_| {
            engine.bounces.wait();
            engine.bounces.read(None).unwrap()
        })
    };
    let refused = export("None", true).map(|report| report.phase);
    assert!(
        !matches!(refused, Ok(render::BouncePhase::Finished)),
        "nothing to master with: {refused:?}"
    );
    add_limiter(&engine);
    // Heard or not while it's made is nothing to the file.
    call(&engine, json!({ "action": "mastering.hear_mastering", "mastering": true })).unwrap();
    let (mix, mastered) = (export("Mix", false).unwrap(), export("Mastered", true).unwrap());
    let peak = |report: &render::BounceReport| {
        let song = &report.songs[0];
        assert_eq!(song.phase, render::BouncePhase::Finished, "{song:?}");
        most(&samples(Path::new(&song.files[0].path)))
    };
    assert!((peak(&mix) - 0.1).abs() < 1e-3, "the mix only: {}", peak(&mix));
    assert!(
        (peak(&mastered) - 0.398).abs() < 5e-3,
        "at its own level, unmatched: {}",
        peak(&mastered)
    );
    assert_eq!((mix.songs[0].mastering, mastered.songs[0].mastering), (false, true));
}

/// The plain mix and its master in one export, the master's limiter set by
/// name, as `master-a-song` has it.
#[test]
fn one_export_has_the_mix_and_a_master_with_its_settings_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let before = engine.project.state();
    let export = |settings: Value| {
        let limiter = json!({
            "action": "effects.add_block", "owner": "mastering", "layer": "Main",
            "block": { "id": "901", "kind": { "signal": "master-limiter" } },
        });
        let set = json!({ "action": "effect_settings.set_effect_settings", "slot": 901, "settings": settings });
        let body = json!({
            "action": "listen.start_bounce", "sample": "float32", "tail_ms": 0, "tail_until_db": null,
            "folder": dir.path().join("Out"),
            "versions": [{ "name": "Mix" }, { "name": "Master", "mastering": true, "change": [limiter, set] }],
            "matched": true,
        });
        call(&engine, body).map(|_| {
            // One call waits for it, and answers what it came to.
            let read = call(&engine, json!({ "action": "listen.read_bounce", "within": 25 })).unwrap();
            serde_json::from_value::<render::BounceReport>(read).unwrap()
        })
    };
    let report = export(json!({ "in_gain": "6 dB", "ceiling": -1 })).expect("it starts");
    let peaks = report.songs.iter().map(|song| {
        assert_eq!(song.phase, render::BouncePhase::Finished, "{song:?}");
        (song.mastering, most(&samples(Path::new(&song.files[0].path))))
    });
    let [(plain, mix), (mastered, master)] = peaks.collect::<Vec<_>>()[..] else {
        panic!("{report:?}")
    };
    assert_eq!((plain, mastered), (false, true));
    assert!((mix - 0.1).abs() < 1e-3, "the mix only: {mix}");
    assert!((master - 0.2).abs() < 5e-3, "6 dB louder: {master}");
    let copies = report.songs.iter().map(|song| {
        let copy = song.matched.as_ref().expect("a copy at one loudness");
        most(&samples(Path::new(&copy.path)))
    });
    let [mix_copy, master_copy] = copies.collect::<Vec<_>>()[..] else {
        panic!("{report:?}")
    };
    assert!(
        (mix_copy - 0.1).abs() < 1e-3 && (master_copy - 0.1).abs() < 5e-3,
        "{mix_copy} {master_copy}"
    );
    assert_eq!(engine.project.state(), before, "the song has none of it");

    let refused = export(json!({ "loudness": 3 })).expect_err("no such setting").to_string();
    assert!(refused.contains("loudness"), "{refused}");
}

#[test]
fn it_is_saved_with_the_song_and_is_the_mix_again_when_opened() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    add_limiter(&engine);
    call(&engine, json!({ "action": "mastering.hear_mastering", "mastering": true })).unwrap();
    call(&engine, json!({ "action": "mixer.set_mute", "id": "master", "muted": false })).unwrap();
    assert!(engine.mastering_heard().unwrap().on, "an edit leaves it as it's heard");
    let wanted = engine.project.state().effects.chain(effect_chains::Owner::Mastering).cloned();
    assert!(wanted.is_some());
    engine.save().expect("saved");
    drop(engine);

    let again = start();
    again.open(&dir.path().join("Song")).expect("it opens");
    let effects = again.project.state().effects;
    assert_eq!(effects.chain(effect_chains::Owner::Mastering).cloned(), wanted);
    assert!(effects.chain(effect_chains::Owner::Master).is_none(), "apart from the mix's own");
    assert!(!again.mastering_heard().unwrap().on);
}
