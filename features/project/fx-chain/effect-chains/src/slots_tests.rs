//! Both ways, and each `fx-chain` action as the `signal` action it is: the
//! same edit made on either side leaves the same chain.

extern crate std;

use alloc::{
    string::ToString,
    vec,
    vec::Vec,
};


use fx_chain::{Chain as Owner, ChainSlots, EffectId, FxAction, FxChains, ParamValue, Slot, SlotId};
use item::Items;
use proptest::prelude::*;
use signal::{Block, Chain, LayerSend, Layer, Phase};
use track::{Track, TrackId, Tracks};

use super::slots::*;
use crate::EffectChains;

fn slot(n: u64, effect: &str, name: &str) -> Slot {
    Slot::new(SlotId(n), EffectId::new(effect), name)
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
    assert_eq!((blocks[2].wet, blocks[2].unloaded, blocks[2].kind.processor().to_string().as_str()), (0.5, true, "clap:com.valhalla.supermassive"));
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
    assert_eq!(with(&|c| c.lanes.push(Layer { name: "B".into(), ..Layer::default() })), MappingError::NotFlat { what: "more or fewer than one layer" });
    assert_eq!(with(&|c| c.bypass = true), MappingError::NotFlat { what: "the whole chain bypassed" });
    assert_eq!(with(&|c| c.lanes[0].sends.push(LayerSend::to("x", 0.0))), MappingError::NotFlat { what: "routing" });
    assert_eq!(with(&|c| c.lanes[0].blocks[0].phase = Some(Phase::Tone)), MappingError::NotFlat { what: "a mix phase" });
    assert!(matches!(with(&|c| c.lanes[0].blocks.push(Block::signal("tone.eq", "eq"))), MappingError::NotASlotId { .. }));
    assert!(matches!(with(&|c| c.lanes[0].blocks.push(Block::signal("13", "eq").param("gain", 3.0))), MappingError::NamedValue { .. }));
    assert!(matches!(with(&|c| c.lanes[0].blocks.push(Block::signal("013", "eq"))), MappingError::NotASlotId { .. }));
}

#[test]
fn a_move_into_another_chain_is_two_actions() {
    let action = FxAction::MoveEffect { id: SlotId(10), to: 0, chain: Some(Owner::Master) };
    assert_eq!(chain_action(&action), Err(MappingError::AcrossChains));
}

fn on_vocal(slots: Vec<Slot>) -> FxChains {
    let tracks = Tracks::from_tracks([Track::new(TrackId(1), "Vocal")]);
    FxChains::from_parts([ChainSlots { chain: Owner::Track(TrackId(1)), slots }], &tracks, &Items::default())
}

fn any_action() -> impl Strategy<Value = FxAction> {
    let id = (10u64..14).prop_map(SlotId);
    let unit = (0u32..=4).prop_map(|n| f64::from(n) / 4.0);
    prop_oneof![
        (13u64..15, 0u32..4).prop_map(|(n, at)| FxAction::AddEffect { chain: Owner::Track(TrackId(1)), slot: slot(n, "clap:x.gate", "Gate"), at: Some(at) }),
        id.clone().prop_map(|id| FxAction::RemoveEffect { id }),
        (id.clone(), 0u32..4).prop_map(|(id, to)| FxAction::MoveEffect { id, to, chain: None }),
        id.clone().prop_map(|id| FxAction::ReplaceEffect { id, effect: EffectId::new("vst3:FFFF"), name: "New".into(), state: None }),
        id.clone().prop_map(|id| FxAction::RenameEffect { id, name: "Renamed".into() }),
        (id.clone(), any::<bool>()).prop_map(|(id, enabled)| FxAction::SetEffectEnabled { id, enabled }),
        (id.clone(), any::<bool>()).prop_map(|(id, offline)| FxAction::SetEffectOffline { id, offline }),
        (id.clone(), unit.clone()).prop_map(|(id, wet)| FxAction::SetEffectWet { id, wet }),
        (id.clone(), 0u32..8, unit).prop_map(|(id, index, value)| FxAction::SetParameter { id, index, value }),
        (id.clone(), 0u32..8).prop_map(|(id, index)| FxAction::RemoveParameter { id, index }),
        id.prop_map(|id| FxAction::SetEffectState { id, state: Some("AQID".into()) }),
    ]
}

