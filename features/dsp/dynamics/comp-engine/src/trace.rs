//! The trace a panel draws across its whole width: levels in and out, the
//! gain between, and where the beats fell. Kept whether anybody looks or
//! not, so a panel opens on what was just played.

use std::sync::atomic::{AtomicU8, Ordering};

use dynamics_dsp::history::{FINE_POINTS, FINE_SECONDS, History, Pace, Point};
use transport::Run;

/// What a point of the beats says.
const NONE: u8 = 0;
const BEAT: u8 = 1;
const BAR: u8 = 2;

/// Written by the audio thread, read by a panel, both without waiting.
pub(crate) struct Trace {
    points: History<FINE_POINTS>,
    beats: [AtomicU8; FINE_POINTS],
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            points: History::default(),
            beats: std::array::from_fn(|_| AtomicU8::new(NONE)),
        }
    }
}

impl Trace {
    /// Take in a block that began `begun` points. For the audio thread.
    pub fn play(&self, begun: usize, block: Point, beat: u8) {
        let places = self.points.places(begun);
        let newest = *places.end();
        for place in places {
            let at = &self.beats[place % FINE_POINTS];
            if begun > 0 {
                at.store(NONE, Ordering::Relaxed);
            }
            if place == newest {
                at.fetch_max(beat, Ordering::Relaxed);
            }
        }
        self.points.play(begun, block);
    }

    /// These by the names a face's meters bind (`effect-schemas`): dB, the
    /// oldest first, and where a beat (1) and a bar (2) began.
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let points = self.points.read();
        let oldest = self.points.newest() + 1;
        // A broken sample has no level to draw: a point like one of silence.
        let of = |f: fn(&Point) -> f32| {
            let drawn = |p: &Point| Some(f(p)).filter(|db| db.is_finite());
            points
                .iter()
                .map(|p| f64::from(drawn(p).unwrap_or(f(&Point::default()))))
                .collect::<Vec<_>>()
        };
        let beats = (0..FINE_POINTS).map(|i| f64::from(self.beats[(oldest + i) % FINE_POINTS].load(Ordering::Relaxed)));
        [
            ("input_trace", of(|p| p.input_db)),
            ("output_trace", of(|p| p.output_db)),
            ("gain_reduction_trace", of(|p| -p.reduction_db)),
            ("beat_trace", beats.collect()),
        ]
        .map(|(name, values)| (name.to_string(), values))
        .into()
    }
}

pub(crate) fn pace(rate: f64) -> Pace {
    Pace::over(rate, FINE_SECONDS, FINE_POINTS)
}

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
