//! Block presets: a block's parameters (and whether it's on), saved by
//! name per kind of block, one JSON file each under
//! `home()/presets/blocks/<kind>/<name>.json`. Saved atomically, as the
//! profile is; a deleted preset is kept aside, never removed.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{FileError, write_json};

/// What a block preset holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlockPreset {
    /// Values by parameter key, plain.
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub bypass: bool,
}

/// Where every kind's block presets are: `home()/presets/blocks`.
#[must_use]
pub fn root() -> PathBuf {
    crate::home().join("presets").join("blocks")
}

/// A preset's file: `<root>/<kind>/<name>.json`.
fn file(root: &Path, kind: &str, name: &str) -> PathBuf {
    root.join(kind).join(format!("{name}.json"))
}

/// Why a name can't be a preset's: empty, or not a plain file name.
fn check_name(name: &str) -> Result<(), FileError> {
    let bad = name.trim().is_empty() || name.contains(['/', '\\']) || name.starts_with('.');
    if bad {
        return Err(FileError::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{name:?} can't be a preset's name"))));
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

/// Preset `name` of kind `kind`.
pub fn load(root: &Path, kind: &str, name: &str) -> Result<BlockPreset, FileError> {
    Ok(serde_json::from_slice(&fs::read(file(root, kind, name))?)?)
}

/// Save `preset` as `name` (over one of that name).
pub fn save(root: &Path, kind: &str, name: &str, preset: &BlockPreset) -> Result<(), FileError> {
    check_name(name)?;
    write_json(&file(root, kind, name), preset)
}

/// Rename preset `from` to `to`; refused when `to` is taken.
pub fn rename(root: &Path, kind: &str, from: &str, to: &str) -> Result<(), FileError> {
    check_name(to)?;
    let target = file(root, kind, to);
    if target.exists() {
        return Err(FileError::Io(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("there's a preset called {to:?} already"))));
    }
    fs::rename(file(root, kind, from), target)?;
    Ok(())
}

/// Delete preset `name`: its file moved aside to
/// `<name>.json.deleted-<unix seconds>`, never removed.
pub fn delete(root: &Path, kind: &str, name: &str) -> Result<PathBuf, FileError> {
    let from = file(root, kind, name);
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let kept = from.with_extension(format!("json.deleted-{seconds}"));
    fs::rename(&from, &kept)?;
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(gain: f64) -> BlockPreset {
        BlockPreset { params: BTreeMap::from([("gain".to_owned(), gain)]), bypass: false }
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
    }

    #[test]
    fn a_name_that_isnt_a_plain_file_name_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "  ", "../x", "a/b", ".hidden"] {
            assert!(save(dir.path(), "eq", bad, &BlockPreset::default()).is_err(), "{bad:?}");
        }
    }
}
