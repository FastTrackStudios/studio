//! Block presets: a block's parameters (and whether it's on), saved by
//! name per kind of block, one JSON file each under
//! `home()/presets/blocks/<kind>/<name>.json`; module presets (the blocks
//! a module sets) the same way under `home()/presets/modules/<module>/`.
//! Saved atomically, as the profile is; a deleted preset is kept aside,
//! never removed.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::de::DeserializeOwned;
use signal::{Block, Since};
use signal_performance::{PresetError, presets::BlockPreset};

use crate::write_json;

/// Any other failure, as the contract's error.
fn files(why: impl std::fmt::Display) -> PresetError {
    PresetError::Files { why: why.to_string() }
}

/// A preset's file: `<root>/<kind>/<name>.json`.
fn file(root: &Path, kind: &str, name: &str) -> PathBuf {
    root.join(kind).join(format!("{name}.json"))
}

/// Why a name can't be a preset's: empty, or not a plain file name.
pub(crate) fn check_name(name: &str) -> Result<(), PresetError> {
    let bad = name.trim().is_empty() || name.contains(['/', '\\']) || name.starts_with('.');
    if bad {
        return Err(PresetError::BadName { name: name.to_owned() });
    }
    Ok(())
}

/// The names of kind `kind`'s presets, in order.
#[must_use]
pub fn list(root: &Path, kind: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join(kind))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Preset `name` of kind `kind`. A delay's that gives a time and not
/// whether it's synced is from before a delay opened synced: it is in
/// milliseconds, and says so.
///
/// # Errors
///
/// It couldn't be read, or isn't a preset.
pub fn load(root: &Path, kind: &str, name: &str) -> Result<BlockPreset, PresetError> {
    let mut preset: BlockPreset = read(root, kind, name)?;
    if ["time_l", "time_r"].iter().any(|time| preset.params.contains_key(*time)) {
        let mut block = Block::signal(kind, kind);
        block.params = preset.params;
        block.state_delay_times(Since::Before);
        preset.params = block.params;
    }
    Ok(preset)
}

/// Preset `name` of kind (or module) `kind`, as a `T`: a block preset, a
/// module preset.
///
/// # Errors
///
/// It couldn't be read, or isn't a `T`.
pub fn read<T: DeserializeOwned>(root: &Path, kind: &str, name: &str) -> Result<T, PresetError> {
    serde_json::from_slice(&fs::read(file(root, kind, name)).map_err(files)?).map_err(files)
}

/// Save `preset` as `name` (over one of that name).
///
/// # Errors
///
/// A name that isn't a plain file name, or it couldn't be written.
pub fn save(root: &Path, kind: &str, name: &str, preset: &impl serde::Serialize) -> Result<(), PresetError> {
    check_name(name)?;
    write_json(&file(root, kind, name), preset).map_err(files)
}

/// The kinds (or modules) under `root` that have a folder, in order.
#[must_use]
pub fn kinds(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Rename preset `from` to `to`; refused when `to` is taken.
///
/// # Errors
///
/// `to` is taken or not a plain name, or the file couldn't be moved.
pub fn rename(root: &Path, kind: &str, from: &str, to: &str) -> Result<(), PresetError> {
    check_name(to)?;
    let target = file(root, kind, to);
    if target.exists() {
        return Err(PresetError::Taken { name: to.to_owned() });
    }
    fs::rename(file(root, kind, from), target).map_err(files)
}

/// Delete preset `name`: its file moved aside to
/// `<name>.json.deleted-<unix seconds>`, never removed.
///
/// # Errors
///
/// The file couldn't be moved aside.
pub fn delete(root: &Path, kind: &str, name: &str) -> Result<PathBuf, PresetError> {
    let from = file(root, kind, name);
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let kept = from.with_extension(format!("json.deleted-{seconds}"));
    fs::rename(&from, &kept).map_err(files)?;
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn preset(gain: f64) -> BlockPreset {
        BlockPreset {
            params: BTreeMap::from([("gain".to_owned(), gain)]),
            bypass: false,
        }
    }

    #[test]
    fn saved_presets_list_load_rename_and_delete_without_losing_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(list(root, "eq").is_empty());
        save(root, "eq", "Warm", &preset(2.0)).unwrap();
        save(root, "eq", "bright", &preset(-1.0)).unwrap();
        assert_eq!(list(root, "eq"), ["bright", "Warm"]);
        assert_eq!(load(root, "eq", "Warm").unwrap(), preset(2.0));
        save(root, "eq", "Warm", &preset(3.0)).unwrap();
        assert_eq!(load(root, "eq", "Warm").unwrap(), preset(3.0));
        assert!(rename(root, "eq", "Warm", "bright").is_err());
        rename(root, "eq", "Warm", "Warmer").unwrap();
        assert_eq!(list(root, "eq"), ["bright", "Warmer"]);
        let kept = delete(root, "eq", "bright").unwrap();
        assert!(kept.exists());
        assert_eq!(list(root, "eq"), ["Warmer"]);
        assert!(list(root, "comp").is_empty());
        assert_eq!(kinds(root), ["eq"]);
    }

    #[test]
    fn a_module_preset_keeps_its_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let mut delay = signal::Block::signal("delay", "delay");
        delay.params.insert("mix".into(), 0.3);
        delay.state_delay_times(Since::Now);
        let time = signal_performance::presets::ModulePreset {
            blocks: vec![delay, signal::Block::signal("verb", "reverb")],
        };
        save(dir.path(), "Time", "Ambience · Hall", &time).unwrap();
        assert_eq!(kinds(dir.path()), ["Time"]);
        assert_eq!(list(dir.path(), "Time"), ["Ambience · Hall"]);
        assert_eq!(
            read::<signal_performance::presets::ModulePreset>(dir.path(), "Time", "Ambience · Hall").unwrap(),
            time
        );
    }

    #[test]
    fn an_old_delay_preset_keeps_its_milliseconds() {
        let dir = tempfile::tempdir().unwrap();
        let write = |kind: &str, name: &str, json: &str| {
            fs::create_dir_all(dir.path().join(kind)).unwrap();
            fs::write(file(dir.path(), kind, name), json).unwrap();
        };
        write("delay", "Slap", r#"{"params": {"time_l": 110.0, "time_r": 110.0}}"#);
        let slap = load(dir.path(), "delay", "Slap").unwrap().params;
        assert_eq!(
            (slap["time_l"], slap["time_sync"], slap["div_l"], slap["div_r"]),
            (110.0, 0.0, 10.0, 10.0)
        );
        // One that sets no time leaves the block's as they are.
        write("delay", "Wetter", r#"{"params": {"mix": 0.6}}"#);
        assert_eq!(load(dir.path(), "delay", "Wetter").unwrap().params.len(), 1);
        // A module preset's blocks are read as any saved block.
        write(
            "Time",
            "Old",
            r#"{"blocks": [{"id": "delay", "kind": {"signal": "delay"}, "params": {"time_l": 420.0}}]}"#,
        );
        let time = read::<signal_performance::presets::ModulePreset>(dir.path(), "Time", "Old").unwrap();
        assert_eq!((time.blocks[0].params["time_sync"], time.blocks[0].params["div_l"]), (0.0, 10.0));
    }

    #[test]
    fn a_name_that_isnt_a_plain_file_name_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "  ", "../x", "a/b", ".hidden"] {
            assert!(save(dir.path(), "eq", bad, &BlockPreset::default()).is_err(), "{bad:?}");
        }
    }
}
