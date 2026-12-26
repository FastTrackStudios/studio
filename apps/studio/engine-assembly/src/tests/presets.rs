//! The preset library, served: every `presets.*` name runs; a block saved
//! from a track's chain is a file in the library's folder, and loading it
//! back is one step of the project, undone by one undo.

use super::studio_parts;
use crate::{Config, Engine, EngineAction, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use project::{HistoryAction, Project as _, ProjectAction};
use serde_json::{Value, json};
use track::{Track, TrackId};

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

/// Where everything the library keeps is, all of it in `dir`.
pub(super) fn library(dir: &std::path::Path) -> studio_config::Config {
    studio_config::Config {
        songs: dir.join("Songs"),
        setlists: dir.join("Setlists"),
        presets: dir.join("Presets"),
        rooms: dir.join("Rooms"),
        lighting_effects: dir.join("lighting/effects"),
        themes: dir.join("Themes"),
        keymaps: dir.join("Keymaps"),
        factory_presets: Some(dir.join("Factory")),
        device_settings: None,
        person: None,
        plugin_folders: Vec::new(),
        file: None,
        reference: false,
    }
}

/// A track with an EQ (block 7, gain 3) on its chain, the library in `dir`.
fn engine(dir: &std::path::Path) -> Engine {
    let engine = offline();
    engine.open_library(&library(dir));
    run(&engine, "track.add_track", json!({"track": Track::new(TrackId(1), "Kick")})).unwrap();
    let eq = signal::Block::signal("7", "eq");
    run(
        &engine,
        "effects.add_block",
        json!({"owner": {"track": 1}, "layer": "Main", "block": eq}),
    )
    .unwrap();
    gain(&engine, 3.0);
    engine
}

fn gain(engine: &Engine, value: f64) {
    run(
        engine,
        "effects.set_block_parameter",
        json!({"owner": {"track": 1}, "layer": "Main", "block": "7", "parameter": "gain", "value": value}),
    )
    .unwrap();
}

fn gain_now(engine: &Engine) -> f64 {
    let state = engine.project.state();
    state
        .effects
        .chain(effect_chains::Owner::Track(TrackId(1)))
        .and_then(|c| c.layer("Main"))
        .and_then(|l| l.block("7"))
        .map(|b| b.params["gain"])
        .unwrap()
}

#[test]
fn a_block_saved_is_a_file_and_loading_it_is_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    run(
        &engine,
        "presets.save_block_preset",
        json!({"id": "mine.eq", "name": "Bright", "owner": {"track": 1}, "layer": "Main", "block": "7"}),
    )
    .unwrap();
    assert!(
        dir.path().join("Presets/Blocks/Bright.styx").is_file(),
        "the preset is a file in the library's folder"
    );
    gain(&engine, -6.0);
    run(
        &engine,
        "presets.load_block_preset",
        json!({"id": "mine.eq", "owner": {"track": 1}, "layer": "Main", "block": "7"}),
    )
    .unwrap();
    assert_eq!(gain_now(&engine), 3.0, "loaded");
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert_eq!(gain_now(&engine), -6.0, "one undo takes the load back");
}

/// The blocks of `track`'s chain: each one's number and effect, in order.
fn chain_of(engine: &Engine, track: u64) -> Vec<(String, String)> {
    let state = engine.project.state();
    let chain = state.effects.chain(effect_chains::Owner::Track(TrackId(track)));
    chain
        .into_iter()
        .flat_map(|chain| &chain.lanes)
        .flat_map(|layer| &layer.blocks)
        .map(|block| (block.id.clone(), block.kind.processor().to_string()))
        .collect()
}

/// An envelope on the first parameter of block `block`.
fn ride(engine: &Engine, id: u64, block: u64) {
    let envelope = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.5)],
        ..automation::Envelope::new(
            automation::EnvelopeId(id),
            parameters::Address::new(parameters::Holder::Slot(block), 0_u32),
        )
    };
    run(engine, "automation.add_envelope", json!({ "envelope": envelope })).unwrap();
}

/// Track 2's compressor has an envelope: a preset loaded in its place, a
/// whole chain or into the block itself, takes the envelope with it, and
/// one undo brings both back.
#[test]
fn a_preset_loaded_over_an_automated_effect_takes_its_envelope_and_one_undo_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    run(&engine, "track.add_track", json!({"track": Track::new(TrackId(2), "Snare")})).unwrap();
    let comp = signal::Block::signal("8", "comp");
    let add = json!({"owner": {"track": 2}, "layer": "Main", "block": comp});
    run(&engine, "effects.add_block", add).unwrap();
    ride(&engine, 1, 8);
    let chain = json!({"id": "mine.kick", "name": "Kick", "owner": {"track": 1}});
    run(&engine, "presets.save_chain_preset", chain).unwrap();
    let block = json!({"id": "mine.eq", "name": "EQ", "owner": {"track": 1}, "layer": "Main", "block": "7"});
    run(&engine, "presets.save_block_preset", block).unwrap();
    let before = engine.project.state();
    for (load, given) in [
        ("presets.load_chain_preset", json!({"id": "mine.kick", "owner": {"track": 2}})),
        (
            "presets.load_block_preset",
            json!({"id": "mine.eq", "owner": {"track": 2}, "layer": "Main", "block": "8"}),
        ),
    ] {
        run(&engine, load, given).unwrap();
        assert_eq!(chain_of(&engine, 2), [("9".to_owned(), "fts:eq".to_owned())], "{load}");
        assert_eq!(chain_of(&engine, 1), [("7".to_owned(), "fts:eq".to_owned())], "{load}");
        assert!(engine.project.state().automation.envelopes().is_empty(), "{load}");
        engine
            .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
            .unwrap();
        let after = engine.project.state();
        assert_eq!(after.effects, before.effects, "{load}");
        assert_eq!(after.automation, before.automation, "{load}");
    }
}

