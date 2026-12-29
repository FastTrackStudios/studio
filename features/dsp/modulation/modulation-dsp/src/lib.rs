//! `modulation` — built-in modulation FX for signal (chorus / flanger / vibrato,
//! tremolo, wah, phaser).
//!
//! Facade over the DSP cores; downstream depends on `modulation`, never the
//! `*-dsp` crates. UI/profiles are opt-in features, wired when the plugin shell
//! lands.

pub mod chorus;
pub mod phaser;
pub mod picture;
pub mod profiles;
pub mod trem;
pub mod wah;
