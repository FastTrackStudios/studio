//! Scores in and out: Finale `.musx` (decrypt, unzip, EnigmaXML to
//! MusicXML), MusicXML and Finale parts laid out page by page, and engraved
//! music read back out of vector PDFs.
//!
//! These were keyflow-lang's `musx` module and the engraver's `score` and
//! `pdfscore` modules; only the `kf` CLI uses them.

#![allow(
    // Ported as they were: clippy -D warnings flags style here that the old code carried as warnings.
    clippy::explicit_counter_loop,
    clippy::if_same_then_else,
    clippy::too_many_arguments,
    clippy::type_complexity,
)]
pub mod musx;
pub mod pdfscore;
pub mod score;

#[cfg(test)]
mod tests;