#[test]
fn a_chain_loaded_where_it_was_saved_keeps_its_automation() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    ride(&engine, 1, 7);
    let mine = json!({"id": "mine.kick", "name": "Kick", "owner": {"track": 1}});
    run(&engine, "presets.save_chain_preset", mine).unwrap();
    gain(&engine, -6.0);
    let load = json!({"id": "mine.kick", "owner": {"track": 1}});
    run(&engine, "presets.load_chain_preset", load).unwrap();
    assert_eq!(gain_now(&engine), 3.0, "loaded");
    assert_eq!(engine.project.state().automation.envelopes().len(), 1);
}

#[test]
fn a_preset_onto_a_track_that_isnt_there_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let mine = json!({"id": "mine.kick", "name": "Kick", "owner": {"track": 1}});
    run(&engine, "presets.save_chain_preset", mine).unwrap();
    let load = json!({"id": "mine.kick", "owner": {"track": 9}});
    assert!(matches!(
        run(&engine, "presets.load_chain_preset", load),
        Err(Refusal::Effects(effect_chains::EffectsError::NoSuchOwner { .. }))
    ));
}

#[test]
fn every_presets_name_is_served() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| e.name.contract == "presets")
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 10);
    let mut problems = Vec::new();
    for name in &names {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine(dir.path());
        let owner = json!({"track": 1});
        for (id, level) in [("b", "save_block_preset"), ("m", "save_layer_preset"), ("c", "save_chain_preset")] {
            run(
                &engine,
                &format!("presets.{level}"),
                json!({"id": id, "name": id, "owner": owner, "layer": "Main", "block": "7"}),
            )
            .unwrap();
        }
        let value = match name.as_str() {
            "presets.save_block_preset" => json!({"id": "x", "name": "X", "owner": owner, "layer": "Main", "block": "7"}),
            "presets.save_module_preset" => {
                run(
                    &engine,
                    "effects.create_module",
                    json!({"owner": owner, "layer": "Main", "module": "tone", "name": "Tone", "blocks": ["7"]}),
                )
                .expect("a module");
                json!({"id": "x", "name": "X", "owner": owner, "layer": "Main", "module": "tone"})
            }
            "presets.save_layer_preset" => json!({"id": "x", "name": "X", "owner": owner, "layer": "Main"}),
            "presets.save_chain_preset" => json!({"id": "x", "name": "X", "owner": owner}),
            "presets.load_block_preset" => json!({"id": "b", "owner": owner, "layer": "Main", "block": "7"}),
            "presets.load_module_preset" => json!({"id": "nope", "owner": owner, "layer": "Main", "module": "again"}),
            "presets.load_layer_preset" => json!({"id": "m", "owner": owner, "layer": "Main"}),
            "presets.load_chain_preset" => json!({"id": "c", "owner": owner}),
            "presets.rename_preset" => json!({"id": "b", "name": "Renamed"}),
            "presets.delete_preset" => json!({"id": "b"}),
            other => {
                problems.push(format!("{other}: no sample: serve it and give it one"));
                continue;
            }
        };
        match run(&engine, name, value) {
            Err(Refusal::Action(ActionError::NotServed { .. })) => problems.push(format!("{name}: not served")),
            // A module that isn't there is the contract's refusal: served.
            Err(Refusal::Presets(_)) if name.contains("module") => {}
            Err(why) => problems.push(format!("{name}: {why:?}")),
            Ok(_) => {}
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn reloading_another_tracks_preset_keeps_the_receiving_tracks_ride() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    run(&engine, "track.add_track", json!({"track": Track::new(TrackId(2), "Snare")})).unwrap();
    let mine = json!({"id": "mine.kick", "name": "Kick", "owner": {"track": 1}});
    run(&engine, "presets.save_chain_preset", mine).unwrap();
    let load = || {
        run(
            &engine,
            "presets.load_chain_preset",
            json!({"id": "mine.kick", "owner": {"track": 2}}),
        )
        .unwrap()
    };
    load();
    let placed = chain_of(&engine, 2);
    let id = placed[0].0.parse().unwrap();
    ride(&engine, 1, id);
    let before = engine.project.state();
    load();
    assert_eq!(chain_of(&engine, 2), placed);
    assert_eq!(engine.project.state().automation, before.automation);
}
