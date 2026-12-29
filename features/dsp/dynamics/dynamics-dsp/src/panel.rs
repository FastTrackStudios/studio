//! What the panel of a level effect draws, measured only while one is open:
//! a [`Tap`] on the audio thread asks once a block whether anybody looks,
//! and with nobody looking that one load is all it costs.

use std::sync::Arc;

use dsp_core::audio::watched::Watched;

use crate::history::{NO_LEVEL_DB, Pace, Point};
use crate::trace::{NONE, Trace, pace};

/// How much sound a look lasts for: more than the engine ever renders ahead
/// in one go (2 s), and the slowest panel's wait. A look that ran out while
/// its panel was open would empty the history on screen.
const LOOK_SECONDS: f64 = 3.0;
/// How many of the trace's points the level now is the loudest of.
const HEARD_POINTS: usize = 4;

struct Shared {
    trace: Trace,
    watched: Watched,
    /// The frames a look lasts.
    look: u32,
}

/// The audio thread's end.
pub struct Tap {
    shared: Arc<Shared>,
    pace: Pace,
    watched: bool,
}

/// A panel's end: what was played since it began to look.
#[derive(Clone)]
pub struct Reader(Arc<Shared>);

/// Both ends for an effect that plays at `rate`.
#[must_use]
pub fn tap(rate: f64) -> (Tap, Reader) {
    let shared = Arc::new(Shared {
        trace: Trace::default(),
        watched: Watched::default(),
        look: (LOOK_SECONDS * rate) as u32,
    });
    let tap = Tap {
        shared: Arc::clone(&shared),
        pace: pace(rate),
        watched: false,
    };
    (tap, Reader(shared))
}

impl Tap {
    /// Whether a panel looks: asked once, before a block is played. One that
    /// begins to look finds silence before it, not what an earlier one saw.
    #[must_use]
    pub fn is_watched(&mut self) -> bool {
        let watched = self.shared.watched.is_watched();
        if watched && !self.watched {
            self.shared.trace.clear();
        }
        self.watched = watched;
        watched
    }

    /// A watched block of `frames` was played.
    pub fn play(&mut self, frames: usize, point: Point) {
        self.shared.trace.play(self.pace.begun(frames), point, NONE);
        self.shared.watched.played(u32::try_from(frames).unwrap_or(u32::MAX));
    }
}

impl Reader {
    /// Look: what the panel's meters bind, by their feeds' names.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        self.0.watched.look(self.0.look);
        let mut feeds = self.0.trace.feeds();
        // The loudest of the last few points: a level that doesn't flicker.
        let heard = feeds.iter().find(|(name, _)| name == "input_trace");
        let heard = heard.map_or(NO_LEVEL_DB.into(), |(_, points)| {
            points
                .iter()
                .rev()
                .take(HEARD_POINTS)
                .fold(f64::from(NO_LEVEL_DB), |high, db| high.max(*db))
        });
        feeds.push(("sidechain".into(), vec![heard]));
        let now = f64::from(-self.0.trace.reduction_db());
        feeds.push(("gain_reduction".into(), vec![if now.is_finite() { now } else { 0.0 }]));
        feeds
    }
}

/// The loudest sample of `channels`, dB.
#[must_use]
pub fn peak_db<'a>(channels: impl IntoIterator<Item = &'a [f32]>) -> f32 {
    let loudest = |peak: f32, samples: &[f32]| samples.iter().fold(peak, |peak, sample| peak.max(sample.abs()));
    db(channels.into_iter().fold(0.0, loudest))
}

/// `level` in dB, down to where nothing is drawn.
#[must_use]
pub fn db(level: f32) -> f32 {
    (20.0 * level.log10()).max(NO_LEVEL_DB)
}

/// How far a gain turns down, dB (up is negative).
#[must_use]
pub fn reduction_db(gain: f64) -> f32 {
    -20.0 * (gain.max(1e-6) as f32).log10()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::FINE_POINTS;

    const LOUD: Point = Point {
        input_db: -6.0,
        output_db: -18.0,
        reduction_db: 12.0,
    };

    const RATE: f64 = 48_000.0;

    /// Rendered without a panel looking in between.
    fn play_seconds(tap: &mut Tap, seconds: f64) {
        for _ in 0..(seconds * RATE / 1024.0).ceil() as usize {
            tap.play(1024, LOUD);
        }
    }

    fn feed(reader: &Reader, name: &str) -> Vec<f64> {
        let feeds = reader.feeds();
        feeds.into_iter().find(|(n, _)| n == name).expect("a feed").1
    }

    #[test]
    fn it_measures_while_somebody_looks_and_stops_after() {
        let (mut tap, reader) = tap(RATE);
        assert!(!tap.is_watched(), "nobody looked yet");
        let _ = reader.feeds();
        assert!(tap.is_watched());
        tap.play(1024, LOUD);
        assert_eq!(feed(&reader, "gain_reduction"), [-12.0]);
        assert_eq!(feed(&reader, "input_trace").last(), Some(&-6.0));
        assert_eq!(feed(&reader, "sidechain"), [-6.0], "what it is held against, now");
        play_seconds(&mut tap, 3.1);
        assert!(!tap.is_watched(), "the last look was over three seconds ago");
    }

    #[test]
    fn a_burst_rendered_ahead_keeps_the_history() {
        let (mut tap, reader) = tap(RATE);
        let _ = reader.feeds();
        assert!(tap.is_watched());
        tap.play(1024, LOUD);
        // An edit: the engine renders all it may ahead before the panel
        // looks again.
        play_seconds(&mut tap, 2.0);
        assert!(tap.is_watched());
        let _ = reader.feeds();
        assert!(tap.is_watched());
        let trace = feed(&reader, "output_trace");
        let kept = trace.iter().filter(|db| **db == -18.0).count();
        assert!(kept > FINE_POINTS / 4, "{kept} of {FINE_POINTS} points");
    }

    #[test]
    fn a_panel_opened_again_begins_with_silence() {
        let (mut tap, reader) = tap(RATE);
        let _ = reader.feeds();
        assert!(tap.is_watched());
        play_seconds(&mut tap, 3.1);
        assert!(!tap.is_watched());
        let _ = reader.feeds();
        assert!(tap.is_watched());
        assert_eq!(feed(&reader, "output_trace"), vec![f64::from(NO_LEVEL_DB); FINE_POINTS]);
    }

    #[test]
    fn levels_are_in_db_and_silence_has_a_floor() {
        assert!((peak_db([&[0.1_f32, -0.5][..], &[0.25][..]]) + 6.02).abs() < 0.01);
        assert_eq!(peak_db([&[0.0_f32; 4][..]]), NO_LEVEL_DB);
        assert!((reduction_db(0.5) - 6.02).abs() < 0.01);
        assert!(reduction_db(0.0).is_finite());
    }
}
