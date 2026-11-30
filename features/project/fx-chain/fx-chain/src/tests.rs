extern crate std;
use std::{string::ToString, vec, vec::Vec};

use item::Item;
use track::Track;

use super::{FxAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn s(n: u64) -> SlotId {
    SlotId(n)
}

fn tracks() -> Tracks {
    Tracks::from_tracks([Track::new(t(1), "Vocal"), Track::new(t(2), "Bass")])
}

fn items() -> Items {
    Items::from_items([Item::new(ItemId(5), t(1), "audio", 0.0, 4.0)])
}

fn effect(n: u64, name: &str) -> Slot {
    Slot::new(s(n), EffectId::new(std::format!("clap:fts.{name}")), name)
}

/// The vocal's chain: an EQ (10), a compressor (11) and a reverb (12);
/// the master has a limiter (20).
fn chains() -> FxChains {
    FxChains::from_parts(
        [
            ChainSlots {
                chain: Chain::Track(t(1)),
                slots: vec![effect(10, "eq"), effect(11, "comp"), effect(12, "verb")],
            },
            ChainSlots {
                chain: Chain::Master,
                slots: vec![effect(20, "limiter")],
            },
        ],
        &tracks(),
        &items(),
    )
}

fn apply(action: FxAction) -> Result<FxChains, FxError> {
    chains().apply(&tracks(), &items(), &action)
}

fn order(chains: &FxChains, chain: Chain) -> Vec<u64> {
    chains.slots(chain).iter().map(|slot| slot.id.0).collect()
}

fn slot(chains: &FxChains, n: u64) -> Slot {
    chains.slot(s(n)).expect("there").1.clone()
}

#[test]
fn add_puts_an_effect_at_a_place_or_the_end() {
    let vocal = Chain::Track(t(1));
    let end = apply(AddEffect {
        chain: vocal,
        slot: effect(13, "delay"),
        at: None,
    })
    .unwrap();
    assert_eq!(order(&end, vocal), [10, 11, 12, 13]);
    let first = apply(AddEffect {
        chain: vocal,
        slot: effect(13, "gate"),
        at: Some(0),
    })
    .unwrap();
    assert_eq!(order(&first, vocal), [13, 10, 11, 12]);
    let on_an_item = apply(AddEffect {
        chain: Chain::Item(ItemId(5)),
        slot: effect(13, "pitch"),
        at: None,
    })
    .unwrap();
    assert_eq!(order(&on_an_item, Chain::Item(ItemId(5))), [13]);
}

#[test]
fn add_is_refused_for_a_missing_owner_a_taken_id_no_effect_or_off_the_end() {
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Input(t(9)),
            slot: effect(13, "x"),
            at: None
        }),
        Err(FxError::NoSuchOwner { chain: Chain::Input(t(9)) })
    );
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Item(ItemId(9)),
            slot: effect(13, "x"),
            at: None
        }),
        Err(FxError::NoSuchOwner { chain: Chain::Item(ItemId(9)) })
    );
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Master,
            slot: effect(10, "x"),
            at: None
        }),
        Err(FxError::SlotExists { id: s(10) })
    );
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Master,
            slot: Slot::new(s(13), EffectId::new(""), "x"),
            at: None
        }),
        Err(FxError::NoEffect { id: s(13) })
    );
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Master,
            slot: effect(13, "x"),
            at: Some(2)
        }),
        Err(FxError::OutOfRange { to: 2, count: 1 })
    );
    let too_wet = Slot { wet: 2.0, ..effect(13, "x") };
    assert_eq!(
        apply(AddEffect {
            chain: Chain::Master,
            slot: too_wet,
            at: None
        }),
        Err(FxError::WetOutOfRange { wet: 2.0 })
    );
}

#[test]
fn remove_takes_an_effect_out_and_an_empty_chain_goes() {
    assert_eq!(order(&apply(RemoveEffect { id: s(11) }).unwrap(), Chain::Track(t(1))), [10, 12]);
    let no_master = apply(RemoveEffect { id: s(20) }).unwrap();
    assert_eq!(no_master.chains().len(), 1);
    assert_eq!(apply(RemoveEffect { id: s(99) }), Err(FxError::NoSuchSlot { id: s(99) }));
}

