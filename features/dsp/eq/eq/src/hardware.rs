//! The hardware models' stepped controls: the frequencies each position
//! selects and what it's called. The plug-in's `model` choices print these
//! labels; the engine reads the frequencies (old Studio's EQ shell at
//! `6985ad98f`, `pultec_low_freq` and the rest); `eq-dsp` checks a Pultec's
//! settings against them; the profiles step through them.
//!
//! The Neve's positions start with Off, which selects no frequency: its
//! `_HZ` tables are the positions after it.

pub const NEVE_HPF_HZ: &[f64] = &[50.0, 80.0, 160.0, 300.0];
pub const NEVE_HPF_LABELS: &[&str] = &["Off", "50 Hz", "80 Hz", "160 Hz", "300 Hz"];
pub const NEVE_LOW_HZ: &[f64] = &[35.0, 60.0, 110.0, 220.0];
pub const NEVE_LOW_LABELS: &[&str] = &["Off", "35 Hz", "60 Hz", "110 Hz", "220 Hz"];
pub const NEVE_MID_HZ: &[f64] = &[360.0, 700.0, 1_600.0, 3_200.0, 4_800.0, 7_200.0];
pub const NEVE_MID_LABELS: &[&str] = &["Off", "360 Hz", "700 Hz", "1.6 kHz", "3.2 kHz", "4.8 kHz", "7.2 kHz"];

pub const PULTEC_LOW_HZ: &[f64] = &[20.0, 30.0, 60.0, 100.0];
pub const PULTEC_LOW_LABELS: &[&str] = &["20 Hz", "30 Hz", "60 Hz", "100 Hz"];
pub const PULTEC_HIGH_BOOST_HZ: &[f64] = &[3_000.0, 4_000.0, 5_000.0, 8_000.0, 10_000.0, 12_000.0, 16_000.0];
pub const PULTEC_HIGH_BOOST_LABELS: &[&str] = &["3 kHz", "4 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz"];
pub const PULTEC_HIGH_ATTEN_HZ: &[f64] = &[5_000.0, 10_000.0, 20_000.0];
pub const PULTEC_HIGH_ATTEN_LABELS: &[&str] = &["5 kHz", "10 kHz", "20 kHz"];

pub const API_LOW_HZ: &[f64] = &[50.0, 100.0, 200.0, 400.0];
pub const API_LOW_LABELS: &[&str] = &["50 Hz", "100 Hz", "200 Hz", "400 Hz"];
pub const API_MID_HZ: &[f64] = &[400.0, 800.0, 1_500.0, 3_000.0, 5_000.0];
pub const API_MID_LABELS: &[&str] = &["400 Hz", "800 Hz", "1.5 kHz", "3 kHz", "5 kHz"];
pub const API_HIGH_HZ: &[f64] = &[5_000.0, 7_000.0, 10_000.0, 12_500.0, 15_000.0];
pub const API_HIGH_LABELS: &[&str] = &["5 kHz", "7 kHz", "10 kHz", "12.5 kHz", "15 kHz"];

/// Position `index` of a table, or `fallback` (the plug-in's default
/// position's frequency) past its end.
#[must_use]
pub fn step(table: &[f64], index: usize, fallback: f64) -> f64 {
    table.get(index).copied().unwrap_or(fallback)
}
