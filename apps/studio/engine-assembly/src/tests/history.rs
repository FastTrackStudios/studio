//! The history store, the song's files and comp analysis, served: every
//! `project_history*`, `project_file*` and `comp_analysis` name runs
//! through `Engine::run`; steps keep who made them; a restore is one step
//! undone by one undo; a backup opened as a session renders what the
//! song rendered.

use super::studio_parts;
use std::path::Path;

use crate::{Config, Engine, EngineAction, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use audio_item::AudioItem;
use item::ItemId;
use project::{HistoryAction, Project as _, ProjectAction};
use serde_json::{Value, json};
use session::{Author, DeviceId, PersonId};
use track::{Track, TrackId};

const RATE: u32 = 48_000;

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value, person: u64) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: Author {
            person: PersonId(person),
            device: DeviceId(1),
        },
        action,
    })
}

/// A song in a session `Song` in `dir`: two tracks of tones, their media
/// outside the session folder.
fn song(dir: &Path) -> Engine {
    let engine = offline();
    engine.new_session(&dir.join("Song")).expect("a session");
    for (id, hz) in [(1_u64, 220.0), (2, 330.0)] {
        let path = dir.join(format!("tone{id}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..RATE {
            let t = f64::from(n) / f64::from(RATE);
            writer.write_sample(((std::f64::consts::TAU * hz * t).sin() * 0.3) as f32).unwrap();
        }
        writer.finalize().unwrap();
        let track = Track::new(TrackId(id), format!("Tone {id}"));
        run(&engine, "track.add_track", json!({ "track": track }), 5).expect("a track");
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), 0.0, 1.0);
        run(&engine, "item.add_item", json!({ "item": item }), 5).expect("an item");
    }
    engine
}

/// Arguments for every name: one added without a line here fails until
/// it's served and given one.
fn sample(name: &str, dir: &Path) -> Option<Value> {
    let backups = dir.join("Backups").display().to_string();
    let saved = dir.join("Song").display().to_string();
    Some(match name {
        "project_history.begin_history_step" => json!({"name": "Agent: tidy"}),
        "project_history.end_history_step" => json!({"name": "Agent: tidy"}),
        "project_history.mark_history" => json!({"name": "Here"}),
        "project_history.remove_history_mark" => json!({"name": "Here"}),
        "project_history.restore_history" => json!({"to": {"step": {"revision": 1}}}),
        "project_history_read.list_history" | "project_history_read.list_changes" => json!({}),
        "project_file.new_session" => {
            json!({"to": dir.join("Another").display().to_string(), "tempo": 100.0, "form": ["Intro", "Verse 8"]})
        }
        "project_file.open_session" => json!({"path": saved}),
        "project_file.open_as_its_own_song" => json!({"path": dir.join("Song/Copy.session")}),
        "project_file.save_session" => json!({}),
        "project_file.checkpoint_session" => json!({"name": "Mix A"}),
        "project_file.backup_session" => json!({"to": backups}),
        "project_file.prune_checkpoints" => json!({"keep": 1}),
        "project_file.check_saved_session" => json!({"path": saved}),
        "project_file.compare_copy" | "project_file.merge_copy" => json!({"path": dir.join("Copy")}),
        "project_file.import_old_session" => json!({
            "from": dir.join("Old").join("Small Song").display().to_string(),
            "to": dir.join("Imported").display().to_string(),
        }),
        "project_file.import_show" => json!({
            "from": dir.join("Show").display().to_string(),
            "to": dir.join("Imported").display().to_string(),
        }),
        "project_file.choose_light_show" => json!({"name": "Acoustic"}),
        "project_file_read.list_versions"
        | "project_file_read.list_recent"
        | "project_file_read.get_opening"
        | "project_file_read.get_song_file" => {
            json!({})
        }
        "comp_analysis.rank_takes" => json!({"group": 1, "stretches": [{"start": 0.0, "end": 1.0}]}),
        "comp_analysis.survey_seams" | "comp_analysis.propose_best_comp" => json!({"group": 1}),
        "comp_analysis.trim_seam" => json!({"group": 1, "at": 1.0}),
        _ => return None,
    })
}

