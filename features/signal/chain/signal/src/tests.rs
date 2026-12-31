//! Each action, what it does and each way it is refused, with plain values.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use parameters::{Address, Holder, Normalized, Parameter, ParameterId, Unit};
use plugin_host::{Format, PluginId};

use crate::offline::{Analysis, Range, State};
use crate::*;

fn gate() -> Block {
    Block::signal("rescue.gate", "gate").phase(Phase::Rescue).param("threshold", -32.0)
}

fn eq() -> Block {
    Block::signal("tone.eq", "eq").phase(Phase::Tone)
}

fn comp() -> Block {
    Block::signal("tone.comp", "comp").phase(Phase::Tone).param("ratio", 4.0)
}

/// `Main` (gate, eq, comp) into `Bus`; a macro on the gate.
fn chain() -> Chain {
    let mut chain = Chain::serial("Kick", vec![gate(), eq(), comp()]);
    chain.lanes[0].to = Some("Bus".into());
    chain.lanes.push(Layer {
        name: "Bus".into(),
        blocks: vec![Block::signal("glue", "comp")],
        ..Layer::default()
    });
    chain.macros.push(Macro {
        name: "Punch".into(),
        targets: vec![target("Main", "rescue.gate", "threshold")],
        ..Default::default()
    });
    chain
}

fn target(lane: &str, block: &str, param: &str) -> MacroTarget {
    MacroTarget {
        lane: lane.into(),
        block: block.into(),
        param: param.into(),
        mode: MacroMode::Set,
        min: -40.0,
        max: -10.0,
        ..Default::default()
    }
}

fn s(text: &str) -> String {
    text.to_string()
}

fn ids(chain: &Chain, layer: &str) -> Vec<String> {
    chain.layer(layer).expect("layer").blocks.iter().map(|b| b.id.clone()).collect()
}

fn run(action: ChainAction) -> Chain {
    chain().apply(&action).expect("allowed")
}

fn refused(action: ChainAction) -> SignalError {
    chain().apply(&action).expect_err("refused")
}

fn block<'a>(chain: &'a Chain, layer: &str, id: &str) -> &'a Block {
    chain.layer(layer).expect("layer").block(id).expect("block")
}

#[test]
fn the_example_chain_keeps_its_rule() {
    assert_eq!(chain().check(), Ok(()));
}

// ── Blocks ──

#[test]
fn add_block_puts_it_at_its_place_or_the_end() {
    let added = run(ChainAction::AddBlock {
        layer: s("Main"),
        block: Block::signal("polish.ess", "deess"),
        at: Some(1),
    });
    assert_eq!(ids(&added, "Main"), ["rescue.gate", "polish.ess", "tone.eq", "tone.comp"]);
    let at_end = run(ChainAction::AddBlock {
        layer: s("Main"),
        block: Block::signal("x", "gain"),
        at: None,
    });
    assert_eq!(ids(&at_end, "Main").last().map(String::as_str), Some("x"));
}

#[test]
fn add_block_is_refused_for_a_taken_id_a_bad_place_a_bad_name_or_a_missing_layer_or_module() {
    let add = |layer: &str, block: Block, at| ChainAction::AddBlock {
        layer: s(layer),
        block,
        at,
    };
    assert!(matches!(refused(add("Main", gate(), None)), SignalError::BlockExists { .. }));
    assert!(matches!(
        refused(add("Main", Block::signal("x", "gain"), Some(9))),
        SignalError::OutOfRange { to: 9, count: 3 }
    ));
    assert!(matches!(
        refused(add("Main", Block::signal("a|b", "gain"), None)),
        SignalError::BadName { .. }
    ));
    assert!(matches!(
        refused(add("Nope", Block::signal("x", "gain"), None)),
        SignalError::NoSuchLayer { .. }
    ));
    let mut in_module = Block::signal("x", "gain");
    in_module.module = Some(s("amp"));
    assert!(matches!(refused(add("Main", in_module, None)), SignalError::NoSuchModule { .. }));
    let mut wet = Block::signal("x", "gain");
    wet.wet = 2.0;
    assert!(matches!(refused(add("Main", wet, None)), SignalError::WetOutOfRange { .. }));
    assert!(matches!(
        refused(add("Main", Block::signal("x", "gain").param("g", f32::NAN), None)),
        SignalError::NotFinite { .. }
    ));
}

#[test]
fn remove_block_takes_it_and_its_macro_targets_out() {
    let removed = run(ChainAction::RemoveBlock {
        layer: s("Main"),
        block: s("rescue.gate"),
    });
    assert_eq!(ids(&removed, "Main"), ["tone.eq", "tone.comp"]);
    assert!(removed.macros[0].targets.is_empty());
    assert!(matches!(
        refused(ChainAction::RemoveBlock {
            layer: s("Main"),
            block: s("nope")
        }),
        SignalError::NoSuchBlock { .. }
    ));
}

#[test]
fn move_block_within_a_layer_and_into_another_carrying_its_targets() {
    let moved = run(ChainAction::MoveBlock {
        layer: s("Main"),
        block: s("rescue.gate"),
        to: 2,
        to_layer: None,
    });
    assert_eq!(ids(&moved, "Main"), ["tone.eq", "tone.comp", "rescue.gate"]);
    let across = run(ChainAction::MoveBlock {
        layer: s("Main"),
        block: s("rescue.gate"),
        to: 0,
        to_layer: Some(s("Bus")),
    });
    assert_eq!(ids(&across, "Bus"), ["rescue.gate", "glue"]);
    assert_eq!(across.macros[0].targets[0].lane, "Bus");
    assert_eq!(across.check(), Ok(()));
}

