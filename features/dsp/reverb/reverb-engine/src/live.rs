//! What a panel draws of the reverb while it plays, by its feeds' names.

use reverb_dsp::{SpectraFrame, Tail};

use crate::ReverbController;

/// What a tail that holds for ever reads, s: the top of a panel's scale.
pub const LONGEST_TAIL_S: f64 = 120.0;

impl ReverbController {
    /// Its feeds now, `dt_s` seconds after they were last read: the three
    /// spectra, dB, and how long the tail rings at each of their frequencies
    /// and altogether, s (at most [`LONGEST_TAIL_S`]).
    ///
    /// Reading is what keeps the spectra measured, and works the tail out
    /// anew when a parameter or the tempo has moved
    /// ([`tail`](Self::tail)): ask only for a panel that's drawn, never on
    /// the audio thread.
    #[must_use]
    pub fn feeds(&self, dt_s: f64) -> Vec<(String, Vec<f64>)> {
        feeds(&self.spectra().read(dt_s), &self.tail())
    }
}

fn feeds(spectra: &SpectraFrame, tail: &Tail) -> Vec<(String, Vec<f64>)> {
    let levels = |db: &[f32]| db.iter().copied().map(f64::from).collect();
    let seconds = |s: f32| f64::from(s).min(LONGEST_TAIL_S);
    vec![
        ("spectrum".into(), levels(&spectra.output)),
        ("spectrum_input".into(), levels(&spectra.input)),
        ("spectrum_wet".into(), levels(&spectra.wet)),
        ("tail_curve".into(), tail.seconds.iter().copied().map(seconds).collect()),
        ("tail_seconds".into(), vec![seconds(tail.overall)]),
    ]
}
