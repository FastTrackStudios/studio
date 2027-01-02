//! Our own effects asked what they can be set to, and set by name in the
//! units their windows show, as an agent does over MCP and the command line.

use actions::{Action, Refusal, Request};
use project::Project as _;
use serde_json::{Value, json};
use signal::Block;

use super::studio_parts;
use crate::{Config, Engine, Output};

/// An offline engine: one track with an EQ (block 1), a compressor (2) and
/// a bare gain (3).
pub(super) fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    run(&engine, "track.add_track", json!({ "track": { "id": 1, "name": "Guitar" } })).unwrap();
    for (id, kind) in [("1", "eq"), ("2", "comp"), ("3", "gain")] {
        run(
            &engine,
            "effects.add_block",
            json!({ "owner": { "track": 1 }, "layer": "Main", "block": Block::signal(id, kind) }),
        )
        .unwrap();
    }
    engine
}

pub(super) fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value).expect("an object");
    engine.run_from_outside(Request {
        by: session::Author::LOCAL,
        action: Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}")),
    })
}

fn listed(engine: &Engine, slot: u64, more: Value) -> Vec<Value> {
    let mut ask = json!({ "slot": slot });
    for (key, value) in more.as_object().unwrap() {
        ask[key] = value.clone();
    }
    let listed = run(engine, "plugin_query.list_effect_parameters", ask).unwrap().unwrap();
    listed.as_array().unwrap().clone()
}

/// The setting `id` of the effect in `slot`, and no other: a filter finds
/// `freq_1` for `q_1` too.
fn setting(engine: &Engine, slot: u64, id: &str) -> Value {
    let all = listed(engine, slot, json!({ "filter": id }));
    all.into_iter()
        .find(|one| one["id"] == id)
        .unwrap_or_else(|| panic!("{id} isn't listed"))
}

fn held(engine: &Engine, block: u64, key: &str) -> Option<f64> {
    let state = engine.project.state();
    let (_, _, block) = state.effects.block(block).unwrap();
    block.params.get(key).copied()
}