#[test]
fn move_block_is_refused_past_the_end_onto_a_taken_id_or_into_no_layer() {
    let mv = |to, to_layer: Option<&str>| ChainAction::MoveBlock {
        layer: s("Main"),
        block: s("tone.eq"),
        to,
        to_layer: to_layer.map(s),
    };
    assert!(matches!(refused(mv(3, None)), SignalError::OutOfRange { to: 3, count: 2 }));
    assert!(matches!(refused(mv(0, Some("Nope"))), SignalError::NoSuchLayer { .. }));
    let mut taken = chain();
    taken.lanes[1].blocks.push(eq());
    assert!(matches!(taken.apply(&mv(0, Some("Bus"))), Err(SignalError::BlockExists { .. })));
}

#[test]
fn replace_block_keeps_its_place_and_drops_its_settings_and_targets() {
    let mut chain = chain();
    chain.lanes[0].blocks[0].wet = 0.5;
    let kind = BlockKind::from_processor(&PluginId::new(Format::Clap, "com.x.gate"), "X Gate");
    let replaced = chain
        .apply(&ChainAction::ReplaceBlock {
            layer: s("Main"),
            block: s("rescue.gate"),
            kind: kind.clone(),
            name: s("X Gate"),
            state: Some(s("AAEC")),
        })
        .expect("allowed");
    let gate = block(&replaced, "Main", "rescue.gate");
    assert_eq!((&gate.kind, gate.name.as_str()), (&kind, "X Gate"));
    assert!(gate.params.is_empty());
    assert_eq!(
        (gate.phase, gate.wet, gate.state.as_deref()),
        (Some(Phase::Rescue), 0.5, Some("AAEC"))
    );
    assert!(replaced.macros[0].targets.is_empty());
}

#[test]
fn the_small_block_settings_each_land() {
    let on = |action| run(action);
    let g = |c: &Chain| block(c, "Main", "rescue.gate").clone();
    let (l, b) = (s("Main"), s("rescue.gate"));
    assert_eq!(
        g(&on(ChainAction::RenameBlock {
            layer: l.clone(),
            block: b.clone(),
            name: s("Gate")
        }))
        .shown_name(),
        "Gate"
    );
    assert!(
        g(&on(ChainAction::BypassBlock {
            layer: l.clone(),
            block: b.clone(),
            bypass: true
        }))
        .bypass
    );
    assert!(
        g(&on(ChainAction::SetBlockUnloaded {
            layer: l.clone(),
            block: b.clone(),
            unloaded: true
        }))
        .is_off()
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockWet {
            layer: l.clone(),
            block: b.clone(),
            wet: 0.25
        }))
        .wet,
        0.25
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockAlgorithm {
            layer: l.clone(),
            block: b.clone(),
            algorithm: Some(s("ssl"))
        }))
        .algorithm
        .as_deref(),
        Some("ssl")
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockFace {
            layer: l.clone(),
            block: b.clone(),
            face: Some(s("fts.comp.la2a-gray"))
        }))
        .face
        .as_deref(),
        Some("fts.comp.la2a-gray")
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockFace {
            layer: l.clone(),
            block: b.clone(),
            face: None
        }))
        .face,
        None
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockKey {
            layer: l.clone(),
            block: b.clone(),
            key: Some(s("Trig"))
        }))
        .key
        .as_deref(),
        Some("Trig")
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockAsset {
            layer: l.clone(),
            block: b.clone(),
            asset: Some(AssetRef::path("ir.wav"))
        }))
        .asset,
        Some(AssetRef::path("ir.wav"))
    );
    assert_eq!(
        g(&on(ChainAction::SetBlockPhase {
            layer: l.clone(),
            block: b.clone(),
            phase: None
        }))
        .phase,
        None
    );
    let text = |text: Option<&str>| ChainAction::SetBlockText {
        layer: l.clone(),
        block: b.clone(),
        key: s("name_3"),
        text: text.map(s),
    };
    let named = on(text(Some(" Mud ")));
    assert_eq!(g(&named).texts["name_3"], "Mud");
    for gone in [None, Some(" ")] {
        assert!(g(&named.apply(&text(gone)).unwrap()).texts.is_empty(), "{gone:?}");
    }
    let route = |id: u32, parameter: String| ChainAction::SetModulation {
        layer: l.clone(),
        block: b.clone(),
        route: parameter_modulation::Route {
            id,
            source: parameter_modulation::Source::Wave {
                wave: curve::Wave::Sine,
                rate: parameter_modulation::Rate::Quarters(1.0),
                phase: 0.0,
            },
            parameter,
            depth: 0.2,
            bipolar: true,
            enabled: true,
        },
    };
    let swung = on(route(1, s("cutoff")));
    assert_eq!(g(&swung).modulation.len(), 1);
    let round = swung.apply(&route(1, parameter_modulation::depth_key(1)));
    assert!(matches!(round, Err(SignalError::Modulation { .. })), "{round:?}");
    let still = ChainAction::RemoveModulation {
        layer: l.clone(),
        block: b.clone(),
        id: 1,
    };
    assert!(g(&swung.apply(&still).unwrap()).modulation.is_empty());
    let nameless = ChainAction::SetBlockText {
        layer: l.clone(),
        block: b.clone(),
        key: s(" "),
        text: Some(s("Mud")),
    };
    assert_eq!(named.apply(&nameless), Err(SignalError::BadName { name: s(" ") }));
    let state = g(&on(ChainAction::SetBlockState {
        layer: l.clone(),
        block: b.clone(),
        state: Some(s("AA")),
    }));
    assert_eq!((state.state.as_deref(), state.params.len()), (Some("AA"), 0));
    assert!(matches!(
        refused(ChainAction::SetBlockWet {
            layer: l.clone(),
            block: b.clone(),
            wet: -0.1
        }),
        SignalError::WetOutOfRange { .. }
    ));
    assert!(matches!(
        refused(ChainAction::BypassBlock {
            layer: l,
            block: s("nope"),
            bypass: true
        }),
        SignalError::NoSuchBlock { .. }
    ));
}

