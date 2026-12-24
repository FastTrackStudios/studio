//! Tempo (BPM) types

use facet::Facet;
use std::fmt;

/// Tempo in beats per minute (BPM)
///
/// Must be > 0. Typical range is 20-300 BPM, but can go up to 960 BPM in REAPER.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Facet)]
pub struct Tempo {
    pub bpm: f64,
}

impl Tempo {
    /// Create a tempo from BPM
    ///
    /// # Panics
    /// Panics if BPM is <= 0
    pub fn from_bpm(bpm: f64) -> Self {
        assert!(bpm > 0.0, "BPM must be positive, got {}", bpm);
        Self { bpm }
    }

    /// Try to create a tempo from BPM
    pub fn try_from_bpm(bpm: f64) -> Result<Self, String> {
        if bpm <= 0.0 {
            Err(format!("BPM must be positive, got {}", bpm))
        } else {
            Ok(Self { bpm })
        }
    }

    /// A tempo as a chart's text writes it: `96bpm`, `96`, or with the note
    /// it counts, `4.=72bpm` (dotted quarters), `8th=168`. Kept in quarter
    /// notes a minute whichever note it is said in.
    #[must_use]
    pub fn parse_text(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_suffix("bpm").or_else(|| text.strip_suffix("BPM")).unwrap_or(text).trim();
        let (quarters, beats) = match text.split_once('=') {
            Some((note, beats)) => (quarters_in(note.trim())?, beats.trim()),
            None => (1.0, text),
        };
        let beats = beats.parse::<f64>().ok().filter(|beats| beats.is_finite())?;
        Self::try_from_bpm(beats * quarters).ok()
    }

    /// This tempo as a chart in `numerator`/`denominator` writes it:
    /// `4.=72bpm` in 6/8, 9/8 and 12/8, which are counted in dotted
    /// quarters, `96bpm` in any other meter.
    #[must_use]
    pub fn to_text(self, meter: (u8, u8)) -> String {
        let rounded = |bpm: f64| (bpm * 100.0).round() / 100.0;
        if Self::counts_dotted_quarters(meter) {
            format!("4.={}bpm", rounded(self.bpm / 1.5))
        } else {
            format!("{}bpm", rounded(self.bpm))
        }
    }

    /// Whether `numerator`/`denominator` is counted in dotted quarters.
    #[must_use]
    pub const fn counts_dotted_quarters((numerator, denominator): (u8, u8)) -> bool {
        denominator == 8 && numerator > 3 && numerator.is_multiple_of(3)
    }

    /// Get the BPM value
    pub fn bpm(&self) -> f64 {
        self.bpm
    }

    /// Common tempo: 120 BPM
    pub const ONE_TWENTY: Self = Self { bpm: 120.0 };

    /// Minimum reasonable tempo: 1 BPM
    pub const ONE: Self = Self { bpm: 1.0 };

    /// Maximum REAPER tempo: 960 BPM
    pub const NINE_SIXTY: Self = Self { bpm: 960.0 };
}

/// How many quarter notes the note `name` lasts: `4`, `4th`, `4.`, `8th`…
fn quarters_in(name: &str) -> Option<f64> {
    let (name, dotted) = name.strip_suffix('.').map_or((name, false), |name| (name, true));
    let digits = name.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let value = digits.parse::<u32>().ok().filter(|value| matches!(value, 1 | 2 | 4 | 8 | 16))?;
    let quarters = 4.0 / f64::from(value);
    Some(if dotted { quarters * 1.5 } else { quarters })
}

impl Default for Tempo {
    fn default() -> Self {
        Self::ONE_TWENTY
    }
}

impl fmt::Display for Tempo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2} BPM", self.bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tempo_says_which_note_it_counts() {
        let quarters = |text| Tempo::parse_text(text).map(|tempo| tempo.bpm);
        assert_eq!(quarters("96bpm"), Some(96.0));
        assert_eq!(quarters("96"), Some(96.0));
        assert_eq!(quarters("4.=72bpm"), Some(108.0));
        assert_eq!(quarters("8th=168bpm"), Some(84.0));
        assert_eq!(quarters("2=60"), Some(120.0));
        for wrong in ["", "bpm", "5=60", "4.=", "4.=x", "0bpm", "inf"] {
            assert_eq!(quarters(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn it_is_written_in_the_meter_s_beat_and_reads_back() {
        for (bpm, meter, text) in [
            (108.0, (6, 8), "4.=72bpm"),
            (145.5, (12, 8), "4.=97bpm"),
            (108.0, (4, 4), "108bpm"),
            (92.5, (3, 8), "92.5bpm"),
        ] {
            assert_eq!(Tempo::from_bpm(bpm).to_text(meter), text);
            assert_eq!(Tempo::parse_text(text), Some(Tempo::from_bpm(bpm)));
        }
    }
}
