//! The multiband splitter's limits and a band's output controls, moved
//! from `multiband-dsp` so that a face needs no DSP.
//!
//! The splitter isn't an effect: with nothing run on its bands it sums back
//! to its input (magnitude-flat), so there is nothing to hear on its own and
//! no engine. An effect made multiband (a compressor or saturator per band)
//! names its crossovers among its own parameters; no plug-in or
//! `plugin-processors` table defines any yet, so this contract describes no
//! `parameters` of its own: only what any of them must keep to.
#![no_std]
#![forbid(unsafe_code)]

/// The most bands a splitter carries.
pub const MAX_BANDS: usize = 6;
/// The most crossovers: one between each pair of bands.
pub const MAX_CROSSOVERS: usize = MAX_BANDS - 1;
/// The lowest a crossover sits, Hz.
pub const MIN_CROSSOVER_HZ: f64 = 20.0;
/// The highest a crossover sits, as a fraction of the sample rate.
pub const MAX_CROSSOVER_OF_RATE: f64 = 0.45;
/// Two crossovers closer than this ratio (about a twelfth of an octave) are
/// one: the higher is dropped.
pub const MIN_CROSSOVER_RATIO: f64 = 1.06;

/// Where a crossover asked for at `hz` sits at `sample_rate`.
#[must_use]
pub fn crossover_hz(hz: f64, sample_rate: f64) -> f64 {
    hz.clamp(MIN_CROSSOVER_HZ, sample_rate * MAX_CROSSOVER_OF_RATE)
}

/// One band's output controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandControls {
    pub gain_db: f64,
    pub mute: bool,
    /// While any band is soloed, only soloed bands sound.
    pub solo: bool,
}

impl Default for BandControls {
    /// Unity, sounding.
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            mute: false,
            solo: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossover_is_held_between_20_hz_and_45_percent_of_the_rate() {
        assert_eq!(crossover_hz(5.0, 48_000.0), 20.0);
        assert_eq!(crossover_hz(1_000.0, 48_000.0), 1_000.0);
        assert_eq!(crossover_hz(30_000.0, 48_000.0), 21_600.0);
    }

    #[test]
    fn a_band_starts_at_unity_and_sounding() {
        assert_eq!(
            BandControls::default(),
            BandControls {
                gain_db: 0.0,
                mute: false,
                solo: false
            }
        );
        assert_eq!(MAX_CROSSOVERS + 1, MAX_BANDS);
    }
}