#[test]
fn every_history_file_and_comp_analysis_name_is_served() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| {
            matches!(
                e.name.contract,
                "project_history" | "project_history_read" | "project_file" | "project_file_read" | "comp_analysis"
            )
        })
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 28, "{names:?}");
    let mut problems = Vec::new();
    for name in &names {
        let dir = tempfile::tempdir().unwrap();
        let engine = song(dir.path());
        if name == "project_history.end_history_step" {
            run(&engine, "project_history.begin_history_step", json!({"name": "Agent: tidy"}), 5).unwrap();
        }
        if name == "project_file.check_saved_session" {
            run(&engine, "project_file.save_session", json!({}), 5).unwrap();
        }
        if name.ends_with("_copy") {
            // The song's folder copied, history and all.
            engine.save().unwrap();
            let copy = dir.path().join("Copy");
            std::fs::create_dir(&copy).unwrap();
            for file in std::fs::read_dir(dir.path().join("Song")).unwrap().map(|file| file.unwrap().path()) {
                if file.is_file() {
                    std::fs::copy(&file, copy.join(file.file_name().unwrap())).unwrap();
                }
            }
        }
        if name == "project_history.remove_history_mark" {
            run(&engine, "project_history.mark_history", json!({"name": "Here"}), 5).unwrap();
        }
        if name == "project_file.open_as_its_own_song" {
            std::fs::copy(engine.save().unwrap(), dir.path().join("Song/Copy.session")).unwrap();
        }
        if name == "project_file.import_old_session" {
            // A song old Studio saved (tests/old_sessions.rs has the rest).
            let old = dir.path().join("Old").join("Small Song");
            std::fs::create_dir_all(&old).unwrap();
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old-session/Small Song/Small Song.session");
            std::fs::copy(fixture, old.join("Small Song.session")).unwrap();
        }
        if name == "project_file.import_show" {
            let show = dir.path().join("Show");
            std::fs::create_dir_all(&show).unwrap();
            let nothing = show_recording::Show::default();
            std::fs::write(show.join(show_recording::SHOW_FILE), serde_json::to_string(&nothing).unwrap()).unwrap();
        }
        let Some(value) = sample(name, dir.path()) else {
            problems.push(format!("{name}: no sample: serve it and give it one"));
            continue;
        };
        match run(&engine, name, value, 5) {
            Ok(Some(_)) => {}
            Err(Refusal::Action(ActionError::NotServed { .. })) => problems.push(format!("{name}: not served")),
            other => problems.push(format!("{name}: {other:?}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn steps_keep_who_made_them_and_a_restore_is_one_step_one_undo_takes_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    run(&engine, "project_history.mark_history", json!({"name": "Two tones"}), 5).unwrap();
    let marked = engine.project.state();
    run(&engine, "track.rename_track", json!({"id": 1, "name": "Low"}), 9).unwrap();
    let edited = engine.project.state();
    let changes = run(&engine, "project_history_read.list_changes", json!({}), 5).unwrap().unwrap();
    let people: Vec<u64> = changes["changes"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["by"]["person"].as_u64().unwrap())
        .collect();
    assert_eq!(people, [5, 5, 5, 5, 9], "who made each step: {changes}");
    run(
        &engine,
        "project_history.restore_history",
        json!({"to": {"mark": {"name": "Two tones"}}}),
        9,
    )
    .unwrap();
    assert!(engine.project.state() == marked, "back to the mark");
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert!(engine.project.state() == edited, "one undo takes the restore back");
}

/// What a snapshot can't put back was dropped without a word.
#[test]
fn a_snapshot_put_back_says_what_the_song_no_longer_has() {
    let engine = offline();
    for id in [1, 2] {
        let track = Track::new(TrackId(id), format!("Track {id}"));
        run(&engine, "track.add_track", json!({ "track": track }), 5).expect("a track");
    }
    run(&engine, "mix_snapshot.take_snapshot", json!({ "id": 1, "name": "Rough" }), 5).expect("taken");
    let recall = || run(&engine, "mix_snapshot.recall_snapshot", json!({ "id": 1 }), 5).expect("put back");
    assert_eq!(recall(), None, "all of it is there");
    run(&engine, "track.remove_track", json!({ "id": 2 }), 5).expect("removed");
    assert_eq!(recall(), Some(json!({ "missing": [{ "track": 2 }] })));
    // An effect added since is left as it is, and named.
    let gate = json!({ "id": "9", "name": "Hall gate", "kind": { "signal": "gate" } });
    run(
        &engine,
        "effects.add_block",
        json!({ "owner": { "track": 1 }, "layer": "Main", "block": gate }),
        5,
    )
    .expect("an effect");
    run(&engine, "track.add_track", json!({ "track": Track::new(TrackId(3), "Hall") }), 5).expect("a track");
    let gates = json!([{ "effect": 9, "owner": { "track": 1 }, "name": "Hall gate" }]);
    let newer = json!({ "tracks": [{ "track": 3, "name": "Hall" }], "sends": [], "effects": gates });
    assert_eq!(recall(), Some(json!({ "missing": [{ "track": 2 }], "newer": newer })));
    let on = || !engine.project.state().effects.block(9).expect("the gate").2.bypass;
    assert!(on());
    // Compared, the mix is heard as it was: without it.
    let compare = || run(&engine, "mix_snapshot.compare_snapshot", json!({ "id": 1 }), 5).expect("compared");
    assert_eq!(compare(), Some(json!({ "missing": [{ "track": 2 }], "switched_off": gates })));
    assert!(!on());
    compare();
    assert!(on(), "and it's back");
}

#[test]
fn a_backup_opened_as_a_session_renders_what_the_song_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let (original, frames) = engine.render_song_wav().unwrap();
    assert!(frames > 0);
    let report = run(
        &engine,
        "project_file.backup_session",
        json!({"to": dir.path().join("Backups").display().to_string()}),
        5,
    )
    .unwrap()
    .unwrap();
    assert_eq!(report["check"]["ok"], json!(true), "{report}");
    let copy = offline();
    copy.open(Path::new(report["path"].as_str().unwrap())).expect("the backup opens");
    let (copied, _) = copy.render_song_wav().unwrap();
    assert!(copied == original, "the backup renders the same samples");
}

fn add(id: u64) -> Value {
    json!({ "action": "track.add_track", "track": { "id": id, "name": format!("Track {id}") } })
}

/// A run longer than one batch holds: batches inside a step the caller has
/// open are one undo, and the read between them is no part of it.
#[test]
fn two_hundred_edits_in_four_batches_are_one_step() {
    let engine = offline();
    engine.run_batch(batch(1..=1)).expect("a track before");
    let before = engine.project.state();
    run(
        &engine,
        "project_history.begin_history_step",
        json!({ "name": "Agent: two hundred" }),
        1,
    )
    .expect("begun");
    for n in 0..4 {
        engine.run_batch(batch(2 + n * 50..=1 + (n + 1) * 50)).expect("fifty");
        run(&engine, "read.get_project", json!({}), 1).expect("read between");
    }
    run(
        &engine,
        "project_history.end_history_step",
        json!({ "name": "Agent: two hundred" }),
        1,
    )
    .expect("ended");
    assert_eq!(engine.project.state().tracks.all().len(), 201);
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .expect("one undo");
    assert_eq!(engine.project.state(), before);
}

fn batch(ids: std::ops::RangeInclusive<u64>) -> actions::Batch {
    let body = json!({ "actions": ids.map(add).collect::<Vec<_>>() });
    actions::Batch::from_value(serde_json::from_value(body).expect("an object")).expect("a batch")
}

/// An engine only an agent edits.
struct Engined(Engine);
impl action_surface::Runner for Engined {
    fn run(&self, request: Request) -> Result<Option<Value>, Refusal> {
        self.0.run(request)
    }
    fn edits_alone(&self) -> bool {
        true
    }
}

/// The same over an agent's tools (`action-surface`), where each batch is a
/// group: they join the step it opened, and one that's refused part way
/// takes back its own part alone.
#[test]
fn an_agents_batches_join_the_step_it_opened_and_a_failed_one_takes_back_its_own() {
    use architect_surface::Surface as _;
    let surface = action_surface::ActionSurface::new(Engined(offline()), Author::LOCAL);
    let add = |id: u64| surface.call("track.add_track", json!({ "track": { "id": id, "name": "Kick" } }));
    let tracks = || {
        surface
            .runner()
            .0
            .project
            .state()
            .tracks
            .all()
            .iter()
            .map(|track| track.id.0)
            .collect::<Vec<_>>()
    };
    surface
        .call("project_history.begin_history_step", json!({ "name": "Agent: a kit" }))
        .expect("begun");
    // Before the song has any step at all.
    let refused = architect_surface::grouped(&surface, "Batch", || [1, 1].iter().try_for_each(|id| add(*id).map(drop)));
    assert!(refused.is_err());
    assert_eq!(tracks(), Vec::<u64>::new(), "back to as it opened");
    surface
        .call("project_history.end_history_step", json!({ "name": "Agent: a kit" }))
        .expect("ended");
    add(1).expect("a track before");
    surface
        .call("project_history.begin_history_step", json!({ "name": "Agent: a kit" }))
        .expect("begun");
    for ids in [[2, 3], [4, 5]] {
        architect_surface::grouped(&surface, "Batch", || ids.iter().try_for_each(|id| add(*id).map(drop))).expect("a batch");
    }
    let refused = architect_surface::grouped(&surface, "Batch", || [6, 2].iter().try_for_each(|id| add(*id).map(drop)));
    assert!(refused.is_err(), "track 2 is there already");
    assert_eq!(tracks(), [1, 2, 3, 4, 5], "6 went with its batch, the ones before stay");
    surface
        .call("project_history.end_history_step", json!({ "name": "Agent: a kit" }))
        .expect("ended");
    surface.call("history.undo", json!({})).expect("one undo");
    assert_eq!(tracks(), [1]);
}

/// A batch left so long that its step closed by itself is in more than one
/// undo: refused after that, it still goes back to where it began.
#[test]
fn a_failed_batch_whose_step_closed_by_itself_is_taken_back_whole() {
    use architect_surface::Surface as _;
    let surface = action_surface::ActionSurface::new(Engined(offline()), Author::LOCAL);
    let add = |id: u64| {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": "Kick" } }))
            .expect("a track");
    };
    add(1);
    surface.begin_group("Batch").expect("begun");
    add(2);
    // As the history closes one left past its time.
    run(
        &surface.runner().0,
        "project_history.end_history_step",
        json!({ "name": "Batch", "unfinished": true }),
        1,
    )
    .expect("closed");
    add(3);
    surface.end_group("Batch", false).expect("taken back");
    let state = surface.runner().0.project.state();
    let tracks: Vec<u64> = state.tracks.all().iter().map(|track| track.id.0).collect();
    assert_eq!(tracks, [1]);
}
