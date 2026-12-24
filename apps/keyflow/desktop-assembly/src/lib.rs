//! What Keyflow has of this computer beside its window: where the piano's
//! pack is ([`piano_pack`]; the engine that plays it is the app's).
//!
//! And each chart's shared document ([`live`]): its copy and session host
//! on the user's own carrier, hosted or joined.
//!
//! And the MIDI keyboards plugged in ([`keyboards`](fn@keyboards)), heard
//! for note input.
//!
//! And the chart as a file or on paper ([`paper`]).

mod keyboards;
pub mod live;
pub mod memory;
pub mod paper;

use std::path::PathBuf;

pub use keyboards::keyboards;

/// Where the piano is: `KEYFLOW_PIANO`, else the content folder's.
#[must_use]
pub fn piano_pack() -> PathBuf {
    std::env::var_os("KEYFLOW_PIANO").map_or_else(
        || {
            dirs::data_dir()
                .unwrap_or_default()
                .join("FastTrackStudio/content/Salamander Grand.signalpack")
        },
        PathBuf::from,
    )
}

#[cfg(test)]
mod tests;
