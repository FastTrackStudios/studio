//! The Keyflow language: the chart parser and the formats it reads and
//! writes.
//!
//! The text parser and ChordPro are always here; MIDI, live performance and
//! chordsheet.com import and MusicXML are each behind a feature of the same
//! name. Finale is in `finale-import`, synced lyrics in
//! `lyric-alignment`, the language server in `apps/keyflow-lsp`.

#![allow(
    // Ported as they were: clippy -D warnings flags style here that the old code carried as warnings.
    clippy::double_must_use,
    clippy::explicit_counter_loop,
    clippy::field_reassign_with_default,
    clippy::if_same_then_else,
    clippy::large_enum_variant,
    clippy::manual_clamp,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::type_complexity,
)]
pub mod chordpro;
pub mod edit;
pub mod patterns;
mod source;
pub mod summary;
pub mod text;

#[cfg(feature = "chordsheet")]
pub mod chordsheet;
#[cfg(feature = "live")]
pub mod live;
#[cfg(feature = "midi")]
pub mod midi;
#[cfg(feature = "musicxml")]
pub mod musicxml;

pub use source::{IntoChart, KeyflowSourceError, parse, parse_document};

#[cfg(test)]
mod tests;
