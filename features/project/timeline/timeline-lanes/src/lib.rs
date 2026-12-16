//! The shared timeline: what every app's timeline has, whatever its lanes.
//! The ruler, the song's sections and tempo on the bands over the lanes,
//! the play cursor, the lanes themselves, zoom and scroll, and seek; painted
//! by the arrangement's canvas (`arrangement-canvas`).
//!
//! It knows nothing of tracks, charts, notation or editing (a test checks
//! its tree has none of them: `tests/no_chart.rs`). Session draws its
//! arrangement with these parts (`timeline-view`); Ignition makes its two
//! lanes, the reference audio (`reference-lane`) and the lighting
//! (`lighting-lane`), and hands them to [`Timeline`].
//!
//! - [`Song`], [`Lane`], [`Item`] and [`lanes`]: the small model, built into
//!   what the canvas paints.
//! - [`bands`]: the regions, markers and tempo bands, and an app's own.
//! - [`gesture`]: seek, and the wheel's scroll and zoom, as pure functions.
//! - [`moving`]: a view moved here first, the document told after.
//! - [`painted`], [`slots`], [`waveform`]: pages drawn, and audio's
//!   waveform and an envelope painted into their slots.

pub mod bands;
pub mod gesture;
mod lane;
pub mod moving;
pub mod painted;
pub mod slots;
mod view;
pub mod waveform;

pub use self::lane::{Item, Lane, Layout, Song, bars, lanes, tempo_chips};
pub use self::view::{Press, Timeline};

/// A number that differs when any of `parts` does.
pub(crate) fn key_of(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests;
