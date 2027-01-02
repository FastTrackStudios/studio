//! Exports and renders with trial changes: they're in the files, and
//! nowhere else. The song, its history and what plays are as they were.

use std::path::Path;

use changes::Changes as _;
use project::Project as _;
use serde_json::{Value, json};

use super::render::{samples, session};
use crate::Engine;

fn call(engine: &Engine, body: Value) -> Result<Value, actions::Refusal> {
    let request = actions::Request::from_value(serde_json::from_value(body).unwrap())?;
    engine.run(request).map(Option::unwrap_or_default)
}

/// An export of the open song with `asked`'s fields, followed to its end.
fn export(engine: &Engine, folder: &Path, mut asked: Value) -> render::BounceReport {
    let plain = json!({
        "action": "listen.start_bounce", "sample": "float32", "tail_ms": 0, "tail_until_db": null,
        "folder": folder.to_str().unwrap(),
    });
    asked.as_object_mut().unwrap().extend(plain.as_object().unwrap().clone());
    call(engine, asked).expect("it starts");
    engine.bounces.wait();
    let report = engine.bounces.read(None).unwrap();
    assert_eq!(report.phase, render::BouncePhase::Finished, "{report:?}");
    report
}

fn limiter(ceiling: f64) -> Value {
    json!({
        "action": "effects.add_block", "owner": "master", "layer": "Main",
        "block": { "id": "90", "kind": { "signal": "master-limiter" }, "params": { "in_gain": 12.0, "ceiling": ceiling } },
    })
}

#[test]
fn a_trial_export_leaves_what_plays_and_the_history_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, twin) = (session(&dir.path().join("a")), session(&dir.path().join("b")));
    for engine in [&engine, &twin] {
        call(engine, json!({ "action": "transport.play" })).unwrap();
    }
    let plays = |engine: &Engine| {
        let mut heard = Vec::new();
        engine.render_into(12_000, &mut heard).unwrap();
        heard
    };
    assert_eq!(plays(&engine), plays(&twin));
    let before = engine.project.state();
    let history = || call(&engine, json!({ "action": "project_history_read.list_history" })).unwrap();
    let (revision, kept) = (engine.since(None).next, history());

    let change = json!([{ "action": "mixer.set_volume", "id": "master", "gain": 0.5 }]);
    let asked = json!({
        "action": "listen.start_bounce", "sample": "float32", "tail_ms": 0, "tail_until_db": null, "change": change,
        "folder": dir.path().join("Out").to_str().unwrap(),
    });
    call(&engine, asked).expect("it starts");
    for _ in 0..4 {
        assert_eq!(plays(&engine), plays(&twin), "what plays hears nothing of it");
    }
    engine.bounces.wait();
    let tried = engine.bounces.read(None).unwrap();
    assert_eq!(engine.project.state(), before);
    assert_eq!((engine.since(None).next, history()), (revision, kept));

    let plain = export(&engine, &dir.path().join("Out"), json!({}));
    let (tried, plain) = (&tried.songs[0], &plain.songs[0]);
    let (half, whole) = (samples(Path::new(&tried.files[0].path)), samples(Path::new(&plain.files[0].path)));
    assert_eq!((half.len(), half.len()), (whole.len(), 2 * 96_000), "the whole song");
    assert!(whole.iter().any(|sample| sample.abs() > 0.1));
    assert!(half.iter().zip(&whole).all(|(half, whole)| (half * 2.0 - whole).abs() < 1e-6));
    assert_eq!((tried.change.len(), plain.change.len()), (1, 0));
    assert_eq!(tried.revision, plain.revision);
}

#[test]
fn versions_are_made_in_one_call_each_with_its_figures_and_one_is_made_the_songs_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let before = engine.project.state();
    let ceilings = [-1.0, -3.0, -6.0];
    let mut versions = vec![json!({ "name": "As it is" })];
    versions.extend(ceilings.map(|ceiling| json!({ "name": format!("Ceiling {ceiling:.1}"), "change": [limiter(ceiling)] })));
    let report = export(&engine, &dir.path().join("Out"), json!({ "versions": versions }));
    let names: Vec<&str> = report.songs.iter().map(|song| song.version.as_str()).collect();
    assert_eq!(names, ["As it is", "Ceiling -1.0", "Ceiling -3.0", "Ceiling -6.0"]);
    assert!(report.songs[1].files[0].path.ends_with("Song (Ceiling -1.0).wav"), "{report:?}");
    for (song, ceiling) in report.songs[1..].iter().zip(ceilings) {
        let peak = song.files[0].loudness.true_peak_dbtp;
        assert!((ceiling - 1.0..=ceiling).contains(&peak), "{}: {peak} dBTP", song.version);
    }
    assert!(report.songs[1].files[0].loudness.integrated_lufs > report.songs[3].files[0].loudness.integrated_lufs + 2.0);
    assert_eq!(engine.project.state(), before);

    // The one liked, made the song's: one step, and exported as it was tried.
    let liked = serde_json::to_value(&report.songs[2].change).unwrap();
    let batch = json!({ "actions": liked, "label": "Ceiling -3" });
    engine
        .run_batch(actions::Batch::from_value(serde_json::from_value(batch).unwrap()).unwrap())
        .expect("made the song's");
    let now = export(&engine, &dir.path().join("Out"), json!({}));
    assert_eq!(
        samples(Path::new(&now.songs[0].files[0].path)),
        samples(Path::new(&report.songs[2].files[0].path))
    );
    call(&engine, json!({ "action": "history.undo" })).unwrap();
    assert_eq!(engine.project.state(), before, "one undo takes it back");
}

