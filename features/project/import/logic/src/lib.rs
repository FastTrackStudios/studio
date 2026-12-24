// Lint debt: workspace flipped dead_code/unused to warn (task cleanup);
// this crate predates that — burn down separately.
#![allow(dead_code, unused)]

//! Logic Pro session file parser (`.logicx`) — pure Rust, no C dependencies.
//!
//! Parses `.logicx` bundle directories produced by Logic Pro (versions 10.4+
//! through 12.x), extracting project metadata, tracks, markers, tempo maps,
//! and summing groups.
//!
//! # Bundle structure
//!
//! A `.logicx` file is a **directory bundle**:
//!
//! ```text
//! MyProject.logicx/
//! ├── Resources/
//! │   └── ProjectInformation.plist   # creator version, variant names
//! └── Alternatives/
//!     ├── 000/                       # earliest saved alternative
//!     │   ├── MetaData.plist
//!     │   └── ProjectData
//!     └── NNN/                       # latest alternative (selected automatically)
//!         ├── MetaData.plist         # BPM, time sig, sample rate, key, track count
//!         └── ProjectData            # binary chunk stream
//! ```
//!
//! # Binary format
//!
//! `ProjectData` is a proprietary binary chunk stream beginning with a 24-byte
//! file header (magic `#G` / `0x2347`) followed by 36-byte chunk headers and
//! variable-length payloads.  The format is partially reverse-engineered from
//! the [cigol](https://gitlab.com/fastfourier666/cigol) project.
//!
//! # Supported features
//!
//! | Feature | Status |
//! |---------|--------|
//! | Project metadata (BPM, time sig, key, sample rate) | ✓ |
//! | Track names and kinds (from mixer Envi chunks) | ✓ partial |
//! | Arrange tracks: channel name, strip kind, fader, pan, colour index, plug-in inserts | ✓ ([`tracks`]) |
//! | Summing groups | ✓ partial |
//! | Chunk inventory | ✓ (always populated) |
//! | Arrangement markers | ✓ ([`timeline`]) |
//! | Tempo and meter maps | ✓ ([`timeline`]; [`timemap`] turns ticks into seconds and bars) |
//! | Audio clips (name, duration, source offset) | ✓ partial |
//! | Audio regions: file, track, position, start in file, length, fades; MIDI notes | ✓ ([`regions`]) |
//! | Take folders, takes and Quick Swipe comps, as playlists | ✓ ([`takes`]) |
//! | The whole session for a converter (`read_model`) | ✓ ([`model`]) |
//! | Automation | TODO |
//! | Write / export | TODO |
//!
//! # Example
//!
//! ```no_run
//! let session = logic::read_session("MyProject.logicx")?;
//!
//! println!("{}", logic::session_summary(&session));
//! for chunk in &session.chunks {
//!     println!("  {:?} @ {:#x} ({} bytes)", chunk.type_name, chunk.offset, chunk.data_len);
//! }
//! # Ok::<(), logic::LogicError>(())
//! ```
//!

#![deny(unsafe_code)]

pub mod convert;
pub mod error;
pub mod io;
pub mod model;
pub mod parse;
pub mod rec;
pub mod regions;
pub mod takes;
pub mod timeline;
pub mod timemap;
pub mod tracks;
pub mod types;

// ── Public API ────────────────────────────────────────────────────────────────

pub use convert::session_summary;
pub use error::{LogicError, LogicResult};
pub use io::read_session;
pub use types::{
    ClipKind, LogicChunk, LogicClip, LogicCompRange, LogicMarker, LogicMidiNote, LogicSession, LogicSummingGroup, LogicTake,
    LogicTakeFolder, LogicTempoEvent, LogicTrack, TrackKind,
};

#[cfg(test)]
mod tests;
