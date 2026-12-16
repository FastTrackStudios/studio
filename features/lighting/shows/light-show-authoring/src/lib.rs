//! Turning a song into a light show.
//!
//! The offline half of the lighting domain's old `daw` feature
//! (`ignition-daw`): it takes a song's shape — sections, tempo, lyrics —
//! and produces the cues, effects and triggers that light it
//! ([`generate`], [`mib`]), holds the result to the cue-design guide with
//! [`lint`], merges hand edits back over a regenerated show ([`draft`]),
//! and places a synced `.lrc` on the song's bars ([`lyrics`]).
//!
//! What stayed behind: reading a song's shape from a REAPER project or
//! an Ableton Live set (`reaper`, `ableton`, and the hit chart read from a
//! project's MIDI, `chart`) goes to project import; following a playhead
//! live (`transport`, `beat_clock`, `timecode`) goes to the transport
//! link; the binaries go to an app. The musical vocabulary is `song-map`.

pub mod draft;
pub mod generate;
pub mod lint;
pub mod lyrics;
pub mod mib;

pub use draft::{Edits, merge, reposition, reposition_from_sidecar};
pub use generate::{Kind, Roles, generate};
pub use mib::{set_class_timing, set_mib};

#[cfg(test)]
mod tests;