proptest! {
    /// Each `fx-chain` action and the `signal` action it maps to leave the
    /// same chain, and are refused together.
    #[test]
    fn an_edit_on_either_side_leaves_the_same_chain(actions in prop::collection::vec(any_action(), 0..16)) {
        let tracks = Tracks::from_tracks([Track::new(TrackId(1), "Vocal")]);
        let mut fx = on_vocal(vocal());
        let mut chain = chain_of("Vocal", &vocal()).expect("maps");
        for action in &actions {
            let on_fx = fx.apply(&tracks, &Items::default(), action);
            let on_chain = chain.apply(&chain_action(action).expect("maps"));
            prop_assert_eq!(on_fx.is_ok(), on_chain.is_ok(), "{:?}: {:?} / {:?}", action, on_fx, on_chain);
            if let (Ok(next_fx), Ok(next_chain)) = (on_fx, on_chain) {
                fx = next_fx;
                chain = next_chain;
                let slots = fx.slots(Owner::Track(TrackId(1))).to_vec();
                prop_assert_eq!(chain_of("Vocal", &slots).expect("maps"), chain.clone());
            }
        }
    }
}

/// Any action on any of three owners: track 1, its input, the master.
fn any_project_action() -> impl Strategy<Value = FxAction> {
    let owner = prop_oneof![Just(Owner::Track(TrackId(1))), Just(Owner::Input(TrackId(1))), Just(Owner::Master)];
    prop_oneof![
        (owner.clone(), 10u64..16, 0u32..4).prop_map(|(chain, n, at)| FxAction::AddEffect { chain, slot: slot(n, "clap:x.gate", "Gate"), at: Some(at) }),
        (owner, 10u64..16, 0u32..4).prop_map(|(chain, n, to)| FxAction::MoveEffect { id: SlotId(n), to, chain: Some(chain) }),
        any_action(),
    ]
}

#[test]
fn a_projects_slots_are_its_flat_chains_both_ways() {
    let tracks = Tracks::from_tracks([Track::new(TrackId(1), "Vocal")]);
    let fx = on_vocal(vocal());
    let chains = chains_of(&fx).expect("maps");
    assert_eq!(chains.chain(Owner::Track(TrackId(1))).map(|c| c.name.as_str()), Some("track 1"));
    assert_eq!(fx_chains_of(&chains, &tracks, &Items::default()), Ok(fx));
    assert_eq!(chains_of(&FxChains::default()), Ok(EffectChains::default()));
}

proptest! {
    /// Each `fx-chain` action on a project and the `effect-chains` action
    /// it maps to leave the same effects (both ways), and are refused
    /// together: ids unique across every chain on both sides.
    #[test]
    fn a_projects_edit_on_either_side_leaves_the_same_effects(actions in prop::collection::vec(any_project_action(), 0..24)) {
        let tracks = Tracks::from_tracks([Track::new(TrackId(1), "Vocal")]);
        let items = Items::default();
        let there = |_| true;
        let mut fx = on_vocal(vocal());
        let mut chains = chains_of(&fx).expect("maps");
        for action in &actions {
            let on_fx = fx.apply(&tracks, &items, action);
            let on_chains = effects_change(&fx, action).map_err(|_| ()).and_then(|mapped| match mapped {
                Mapped::Edit(edit) => chains.apply(&edit, there).map_err(|_| ()),
                Mapped::Move(moved) => chains.move_block(&moved, there).map_err(|_| ()),
            });
            prop_assert_eq!(on_fx.is_ok(), on_chains.is_ok(), "{:?}: {:?} / {:?}", action, on_fx, on_chains);
            if let (Ok(next_fx), Ok(next_chains)) = (on_fx, on_chains) {
                fx = next_fx;
                chains = next_chains;
                prop_assert_eq!(chains_of(&fx).expect("maps"), chains.clone());
                prop_assert_eq!(fx_chains_of(&chains, &tracks, &items).expect("flat"), fx.clone());
            }
        }
    }
}

