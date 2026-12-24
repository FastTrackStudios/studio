//! Both ways, and each old slot action as the `signal` action it is, on
//! fixtures written in the old forms.

extern crate std;

use alloc::{string::ToString, vec, vec::Vec};

use signal::{Block, Chain, Layer, LayerSend, Phase};
use track::TrackId;

use super::slots::*;
use crate::old::{ChainSlots, EffectId, FxAction, Slot};
use crate::{BlockId, EffectChains, Owner, ParamValue};

fn slot(n: u64, effect: &str, name: &str) -> Slot {
    Slot::new(BlockId(n), EffectId::new(effect), name)
}

/// A vocal's effects: a built-in EQ with a value set, a bypassed hosted
/// compressor with state, a half-wet unloaded reverb.
fn vocal() -> Vec<Slot> {
    let mut eq = slot(10, "fts:eq", "EQ");
    eq.params = vec![ParamValue { index: 2, value: 0.125 }, ParamValue { index: 7, value: 0.9 }];
    let mut comp = slot(11, "vst3:ABCDEF", "Comp");
    comp.enabled = false;
    comp.state = Some("AAEC".into());
    let mut verb = slot(12, "clap:com.valhalla.supermassive", "Supermassive");
    verb.wet = 0.5;
    verb.offline = true;
    vec![eq, comp, verb]
}

#[test]
fn slots_become_a_chain_of_one_layer_and_come_back_the_same() {
    let chain = chain_of("Vocal", &vocal()).expect("maps");
    assert_eq!(chain.lanes.len(), 1);
    let blocks = &chain.lanes[0].blocks;
    assert_eq!(blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["10", "11", "12"]);
    assert_eq!(blocks[0].kind, signal::BlockKind::Signal("eq".into()));
    assert_eq!(blocks[0].params["7"], 0.9);
    assert_eq!((blocks[1].bypass, blocks[1].state.as_deref()), (true, Some("AAEC")));
    assert_eq!(
        (blocks[2].wet, blocks[2].unloaded, blocks[2].kind.processor().to_string().as_str()),
        (0.5, true, "clap:com.valhalla.supermassive")
    );
    assert_eq!(chain.check(), Ok(()));
    assert_eq!(slots_of(&chain).expect("flat"), vocal());
}

#[test]
fn a_flat_chain_becomes_slots_and_comes_back_the_same() {
    let chain = chain_of("Vocal", &vocal()).expect("maps");
    assert_eq!(chain_of("Vocal", &slots_of(&chain).expect("flat")).expect("maps"), chain);
}

#[test]
fn a_slot_whose_effect_id_isnt_one_is_refused() {
    assert!(matches!(block_of(&slot(1, "ReaEQ", "x")), Err(MappingError::NotAnEffectId { .. })));
}

#[test]
fn what_a_slot_cant_hold_is_refused_by_name() {
    let flat = chain_of("V", &vocal()).expect("maps");
    let with = |edit: &dyn Fn(&mut Chain)| {
        let mut chain = flat.clone();
        edit(&mut chain);
        slots_of(&chain).expect_err("refused")
    };
    assert_eq!(
        with(&|c| c.lanes.push(Layer {
            name: "B".into(),
            ..Layer::default()
        })),
        MappingError::NotFlat {
            what: "more or fewer than one layer"
        }
    );
    assert_eq!(
        with(&|c| c.bypass = true),
        MappingError::NotFlat {
            what: "the whole chain bypassed"
        }
    );
    assert_eq!(
        with(&|c| c.lanes[0].sends.push(LayerSend::to("x", 0.0))),
        MappingError::NotFlat { what: "routing" }
    );
    assert_eq!(
        with(&|c| c.lanes[0].blocks[0].phase = Some(Phase::Tone)),
        MappingError::NotFlat { what: "a mix phase" }
    );
    assert!(matches!(
        with(&|c| c.lanes[0].blocks.push(Block::signal("tone.eq", "eq"))),
        MappingError::NotASlotId { .. }
    ));
    assert!(matches!(
        with(&|c| c.lanes[0].blocks.push(Block::signal("13", "eq").param("gain", 3.0))),
        MappingError::NamedValue { .. }
    ));
    assert!(matches!(
        with(&|c| c.lanes[0].blocks.push(Block::signal("013", "eq"))),
        MappingError::NotASlotId { .. }
    ));
}

