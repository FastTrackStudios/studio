//! The preset library in folders: the contract's promises, and its files.

use std::path::{Path, PathBuf};

use crate::{PresetFiles, write_all};
use macro_modulation::{BlockParameter, ParameterRange, Unit};
use signal::{Block, Chain, Owner, PresetAction, PresetId, PresetLibrary, Presets};

/// A library whose factory set is `factory`, written to a folder that
/// lives as long as the test.
fn in_folders(factory: Presets) -> PresetFiles {
    let dir: &'static Path = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
    write_all(&dir.join("Factory"), &factory).unwrap();
    PresetFiles::open(Some(&dir.join("User")), Some(&dir.join("Factory")))
}

signal_conformance::suite!(in_folders);

fn chain() -> Chain {
    let mut eq = Block::signal("tone.eq", "eq");
    eq.params.insert("gain".into(), 3.0);
    Chain::serial("Kick", vec![Block::signal("rescue.gate", "gate"), eq])
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            out.extend(files(&entry.path()));
        } else {
            out.push(entry.path());
        }
    }
    out.sort();
    out
}

#[test]
fn a_saved_preset_is_a_readable_file_that_reads_back_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let library = PresetFiles::open(Some(dir.path()), None);
    library
        .apply(
            chain(),
            PresetAction::SaveChainPreset {
                id: PresetId::new("mine.kick"),
                name: "Kick: tight".into(),
                owner: Owner::Master,
            },
        )
        .unwrap();
    let written = files(dir.path());
    assert_eq!(
        written,
        [dir.path().join("Chains/Kick- tight.styx")],
        "named after the preset, made safe"
    );
    let text = std::fs::read_to_string(&written[0]).unwrap();
    assert!(
        text.starts_with("version 1\nid \"mine.kick\"\nname \"Kick: tight\"\nlevel chain\n"),
        "{text}"
    );
    assert!(
        text.contains(&session_text::value_text(&chain())),
        "the chain as a session writes it"
    );
    let again = PresetFiles::open(Some(dir.path()), None);
    assert_eq!(again.presets(), library.presets());
    assert!(again.unread().is_empty());
}

#[test]
fn rename_and_delete_touch_the_user_s_files_only() {
    let dir = tempfile::tempdir().unwrap();
    let library = PresetFiles::open(Some(dir.path()), None);
    let save = PresetAction::SaveBlockPreset {
        id: PresetId::new("mine.eq"),
        name: "Bright".into(),
        owner: Owner::Master,
        layer: "Main".into(),
        block: "tone.eq".into(),
    };
    library.apply(chain(), save).unwrap();
    library
        .apply(
            chain(),
            PresetAction::RenamePreset {
                id: PresetId::new("mine.eq"),
                name: "Brighter".into(),
            },
        )
        .unwrap();
    assert_eq!(files(dir.path()), [dir.path().join("Blocks/Brighter.styx")]);
    library
        .apply(
            chain(),
            PresetAction::DeletePreset {
                id: PresetId::new("mine.eq"),
            },
        )
        .unwrap();
    assert!(files(dir.path()).is_empty());
}

#[test]
fn old_studio_s_block_presets_read_where_they_lie_and_a_bad_file_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let threshold = |db| BlockParameter::ranged("threshold", "Threshold", db, ParameterRange::linear(-60.0, 0.0, Unit::Decibels));
    let snap = |id: &str, name: &str, db| {
        signal_model::Snapshot::new(
            signal_model::SnapshotId::from_uuid(signal_model::seed_id(id)),
            name,
            signal_model::Block::from_parameters(vec![threshold(db)]),
        )
    };
    let old = signal_model::Preset::new(
        signal_model::PresetId::from_uuid(signal_model::seed_id("comp")),
        "Glue",
        signal_model::BlockType::Compressor,
        snap("glue-default", "Default", -18.0),
        vec![snap("glue-hard", "Hard", -30.0)],
    );
    std::fs::write(dir.path().join("glue.json"), serde_json::to_string(&old).unwrap()).unwrap();
    std::fs::write(dir.path().join("broken.styx"), "version 1\nid \"x\"\n").unwrap();
    let library = PresetFiles::open(Some(dir.path()), None);
    let names: Vec<String> = library.presets().blocks.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["Glue", "Glue / Hard"], "each snapshot a preset of its own");
    assert_eq!(library.presets().blocks[0].block.params["threshold"], -18.0, "the plain value");
    let unread = library.unread();
    assert_eq!(unread.len(), 1, "{unread:?}");
    assert!(unread[0].contains("broken.styx") && unread[0].contains("`name` is missing"));
}

/// One of old Studio's files holds several presets: deleting or renaming
/// one leaves the others on disk.
#[test]
fn deleting_one_of_an_old_file_s_presets_keeps_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let snap = |id: &str, name: &str| {
        signal_model::Snapshot::new(
            signal_model::SnapshotId::from_uuid(signal_model::seed_id(id)),
            name,
            signal_model::Block::from_parameters(Vec::new()),
        )
    };
    let old = signal_model::Preset::new(
        signal_model::PresetId::from_uuid(signal_model::seed_id("comp")),
        "Glue",
        signal_model::BlockType::Compressor,
        snap("glue-default", "Default"),
        vec![snap("glue-hard", "Hard"), snap("glue-soft", "Soft")],
    );
    std::fs::write(dir.path().join("glue.json"), serde_json::to_string(&old).unwrap()).unwrap();
    let names = |library: &PresetFiles| -> Vec<String> {
        let mut names: Vec<String> = library.presets().blocks.iter().map(|p| p.name.clone()).collect();
        names.sort();
        names
    };
    let library = PresetFiles::open(Some(dir.path()), None);
    let id_of = |name: &str| {
        let presets = library.presets();
        let found = presets.blocks.iter().find(|p| p.name == name).expect("a preset");
        found.id.clone()
    };
    library
        .apply(
            Chain::serial("Rig", Vec::new()),
            PresetAction::DeletePreset { id: id_of("Glue / Hard") },
        )
        .unwrap();
    let rename = PresetAction::RenamePreset {
        id: id_of("Glue / Soft"),
        name: "Gentle".into(),
    };
    library.apply(Chain::serial("Rig", Vec::new()), rename).unwrap();
    assert_eq!(names(&library), ["Gentle", "Glue"]);
    let again = PresetFiles::open(Some(dir.path()), None);
    assert_eq!(names(&again), ["Gentle", "Glue"], "at the next launch too");
    assert!(again.unread().is_empty(), "{:?}", again.unread());
    assert!(dir.path().join("glue.json.old").exists(), "nothing is thrown away");
}
