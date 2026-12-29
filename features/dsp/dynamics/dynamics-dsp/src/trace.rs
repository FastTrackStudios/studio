//! The trace a panel draws across its whole width: levels in and out, the
//! gain between, and where the beats fell.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::history::{FINE_POINTS, FINE_SECONDS, History, Pace, Point};

/// What a point of the beats says.
pub const NONE: u8 = 0;
pub const BEAT: u8 = 1;
pub const BAR: u8 = 2;

/// Written by the audio thread, read by a panel, both without waiting.
pub struct Trace {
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

    /// Forget what was played. For the audio thread.
    pub fn clear(&self) {
        self.play(FINE_POINTS, Point::default(), NONE);
    }

    /// The gain change of the newest point, dB (positive is turned down).
    #[must_use]
    pub fn reduction_db(&self) -> f32 {
        self.points.latest().reduction_db
    }

    /// These by the names a face's meters bind (`effect-schemas`): dB, the
    /// oldest first, and where a beat (1) and a bar (2) began.
    #[must_use]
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

/// How fast a trace's points go by at `rate`.
#[must_use]
pub fn pace(rate: f64) -> Pace {
    Pace::over(rate, FINE_SECONDS, FINE_POINTS)
}