#[test]
fn set_and_reset_a_parameter() {
    let set = run(ChainAction::SetBlockParameter {
        layer: s("Main"),
        block: s("tone.comp"),
        parameter: s("ratio"),
        value: 8.0,
    });
    assert_eq!(block(&set, "Main", "tone.comp").params["ratio"], 8.0);
    let reset = run(ChainAction::ResetBlockParameter {
        layer: s("Main"),
        block: s("tone.comp"),
        parameter: s("ratio"),
    });
    assert!(block(&reset, "Main", "tone.comp").params.is_empty());
    assert!(matches!(
        refused(ChainAction::ResetBlockParameter {
            layer: s("Main"),
            block: s("tone.eq"),
            parameter: s("gain")
        }),
        SignalError::NoSuchParameter { .. }
    ));
    assert!(matches!(
        refused(ChainAction::SetBlockParameter {
            layer: s("Main"),
            block: s("tone.eq"),
            parameter: s("gain"),
            value: f64::INFINITY
        }),
        SignalError::NotFinite { .. }
    ));
}

#[test]
fn an_analysis_lands_and_goes_stale_where_the_audio_changed() {
    let analysis = Analysis {
        state: State::Fresh,
        range: Some(Range::new(0.0, 100.0)),
        ..Analysis::default()
    };
    let landed = run(ChainAction::SetBlockAnalysis {
        layer: s("Main"),
        block: s("tone.eq"),
        analysis: Some(analysis),
    });
    let stale = landed
        .apply(&ChainAction::MarkAnalysisStale {
            layer: s("Main"),
            block: None,
            range: Range::new(10.0, 20.0),
        })
        .expect("allowed");
    let marked = block(&stale, "Main", "tone.eq").analysis.as_ref().expect("kept");
    assert_eq!(
        (marked.state, marked.stale.as_slice()),
        (State::Stale, [Range::new(10.0, 20.0)].as_slice())
    );
    assert!(matches!(
        refused(ChainAction::MarkAnalysisStale {
            layer: s("Main"),
            block: Some(s("nope")),
            range: Range::new(0.0, 1.0)
        }),
        SignalError::NoSuchBlock { .. }
    ));
}

// ── Modules ──

fn with_module() -> Chain {
    run(ChainAction::CreateModule {
        layer: s("Main"),
        module: s("tone"),
        name: s("Tone"),
        blocks: vec![s("tone.eq"), s("tone.comp")],
    })
}

#[test]
fn create_module_groups_blocks() {
    let chain = with_module();
    let layer = chain.layer("Main").expect("layer");
    assert_eq!(layer.module_blocks("tone").count(), 2);
    assert_eq!(layer.module("tone").map(|m| m.name.as_str()), Some("Tone"));
    assert_eq!(chain.check(), Ok(()));
}

#[test]
fn create_module_is_refused_for_a_taken_id_or_a_missing_block() {
    let create = |module: &str, blocks: Vec<String>| ChainAction::CreateModule {
        layer: s("Main"),
        module: s(module),
        name: s("M"),
        blocks,
    };
    assert!(matches!(
        with_module().apply(&create("tone", vec![])),
        Err(SignalError::ModuleExists { .. })
    ));
    assert!(matches!(refused(create("m", vec![s("nope")])), SignalError::NoSuchBlock { .. }));
    assert!(matches!(refused(create("", vec![])), SignalError::BadName { .. }));
}

#[test]
fn a_bypassed_module_switches_its_blocks_off() {
    let off = with_module()
        .apply(&ChainAction::BypassModule {
            layer: s("Main"),
            module: s("tone"),
            bypass: true,
        })
        .expect("allowed");
    let layer = off.layer("Main").expect("layer");
    assert!(off.is_block_off(layer, block(&off, "Main", "tone.eq")));
    assert!(!off.is_block_off(layer, block(&off, "Main", "rescue.gate")));
}

#[test]
fn set_block_module_ungroup_rename_and_remove_a_module() {
    let m = with_module();
    let out = m
        .apply(&ChainAction::SetBlockModule {
            layer: s("Main"),
            block: s("tone.eq"),
            module: None,
        })
        .expect("allowed");
    assert_eq!(out.layer("Main").expect("layer").module_blocks("tone").count(), 1);
    assert!(matches!(
        m.apply(&ChainAction::SetBlockModule {
            layer: s("Main"),
            block: s("tone.eq"),
            module: Some(s("nope"))
        }),
        Err(SignalError::NoSuchModule { .. })
    ));
    let renamed = m
        .apply(&ChainAction::RenameModule {
            layer: s("Main"),
            module: s("tone"),
            name: s("Colour"),
        })
        .expect("allowed");
    assert_eq!(
        renamed.layer("Main").and_then(|l| l.module("tone")).map(|m| m.name.as_str()),
        Some("Colour")
    );
    let ungrouped = m
        .apply(&ChainAction::UngroupModule {
            layer: s("Main"),
            module: s("tone"),
        })
        .expect("allowed");
    assert_eq!(ids(&ungrouped, "Main").len(), 3);
    assert!(ungrouped.layer("Main").expect("layer").modules.is_empty());
    let removed = m
        .apply(&ChainAction::RemoveModule {
            layer: s("Main"),
            module: s("tone"),
        })
        .expect("allowed");
    assert_eq!(ids(&removed, "Main"), ["rescue.gate"]);
    assert!(matches!(
        refused(ChainAction::UngroupModule {
            layer: s("Main"),
            module: s("x")
        }),
        SignalError::NoSuchModule { .. }
    ));
    assert!(matches!(
        refused(ChainAction::RemoveModule {
            layer: s("Main"),
            module: s("x")
        }),
        SignalError::NoSuchModule { .. }
    ));
}

