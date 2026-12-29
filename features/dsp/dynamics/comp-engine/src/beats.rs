//! Where the song's beats fall in a block, for the panel's trace.

use dynamics_dsp::trace::{BAR, BEAT, NONE};
use transport::Run;

/// Whether a beat or a bar begins in `runs`, at `rate`.
pub(crate) fn beat_in(runs: &[Run], rate: f64) -> u8 {
    let one = |run: &Run| {
        if !run.playing {
            return NONE;
        }
        let beat = 4.0 / f64::from(run.meter.denominator.max(1));
        let [from, to] = [0, run.frames].map(|n| run.quarters_at(run.exact(n), rate) / beat);
        // One a rounding error past is that one.
        let next = (from - 1e-6).ceil();
        match next < to - 1e-6 {
            false => NONE,
            true if next.rem_euclid(f64::from(run.meter.numerator.max(1))) < 0.5 => BAR,
            true => BEAT,
        }
    };
    runs.iter().map(one).max().unwrap_or(NONE)
}
