extern crate std;

use alloc::{string::ToString, vec};

use signal::{BlockKind, ChainAction as C, Layer, MAIN};
use track::TrackId;

use super::*;

fn eq(id: &str) -> Block {
    Block::new(id, BlockKind::Signal("eq".into()))
}

fn add(owner: Owner, id: &str) -> EffectsAction {
    EffectsAction {
        owner,
        action: C::AddBlock {
            layer: MAIN.into(),
            block: eq(id),
            at: None,
        },
    }
}

const T1: Owner = Owner::Track(TrackId(1));
const T2: Owner = Owner::Track(TrackId(2));

fn there(owner: Owner) -> bool {
    owner != Owner::Track(TrackId(9))
}

/// Track 1 with blocks 1 and 2; the master with block 3.
fn chains() -> EffectChains {
    [add(T1, "1"), add(T1, "2"), add(Owner::Master, "3")]
        .iter()
        .fold(EffectChains::default(), |chains, action| chains.apply(action, there).unwrap())
}

#[test]
fn a_block_is_added_to_its_owners_chain_which_is_made_on_first_use() {
    let chains = chains();
    assert_eq!(chains.chains().len(), 2);
    let track = chains.chain(T1).unwrap();
    assert_eq!(track.name, "track 1");
    let ids: vec::Vec<&str> = track.lanes[0].blocks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
    assert_eq!(chains.block(3).map(|(owner, layer, _)| (owner, layer)), Some((Owner::Master, MAIN)));
}

#[test]
fn every_chain_action_runs_on_its_owners_chain() {
    let bypassed = chains()
        .apply(
            &EffectsAction {
                owner: T1,
                action: C::BypassBlock {
                    layer: MAIN.into(),
                    block: "2".into(),
                    bypass: true,
                },
            },
            there,
        )
        .unwrap();
    assert!(bypassed.block(2).unwrap().2.bypass);
    let layered = bypassed
        .apply(
            &EffectsAction {
                owner: T1,
                action: C::AddLayer {
                    layer: Layer {
                        name: "Parallel".into(),
                        ..Layer::default()
                    },
                    at: None,
                },
            },
            there,
        )
        .unwrap();
    assert_eq!(layered.chain(T1).unwrap().lanes.len(), 2, "a chain holds what a slot list can't");
}

#[test]
fn ids_are_numbers_unique_across_the_project_and_the_owner_must_be_there() {
    assert_eq!(
        chains().apply(&add(T2, "3"), there),
        Err(EffectsError::BlockExists { block: "3".into() })
    );
    assert_eq!(
        chains().apply(&add(T2, "eq"), there),
        Err(EffectsError::NotABlockNumber { block: "eq".into() })
    );
    assert_eq!(
        chains().apply(&add(T2, "07"), there),
        Err(EffectsError::NotABlockNumber { block: "07".into() })
    );
    let gone = Owner::Track(TrackId(9));
    assert_eq!(
        chains().apply(&add(gone, "4"), there),
        Err(EffectsError::NoSuchOwner { owner: gone })
    );
    assert!(matches!(
        chains().apply(
            &EffectsAction {
                owner: T1,
                action: C::RemoveBlock {
                    layer: MAIN.into(),
                    block: "9".into()
                }
            },
            there
        ),
        Err(EffectsError::Signal(SignalError::NoSuchBlock { .. }))
    ));
}

#[test]
fn a_chain_emptied_is_no_chain() {
    let emptied = [("1", T1), ("2", T1)].iter().fold(chains(), |chains, (block, owner)| {
        let remove = EffectsAction {
            owner: *owner,
            action: C::RemoveBlock {
                layer: MAIN.into(),
                block: block.to_string(),
            },
        };
        chains.apply(&remove, there).unwrap()
    });
    assert_eq!(emptied.chain(T1), None);
    assert_eq!(emptied.chains().len(), 1);
}

#[test]
fn from_parts_keeps_what_the_actions_would() {
    let owned = |owner, ids: &[&str]| OwnedChain {
        owner,
        chain: Chain::serial(owner_name(owner), ids.iter().map(|id| eq(id)).collect()),
    };
    let kept = EffectChains::from_parts(
        [
            owned(T1, &["1", "2"]),
            owned(T1, &["5"]),
            owned(T2, &["2"]),
            owned(Owner::Master, &["x"]),
            owned(Owner::Track(TrackId(9)), &["6"]),
            owned(Owner::Monitoring, &[]),
            owned(Owner::Input(TrackId(1)), &["7", "7"]),
            owned(Owner::Item(item::ItemId(4)), &["8"]),
        ],
        there,
    );
    let owners: vec::Vec<Owner> = kept.chains().iter().map(|owned| owned.owner).collect();
    assert_eq!(
        owners,
        [T1, Owner::Item(item::ItemId(4))],
        "a second chain for an owner, a taken id, a name, an owner not there, an empty chain, a repeat: left out"
    );
    assert_eq!(EffectChains::from_parts(chains().chains().to_vec(), there), chains());
}