#[test]
fn move_module_carries_its_blocks_together() {
    let moved = with_module()
        .apply(&ChainAction::MoveModule {
            layer: s("Main"),
            module: s("tone"),
            to: 0,
        })
        .expect("allowed");
    assert_eq!(ids(&moved, "Main"), ["tone.eq", "tone.comp", "rescue.gate"]);
    assert!(matches!(
        with_module().apply(&ChainAction::MoveModule {
            layer: s("Main"),
            module: s("tone"),
            to: 2
        }),
        Err(SignalError::OutOfRange { to: 2, count: 1 })
    ));
}

// ── Layers ──

#[test]
fn add_layer_and_its_refusals() {
    let room = Layer {
        name: s("Room"),
        to: Some(s("Bus")),
        ..Layer::default()
    };
    let added = run(ChainAction::AddLayer {
        layer: room.clone(),
        at: Some(1),
    });
    assert_eq!(added.lanes[1].name, "Room");
    assert!(matches!(
        refused(ChainAction::AddLayer {
            layer: Layer {
                name: s("Main"),
                ..Layer::default()
            },
            at: None
        }),
        SignalError::LayerExists { .. }
    ));
    let lost = Layer {
        to: Some(s("Nowhere")),
        ..room.clone()
    };
    assert!(matches!(
        refused(ChainAction::AddLayer { layer: lost, at: None }),
        SignalError::NoSuchLayer { .. }
    ));
    assert!(matches!(
        refused(ChainAction::AddLayer { layer: room, at: Some(5) }),
        SignalError::OutOfRange { .. }
    ));
}

#[test]
fn remove_layer_is_refused_while_fed() {
    assert!(matches!(
        refused(ChainAction::RemoveLayer { layer: s("Bus") }),
        SignalError::LayerInUse { .. }
    ));
    let gone = run(ChainAction::RemoveLayer { layer: s("Main") });
    assert_eq!(gone.lanes.len(), 1);
    assert!(gone.macros[0].targets.is_empty());
}

#[test]
fn rename_layer_renames_every_reference() {
    let renamed = run(ChainAction::RenameLayer {
        layer: s("Bus"),
        name: s("Kick Bus"),
    });
    assert_eq!(renamed.lanes[0].to.as_deref(), Some("Kick Bus"));
    let renamed = run(ChainAction::RenameLayer {
        layer: s("Main"),
        name: s("In"),
    });
    assert_eq!(renamed.macros[0].targets[0].lane, "In");
    assert_eq!(renamed.check(), Ok(()));
    assert!(matches!(
        refused(ChainAction::RenameLayer {
            layer: s("Main"),
            name: s("Bus")
        }),
        SignalError::LayerExists { .. }
    ));
    assert!(matches!(
        refused(ChainAction::RenameLayer {
            layer: s("Main"),
            name: s("a|b")
        }),
        SignalError::BadName { .. }
    ));
}

#[test]
fn layer_settings_and_routing() {
    assert_eq!(run(ChainAction::MoveLayer { layer: s("Bus"), to: 0 }).lanes[0].name, "Bus");
    assert_eq!(
        run(ChainAction::SetLayerGain {
            layer: s("Bus"),
            gain_db: -3.0
        })
        .lanes[1]
            .gain_db,
        -3.0
    );
    assert!(
        run(ChainAction::MuteLayer {
            layer: s("Bus"),
            mute: true
        })
        .lanes[1]
            .mute
    );
    let shown = run(ChainAction::SetLayerForm {
        layer: s("Bus"),
        form: Some(s("pedal")),
    });
    assert_eq!(shown.lanes[1].form.as_deref(), Some("pedal"), "how a view shows it");
    assert!(matches!(
        refused(ChainAction::SetLayerForm {
            layer: s("Nope"),
            form: None
        }),
        SignalError::NoSuchLayer { .. }
    ));
    let out = run(ChainAction::SetLayerOutput {
        layer: s("Main"),
        to: None,
        output: 2,
    });
    assert_eq!((out.lanes[0].to.as_ref(), out.lanes[0].output), (None, 2));
    assert!(matches!(
        refused(ChainAction::SetLayerOutput {
            layer: s("Bus"),
            to: Some(s("Main")),
            output: 0
        }),
        SignalError::FeedsItself { .. }
    ));
    assert!(matches!(
        refused(ChainAction::SetLayerOutput {
            layer: s("Bus"),
            to: Some(s("Bus")),
            output: 0
        }),
        SignalError::FeedsItself { .. }
    ));
    let trig = run(ChainAction::SetLayerTrigger {
        layer: s("Main"),
        trigger: Some(Trigger {
            threshold_db: -24.0,
            note: None,
        }),
    });
    assert!(trig.lanes[0].trigger.is_some());
}

