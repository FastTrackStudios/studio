//! A mix checked through the engine, as an agent asks it: from the song, and
//! from a stretch listened to. Tones made here, nothing else.

use project::Project as _;
use serde_json::{Value, json};
use time::SampleRate;

use super::effect_settings::run;
use super::studio_parts;
use crate::{Config, Engine, Output};

/// A folder with two microphones of one made-up drum, the second upside down
/// and a little quieter, and a third track on its own.
fn song(dir: &std::path::Path) -> Engine {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    for (id, amplitude) in [(2, 0.1), (3, -0.08), (4, 0.1)] {
        let mut writer = hound::WavWriter::create(dir.join(format!("Media/{id}.wav")), spec).unwrap();
        for k in 0..2 * 48_000 {
            let phase = f64::from(k) / 480.0 * std::f64::consts::TAU;
            writer.write_sample((phase.sin() * amplitude) as f32).unwrap();
        }
        writer.finalize().unwrap();
    }
    let item = |id: u64| json!({"id": id, "track": id, "kind": "audio", "position": 0, "length": 2, "data": {"source": format!("Media/{id}.wav")}});
    let song = json!({
        "tracks": [
            {"id": 1, "name": "Snare"},
            {"id": 2, "name": "Top", "parent": 1},
            {"id": 3, "name": "Bottom", "parent": 1},
            {"id": 4, "name": "Bass"},
        ],
        "items": [item(2), item(3), item(4)],
    });
    let description = dir.join("song.json");
    std::fs::write(&description, song.to_string()).unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(48_000),
        ..Config::default()
    })
    .unwrap();
    engine.open(&description).unwrap();
    engine
}

fn checked(engine: &Engine, asked: Value) -> Value {
    run(engine, "mix_check.check_mix", asked).unwrap().unwrap()
}

fn kinds(report: &Value) -> Vec<&str> {
    let findings = report["findings"].as_array().unwrap();
    findings.iter().map(|one| one["kind"].as_str().unwrap()).collect()
}

#[test]
fn a_mix_is_checked_and_nothing_in_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let quiet = checked(&engine, json!({}));
    assert_eq!(kinds(&quiet), Vec::<&str>::new(), "{quiet}");
    assert!(quiet["not_checked"][0].as_str().unwrap().contains("listen"));
    run(&engine, "mixer.set_mute", json!({ "id": 4, "muted": true })).unwrap();
    run(
        &engine,
        "effects.add_block",
        json!({ "owner": { "track": 2 }, "layer": "Main", "block": signal::Block::signal("50", "eq") }),
    )
    .unwrap();
    let before = engine.project.state();
    let report = checked(&engine, json!({}));
    assert_eq!(kinds(&report), ["not_heard", "idle_effect"], "{report}");
    assert_eq!(engine.project.state(), before, "it only reports");
    // What it says would put it right does, when somebody runs it.
    let mut fix = report["findings"][0]["fix"]["actions"][0].clone();
    let name = fix["action"].take();
    run(&engine, name.as_str().unwrap(), fix).unwrap();
    assert_eq!(kinds(&checked(&engine, json!({}))), ["idle_effect"]);
    // Meant: quiet from then on.
    let key = report["findings"][1]["key"].clone();
    let mark = json!({ "section": "mix_check", "key": key, "value": "intended" });
    run(&engine, "script_state.set_script_state", mark).unwrap();
    let after = checked(&engine, json!({}));
    assert_eq!((kinds(&after), &after["intended"]), (Vec::new(), &json!(1)));
    assert_eq!(kinds(&checked(&engine, json!({ "intended": true }))), ["idle_effect"]);
}

#[test]
fn listening_finds_what_cancels_and_a_gate_that_never_opens() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let gate = signal::Block {
        params: [("threshold".to_owned(), 0.0)].into(),
        ..signal::Block::signal("50", "gate")
    };
    run(
        &engine,
        "effects.add_block",
        json!({ "owner": { "track": 4 }, "layer": "Main", "block": gate }),
    )
    .unwrap();
    let before = engine.project.state();
    let report = checked(&engine, json!({ "listen": { "from": 0.5, "to": 1.5 } }));
    assert_eq!(kinds(&report), ["silenced_by_effects", "cancelling"], "{report}");
    assert_eq!(report["findings"][1]["tracks"], json!([1, 2, 3]));
    assert_eq!(report["not_checked"], json!([]));
    assert_eq!(engine.project.state(), before);
    let long = run(&engine, "mix_check.check_mix", json!({ "listen": { "from": 0, "to": 500 } }));
    assert!(long.unwrap_err().to_string().contains("120 s at most"));
    assert!(run(&engine, "mix_check.check_mix", json!({ "tracks": [99] })).is_err());
}

/// Listening for the check is a job: it waits while somebody listens, and
/// once stopped isn't tried again a point at a time.
#[test]
fn the_listen_is_a_job_that_waits_and_can_be_stopped() {
    use jobs::Jobs as _;
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    engine.listening_now(true);
    let asked = mix_check::MixCheckQuery::CheckMix {
        tracks: std::collections::BTreeSet::default(),
        listen: Some(render::Span::new(0.0, 1.0)),
        intended: false,
    };
    let listening = || {
        engine
            .jobs
            .list()
            .into_iter()
            .find(|job| job.label == "Listening for the mix check")
    };
    std::thread::scope(|scope| {
        let checking = scope.spawn(|| engine.run_mix_check(&asked));
        let job = loop {
            if let Some(job) = listening() {
                break job;
            }
            assert!(!checking.is_finished(), "it listened with no job");
            std::thread::yield_now();
        };
        engine.jobs.cancel(job.id).unwrap();
        let stopped = checking.join().unwrap();
        assert_eq!(stopped, Err(actions::Refusal::MixCheck(render::ListenError::Cancelled)));
    });
    assert_eq!(listening(), None);
}
