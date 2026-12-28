//! What lies between the phrases of a recorded part, and where its notes start.
//!
//! - [`sounding`]: the stretches worth keeping (strip silence).
//! - [`played`]: which of several microphones anybody played on.
//! - [`between_phrases`]: silence, breaths, clicks and noise between sung phrases.
//! - [`attacks`]: where notes and words start, to the sample.
//! - [`zero_near`]: a quiet place to cut.
//!
//! Pure code: mono samples in, seconds from the first sample out.

mod attacks;
mod between;
mod frames;
mod keep;
mod spectrum;
#[cfg(test)]
mod tests;
mod zero;

pub use attacks::attacks;
pub use between::between_phrases;
#[doc(hidden)]
pub use frames::table;
pub use keep::{envelope, played, played_from, playing_levels, sounding, sounding_from};
pub use zero::zero_near;

/// What a stretch between phrases is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Nothing but the part's own quiet floor.
    Silence,
    /// The singer breathing.
    Breath,
    /// A mouth click or a tick, under about 15 ms.
    Click,
    /// Anything else: headphone bleed, rustle, hum.
    Noise,
}

/// One stretch between phrases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub kind: Kind,
    /// Seconds from the first sample.
    pub start: f64,
    /// Seconds from the first sample.
    pub end: f64,
    /// Its loudest sample, dBFS (-120 for digital silence).
    pub peak_db: f64,
    /// How sure the kind is, 0 to 1.
    pub sure: f64,
}

/// How [`sounding`] and [`between_phrases`] listen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The level (RMS, dBFS) sound starts at; it ends 6 dB lower.
    /// `None`: worked out from the part's own noise floor.
    pub threshold_db: Option<f64>,
    /// A gap shorter than this is kept, seconds.
    pub least_silence: f64,
    /// A sound shorter than this, with nothing near it, is not kept, seconds.
    pub least_sound: f64,
    /// Kept before a sound, seconds.
    pub before: f64,
    /// Kept after a sound, seconds.
    pub after: f64,
    /// 0 only the plainest breaths, 1 anything like one.
    pub breath_sensitivity: f64,
    /// 0 only the plainest clicks, 1 anything like one.
    pub click_sensitivity: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold_db: None,
            least_silence: 0.25,
            least_sound: 0.05,
            before: 0.03,
            after: 0.08,
            breath_sensitivity: 0.5,
            click_sensitivity: 0.5,
        }
    }
}

/// Whether there is anything to read.
fn readable(samples: &[f32], rate: f64) -> bool {
    !samples.is_empty() && rate.is_finite() && rate >= 1_000.0
}