#[test]
fn sends_add_and_remove_with_their_refusals() {
    let sent = run(ChainAction::AddLayerSend {
        layer: s("Bus"),
        send: LayerSend::to("Main", -6.0),
    });
    assert_eq!(sent.lanes[1].sends.len(), 1);
    assert!(matches!(
        sent.apply(&ChainAction::AddLayerSend {
            layer: s("Bus"),
            send: LayerSend::to("Main", 0.0)
        }),
        Err(SignalError::SendExists { .. })
    ));
    assert!(matches!(
        refused(ChainAction::AddLayerSend {
            layer: s("Bus"),
            send: LayerSend::to("Bus", 0.0)
        }),
        SignalError::FeedsItself { .. }
    ));
    assert!(matches!(
        refused(ChainAction::AddLayerSend {
            layer: s("Main"),
            send: LayerSend::to("Bus", 0.0).port("nope", "room")
        }),
        SignalError::NoSuchBlock { .. }
    ));
    let stopped = sent
        .apply(&ChainAction::RemoveLayerSend {
            layer: s("Bus"),
            to: s("Main"),
        })
        .expect("allowed");
    assert!(stopped.lanes[1].sends.is_empty());
    assert!(matches!(
        refused(ChainAction::RemoveLayerSend {
            layer: s("Bus"),
            to: s("Main")
        }),
        SignalError::NoSuchSend { .. }
    ));
}

// ── Phases and the chain ──

#[test]
fn phases_bypass_and_take_a_makeup() {
    let off = run(ChainAction::BypassPhase {
        layer: s("Main"),
        phase: Phase::Tone,
        bypass: true,
    });
    assert_eq!(off.lanes[0].bypass_phases, [Phase::Tone]);
    assert!(off.is_block_off(&off.lanes[0], block(&off, "Main", "tone.eq")));
    let on = off
        .apply(&ChainAction::BypassPhase {
            layer: s("Main"),
            phase: Phase::Tone,
            bypass: false,
        })
        .expect("allowed");
    assert!(on.lanes[0].bypass_phases.is_empty());
    let trimmed = run(ChainAction::SetPhaseMakeup {
        layer: s("Main"),
        phase: Phase::Rescue,
        gain_db: 1.7,
    });
    assert_eq!(
        trimmed.lanes[0].trims,
        [PhaseTrim {
            phase: Phase::Rescue,
            gain_db: 1.7
        }]
    );
    assert!(matches!(
        refused(ChainAction::SetPhaseMakeup {
            layer: s("Main"),
            phase: Phase::Rescue,
            gain_db: f32::NAN
        }),
        SignalError::NotFinite { .. }
    ));
}

#[test]
fn the_whole_chain_bypasses_renames_and_is_replaced() {
    let off = run(ChainAction::BypassChain { bypass: true });
    assert!(off.is_block_off(&off.lanes[1], &off.lanes[1].blocks[0]));
    assert_eq!(run(ChainAction::RenameChain { name: s("Snare") }).name, "Snare");
    let other = Chain::serial("Other", vec![eq()]);
    assert_eq!(run(ChainAction::ReplaceChain { chain: other.clone() }), other);
    let mut broken = other;
    broken.lanes[0].to = Some(s("Nowhere"));
    assert!(matches!(
        refused(ChainAction::ReplaceChain { chain: broken }),
        SignalError::NoSuchLayer { .. }
    ));
}

// ── Macros ──

#[test]
fn macros_add_rename_assign_set_unassign_and_remove() {
    let added = run(ChainAction::AddMacro { name: s("Air") });
    assert_eq!(added.macros.len(), 2);
    assert!(matches!(
        refused(ChainAction::AddMacro { name: s("Punch") }),
        SignalError::MacroExists { .. }
    ));
    let renamed = run(ChainAction::RenameMacro {
        name: s("Punch"),
        to: s("Snap"),
    });
    assert_eq!(renamed.macros[0].name, "Snap");
    let assigned = run(ChainAction::AssignMacro {
        name: s("Punch"),
        target: target("Main", "tone.comp", "ratio"),
    });
    assert_eq!(assigned.macros[0].targets.len(), 2);
    assert!(matches!(
        refused(ChainAction::AssignMacro {
            name: s("Punch"),
            target: target("Main", "rescue.gate", "threshold")
        }),
        SignalError::TargetExists { .. }
    ));
    assert!(matches!(
        refused(ChainAction::AssignMacro {
            name: s("Punch"),
            target: target("Main", "nope", "x")
        }),
        SignalError::NoSuchBlock { .. }
    ));
    let turned = run(ChainAction::SetMacro {
        name: s("Punch"),
        value: Normalized::new(0.5),
    });
    assert_eq!(block(&turned, "Main", "rescue.gate").params["threshold"], -25.0);
    assert_eq!(turned.macros[0].value, Normalized::new(0.5));
    let unassigned = run(ChainAction::UnassignMacro {
        name: s("Punch"),
        lane: s("Main"),
        block: s("rescue.gate"),
        param: s("threshold"),
        on: None,
    });
    assert!(unassigned.macros[0].targets.is_empty());
    assert!(matches!(
        refused(ChainAction::UnassignMacro {
            name: s("Punch"),
            lane: s("Main"),
            block: s("tone.eq"),
            param: s("x"),
            on: None,
        }),
        SignalError::NoSuchTarget { .. }
    ));
    assert!(run(ChainAction::RemoveMacro { name: s("Punch") }).macros.is_empty());
    assert!(matches!(
        refused(ChainAction::RemoveMacro { name: s("Nope") }),
        SignalError::NoSuchMacro { .. }
    ));
}

#[test]
fn a_modulating_target_is_left_alone_by_set_macro() {
    let mut chain = chain();
    chain.macros[0].targets[0].mode = MacroMode::Modulate;
    let turned = chain
        .apply(&ChainAction::SetMacro {
            name: s("Punch"),
            value: Normalized::MAX,
        })
        .expect("allowed");
    assert_eq!(block(&turned, "Main", "rescue.gate").params["threshold"], -32.0);
}

// ── Presets ──

