//! A request from outside the app (`Engine::run_from_outside`,
//! `run_batch`, `run_on`): an effect or a parameter that doesn't exist is
//! refused before it runs, against the effects Studio really has; every
//! one there is goes through, and so does an old session.

use actions::{Action, Batch, BatchError, Refusal, Request};
use effect_chains::EffectsError;
use project::Project as _;
use serde_json::{Value, json};
use signal::{Block, SignalError};

use super::studio_parts;
use crate::{Config, Engine, Output};

fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine
        .run(request("track.add_track", json!({ "track": { "id": 1, "name": "Guitar" } })))
        .expect("a track");
    engine
}

fn request(name: &str, mut value: Value) -> Request {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value).expect("an object");
    Request {
        by: session::Author::LOCAL,
        action: Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}")),
    }
}

fn add(block: &Block) -> Request {
    request(
        "effects.add_block",
        json!({ "owner": { "track": 1 }, "layer": "Main", "block": block }),
    )
}

fn set(block: &str, parameter: &str, value: f64) -> Request {
    request(
        "effects.set_block_parameter",
        json!({ "owner": { "track": 1 }, "layer": "Main", "block": block, "parameter": parameter, "value": value }),
    )
}

#[test]
fn an_unknown_effect_or_parameter_is_refused_and_nothing_changes() {
    let engine = engine();
    let refused = engine.run_from_outside(add(&Block::signal("1", "compressor")));
    let Err(Refusal::Effects(EffectsError::Signal(SignalError::NoSuchEffect { nearest, .. }))) = &refused else {
        panic!("{refused:?}")
    };
    assert!(nearest.contains(&"comp".to_owned()), "{nearest:?}");
    engine.run_from_outside(add(&Block::signal("1", "reverb"))).expect("a reverb");
    let before = engine.project.state();
    let refused = engine.run_from_outside(set("1", "decya", 0.5));
    let Err(Refusal::Effects(EffectsError::Signal(SignalError::UnknownParameter { nearest, has, .. }))) = &refused else {
        panic!("{refused:?}")
    };
    assert!(
        nearest.contains(&"decay".to_owned()) && has.contains(&"mix".to_owned()),
        "{nearest:?} {has:?}"
    );
    assert_eq!(engine.project.state(), before);
    engine.run_from_outside(set("1", "decay", 0.5)).expect("its decay");
    // The app's own edits aren't asked.
    engine
        .run(add(&Block::signal("2", "from-a-newer-app")))
        .expect("the document holds any name");
}

#[test]
fn a_batch_is_checked_against_what_its_steps_before_leave() {
    let engine = engine();
    let batch = |parameter: &str| Batch {
        by: session::Author::LOCAL,
        actions: vec![add(&Block::signal("1", "eq")).action, set("1", parameter, 1.0).action],
        label: None,
        if_revision: None,
    };
    let refused = engine.run_batch(batch("gian_1"));
    assert!(
        matches!(&refused, Err(BatchError::Refused { step: 1, why }) if matches!(**why, Refusal::Effects(_))),
        "{refused:?}"
    );
    assert!(engine.project.state().effects.chains().is_empty(), "none of it");
    engine.run_batch(batch("gain_1")).expect("both");
}

#[test]
fn every_effect_and_parameter_there_is_goes_in() {
    let engine = engine();
    let built_ins = engine.built_ins();
    let mut n = 0;
    let kinds = crate::effects::built_ins(&built_ins)
        .into_iter()
        .chain(built_ins.chain_names())
        .chain(["guide"]);
    for kind in kinds {
        n += 1;
        let mut block = Block::signal(n.to_string(), kind);
        for parameter in built_ins.parameters(kind).iter().flat_map(|list| list.iter()) {
            block.params.insert(signal::parameter_key(&parameter.id), parameter.default);
        }
        for id in built_ins.chain_parameters(kind, None).into_iter().flatten() {
            block.params.insert(id.to_owned(), 0.0);
        }
        engine
            .check_from_outside(&add(&block).action)
            .unwrap_or_else(|why| panic!("{kind}: {why}"));
    }
}

#[test]
fn a_whole_rig_goes_in_and_one_with_a_misspelt_block_names_it() {
    let engine = engine();
    let rig = |profile: &signal_performance::Profile| {
        let mut block = Block::signal("1", "signal");
        block.state = Some(serde_json::to_string(profile).expect("plain data"));
        add(&block).action
    };
    let mut guitar = signal_performance::worship_guitar("captures");
    for profile in [&guitar, &signal_performance::worship_bass("captures")] {
        engine
            .check_from_outside(&rig(profile))
            .unwrap_or_else(|why| panic!("{}: {why}", profile.name));
    }
    let patch = &mut guitar.stacks[0].patches[0];
    let block = &mut patch.chain.lanes[0].blocks[0];
    block.kind = signal::BlockKind::Signal("ampsim".into());
    let place = format!("{}/{}", patch.id.0, block.id);
    let refused = engine.check_from_outside(&rig(&guitar)).expect_err("a kind that isn't").to_string();
    assert!(
        refused.contains("ampsim") && refused.contains(&place) && refused.contains("amp-sim"),
        "{refused}"
    );
}

#[test]
fn an_old_session_with_names_nobody_knows_opens_and_is_edited() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = dir.path().join("Old");
    let saved = engine();
    saved.new_session(&folder).expect("a session");
    saved
        .run(request("track.add_track", json!({ "track": { "id": 1, "name": "Guitar" } })))
        .expect("a track");
    saved
        .run(add(&Block::signal("1", "flanger-9000").param("rate", 0.3)))
        .expect("as it was once");
    saved
        .run(add(&Block::signal("2", "reverb").param("shimmer_of_old", 0.3)))
        .expect("as it was once");
    saved.save().expect("saved");
    drop(saved);

    let engine = engine();
    engine.open(&folder).expect("it opens");
    let chain = |engine: &Engine| {
        engine
            .project
            .state()
            .effects
            .chain(effect_chains::Owner::Track(track::TrackId(1)))
            .cloned()
            .expect("its chain")
    };
    let old = chain(&engine);
    assert_eq!(old.lanes[0].blocks.len(), 2);
    engine
        .run_from_outside(request(
            "effects.bypass_block",
            json!({ "owner": { "track": 1 }, "layer": "Main", "block": "1", "bypass": true }),
        ))
        .expect("its bypass");
    engine.run_from_outside(set("2", "mix", 0.4)).expect("a parameter it has");
    engine
        .run_from_outside(request(
            "effects.replace_chain",
            json!({ "owner": { "track": 1 }, "chain": chain(&engine) }),
        ))
        .expect("the chain put back as it is");
    engine
        .run_from_outside(request(
            "effects_move.move_block_to_chain",
            json!({ "owner": "master", "block": "1" }),
        ))
        .expect("moved");
}
