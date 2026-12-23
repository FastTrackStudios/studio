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
    /// Reading is what keeps the spectra measured. A parameter that shapes
    /// the tail having moved, it is worked out anew on a thread of its own,
    /// the last one told until it's ready (none before the first): the
    /// thread that draws never waits for it. Ask only for a panel that's
    /// drawn, never on the audio thread.
    #[must_use]
    pub fn feeds(&self, dt_s: f64) -> Vec<(String, Vec<f64>)> {
        let tail = self.tails.lock().clone().latest(self.asked());
        feeds(&self.spectra().read(dt_s), tail.as_ref())
    }
}

fn feeds(spectra: &SpectraFrame, tail: Option<&Tail>) -> Vec<(String, Vec<f64>)> {
    let levels = |db: &[f32]| db.iter().copied().map(f64::from).collect();
    let seconds = |s: f32| f64::from(s).min(LONGEST_TAIL_S);
    let mut feeds = vec![
        ("spectrum".into(), levels(&spectra.output)),
        ("spectrum_input".into(), levels(&spectra.input)),
        ("spectrum_wet".into(), levels(&spectra.wet)),
    ];
    if let Some(tail) = tail {
        feeds.push(("tail_curve".into(), tail.seconds.iter().copied().map(seconds).collect()));
        feeds.push(("tail_seconds".into(), vec![seconds(tail.overall)]));
    }
    feeds
}