#[test]
fn a_setting_says_its_range_its_unit_its_default_and_what_it_does() {
    let engine = engine();
    let q = setting(&engine, 1, "q_1");
    assert_eq!((&q["id"], &q["value"]), (&json!("q_1"), &json!("0.71")));
    assert_eq!((&q["lowest"], &q["highest"]), (&json!(0.025), &json!(40.0)));
    assert!((q["default"].as_f64().unwrap() - 0.5_f64.sqrt()).abs() < 1e-6, "{q}");
    assert!(
        (q["held"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "what set_block_parameter takes: {q}"
    );
    assert!(q["about"].as_str().unwrap().contains("narrower"), "{q}");
    let gain = listed(&engine, 3, json!({}));
    assert_eq!((&gain[0]["id"], &gain[0]["unit"]), (&json!("gain"), &json!("dB")), "{gain:?}");
}

#[test]
fn choices_by_name_and_numbers_as_shown_are_one_undo_step() {
    let engine = engine();
    let before = engine.project.state();
    let answer = run(
        &engine,
        "effect_settings.set_effect_settings",
        json!({ "slot": 1, "settings": { "on_1": true, "type_1": "high shelf", "gain_1": -3, "q_1": 0.5, "freq_1": "1.2 kHz" } }),
    )
    .unwrap()
    .unwrap();
    assert!((held(&engine, 1, "q_1").unwrap() - 0.5 * std::f64::consts::SQRT_2).abs() < 1e-12);
    assert_eq!(held(&engine, 1, "gain_1"), Some(-3.0));
    assert_eq!(held(&engine, 1, "freq_1"), Some(1200.0));
    let set = answer["set"].as_array().unwrap();
    let kind = set.iter().find(|one| one["id"] == "type_1").unwrap();
    assert_eq!(kind["now"], "High Shelf", "{answer}");
    assert_eq!(held(&engine, 1, "type_1"), kind["held"].as_f64());
    // By its number, the same.
    run(
        &engine,
        "effect_settings.set_effect_settings",
        json!({ "slot": 1, "settings": { "type_1": kind["held"] } }),
    )
    .unwrap();
    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(
        engine.project.state().effects,
        before.effects,
        "one step, and setting it again was none"
    );
}

#[test]
fn what_was_set_is_listed_alone() {
    let engine = engine();
    assert_eq!(listed(&engine, 1, json!({ "changed": true })), Vec::<Value>::new());
    assert!(listed(&engine, 1, json!({})).len() > 400);
    let settings = json!({ "on_3": true, "gain_3": 4.5 });
    run(
        &engine,
        "effect_settings.set_effect_settings",
        json!({ "slot": 1, "settings": settings }),
    )
    .unwrap();
    let changed = listed(&engine, 1, json!({ "changed": true }));
    let ids: Vec<&str> = changed.iter().filter_map(|one| one["id"].as_str()).collect();
    assert_eq!(ids, ["on_3", "gain_3"]);
}

#[test]
fn one_wrong_setting_and_nothing_changes() {
    let engine = engine();
    let before = engine.project.state();
    for (settings, says) in [
        (json!({ "gain_1": 3, "q_1": 90 }), "q_1 goes from 0.03 to 40.00, not 90"),
        (json!({ "type_1": "shelf" }), "type_1 isn't shelf: it is one of Bell"),
        (json!({ "treble": 3 }), "has no setting treble"),
    ] {
        let why = run(
            &engine,
            "effect_settings.set_effect_settings",
            json!({ "slot": 1, "settings": settings }),
        )
        .unwrap_err();
        assert!(matches!(why, Refusal::EffectSettings(_)) && why.to_string().contains(says), "{why}");
    }
    let nowhere = run(
        &engine,
        "effect_settings.set_effect_settings",
        json!({ "slot": 99, "settings": { "q_1": 1 } }),
    );
    assert!(nowhere.unwrap_err().to_string().contains("slot 99"));
    assert_eq!(engine.project.state(), before);
}

#[test]
fn an_effect_that_isnt_in_the_song_is_described() {
    let engine = engine();
    let described = |effect: &str| {
        run(&engine, "plugin_query.describe_effect", json!({ "effect": effect }))
            .unwrap()
            .unwrap()
    };
    let eq = described("eq");
    let settings = eq["settings"].as_array().unwrap();
    assert!(settings.len() < 120, "24 bands said once: {}", settings.len());
    let kind = settings.iter().find(|one| one["id"] == "type_#").unwrap();
    assert_eq!(kind["numbered"], json!(["1", "24"]));
    assert!(kind["choices"].as_array().unwrap().contains(&json!("Low Shelf")), "{kind}");
    let kinds = run(&engine, "plugin_query.list_effect_kinds", json!({})).unwrap().unwrap();
    let kinds: Vec<&str> = kinds.as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for kind in ["fts:eq", "fts:comp", "fts:gain", "fts:cab", "fts:arpeggiator"] {
        assert!(kinds.contains(&kind), "{kind}: {kinds:?}");
    }
    for kind in kinds {
        let all = described(kind);
        for one in all["settings"].as_array().unwrap() {
            assert!(!one["about"].as_str().unwrap().is_empty(), "{kind}: {one}");
        }
    }
    let why = run(&engine, "plugin_query.describe_effect", json!({ "effect": "compressor" })).unwrap_err();
    assert!(why.to_string().contains("list_effect_kinds"), "{why}");
}

/// A song from before this holds the numbers it held, and plays from them:
/// only what's said of them changed.
#[test]
fn a_saved_q_is_held_as_it_was_and_reads_true() {
    let engine = engine();
    let old = json!({ "owner": { "track": 1 }, "layer": "Main", "block": "1", "parameter": "q_2", "value": std::f64::consts::SQRT_2 });
    run(&engine, "effects.set_block_parameter", old).unwrap();
    assert_eq!(held(&engine, 1, "q_2"), Some(std::f64::consts::SQRT_2));
    let q = setting(&engine, 1, "q_2");
    assert_eq!((&q["value"], &q["shown"]), (&json!("1.00"), &json!(1.0)));
}