#[test]
fn a_move_into_another_chain_is_two_actions() {
    let action = FxAction::MoveEffect {
        id: BlockId(10),
        to: 0,
        chain: Some(Owner::Master),
    };
    assert_eq!(chain_action(&action), Err(MappingError::AcrossChains));
}

/// The vocal's slots on track 1, as a project's chains.
fn on_vocal() -> EffectChains {
    chains_of(
        &[ChainSlots {
            chain: Owner::Track(TrackId(1)),
            slots: vocal(),
        }],
        |_| true,
    )
}

#[test]
fn a_slot_list_in_its_stored_json_reads_as_the_projects_chains() {
    // As a project description kept them: `"fx": [{"chain": {"track": 1}, "slots": [...]}]`.
    let stored = r#"[{"chain": {"track": 1}, "slots": [
        {"id": 10, "effect": "fts:eq", "name": "EQ", "params": [{"index": 2, "value": 0.125}, {"index": 7, "value": 0.9}]},
        {"id": 11, "effect": "vst3:ABCDEF", "name": "Comp", "enabled": false, "state": "AAEC"},
        {"id": 12, "effect": "clap:com.valhalla.supermassive", "name": "Supermassive", "wet": 0.5, "offline": true}
    ]}, {"chain": "master", "slots": [{"id": 13, "effect": "ReaEQ"}]}]"#;
    let fx: Vec<ChainSlots> = serde_json::from_str(stored).expect("the old form reads");
    let chains = chains_of(&fx, |_| true);
    assert_eq!(chains, on_vocal(), "the master's slot isn't an effect id: left out, the rest kept");
    assert_eq!(chains.chain(Owner::Track(TrackId(1))).map(|c| c.name.as_str()), Some("track 1"));
    assert_eq!(
        flat_view(&chains).slots(Owner::Track(TrackId(1))),
        vocal().as_slice(),
        "and seen as slots again"
    );
    assert_eq!(
        flat_view(&chains).slot(BlockId(11)).map(|(owner, slot)| (owner, slot.enabled)),
        Some((Owner::Track(TrackId(1)), false))
    );
}

/// `history`, a saved history's slot actions in their JSON, replayed on `chains`.
fn replay(mut chains: EffectChains, history: &str) -> EffectChains {
    for line in history.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let action: FxAction = serde_json::from_str(line).unwrap_or_else(|why| panic!("{line}: {why}"));
        chains = match effects_change(&chains, &action).unwrap_or_else(|why| panic!("{line}: {why}")) {
            Mapped::Edit(edit) => chains.apply(&edit, |_| true),
            Mapped::Move(moved) => chains.move_block(&moved, |_| true),
        }
        .unwrap_or_else(|why| panic!("{line}: {why:?}"));
    }
    chains
}