fn saved() -> (Presets, Chain) {
    let library = Presets::default();
    let chain = with_module();
    let (library, chain) = library
        .apply(
            &chain,
            &PresetAction::SaveBlockPreset {
                id: "b".into(),
                owner: crate::Owner::Master,
                name: s("Tight gate"),
                layer: s("Main"),
                block: s("rescue.gate"),
            },
        )
        .expect("saved");
    let (library, chain) = library
        .apply(
            &chain,
            &PresetAction::SaveModulePreset {
                id: "m".into(),
                owner: crate::Owner::Master,
                name: s("Tone"),
                layer: s("Main"),
                module: s("tone"),
            },
        )
        .expect("saved");
    let (library, chain) = library
        .apply(
            &chain,
            &PresetAction::SaveLayerPreset {
                id: "l".into(),
                owner: crate::Owner::Master,
                name: s("Kick in"),
                layer: s("Main"),
            },
        )
        .expect("saved");
    library
        .apply(
            &chain,
            &PresetAction::SaveChainPreset {
                id: "c".into(),
                owner: crate::Owner::Master,
                name: s("Kick"),
            },
        )
        .expect("saved")
}

#[test]
fn a_preset_is_saved_at_each_level() {
    let (library, _) = saved();
    assert_eq!(
        ["b", "m", "l", "c"].map(|id| library.level(&id.into())),
        [Some(Level::Block), Some(Level::Module), Some(Level::Layer), Some(Level::Chain)]
    );
    assert_eq!(library.modules[0].blocks.len(), 2);
    assert_eq!(library.check(), Ok(()));
}

#[test]
fn saving_is_refused_for_a_taken_id_a_bad_name_or_nothing_to_save() {
    let (library, chain) = saved();
    let save = |id: &str, name: &str, layer: &str, block: &str| PresetAction::SaveBlockPreset {
        id: id.into(),
        name: s(name),
        owner: crate::Owner::Master,
        layer: s(layer),
        block: s(block),
    };
    assert!(matches!(
        library.apply(&chain, &save("c", "x", "Main", "tone.eq")),
        Err(SignalError::PresetExists { .. })
    ));
    assert!(matches!(
        library.apply(&chain, &save("n", " ", "Main", "tone.eq")),
        Err(SignalError::BadName { .. })
    ));
    assert!(matches!(
        library.apply(&chain, &save("n", "x", "Main", "nope")),
        Err(SignalError::NoSuchBlock { .. })
    ));
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::SaveModulePreset {
                id: "n".into(),
                owner: crate::Owner::Master,
                name: s("x"),
                layer: s("Main"),
                module: s("nope")
            }
        ),
        Err(SignalError::NoSuchModule { .. })
    ));
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::SaveLayerPreset {
                id: "n".into(),
                owner: crate::Owner::Master,
                name: s("x"),
                layer: s("Nope")
            }
        ),
        Err(SignalError::NoSuchLayer { .. })
    ));
}

#[test]
fn a_block_preset_loads_into_a_block_keeping_its_place() {
    let (library, chain) = saved();
    let (_, loaded) = library
        .apply(
            &chain,
            &PresetAction::LoadBlockPreset {
                id: "b".into(),
                owner: crate::Owner::Master,
                layer: s("Main"),
                block: s("tone.eq"),
            },
        )
        .expect("loaded");
    let eq = block(&loaded, "Main", "tone.eq");
    assert_eq!(
        (eq.kind.clone(), eq.phase, eq.module.as_deref()),
        (BlockKind::Signal(s("gate")), Some(Phase::Tone), Some("tone"))
    );
    assert_eq!(eq.params["threshold"], -32.0);
}

#[test]
fn a_module_preset_loads_as_a_new_module_with_its_own_ids() {
    let (library, chain) = saved();
    let (_, loaded) = library
        .apply(
            &chain,
            &PresetAction::LoadModulePreset {
                id: "m".into(),
                owner: crate::Owner::Master,
                layer: s("Bus"),
                module: s("again"),
                at: Some(0),
            },
        )
        .expect("loaded");
    assert_eq!(ids(&loaded, "Bus"), ["again.tone.eq", "again.tone.comp", "glue"]);
    assert_eq!(loaded.check(), Ok(()));
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::LoadModulePreset {
                id: "m".into(),
                owner: crate::Owner::Master,
                layer: s("Main"),
                module: s("tone"),
                at: None
            }
        ),
        Err(SignalError::ModuleExists { .. })
    ));
}

#[test]
fn a_layer_preset_loads_its_processing_keeping_the_routing() {
    let (library, chain) = saved();
    let (_, loaded) = library
        .apply(
            &chain,
            &PresetAction::LoadLayerPreset {
                id: "l".into(),
                owner: crate::Owner::Master,
                layer: s("Bus"),
            },
        )
        .expect("loaded");
    assert_eq!(ids(&loaded, "Bus"), ids(&chain, "Main"));
    assert_eq!(loaded.lanes[1].name, "Bus");
    assert_eq!(loaded.check(), Ok(()));
}

#[test]
fn a_chain_preset_replaces_the_chain() {
    let (library, chain) = saved();
    let (library, changed) = library
        .apply(
            &chain,
            &PresetAction::LoadChainPreset {
                id: "c".into(),
                owner: crate::Owner::Master,
            },
        )
        .expect("loaded");
    assert_eq!(changed, chain);
    let (_, back) = library
        .apply(
            &Chain::passthrough(),
            &PresetAction::LoadChainPreset {
                id: "c".into(),
                owner: crate::Owner::Master,
            },
        )
        .expect("loaded");
    assert_eq!(back, chain);
}

