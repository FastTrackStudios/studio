//! Where the viewer finds what is not in this crate: the GDTF profiles.
//!
//! Old Studio kept them in `crates/studio-engine/lighting/data/gdtf`;
//! `lighting-data` carries them, unchanged, in its `data/gdtf` (and
//! `data/gdtf/generated`). The viewer looks, in order, at `--gdtf-dir`
//! (`set_gdtf_dir`), `$VISUALIZER_3D_GDTF`, `data/gdtf` under the working
//! directory, and `lighting-data`'s `data/gdtf`. Without profiles every
//! fixture still draws, from its category's mesh.

use std::path::PathBuf;
use std::sync::OnceLock;

// layout:allow(static) `--gdtf-dir`, set once at start-up by the program
static GDTF_DIR: OnceLock<PathBuf> = OnceLock::new();

/// `--gdtf-dir`: where the profiles are, over every other place. Only the
/// first call counts.
pub fn set_gdtf_dir(dir: PathBuf) {
    let _ = GDTF_DIR.set(dir);
}

/// The folder of `.gdtf` profiles, the first of the places above that is
/// a directory.
#[must_use]
pub fn gdtf_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.extend(GDTF_DIR.get().cloned());
    candidates.extend(std::env::var_os("VISUALIZER_3D_GDTF").map(PathBuf::from));
    candidates.push(PathBuf::from("data/gdtf"));
    candidates.push(lighting_data::root().join("data/gdtf"));
    candidates.into_iter().find(|d| d.is_dir())
}