#[test]
fn every_old_slot_action_in_a_saved_history_replays_as_its_chain_action() {
    let history = r#"
        {"action": "add_effect", "chain": {"track": 1}, "slot": {"id": 14, "effect": "clap:x.gate", "name": "Gate"}, "at": 0}
        {"action": "move_effect", "id": 12, "to": 1}
        {"action": "replace_effect", "id": 11, "effect": "vst3:FFFF", "name": "New"}
        {"action": "rename_effect", "id": 10, "name": "Tone"}
        {"action": "set_effect_enabled", "id": 14, "enabled": false}
        {"action": "set_effect_offline", "id": 12, "offline": false}
        {"action": "set_effect_wet", "id": 10, "wet": 0.25}
        {"action": "set_parameter", "id": 10, "index": 3, "value": 0.5}
        {"action": "remove_parameter", "id": 10, "index": 2}
        {"action": "set_effect_state", "id": 14, "state": "AQID"}
        {"action": "move_effect", "id": 11, "to": 0, "chain": "master"}
        {"action": "remove_effect", "id": 14}
    "#;
    let after = replay(on_vocal(), history);
    let vocal = flat_view(&after).slots(Owner::Track(TrackId(1))).to_vec();
    let master = flat_view(&after).slots(Owner::Master).to_vec();
    let ids = |slots: &[Slot]| slots.iter().map(|s| s.id.0).collect::<Vec<_>>();
    assert_eq!((ids(&vocal), ids(&master)), (vec![12, 10], vec![11]));
    let (verb, eq) = (&vocal[0], &vocal[1]);
    assert_eq!((verb.offline, verb.wet), (false, 0.5));
    assert_eq!(
        (eq.name.as_str(), eq.wet, eq.params.clone()),
        (
            "Tone",
            0.25,
            vec![ParamValue { index: 3, value: 0.5 }, ParamValue { index: 7, value: 0.9 }]
        )
    );
    assert_eq!(
        (master[0].effect.0.as_str(), master[0].name.as_str(), master[0].state.as_deref()),
        ("vst3:FFFF", "New", None)
    );
}

#[test]
fn an_old_action_on_a_block_no_chain_holds_is_refused_by_name() {
    let action = FxAction::SetEffectWet { id: BlockId(99), wet: 0.5 };
    assert_eq!(
        effects_change(&on_vocal(), &action),
        Err(MappingError::NoSuchBlock { block: "99".into() })
    );
}

#[test]
fn an_owner_is_written_as_fx_chains_chain_was() {
    use item::ItemId;
    let written: Vec<std::string::String> = [
        Owner::Track(TrackId(1)),
        Owner::Input(TrackId(2)),
        Owner::Item(ItemId(10)),
        Owner::Master,
        Owner::Monitoring,
    ]
    .iter()
    .map(|owner| serde_json::to_string(owner).unwrap())
    .collect();
    assert_eq!(
        written,
        [
            r#"{"track":1}"#,
            r#"{"input":2}"#,
            r#"{"item":10}"#,
            r#""master""#,
            r#""monitoring""#
        ]
    );
    for text in &written {
        let back: Owner = serde_json::from_str(text).unwrap();
        assert_eq!(&serde_json::to_string(&back).unwrap(), text);
    }
    assert!(
        Owner::Track(TrackId(9)) < Owner::Input(TrackId(1)) && Owner::Master < Owner::Monitoring,
        "tracks, inputs, items, master, monitoring"
    );
}

#[test]
fn an_old_delays_slot_that_leaves_its_times_out_keeps_them() {
    // Its number of milliseconds, sync off and a dotted eighth waiting,
    // as the build that wrote it had them.
    let mut old = slot(20, "fts:delay", "Echo");
    old.params = vec![ParamValue { index: 1, value: 0.4 }];
    let block = block_of(&old).expect("maps");
    assert_eq!(
        (block.params["1"], block.params["3"], block.params["4"], block.params["5"]),
        (0.4, 0.0, 0.5, 0.5)
    );
    // And written as a slot again it says so.
    let again = slot_of(&block).expect("a slot");
    assert!(again.params.contains(&ParamValue { index: 3, value: 0.0 }), "{:?}", again.params);
    assert_eq!(block_of(&again).expect("maps"), block);
    // An add in a saved history is that slot too; one made now is synced.
    let replayed = chain_action(&FxAction::AddEffect {
        chain: Owner::Master,
        slot: old,
        at: None,
    })
    .expect("maps");
    assert!(matches!(replayed, signal::ChainAction::AddBlock { block, .. } if block.params["3"] == 0.0));
    let new = slot_of(&Block::signal("21", "delay")).expect("a slot");
    assert!(new.params.contains(&ParamValue { index: 3, value: 1.0 }), "{:?}", new.params);
}
