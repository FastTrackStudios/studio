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

/// The setlists and their songs, in the folders every Studio app reads.
#[must_use]
pub fn setlists(songs: PathBuf, setlists: PathBuf) -> setlist::SetlistStoreRef {
    std::sync::Arc::new(setlist_files::FolderStore::new(setlist_files::Folders { songs, setlists }))
}

/// Where the piano is: `KEYFLOW_PIANO`, else the content folder's; in a
/// phone's app, beside the program (scripts/bundle/ios.sh puts it there).
#[must_use]
pub fn piano_pack() -> PathBuf {
    std::env::var_os("KEYFLOW_PIANO").map_or_else(
        || {
            if cfg!(target_os = "ios") {
                let program = std::env::current_exe().unwrap_or_default();
                return program.with_file_name("piano").join("Salamander Grand.signalpack");
            }
            dirs::data_dir()
                .unwrap_or_default()
                .join("FastTrackStudio/content/Salamander Grand.signalpack")
        },
        PathBuf::from,
    )
}

#[cfg(test)]
mod tests;
