//! The factory packages, carried in the binary: a released app has no
//! source tree to read them from. [`folder`] gives the folder to read:
//! the source folder in a development build (so a saved edit redraws a
//! running window), else a copy unpacked once into a cache folder.

use std::path::{Path, PathBuf};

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
mod eq;
mod gate;
mod limiter;
mod master_limiter;
mod mic_modeling;
mod modulation;
mod nam;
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
    eq::FILES,
    gate::FILES,
    limiter::FILES,
    master_limiter::FILES,
    mic_modeling::FILES,
    modulation::FILES,
    nam::FILES,
    pitch::FILES,
    pitch_correction::FILES,
    reverb::FILES,
    saturation::FILES,
    transient::FILES,
    unison::FILES,
];

/// The factory folder to read: `SOURCE` when it is there (a development
/// build on its own machine), else `FILES` unpacked into `cache` under
/// this build's version (written once; a later build writes its own).
///
/// # Errors
/// A cache folder that can't be written.
pub fn folder(cache: &Path) -> Result<PathBuf, String> {
    let source = PathBuf::from(SOURCE);
    if source.is_dir() {
        return Ok(source);
    }
    let at = cache.join(format!("faces-factory-{}", env!("CARGO_PKG_VERSION")));
    for (path, bytes) in FILES.iter().copied().flatten() {
        let file = at.join(path);
        if std::fs::read(&file).is_ok_and(|on_disk| on_disk == *bytes) {
            continue;
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(at)
}