#[test]
fn move_reorders_a_chain_or_moves_to_another() {
    let vocal = Chain::Track(t(1));
    let last = apply(MoveEffect { id: s(10), to: 2, chain: None }).unwrap();
    assert_eq!(order(&last, vocal), [11, 12, 10]);
    let to_bass = apply(MoveEffect {
        id: s(12),
        to: 0,
        chain: Some(Chain::Track(t(2))),
    })
    .unwrap();
    assert_eq!((order(&to_bass, vocal), order(&to_bass, Chain::Track(t(2)))), (vec![10, 11], vec![12]));
}

#[test]
fn move_is_refused_off_the_end_to_a_missing_owner_or_for_a_missing_effect() {
    assert_eq!(apply(MoveEffect { id: s(10), to: 3, chain: None }), Err(FxError::OutOfRange { to: 3, count: 2 }));
    assert_eq!(
        apply(MoveEffect {
            id: s(10),
            to: 0,
            chain: Some(Chain::Track(t(9)))
        }),
        Err(FxError::NoSuchOwner { chain: Chain::Track(t(9)) })
    );
    assert_eq!(apply(MoveEffect { id: s(99), to: 0, chain: None }), Err(FxError::NoSuchSlot { id: s(99) }));
}

#[test]
fn replace_keeps_the_place_and_drops_the_settings() {
    let set = apply(SetParameter {
        id: s(11),
        index: 0,
        value: 0.5,
    })
    .unwrap();
    let replaced = set
        .apply(
            &tracks(),
            &items(),
            &ReplaceEffect {
                id: s(11),
                effect: EffectId::new("vst3:LA2A"),
                name: "LA-2A".to_string(),
                state: Some("AAAA".to_string()),
            },
        )
        .unwrap();
    let la2a = slot(&replaced, 11);
    assert_eq!((la2a.effect.0.as_str(), la2a.name.as_str(), la2a.state.as_deref()), ("vst3:LA2A", "LA-2A", Some("AAAA")));
    assert!(la2a.params.is_empty());
    assert_eq!(order(&replaced, Chain::Track(t(1))), [10, 11, 12]);
    assert_eq!(
        apply(ReplaceEffect {
            id: s(11),
            effect: EffectId::new(""),
            name: std::string::String::new(),
            state: None
        }),
        Err(FxError::NoEffect { id: s(11) })
    );
    assert_eq!(
        apply(ReplaceEffect {
            id: s(99),
            effect: EffectId::new("x"),
            name: std::string::String::new(),
            state: None
        }),
        Err(FxError::NoSuchSlot { id: s(99) })
    );
}

#[test]
fn rename_bypass_offline_and_wet() {
    assert_eq!(
        slot(
            &apply(RenameEffect {
                id: s(10),
                name: "Tone".to_string()
            })
            .unwrap(),
            10
        )
        .name,
        "Tone"
    );
    assert!(!slot(&apply(SetEffectEnabled { id: s(10), enabled: false }).unwrap(), 10).enabled);
    assert!(slot(&apply(SetEffectOffline { id: s(10), offline: true }).unwrap(), 10).offline);
    assert_eq!(slot(&apply(SetEffectWet { id: s(12), wet: 0.25 }).unwrap(), 12).wet, 0.25);
    assert_eq!(apply(SetEffectWet { id: s(12), wet: -0.1 }), Err(FxError::WetOutOfRange { wet: -0.1 }));
    for action in [
        RenameEffect {
            id: s(99),
            name: "x".to_string(),
        },
        SetEffectEnabled { id: s(99), enabled: true },
        SetEffectOffline { id: s(99), offline: true },
        SetEffectWet { id: s(99), wet: 0.5 },
    ] {
        assert_eq!(apply(action.clone()), Err(FxError::NoSuchSlot { id: s(99) }), "{action:?}");
    }
}

