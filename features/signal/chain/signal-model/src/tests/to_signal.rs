//! Old rig presets, read from their saved JSON, become `signal`'s presets:
//! plain values through each parameter's own range, the processor each
//! kind names, modules from the block library with their overrides.

use crate::block_kind::{BlockKind, HostChainRef, NamRef};
use crate::to_signal::{Unconvertible, block_presets, module_presets};
use crate::{
    Block, BlockParameterOverride, BlockType, Module, ModuleBlock, ModuleBlockSource, ModulePreset, ModuleSnapshot, ModuleType, Preset,
    PresetId, SignalChain, SignalNode, Snapshot, SnapshotId, seed_id,
};
use macro_modulation::{BlockParameter, ParameterRange, Unit};

/// Through the saved form, as a library on disk had it.
fn reloaded<T: serde::Serialize + serde::de::DeserializeOwned>(old: &T) -> T {
    serde_json::from_str(&serde_json::to_string(old).expect("writes")).expect("an old preset reads")
}

fn comp_preset() -> Preset {
    let threshold = |db| BlockParameter::ranged("threshold", "Threshold", db, ParameterRange::linear(-60.0, 0.0, Unit::Decibels));
    let snap = |id: &str, name: &str, db| {
        Snapshot::new(
            SnapshotId::from_uuid(seed_id(id)),
            name,
            Block::from_parameters(vec![threshold(db)]),
        )
    };
    Preset::new(
        PresetId::from_uuid(seed_id("comp")),
        "Glue",
        BlockType::Compressor,
        snap("glue-default", "Default", -18.0),
        vec![snap("glue-hard", "Hard", -30.0)],
    )
}

#[test]
fn a_block_preset_and_its_snapshots_become_block_presets_with_plain_values() {
    let presets = block_presets(&reloaded(&comp_preset())).expect("converts");
    assert_eq!(presets.len(), 2);
    assert_eq!(
        (presets[0].id.0.as_str(), presets[0].name.as_str()),
        (seed_id("comp").to_string().as_str(), "Glue")
    );
    assert_eq!(presets[1].name, "Glue / Hard");
    assert_eq!(presets[0].block.kind.processor().to_string(), "fts:comp");
    assert!((presets[0].block.params["threshold"] - -18.0).abs() < 1e-4);
    assert!((presets[1].block.params["threshold"] - -30.0).abs() < 1e-4);
}

#[test]
fn each_kind_names_its_processor() {
    let mut nam = Block::from_parameters(vec![]);
    nam.kind = BlockKind::Nam {
        model: NamRef {
            model_path: "amp.nam".into(),
            model_id: None,
        },
    };
    let amp = Preset::with_default_snapshot(
        PresetId::from_uuid(seed_id("amp")),
        "Amp",
        BlockType::Amp,
        Snapshot::new(SnapshotId::from_uuid(seed_id("a")), "A", nam),
    );
    let block = &block_presets(&reloaded(&amp)).expect("converts")[0].block;
    assert_eq!(
        (block.kind.processor().to_string(), block.asset.as_ref().map(|a| a.path.as_str())),
        ("fts:nam".into(), Some("amp.nam"))
    );
    let mut chain = Block::from_parameters(vec![]);
    chain.kind = BlockKind::HostChain {
        chain: HostChainRef::default(),
    };
    let reaper = Preset::with_default_snapshot(
        PresetId::from_uuid(seed_id("r")),
        "R",
        BlockType::Custom,
        Snapshot::new(SnapshotId::from_uuid(seed_id("r1")), "R", chain),
    );
    assert!(matches!(
        block_presets(&reaper),
        Err(Unconvertible::NotOneProcessor { kind: "host-chain" })
    ));
}

#[test]
fn a_module_preset_takes_its_blocks_from_the_library_with_overrides() {
    let library = vec![comp_preset()];
    let by_preset = ModuleBlock::new(
        "comp",
        "Glue comp",
        BlockType::Compressor,
        ModuleBlockSource::PresetSnapshot {
            preset_id: PresetId::from_uuid(seed_id("comp")),
            snapshot_id: SnapshotId::from_uuid(seed_id("glue-hard")),
            saved_at_version: None,
        },
    )
    .with_overrides(vec![BlockParameterOverride::new("threshold", 0.5)]);
    let inline = ModuleBlock::new(
        "eq",
        "EQ",
        BlockType::Eq,
        ModuleBlockSource::Inline {
            block: Block::from_parameters(vec![BlockParameter::new("gain", "Gain", 0.25)]),
        },
    );
    let module = Module::from_blocks(vec![by_preset, inline]);
    let old = ModulePreset::new(
        crate::ModulePresetId::from_uuid(seed_id("dyn")),
        "Dynamics",
        ModuleType::Dynamics,
        ModuleSnapshot::new(crate::ModuleSnapshotId::from_uuid(seed_id("dyn-a")), "A", module),
        vec![],
    );
    let presets = module_presets(&reloaded(&old), &library).expect("converts");
    let p = &presets[0];
    assert_eq!(p.blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["comp", "eq"]);
    assert!(p.blocks.iter().all(|b| b.module.as_deref() == Some(p.module.id.as_str())));
    assert!(
        (p.blocks[0].params["threshold"] - -30.0).abs() < 1e-4,
        "the override, 0.5 of -60..0"
    );
    assert_eq!(p.blocks[0].name, "Glue comp");
    assert!(matches!(module_presets(&old, &[]), Err(Unconvertible::MissingPreset { .. })));
}

#[test]
fn a_parallel_module_is_refused() {
    let one = |id: &str| {
        ModuleBlock::new(
            id,
            id,
            BlockType::Delay,
            ModuleBlockSource::Inline {
                block: Block::from_parameters(vec![]),
            },
        )
    };
    let split = SignalChain::new(vec![SignalNode::Split {
        lanes: vec![SignalChain::serial(vec![one("a")]), SignalChain::serial(vec![one("b")])],
    }]);
    let old = ModulePreset::new(
        crate::ModulePresetId::from_uuid(seed_id("par")),
        "Par",
        ModuleType::Time,
        ModuleSnapshot::new(crate::ModuleSnapshotId::from_uuid(seed_id("par-a")), "A", Module::from_chain(split)),
        vec![],
    );
    assert!(matches!(module_presets(&old, &[]), Err(Unconvertible::Parallel { .. })));
}

#[test]
fn an_old_rig_delay_keeps_its_milliseconds() {
    let time = BlockParameter::ranged("time_l", "Time L", 420.0, ParameterRange::linear(1.0, 4_000.0, Unit::Milliseconds));
    let snapshot = Snapshot::new(SnapshotId::from_uuid(seed_id("echo")), "Echo", Block::from_parameters(vec![time]));
    let old = Preset::with_default_snapshot(PresetId::from_uuid(seed_id("delay")), "Echo", BlockType::Delay, snapshot);
    let params = &block_presets(&reloaded(&old)).expect("converts")[0].block.params;
    assert!((params["time_l"] - 420.0).abs() < 0.1);
    assert_eq!((params["time_sync"], params["div_l"], params["div_r"]), (0.0, 10.0, 10.0));
}
