//! What a panel draws of the reverb while it plays, by its feeds' names.

use reverb_dsp::algorithm::EngineTraits as _;
use reverb_dsp::{SpectraFrame, Tail};

use crate::ReverbController;

/// What a tail that holds for ever reads, s: the top of a panel's scale.
pub const LONGEST_TAIL_S: f64 = reverb::live::FOR_EVER_S;
/// What silence reads, dB.
const SILENT_DB: f64 = -120.0;

impl ReverbController {
    /// Its feeds now, `dt_s` seconds after they were last read: the three
    /// spectra, dB, the peak of the reverb alone since then (`wet`, dB, left
    /// and right), how long the tail rings at each of the spectra's
    /// frequencies and altogether, s (at most [`LONGEST_TAIL_S`]), and at
    /// each without its decay bands (`tail_plain`). `tail_span` is the
    /// shortest and longest its decay can be, s; none for a space whose
    /// decay isn't a time.
    ///
    /// Reading is what keeps the spectra measured. A parameter that shapes
    /// the tail having moved, it is worked out anew on a thread of its own,
    /// the last one told until it's ready (none before the first): the
    /// thread that draws never waits for it. Ask only for a panel that's
    /// drawn, never on the audio thread.
    #[must_use]
    pub fn feeds(&self, dt_s: f64) -> Vec<(String, Vec<f64>)> {
        let asked = self.asked();
        let plain = asked.without_bands();
        let tail = self.tails.lock().clone().latest(asked);
        // With no band on they are the same, worked out once.
        let without = if plain == asked {
            tail
        } else {
            self.tails_without_bands.lock().clone().latest(plain).or(tail)
        };
        let profile = self.values().profile();
        let span = profile.algorithm.t60_range(profile.variant);
        feeds(&self.spectra().read(dt_s), [tail, without], span)
    }
}

fn feeds(spectra: &SpectraFrame, [tail, without]: [Option<Tail>; 2], span: Option<(f64, f64)>) -> Vec<(String, Vec<f64>)> {
    let levels = |db: &[f32]| db.iter().copied().map(f64::from).collect();
    let seconds = |s: f32| f64::from(s).min(LONGEST_TAIL_S);
    let curve = |tail: &Tail| tail.seconds.iter().copied().map(seconds).collect();
    let db = |peak: f32| (20.0 * f64::from(peak).max(1e-9).log10()).max(SILENT_DB);
    let mut feeds = vec![
        ("spectrum".into(), levels(&spectra.output)),
        ("spectrum_input".into(), levels(&spectra.input)),
        ("spectrum_wet".into(), levels(&spectra.wet)),
        ("wet".into(), spectra.level.map(db).into()),
    ];
    if let Some((shortest, longest)) = span {
        feeds.push(("tail_span".into(), vec![shortest, longest]));
    }
    if let Some(without) = &without {
        feeds.push(("tail_plain".into(), curve(without)));
    }
    if let Some(tail) = &tail {
        feeds.push(("tail_curve".into(), curve(tail)));
        feeds.push(("tail_seconds".into(), vec![seconds(tail.overall)]));
    }
    feeds
}