#[test]
fn loading_is_refused_for_a_missing_preset_or_one_of_another_level() {
    let (library, chain) = saved();
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::LoadChainPreset {
                id: "b".into(),
                owner: crate::Owner::Master
            }
        ),
        Err(SignalError::WrongLevel {
            holds: Level::Block,
            wanted: Level::Chain,
            ..
        })
    ));
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::LoadLayerPreset {
                id: "nope".into(),
                owner: crate::Owner::Master,
                layer: s("Main")
            }
        ),
        Err(SignalError::NoSuchPreset { .. })
    ));
}

#[test]
fn presets_rename_and_delete() {
    let (library, chain) = saved();
    let (renamed, _) = library
        .apply(
            &chain,
            &PresetAction::RenamePreset {
                id: "l".into(),
                name: s("Kick, close"),
            },
        )
        .expect("renamed");
    assert_eq!(renamed.layers[0].name, "Kick, close");
    let (deleted, _) = library
        .apply(&chain, &PresetAction::DeletePreset { id: "m".into() })
        .expect("deleted");
    assert!(deleted.modules.is_empty());
    assert!(matches!(
        library.apply(&chain, &PresetAction::DeletePreset { id: "x".into() }),
        Err(SignalError::NoSuchPreset { .. })
    ));
    assert!(matches!(
        library.apply(
            &chain,
            &PresetAction::RenamePreset {
                id: "x".into(),
                name: s("y")
            }
        ),
        Err(SignalError::NoSuchPreset { .. })
    ));
}

// ── Processors and addresses ──

#[test]
fn a_block_names_its_processor_as_plugin_host_and_fx_chain_do() {
    assert_eq!(BlockKind::Signal(s("eq")).processor().to_string(), "fts:eq");
    for text in [
        "clap:com.valhalla.supermassive",
        "vst3:ABCD",
        "vst:ReaEQ",
        "au:aufx",
        "lv2:urn:x",
        "js:utility/volume",
        "fts:reverb",
    ] {
        let id = PluginId::parse(text).expect("an id");
        assert_eq!(BlockKind::from_processor(&id, "Name").processor(), id, "{text}");
    }
}

#[test]
fn a_block_parameter_is_an_address_and_back() {
    let p = BlockParameter::new("Kick/In", "tone.eq", &ParameterId::name("band.7.freq"));
    let address = p.address(Holder::Track(3));
    assert_eq!(address, Address::new(Holder::Track(3), "Kick/In|tone.eq|band.7.freq"));
    assert_eq!(BlockParameter::from_address(&address), Some(p));
    assert_eq!(BlockParameter::from_address(&Address::new(Holder::Track(3), "volume")), None);
    assert_eq!(BlockParameter::from_address(&Address::new(Holder::Track(3), 7)), None);
    assert_eq!(BlockParameter::from_address(&Address::new(Holder::Track(3), "a||c")), None);
}

#[test]
fn parameter_keys_are_names_or_decimal_numbers() {
    assert_eq!(parameter_key(&ParameterId::Number(1407)), "1407");
    assert_eq!(parameter_id("1407"), ParameterId::Number(1407));
    assert_eq!(parameter_id("0"), ParameterId::Number(0));
    assert_eq!(parameter_id("007"), ParameterId::name("007"));
    assert_eq!(parameter_id("threshold"), ParameterId::name("threshold"));
}

/// An older song has a built-in's value under its place in the list, as a
/// position; a name's is plain, and wins as it does when it plays.
#[test]
fn a_block_holds_a_value_by_name_or_by_place() {
    let named = |id: &str| Parameter::new(ParameterId::name(id), id, Unit::Hertz, 20.0, 220.0, 100.0);
    let list = [named("low"), named("high")];
    let mut block = Block::signal("1", "eq");
    assert_eq!(block.held(&list, 1), None, "never set");
    block.params.insert("1".into(), 0.25);
    assert_eq!((block.held(&list, 0), block.held(&list, 1)), (None, Some(70.0)));
    block.params.insert("high".into(), 71.0);
    assert_eq!(block.held(&list, 1), Some(71.0));
    assert_eq!(block.held(&list, 2), None, "there's no such parameter");
    // A plug-in's own numbers aren't places, nor its values positions.
    let hosted = [1407, 1].map(|id| Parameter::new(ParameterId::Number(id), "Size", Unit::Hertz, 20.0, 220.0, 100.0));
    assert_eq!((block.held(&hosted, 0), block.held(&hosted, 1)), (None, Some(0.25)));
}

#[test]
fn a_newer_state_is_refused() {
    let mut state = SignalState::new(chain());
    assert!(state.clone().check_version().is_ok());
    state.version = STATE_VERSION + 1;
    assert_eq!(state.check_version(), Err(StateError::TooNew { found: 2, supported: 1 }));
}

#[test]
fn platforms_round_trip_through_json() {
    use crate::platform::{Platform, Platforms};
    assert!(Platforms::DESKTOP.contains(Platform::Linux));
    assert!(!Platforms::DESKTOP.contains(Platform::Ios));
    for set in [
        Platforms::ALL,
        Platforms::DESKTOP,
        Platforms::only(Platform::Ios).with(Platform::Web),
        Platforms::NONE,
    ] {
        let json = serde_json::to_string(&set).expect("writes");
        assert_eq!(serde_json::from_str::<Platforms>(&json).expect("reads"), set, "{json}");
    }
}

/// Moved from `signal-dsp` (`offline/mod.rs`) with `Analysis`.
#[test]
fn staleness_merges_ranges_and_waits_for_a_first_analysis() {
    let mut a = Analysis::default();
    a.mark_stale(Range::new(0.0, 1.0));
    assert_eq!(a.state, State::None, "nothing to be stale");
    a.state = State::Fresh;
    a.source_revision = Some("r1".into());
    a.range = Some(Range::new(0.0, 100.0));
    a.check_source("r1", None);
    assert_eq!(a.state, State::Fresh);
    a.check_source("r2", Some(Range::new(10.0, 12.0)));
    a.mark_stale(Range::new(11.0, 15.0));
    a.mark_stale(Range::new(50.0, 51.0));
    assert_eq!(a.state, State::Stale);
    assert_eq!(a.stale, [Range::new(10.0, 15.0), Range::new(50.0, 51.0)]);
}