#[test]
fn set_parameter_keeps_values_in_index_order() {
    let set = apply(SetParameter {
        id: s(11),
        index: 4,
        value: 0.75,
    })
    .unwrap();
    let set = set
        .apply(
            &tracks(),
            &items(),
            &SetParameter {
                id: s(11),
                index: 1,
                value: 0.25,
            },
        )
        .unwrap();
    let comp = slot(&set, 11);
    let indexes: Vec<u32> = comp.params.iter().map(|param| param.index).collect();
    assert_eq!((indexes, comp.param(4)), (vec![1, 4], Some(0.75)));
    assert_eq!(
        apply(SetParameter {
            id: s(11),
            index: 0,
            value: 1.5
        }),
        Err(FxError::ValueOutOfRange { value: 1.5 })
    );
    assert_eq!(
        apply(SetParameter {
            id: s(99),
            index: 0,
            value: 0.5
        }),
        Err(FxError::NoSuchSlot { id: s(99) })
    );
}

#[test]
fn remove_parameter_lets_go_of_one_value_and_is_refused_for_one_not_set() {
    let set = apply(SetParameter {
        id: s(11),
        index: 4,
        value: 0.75,
    })
    .unwrap();
    let set = set.apply(&tracks(), &items(), &SetParameter { id: s(11), index: 1, value: 0.25 }).unwrap();
    let removed = set.apply(&tracks(), &items(), &RemoveParameter { id: s(11), index: 4 }).unwrap();
    let comp = slot(&removed, 11);
    assert_eq!((comp.param(4), comp.param(1)), (None, Some(0.25)), "only that one");
    assert_eq!(
        removed.apply(&tracks(), &items(), &RemoveParameter { id: s(11), index: 4 }),
        Err(FxError::NoSuchParameter { id: s(11), index: 4 })
    );
    assert_eq!(apply(RemoveParameter { id: s(99), index: 0 }), Err(FxError::NoSuchSlot { id: s(99) }));
}

#[test]
fn set_state_lets_go_of_the_values_set_over_the_old_one() {
    let set = apply(SetParameter {
        id: s(11),
        index: 0,
        value: 0.5,
    })
    .unwrap();
    let loaded = set
        .apply(
            &tracks(),
            &items(),
            &SetEffectState {
                id: s(11),
                state: Some("c3RhdGU=".to_string()),
            },
        )
        .unwrap();
    let comp = slot(&loaded, 11);
    assert_eq!((comp.state.as_deref(), comp.params.len()), (Some("c3RhdGU="), 0));
    assert_eq!(apply(SetEffectState { id: s(99), state: None }), Err(FxError::NoSuchSlot { id: s(99) }));
}

#[test]
fn a_removed_owner_takes_its_chains() {
    let fewer = Tracks::from_tracks([Track::new(t(2), "Bass")]);
    let kept = chains().with_owners(&fewer, &items());
    let owners: Vec<Chain> = kept.chains().iter().map(|chains| chains.chain).collect();
    assert_eq!(owners, [Chain::Master]);
}

#[test]
fn from_parts_drops_and_tidies() {
    let wild = Slot {
        wet: 7.0,
        params: vec![ParamValue { index: 3, value: 2.0 }, ParamValue { index: 1, value: f64::NAN }],
        ..effect(1, "x")
    };
    let chains = FxChains::from_parts(
        [
            ChainSlots {
                chain: Chain::Track(t(9)),
                slots: vec![effect(2, "gone")],
            },
            ChainSlots {
                chain: Chain::Master,
                slots: vec![wild, effect(1, "again"), Slot::new(s(3), EffectId::new(""), "none")],
            },
        ],
        &tracks(),
        &items(),
    );
    let master = chains.slots(Chain::Master);
    assert_eq!(master.len(), 1);
    assert_eq!((master[0].wet, master[0].params.clone()), (1.0, vec![ParamValue { index: 3, value: 1.0 }]));
}

#[test]
fn json_round_trips() {
    let json = serde_json::to_string(&chains()).unwrap();
    assert_eq!(serde_json::from_str::<FxChains>(&json).unwrap(), chains());
    let action: FxAction = serde_json::from_str(r#"{"action": "set_effect_enabled", "id": 7, "enabled": false}"#).unwrap();
    assert_eq!(action, SetEffectEnabled { id: s(7), enabled: false });
    let chain: Chain = serde_json::from_str(r#"{"track": 3}"#).unwrap();
    assert_eq!((chain, serde_json::from_str::<Chain>(r#""master""#).unwrap()), (Chain::Track(t(3)), Chain::Master));
}