#[test]
fn an_effect_is_taken_out_or_put_in_on_the_copy_and_a_render_takes_the_same_list() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let gain = json!({
        "action": "effects.add_block", "owner": "master", "layer": "Main",
        "block": { "id": "90", "kind": { "signal": "gain" }, "params": { "gain": -6.020_6 } },
    });
    let plain = export(&engine, &dir.path().join("Out"), json!({}));
    let added = export(&engine, &dir.path().join("Out"), json!({ "change": [gain] }));
    call(&engine, gain.clone()).expect("in the song");
    let out = json!({ "action": "effects.remove_block", "owner": "master", "layer": "Main", "block": "90" });
    let removed = export(&engine, &dir.path().join("Out"), json!({ "change": [out] }));
    let heard = |report: &render::BounceReport| samples(Path::new(&report.songs[0].files[0].path));
    let (plain, added, removed) = (heard(&plain), heard(&added), heard(&removed));
    assert!(added.iter().zip(&plain).all(|(added, plain)| (added * 2.0 - plain).abs() < 1e-5));
    assert_eq!(removed, plain);

    let rendered = |change: Value, name: &str| {
        let request = json!({ "format": { "sample": "float32" }, "naming": { "folder": "Renders", "pattern": name } });
        let asked = json!({ "action": "listen.render_mix", "request": request, "change": change });
        let files = call(&engine, asked).expect("rendered");
        samples(&dir.path().join("Song").join(files[0]["path"].as_str().unwrap()))
    };
    let (with, without) = (rendered(json!([]), "With"), rendered(json!([out]), "Without"));
    assert!(with.iter().zip(&without).all(|(with, without)| (with * 2.0 - without).abs() < 1e-5));
    assert!(without.iter().any(|sample| sample.abs() > 0.1));
}

#[test]
fn a_choice_and_a_frequency_are_tried_by_name_as_they_are_set() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let eq = json!({
        "action": "effects.add_block", "owner": "master", "layer": "Main",
        "block": { "id": "90", "kind": { "signal": "eq" } },
    });
    let named = json!({
        "action": "effect_settings.set_effect_settings", "slot": 90,
        "settings": { "type_1": "high shelf", "freq_1": "8 kHz", "gain_1": 1 },
    });
    let calls = |list: &[&Value]| list.iter().map(|call| serde_json::from_value((*call).clone()).unwrap()).collect();
    let tried = engine.tried_on(&engine.project.state(), calls(&[&eq, &named])).expect("tried");
    for made in [&eq, &named] {
        call(&engine, made.clone()).expect("in the song");
    }
    let block = |state: &project::ProjectState| state.effects.block(90).unwrap().2.clone();
    assert_eq!(block(&tried), block(&engine.project.state()));
}

#[test]
fn what_may_not_be_tried_is_refused_before_anything_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let plugin = json!({
        "action": "effects.add_block", "owner": "master", "layer": "Main",
        "block": { "id": "90", "kind": { "plugin": { "format": "clap", "id": "com.example.room", "name": "Room" } } },
    });
    for (change, why) in [
        (json!([{ "action": "transport.play" }]), "can't be tried"),
        (json!([plugin]), "our own effects"),
        (json!([{ "action": "mixer.set_volume", "id": 99, "gain": 0.5 }]), "99"),
    ] {
        for action in ["listen.start_bounce", "listen.compare"] {
            let mut asked = json!({ "action": action, "change": change });
            if action == "listen.compare" {
                asked["span"] = json!({ "from": 0.0, "to": 1.0 });
            }
            let refused = call(&engine, asked).expect_err("refused").to_string();
            assert!(refused.contains(why), "{refused}");
        }
    }
    let twice = json!({ "action": "listen.start_bounce", "versions": [{ "name": "Loud" }, { "name": " loud" }] });
    assert!(call(&engine, twice).is_err(), "two of one name");
    assert!(engine.bounces.read(None).is_err(), "nothing was started");
}