mod properties {
    use proptest::prelude::*;

    use super::*;

    fn any_action() -> impl Strategy<Value = ChainAction> {
        let layer = prop::sample::select(vec!["Main", "Bus", "Nope"]).prop_map(s);
        let id = prop::sample::select(vec!["rescue.gate", "tone.eq", "tone.comp", "glue", "x"]).prop_map(s);
        prop_oneof![
            (layer.clone(), id.clone(), 0u32..5).prop_map(|(layer, id, at)| ChainAction::AddBlock {
                layer,
                block: Block::signal(id, "gain"),
                at: Some(at)
            }),
            (layer.clone(), id.clone()).prop_map(|(layer, block)| ChainAction::RemoveBlock { layer, block }),
            (layer.clone(), id.clone(), 0u32..5, prop::option::of(layer.clone())).prop_map(|(layer, block, to, to_layer)| {
                ChainAction::MoveBlock {
                    layer,
                    block,
                    to,
                    to_layer,
                }
            }),
            (layer.clone(), prop::option::of(layer.clone())).prop_map(|(layer, to)| ChainAction::SetLayerOutput { layer, to, output: 0 }),
            (layer.clone(), layer.clone()).prop_map(|(layer, to)| ChainAction::AddLayerSend {
                layer,
                send: LayerSend::to(to, 0.0)
            }),
            layer.clone().prop_map(|layer| ChainAction::RemoveLayer { layer }),
            (layer.clone(), prop::sample::select(vec!["In", "Bus", "Main"]))
                .prop_map(|(layer, name)| ChainAction::RenameLayer { layer, name: s(name) }),
            (layer, id).prop_map(|(layer, id)| ChainAction::CreateModule {
                layer,
                module: s("m"),
                name: s("M"),
                blocks: vec![id]
            }),
        ]
    }

    proptest! {
        /// Whatever is allowed leaves a chain that keeps its rule: no
        /// action makes a dangling reference, a loop or a repeated id.
        #[test]
        fn every_allowed_action_keeps_the_rule(actions in prop::collection::vec(any_action(), 0..24)) {
            let mut chain = chain();
            for action in &actions {
                if let Ok(next) = chain.apply(action) {
                    prop_assert_eq!(next.check(), Ok(()), "{:?}", action);
                    chain = next;
                }
            }
        }
    }
}

#[test]
fn a_preset_owner_reads_as_the_project_s_owner_does() {
    let owners = [
        crate::Owner::Track(3),
        crate::Owner::Input(3),
        crate::Owner::Item(9),
        crate::Owner::Master,
        crate::Owner::Monitoring,
    ];
    let json = serde_json::to_string(&owners).unwrap();
    assert_eq!(json, r#"[{"track":3},{"input":3},{"item":9},"master","monitoring"]"#);
}

mod patches {
    use alloc::{string::String, vec};

    use crate::{Block, Chain, Patches};

    fn three() -> Patches {
        let patch = |id: &str| (String::from(id), Chain::serial(id, vec![Block::signal("g", "gain")]));
        Patches {
            patches: vec![patch("a"), patch("b"), patch("c")],
            playing: "b".into(),
        }
    }

    #[test]
    fn the_patch_named_plays_first_else_the_first() {
        let mut patches = three();
        assert_eq!(patches.playing_place(), 1);
        patches.playing = "gone".into();
        assert_eq!(patches.playing_place(), 0);
        assert_eq!(patches.place("c"), Some(2));
        assert_eq!(patches.place("z"), None);
    }

    #[test]
    fn a_patch_value_picks_by_place_rounded_and_held_in_range() {
        let patches = three();
        assert_eq!(patches.picked(0.0), Some(0));
        assert_eq!(patches.picked(1.4), Some(1));
        assert_eq!(patches.picked(1.6), Some(2));
        assert_eq!(patches.picked(9.0), Some(2), "held to the last");
        assert_eq!(patches.picked(-3.0), Some(0));
        assert_eq!(patches.picked(f64::NAN), Some(0));
        assert_eq!(Patches::default().picked(1.0), None, "none to pick");
    }

    /// The block's state is the form Signal Live's sessions saved.
    #[test]
    fn its_json_is_the_saved_form() {
        let text = serde_json::to_string(&three()).expect("serializes");
        assert!(text.starts_with("{\"patches\":[[\"a\","), "{text}");
        assert!(text.ends_with(",\"playing\":\"b\"}"), "{text}");
        assert_eq!(serde_json::from_str::<Patches>(&text).expect("reads"), three());
    }
}

mod delay_times;
mod macros;
mod notes;
mod old_data;

#[test]
fn grouped_changes_save_editor_state_without_losing_other_parameters() {
    let edit = |value| ChainAction::EditBlock {
        layer: s("Main"),
        block: s("tone.comp"),
        changes: vec![(s("mix"), 0.5), (s("gain"), value)],
        editor: Some(s("comparison")),
    };
    let chain = run(edit(3.0));
    let slot = block(&chain, "Main", "tone.comp");
    assert_eq!(slot.state.as_deref(), Some("comparison"));
    assert_eq!((slot.params["ratio"], slot.params["mix"], slot.params["gain"]), (4.0, 0.5, 3.0));
    assert!(matches!(refused(edit(f64::NAN)), SignalError::NotFinite { .. }));
}
