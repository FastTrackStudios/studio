//! An effect keyed from another track in one action, as an agent asks for it,
//! and what's said of a key that does nothing.

use serde_json::{Value, json};

use super::effect_settings::{engine, run};
use project::Project as _;
use signal::Block;

/// The engine of `effect_settings`' tests, a kick beside its guitar.
fn with_a_kick() -> crate::Engine {
    let engine = engine();
    run(&engine, "track.add_track", json!({ "track": { "id": 2, "name": "Kick" } })).unwrap();
    let gate = Block::signal("4", "gate");
    run(
        &engine,
        "effects.add_block",
        json!({ "owner": { "track": 1 }, "layer": "Main", "block": gate }),
    )
    .unwrap();
    engine
}

fn problem(engine: &crate::Engine, slot: u64) -> Option<Value> {
    let listed = run(engine, "plugin_query.list_effects", json!({ "track": 1 })).unwrap().unwrap();
    let one = listed.as_array().unwrap().iter().find(|one| one["slot"] == slot).unwrap().clone();
    one.get("key_problem").cloned()
}

#[test]
fn an_effect_is_keyed_from_a_track_in_one_undo_step() {
    let engine = with_a_kick();
    let before = engine.project.state();
    let answer = run(&engine, "effect_settings.key_from", json!({ "slot": 4, "from": 2 }))
        .unwrap()
        .unwrap();
    let fed = &answer["fed_by"][0];
    assert_eq!(
        (&fed["track"], &fed["name"], &fed["channels"]),
        (&json!(2), &json!("Kick"), &json!("3-4")),
        "{answer}"
    );
    assert!(answer.get("problem").is_none(), "{answer}");
    assert_eq!(problem(&engine, 4), None);
    run(&engine, "history.undo", json!({})).unwrap();
    let back = engine.project.state();
    assert_eq!(
        (back.routing, back.effects),
        (before.routing, before.effects),
        "one undo takes it all back"
    );
}

#[test]
fn a_band_that_cant_move_says_its_key_does_nothing() {
    let engine = with_a_kick();
    let answer = run(&engine, "effect_settings.key_from", json!({ "slot": 1, "from": 2, "band": 3 }))
        .unwrap()
        .unwrap();
    assert_eq!(answer["listening"], json!(["dynkey_3"]));
    assert!(answer["problem"].as_str().unwrap().contains("no dynamic range"), "{answer}");
    let settings = json!({ "on_3": true, "dynrange_3": -4 });
    run(
        &engine,
        "effect_settings.set_effect_settings",
        json!({ "slot": 1, "settings": settings }),
    )
    .unwrap();
    assert_eq!(problem(&engine, 1), None);
}

#[test]
fn whoever_leaves_a_key_unfed_is_told() {
    let engine = with_a_kick();
    // Told to listen with nothing there.
    let set = json!({ "slot": 4, "settings": { "key": "Sidechain" } });
    let answer = run(&engine, "effect_settings.set_effect_settings", set).unwrap().unwrap();
    assert!(
        answer["keys"][0]["why"].as_str().unwrap().contains("nothing is sent to it"),
        "{answer}"
    );
    assert!(problem(&engine, 4).is_some());
    // Its send taken off by hand.
    let answer = run(&engine, "effect_settings.key_from", json!({ "slot": 4, "from": 2 }))
        .unwrap()
        .unwrap();
    let send = answer["fed_by"][0]["send"].clone();
    let answer = run(&engine, "routing.remove_send", json!({ "id": send }))
        .unwrap()
        .expect("it says so");
    assert_eq!(answer["keys"][0]["slot"], json!(4), "{answer}");
    // And let go: nothing is wrong any more.
    let answer = run(&engine, "effect_settings.release_key", json!({ "slot": 4 })).unwrap().unwrap();
    assert!(answer.get("problem").is_none() && answer["listening"] == json!([]), "{answer}");
    assert_eq!(problem(&engine, 4), None);
}
