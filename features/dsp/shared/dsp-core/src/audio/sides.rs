//! The spectrum of a sound before and after an effect, for its panel: the
//! audio thread keeps the last samples of both only while a panel looks,
//! and with nobody looking that costs one load a block.

use std::sync::Arc;

use super::spectrum::{Levels, Ring, window};
use super::watched::Watched;

/// How long a look lasts: longer than the slowest panel takes to look again,
/// also while the engine puts an edit into the mix and has no answer for it.
const LOOK_SECONDS: f64 = 3.0;
/// The points a panel's spectrum has.
const POINTS: usize = 480;

struct Shared {
    before: Ring,
    after: Ring,
    watched: Watched,
    look: u32,
}

/// The audio thread's end.
pub struct Tap(Arc<Shared>, bool);

/// The panel's end.
#[derive(Clone)]
pub struct Reader {
    shared: Arc<Shared>,
    levels: Arc<Levels>,
}

/// Both ends for an effect that plays at `rate`.
#[must_use]
pub fn sides(rate: f64) -> (Tap, Reader) {
    let samples = window(rate);
    let shared = Arc::new(Shared {
        before: Ring::new(samples),
        after: Ring::new(samples),
        watched: Watched::default(),
        look: (LOOK_SECONDS * rate) as u32,
    });
    let levels = Arc::new(Levels::new(rate));
    (Tap(Arc::clone(&shared), false), Reader { shared, levels })
}

impl Tap {
    /// Whether a panel looks: asked once a block. One that begins to look
    /// finds silence, not what an earlier one saw. Real-time safe.
    #[must_use]
    pub fn is_watched(&mut self) -> bool {
        let watched = self.0.watched.is_watched();
        if watched && !self.1 {
            self.0.before.silence();
            self.0.after.silence();
        }
        self.1 = watched;
        watched
    }

    /// What went into a watched block. Real-time safe.
    pub fn before(&self, samples: impl IntoIterator<Item = f32>) {
        self.0.before.keep(samples);
    }

    /// What came out of it, `frames` long. Real-time safe.
    pub fn after(&self, samples: impl IntoIterator<Item = f32>, frames: usize) {
        self.0.after.keep(samples);
        self.0.watched.played(u32::try_from(frames).unwrap_or(u32::MAX));
    }
}

impl Reader {
    /// Look: `spectrum_input` and `spectrum`, dB, even in octaves.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        self.shared.watched.look(self.shared.look);
        [("spectrum_input", &self.shared.before), ("spectrum", &self.shared.after)]
            .map(|(name, ring)| (name.to_string(), self.levels.of(ring, POINTS).into_iter().map(f64::from).collect()))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_both_sides_while_somebody_looks() {
        const RATE: f64 = 48_000.0;
        let (mut tap, reader) = sides(RATE);
        assert!(!tap.is_watched(), "nobody looked yet");
        let silent = reader.feeds();
        assert!(silent.iter().all(|(_, db)| db.iter().all(|db| *db <= -119.0)));
        let tone = |hz: f64| move |i: usize| (core::f64::consts::TAU * hz * i as f64 / RATE).sin() as f32;
        for block in 0..16 {
            assert!(tap.is_watched());
            let at = block * 256..(block + 1) * 256;
            tap.before(at.clone().map(tone(440.0)));
            tap.after(at.map(tone(880.0)), 256);
        }
        let loudest = |name: &str| {
            let feeds = reader.feeds();
            let (_, db) = feeds.into_iter().find(|(n, _)| n == name).expect("a side");
            let at = (0..db.len()).max_by(|a, b| db[*a].total_cmp(&db[*b])).expect("points");
            20.0 * 1000_f64.powf(at as f64 / (db.len() - 1) as f64)
        };
        assert!((loudest("spectrum_input") / 440.0 - 1.0).abs() < 0.04);
        assert!((loudest("spectrum") / 880.0 - 1.0).abs() < 0.04);
        let silence = |tap: &mut Tap, seconds: f64| {
            for _ in 0..(seconds * RATE / 256.0) as usize {
                if tap.is_watched() {
                    tap.after((0..256).map(|_| 0.0), 256);
                }
            }
        };
        silence(&mut tap, 2.0);
        assert!(tap.is_watched(), "a slow edit doesn't end the look");
        silence(&mut tap, 1.5);
        assert!(!tap.is_watched(), "the last look was over three seconds ago");
    }
}
