//! The drum sounds on this computer, for a kit's window.

use sound_layers::{Articulation, Sound};

/// All of them. Reads folders: not on a window's thread.
#[must_use]
pub fn sounds() -> Vec<Sound> {
    sound_layers_engine::drum_sounds()
}

/// What `pack` can play.
///
/// # Errors
///
/// Why not, in words.
pub fn articulations(pack: &str) -> Result<Vec<Articulation>, String> {
    sound_layers_engine::articulations(pack).map_err(|why| why.to_string())
}
