//! A delay saved before it opened synced keeps its times, in every form a
//! block is saved in here; one made now opens on the song's eighth.

use alloc::vec;
use alloc::vec::Vec;

use crate::*;

const OLD: [(&str, f64); 3] = [("time_sync", 0.0), ("div_l", 10.0), ("div_r", 10.0)];
const NEW: [(&str, f64); 3] = [("time_sync", 1.0), ("div_l", 9.0), ("div_r", 9.0)];
const OLD_NUMBERED: [(&str, f64); 3] = [("3", 0.0), ("4", 0.5), ("5", 0.5)];
const NEW_NUMBERED: [(&str, f64); 3] = [("3", 1.0), ("4", 0.45), ("5", 0.45)];

#[track_caller]
fn times(block: &Block, want: [(&str, f64); 3]) {
    let has: Vec<(&str, f64)> = want.iter().map(|(key, _)| (*key, block.params.get(*key).copied().unwrap_or(f64::NAN))).collect();
    assert_eq!(has, want, "{:?}", block.params);
}

fn read(json: &str) -> Block {
    serde_json::from_str(json).expect("a block")
}

#[test]
fn the_new_values_are_the_delay_contracts() {
    let named = Block::signal("dly", "delay");
    let mut named = named;
    named.state_delay_times(Since::Now);
    let mut numbered = Block::signal("7", "delay");
    numbered.state_delay_times(Since::Now);
    assert_eq!((named.params.len(), numbered.params.len()), (3, 3));
    for (at, p) in delay::parameters().iter().enumerate() {
        let ::parameters::ParameterId::Name(id) = &p.id else { panic!("named") };
        if let Some(value) = named.params.get(id) {
            assert_eq!(*value, p.default, "{id}");
            assert_eq!(numbered.params[&alloc::format!("{at}")], p.normalize(p.default).get(), "{id} by number");
        }
    }
}

#[test]
fn an_old_block_that_leaves_its_times_out_keeps_them() {
    times(&read(r#"{"id": "dly", "kind": {"signal": "delay"}, "params": {"time_l": 420.0}}"#), OLD);
    times(&read(r#"{"id": "7", "kind": {"signal": "delay"}, "params": {"1": 0.4}}"#), OLD_NUMBERED);
    times(&read(r#"{"id": "7", "kind": {"signal": "delay"}}"#), OLD_NUMBERED);
    times(&read(r#"{"id": "dly", "kind": {"signal": "delay"}}"#), OLD);
    // Synced with its note left out: a dotted eighth, as it played.
    times(&read(r#"{"id": "dly", "kind": {"signal": "delay"}, "params": {"time_sync": 1.0}}"#), [("time_sync", 1.0), ("div_l", 10.0), ("div_r", 10.0)]);
}

#[test]
fn what_a_block_says_is_never_changed_and_no_other_block_is_touched() {
    let said = [("time_sync", 1.0), ("div_l", 6.0), ("div_r", 12.0)];
    times(&read(r#"{"id": "d", "kind": {"signal": "delay"}, "params": {"time_sync": 1.0, "div_l": 6.0, "div_r": 12.0}}"#), said);
    for other in [
        r#"{"id": "7", "kind": {"signal": "reverb"}}"#,
        r#"{"id": "7", "kind": {"plugin": {"format": "clap", "id": "delay", "name": "delay"}}}"#,
        // The rig's own delay, with its one time.
        r#"{"id": "d", "kind": {"signal": "delay"}, "params": {"time": 300.0}}"#,
        r#"{"id": "d", "kind": {"signal": "delay"}, "algorithm": "tape"}"#,
    ] {
        let block = read(other);
        assert!(!block.params.contains_key("time_sync") && !block.params.contains_key("3"), "{other}");
    }
}

#[test]
fn an_old_instance_and_an_old_preset_keep_their_times() {
    let state: SignalState = serde_json::from_str(
        r#"{"version": 1, "preset": {"name": "Rig", "lanes": [{"name": "Main", "blocks": [
            {"id": "dly", "kind": {"signal": "delay"}, "params": {"time_l": 420.0}, "bypass": false}]}]}}"#,
    )
    .expect("an old state");
    times(&state.chain.lanes[0].blocks[0], OLD);
    let preset: BlockPreset =
        serde_json::from_str(r#"{"id": "p", "name": "Slap", "block": {"id": "dly", "kind": {"signal": "delay"}, "params": {"time_l": 110.0}}}"#).expect("a preset");
    times(&preset.block, OLD);
}

#[test]
fn a_saved_delay_always_says_its_times() {
    let written = serde_json::to_value(Block::signal("dly", "delay").param("mix", 0.5)).expect("writes");
    assert_eq!(written["params"]["time_sync"], 1.0);
    assert_eq!(written["params"]["div_l"], 9.0);
    // So it reads back as it was, not as an old one.
    times(&serde_json::from_value(written).expect("reads"), NEW);
}

#[test]
fn a_new_delay_opens_on_the_songs_eighth_however_it_is_added() {
    let chain = Chain::serial("Vocal", vec![]);
    let add = ChainAction::AddBlock { layer: MAIN.into(), block: Block::signal("7", "delay"), at: None };
    times(&chain.apply(&add).expect("added").lanes[0].blocks[0], NEW_NUMBERED);
    // As an agent sends it: the block's JSON is new, not saved.
    let add: ChainAction =
        serde_json::from_str(r#"{"action": "add_block", "layer": "Main", "block": {"id": "echo", "kind": {"signal": "delay"}, "params": {"mix": 0.2}}}"#).expect("reads");
    let added = chain.apply(&add).expect("added");
    times(&added.lanes[0].blocks[0], NEW);
    let mut other = chain.apply(&ChainAction::AddBlock { layer: MAIN.into(), block: Block::signal("7", "eq"), at: None }).expect("added");
    other = other
        .apply(&ChainAction::ReplaceBlock { layer: MAIN.into(), block: "7".into(), kind: BlockKind::Signal("delay".into()), name: "".into(), state: None })
        .expect("replaced");
    times(&other.lanes[0].blocks[0], NEW_NUMBERED);
    // Let go of, the value is today's default, and still said.
    let reset = added
        .apply(&ChainAction::SetBlockParameter { layer: MAIN.into(), block: "echo".into(), parameter: "time_sync".into(), value: 0.0 })
        .and_then(|c| c.apply(&ChainAction::ResetBlockParameter { layer: MAIN.into(), block: "echo".into(), parameter: "time_sync".into() }))
        .expect("reset");
    times(&reset.lanes[0].blocks[0], NEW);
}

#[test]
fn a_blocks_schema_is_still_block() {
    let schema = serde_json::to_value(schemars::schema_for!(Block)).expect("a schema");
    assert_eq!(schema["title"], "Block");
    assert_eq!(schema["properties"]["params"]["type"], "object");
    let action = serde_json::to_string(&schemars::schema_for!(ChainAction)).expect("a schema");
    assert!(action.contains("#/$defs/Block\""), "an added block is described as one");
}
