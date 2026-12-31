//! The factory packages, carried in the binary: a released app has no
//! source tree to read them from. [`folder`] gives the folder to read:
//! the source folder in a debug build (so a saved edit redraws a running
//! window), else a copy unpacked once into a cache folder.

use std::cmp::Reverse;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The factory folder in the source tree.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/factory");

/// Files by their paths in the folder, with what is in them.
type Files = &'static [(&'static str, &'static [u8])];

/// Files of the folder, read when this is built: for a module in `factory/`,
/// from which the path is.
macro_rules! carried {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!("../../factory/", $path)))),*]
    };
}

mod amp_sim;
mod bass_enhancer;
mod cab;
mod comp;
mod de_esser;
mod delay;
mod drum_trigger;
mod eq;
mod gate;
mod limiter;
mod master_limiter;
mod mic_modeling;
mod modulation;
mod nam;
mod notes;
mod pitch;
mod pitch_correction;
mod reverb;
mod saturation;
mod transient;
mod unison;

/// Every factory file: each effect's are listed in a file of its own.
pub const FILES: &[Files] = &[
    amp_sim::FILES,
    bass_enhancer::FILES,
    cab::FILES,
    comp::FILES,
    de_esser::FILES,
    delay::FILES,
    drum_trigger::FILES,
    eq::FILES,
    gate::FILES,
    limiter::FILES,
    master_limiter::FILES,
    mic_modeling::FILES,
    modulation::FILES,
    nam::FILES,
    notes::FILES,
    pitch::FILES,
    pitch_correction::FILES,
    reverb::FILES,
    saturation::FILES,
    transient::FILES,
    unison::FILES,
];

/// The factory folder to read: `SOURCE` in a debug build on its own machine,
/// else what's carried, [`unpacked`]. A release build never reads `SOURCE`:
/// that folder moves on to other commits, whose packages don't fit it.
///
/// # Errors
/// A cache folder that can't be written.
pub fn folder(cache: &Path) -> Result<PathBuf, String> {
    let source = PathBuf::from(SOURCE);
    if cfg!(debug_assertions) && source.is_dir() {
        return Ok(source);
    }
    unpacked(&FILES.concat(), cache)
}

/// How the folders [`unpacked`] makes are named.
const UNPACKED: &str = "faces-factory-";

/// How many folders of other builds stay: a window of one may still be open.
const OTHERS: usize = 2;

/// `files` in a folder of `cache` named by what they say, written once: a
/// build with others writes its own and leaves these to a window still open.
/// All but the [`OTHERS`] used last are removed.
///
/// # Errors
/// A cache folder that can't be written.
pub fn unpacked(files: &[(&str, &[u8])], cache: &Path) -> Result<PathBuf, String> {
    let mut said = DefaultHasher::new();
    files.hash(&mut said);
    let at = cache.join(format!("{UNPACKED}{:016x}", said.finish()));
    for (path, bytes) in files {
        let file = at.join(path);
        if std::fs::read(&file).is_ok_and(|on_disk| on_disk == *bytes) {
            continue;
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    tidy(cache, &at);
    Ok(at)
}

/// Remove what other builds unpacked in `cache`, but for the [`OTHERS`] used
/// last. What can't be removed stays: it's in nobody's way.
fn tidy(cache: &Path, own: &Path) {
    // A folder's own time is when a build last started on it.
    let _ = File::open(own).and_then(|folder| folder.set_modified(SystemTime::now()));
    let mut others: Vec<PathBuf> = std::fs::read_dir(cache)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(UNPACKED))
        .map(|entry| entry.path())
        .filter(|at| at != own)
        .collect();
    others.sort_by_key(|at| Reverse(std::fs::metadata(at).and_then(|of| of.modified()).ok()));
    for old in others.iter().skip(OTHERS) {
        let _ = std::fs::remove_dir_all(old);
    }
}