/// One person takes an effect out while another puts it on a macro: the
/// document then has a knob that moves nothing there. The knob goes, and
/// what it still moves stays; the chain's other effects stay either way.
#[test]
fn a_macro_on_a_block_that_is_gone_doesnt_take_the_chain_with_it() {
    let knob = |name: &str, blocks: &[&str]| Macro {
        name: name.into(),
        targets: blocks
            .iter()
            .map(|block| signal::MacroTarget {
                lane: MAIN.into(),
                block: (*block).into(),
                param: "gain".into(),
                mode: signal::MacroMode::default(),
                min: 0.0,
                max: 1.0,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut chain = Chain::serial(owner_name(T1), vec![eq("1"), eq("2")]);
    chain.macros = vec![knob("Gone", &["9"]), knob("Half", &["1", "9"]), knob("Empty", &[])];
    let kept = EffectChains::from_parts([OwnedChain { owner: T1, chain }], there);
    let chain = kept.chain(T1).expect("the chain is still there");
    let ids: vec::Vec<&str> = chain.lanes[0].blocks.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["1", "2"]);
    assert_eq!(chain.macros, [knob("Half", &["1"]), knob("Empty", &[])]);
}

/// One person takes a module apart while another puts an effect in it.
#[test]
fn a_block_in_a_module_that_is_gone_doesnt_take_the_chain_with_it() {
    let mut chain = Chain::serial(owner_name(T1), vec![eq("1"), eq("2")]);
    chain.lanes[0].modules = vec![signal::Module {
        id: "drive".into(),
        name: "Drive".into(),
        bypass: false,
    }];
    chain.lanes[0].blocks[0].module = Some("drive".into());
    chain.lanes[0].blocks[1].module = Some("gone".into());
    let kept = EffectChains::from_parts([OwnedChain { owner: T1, chain }], there);
    let layer = &kept.chain(T1).expect("the chain is still there").lanes[0];
    let modules: vec::Vec<Option<&str>> = layer.blocks.iter().map(|block| block.module.as_deref()).collect();
    assert_eq!(modules, [Some("drive"), None]);
}

#[test]
fn an_action_reads_as_written() {
    let json = serde_json::to_value(add(T1, "4")).unwrap();
    assert_eq!(json["owner"], serde_json::json!({"track": 1}));
    assert_eq!(serde_json::from_value::<EffectsAction>(json).unwrap(), add(T1, "4"));
    assert!(action_schema().as_object().is_some());
}

#[test]
fn the_chains_are_read_by_owner_block_and_analysis() {
    let chains = chains();
    let read = |query: EffectsQuery| query.answer(&chains);
    assert!(matches!(read(EffectsQuery::GetChain { owner: T1 }), Ok(EffectsAnswer::Chain { chain }) if chain.lanes[0].blocks.len() == 2));
    assert_eq!(
        read(EffectsQuery::GetChain { owner: T2 }),
        Err(EffectsError::NoSuchChain { owner: T2 })
    );
    let block = |id: &str| EffectsQuery::GetBlock {
        owner: T1,
        layer: MAIN.into(),
        block: id.into(),
    };
    assert_eq!(
        read(block("2")),
        Ok(EffectsAnswer::Block {
            block: eq("2"),
            bands: Vec::new()
        })
    );
    assert!(matches!(
        read(block("9")),
        Err(EffectsError::Signal(SignalError::NoSuchBlock { .. }))
    ));
    assert_eq!(
        read(EffectsQuery::GetBlockAnalysis {
            owner: T1,
            layer: MAIN.into(),
            block: "1".into()
        }),
        Ok(EffectsAnswer::Analysis { analysis: None })
    );
    assert!(matches!(read(EffectsQuery::ListChains), Ok(EffectsAnswer::Chains { chains }) if chains.len() == 2));
}

#[test]
fn an_offline_block_is_analysed_and_its_result_lands_in_the_chain() {
    use signal::offline::{Analysis, Range, State};
    let leveler = Block::new("5", BlockKind::Signal("level".into()));
    let chains = chains()
        .apply(
            &EffectsAction {
                owner: T1,
                action: C::AddBlock {
                    layer: MAIN.into(),
                    block: leveler,
                    at: None,
                },
            },
            there,
        )
        .unwrap();
    let ask = |block: &str, range| AnalysisRequest::AnalyzeBlock {
        owner: T1,
        layer: MAIN.into(),
        block: block.into(),
        range,
        settings: [("consistency".into(), 80.0)].into(),
    };
    assert_eq!(ask("5", Some(Range { from: 0.0, to: 30.0 })).check(&chains), Ok(()));
    assert_eq!(ask("1", None).check(&chains), Err(EffectsError::NotOffline { block: "1".into() }));
    assert_eq!(
        ask("5", Some(Range { from: 4.0, to: 2.0 })).check(&chains),
        Err(EffectsError::BadRange { from: 4.0, to: 2.0 })
    );
    let analysis = Analysis {
        state: State::Fresh,
        ..Analysis::default()
    };
    let landed = chains.apply(&ask("5", None).result(analysis.clone()), there).unwrap();
    assert_eq!(
        EffectsQuery::GetBlockAnalysis {
            owner: T1,
            layer: MAIN.into(),
            block: "5".into()
        }
        .answer(&landed),
        Ok(EffectsAnswer::Analysis { analysis: Some(analysis) })
    );
    let json = serde_json::to_value(ask("5", None)).unwrap();
    assert_eq!(json["action"], "analyze_block");
}

#[test]
fn a_block_moves_into_another_owners_chain_or_stays_and_says_why() {
    let moved = chains()
        .move_block(
            &EffectsMove::MoveBlockToChain {
                block: "2".into(),
                owner: Owner::Master,
                layer: None,
                at: Some(0),
            },
            there,
        )
        .unwrap();
    assert_eq!(moved.block(2).map(|(owner, layer, _)| (owner, layer)), Some((Owner::Master, MAIN)));
    let master: vec::Vec<&str> = moved.chain(Owner::Master).unwrap().lanes[0]
        .blocks
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    assert_eq!(master, ["2", "3"], "put first");
    let gone = Owner::Track(TrackId(9));
    let to_nowhere = EffectsMove::MoveBlockToChain {
        block: "2".into(),
        owner: gone,
        layer: None,
        at: None,
    };
    assert_eq!(
        chains().move_block(&to_nowhere, there),
        Err(EffectsError::NoSuchOwner { owner: gone })
    );
    let nothing = EffectsMove::MoveBlockToChain {
        block: "9".into(),
        owner: T2,
        layer: None,
        at: None,
    };
    assert!(matches!(
        chains().move_block(&nothing, there),
        Err(EffectsError::Signal(SignalError::NoSuchBlock { .. }))
    ));
    let past = EffectsMove::MoveBlockToChain {
        block: "1".into(),
        owner: Owner::Master,
        layer: None,
        at: Some(5),
    };
    assert!(matches!(
        chains().move_block(&past, there),
        Err(EffectsError::Signal(SignalError::OutOfRange { .. }))
    ));
}

#[test]
fn a_chains_own_refusal_is_written_with_its_own_word_and_reads_back_as_itself() {
    let refusals = [
        EffectsError::Signal(SignalError::NoSuchLayer { layer: "Nope".into() }),
        EffectsError::Signal(SignalError::NoSuchEffect {
            block: "1".into(),
            kind: "reverbb".into(),
            nearest: vec!["reverb".into()],
        }),
        EffectsError::NotABlockNumber { block: "eq".into() },
    ];
    for refusal in refusals {
        let written = serde_json::to_value(&refusal).unwrap();
        assert_eq!(
            serde_json::from_value::<EffectsError>(written.clone()).unwrap(),
            refusal,
            "{written}"
        );
    }
    let written = serde_json::to_value(EffectsError::Signal(SignalError::NoSuchLayer { layer: "Nope".into() })).unwrap();
    assert_eq!(written, serde_json::json!({ "error": "no_such_layer", "layer": "Nope" }));
}

/// A chain saved from track 1 and loaded onto track 2: both have it, each
/// block a number of its own, a macro on the one it was on; loaded back onto
/// track 1, the numbers are its own already.
#[test]
fn a_preset_loaded_onto_another_track_leaves_the_one_it_was_saved_from() {
    let mut saved = chains().chain(T1).unwrap().clone();
    let target = signal::MacroTarget {
        lane: MAIN.into(),
        block: "2".into(),
        param: "output".into(),
        mode: signal::MacroMode::Set,
        min: 0.0,
        max: 1.0,
        ..Default::default()
    };
    saved.macros.push(signal::Macro {
        name: "Drive".into(),
        targets: vec![target],
        ..Default::default()
    });
    let mut wide = new_chain(T2);
    (wide.inputs, wide.outputs) = (4, 4);
    let replace = EffectsAction {
        owner: T2,
        action: C::ReplaceChain { chain: wide },
    };
    let before = chains().apply(&replace, there).unwrap();
    let after = before.loaded(T2, saved.clone(), 0).unwrap();
    let ids = |owner| -> Vec<String> { blocks(after.chain(owner).unwrap()).map(|block| block.id.clone()).collect() };
    assert_eq!((ids(T1), ids(T2)), (vec!["1".into(), "2".into()], vec!["4".into(), "5".into()]));
    let there = after.chain(T2).unwrap();
    assert_eq!(there.macros[0].targets[0].block, "5");
    assert_eq!((there.name.as_str(), there.inputs), ("track 2", 4), "its own name and channels");
    let back = before.loaded(T1, saved, 0).unwrap();
    assert_eq!(
        blocks(back.chain(T1).unwrap()).map(|block| block.id.as_str()).collect::<Vec<_>>(),
        ["1", "2"]
    );

    // One saved when its 2 was another effect than the track's 2 is now: a
    // number of its own, not that one's envelopes.
    let mut other = before.chain(T1).unwrap().clone();
    other.lanes[0].blocks[1].kind = BlockKind::Signal("level".into());
    let swapped = before.loaded(T1, other, 0).unwrap();
    assert_eq!(
        blocks(swapped.chain(T1).unwrap())
            .map(|block| block.id.as_str())
            .collect::<Vec<_>>(),
        ["1", "4"]
    );

    // A module's preset names its blocks by words: numbered too.
    let worded = Chain::serial("", vec![eq("amp"), eq("cab")]);
    assert_eq!(
        chains().loaded(T2, worded, 0).unwrap().chain(T2).map(|chain| blocks(chain).count()),
        Some(2)
    );
}

#[test]
fn a_number_in_two_layers_is_refused_not_left_out_when_next_read() {
    let mut chain = Chain::serial("Kit", vec![eq("5")]);
    chain.lanes.push(Layer {
        name: "Room".into(),
        blocks: vec![eq("5")],
        ..Layer::default()
    });
    let replace = EffectsAction {
        owner: T2,
        action: C::ReplaceChain { chain },
    };
    assert_eq!(
        chains().apply(&replace, there),
        Err(EffectsError::BlockExists { block: "5".into() })
    );
}

/// The Room's preset put in the first layer: the Room's own block keeps its
/// number, and so its envelopes.
#[test]
fn a_layers_preset_in_another_layer_leaves_the_numbers_of_the_one_it_was_saved_from() {
    let mut chain = Chain::serial("track 2", vec![eq("5")]);
    chain.lanes.push(Layer {
        name: "Room".into(),
        blocks: vec![eq("6")],
        ..Layer::default()
    });
    let replace = EffectsAction {
        owner: T2,
        action: C::ReplaceChain { chain: chain.clone() },
    };
    let before = chains().apply(&replace, there).unwrap();
    chain.lanes[0].blocks = vec![eq("6")];
    let after = before.loaded(T2, chain, 0).unwrap();
    let ids: Vec<&str> = blocks(after.chain(T2).unwrap()).map(|block| block.id.as_str()).collect();
    assert_eq!(ids, ["7", "6"]);
}

#[test]
fn loading_the_same_chain_again_keeps_the_destinations_automation_numbers() {
    let before = chains();
    let preset = before.chain(T1).unwrap().clone();
    let once = before.loaded(T2, preset.clone(), 4).unwrap();
    let twice = once.loaded(T2, preset, 6).unwrap();
    assert_eq!(once, twice);
}

/// Track 1's folder macro: track 2's effect, and track 2's width.
fn reaching() -> EffectChains {
    let theirs = signal::MacroTarget {
        lane: MAIN.into(),
        block: "4".into(),
        param: "output_gain".into(),
        min: -6.0,
        max: 6.0,
        on: Some(T2.into()),
        ..Default::default()
    };
    let width = signal::MacroTarget {
        param: "width".into(),
        max: 2.0,
        on: Some(T2.into()),
        ..Default::default()
    };
    let knob = Macro {
        name: "Size".into(),
        targets: vec![theirs, width],
        ..Default::default()
    };
    let put = EffectsAction {
        owner: T1,
        action: C::PutMacro { knob, at: None },
    };
    chains().apply(&add(T2, "4"), there).unwrap().apply(&put, there).unwrap()
}

/// How many things track 1's macro moves; none when it's gone with them.
fn moved(chains: &EffectChains) -> usize {
    chains.chain(T1).unwrap().macros.iter().map(|knob| knob.targets.len()).sum()
}

#[test]
fn a_macro_on_another_tracks_effect_is_kept_while_that_is_there() {
    let chains = reaching();
    assert_eq!(moved(&chains), 2);
    let again = EffectChains::from_parts(chains.chains().to_vec(), there);
    assert_eq!(again, chains, "read back whole");
    // Another edit there leaves it.
    let bypass = EffectsAction {
        owner: T2,
        action: C::BypassBlock {
            layer: MAIN.into(),
            block: "4".into(),
            bypass: true,
        },
    };
    assert_eq!(moved(&chains.apply(&bypass, there).unwrap()), 2);
    // Taken out, its number may be another effect's next.
    let out = EffectsAction {
        owner: T2,
        action: C::RemoveBlock {
            layer: MAIN.into(),
            block: "4".into(),
        },
    };
    assert_eq!(moved(&chains.apply(&out, there).unwrap()), 1);
    // The track itself gone: nothing left to move, and no knob.
    let without = EffectChains::from_parts(chains.chains().to_vec(), |owner| owner != T2);
    assert!(without.chain(T1).unwrap().macros.is_empty());
}

/// Another effect under the number one had isn't what the macro moved.
#[test]
fn an_effect_put_in_anothers_place_is_let_go_of() {
    let replace = EffectsAction {
        owner: T2,
        action: C::ReplaceBlock {
            layer: MAIN.into(),
            block: "4".into(),
            kind: BlockKind::Signal("reverb".into()),
            name: String::new(),
            state: None,
        },
    };
    assert_eq!(moved(&reaching().apply(&replace, there).unwrap()), 1);
}

/// A track taken out of the song: what comes next gets its number and its
/// effect's.
#[test]
fn a_macro_lets_go_of_a_track_that_is_gone() {
    let without = reaching().with_owners(|owner| owner != T2);
    assert_eq!(moved(&without), 1, "its strip is another matter");
    let without = without.without_track(TrackId(2));
    assert_eq!(moved(&without), 0);
}

#[test]
fn an_effect_moved_to_another_track_stays_on_its_folders_macro() {
    let to = EffectsMove::MoveBlockToChain {
        block: "4".into(),
        owner: Owner::Master,
        layer: None,
        at: None,
    };
    let after = reaching().move_block(&to, there).unwrap();
    assert_eq!(after.block(4).map(|(owner, ..)| owner), Some(Owner::Master));
    assert_eq!(moved(&after), 2);
}

/// Chains go in one after the other: a folder's macro may be there before the
/// effects it moves are.
#[test]
fn a_chain_replaced_takes_only_what_was_in_it_off_a_macro() {
    let mut chains = reaching();
    let to_come = signal::MacroTarget {
        lane: MAIN.into(),
        block: "7".into(),
        param: "output_gain".into(),
        on: Some(Owner::Track(TrackId(3)).into()),
        ..Default::default()
    };
    let assign = EffectsAction {
        owner: T1,
        action: C::AssignMacro {
            name: "Size".into(),
            target: to_come,
        },
    };
    chains = chains.apply(&assign, there).unwrap();
    assert_eq!(moved(&chains), 3);
    let replace = EffectsAction {
        owner: T2,
        action: C::ReplaceChain {
            chain: Chain::serial("track 2", vec![eq("5")]),
        },
    };
    assert_eq!(moved(&chains.apply(&replace, there).unwrap()), 2, "effect 4 left, 7 is yet to come");
}

#[test]
fn the_master_and_the_mastering_section_are_read_with_nothing_in_them() {
    let read = |owner| EffectsQuery::GetChain { owner }.answer(&EffectChains::default());
    for owner in [Owner::Master, Owner::Mastering] {
        let Ok(EffectsAnswer::Chain { chain }) = read(owner) else {
            panic!("{owner:?} is in every song")
        };
        assert!(chain.lanes.iter().all(|layer| layer.blocks.is_empty()), "{chain:?}");
    }
    let track = Owner::Track(track::TrackId(9));
    assert_eq!(read(track), Err(EffectsError::NoSuchChain { owner: track }));
}
