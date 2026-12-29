//! Whether anybody is looking: a panel's reader arms it, the audio thread
//! asks it before it measures anything for a panel, and it runs out by
//! itself when the reader stops. One relaxed load a block while nobody
//! looks.

use std::sync::atomic::{AtomicU32, Ordering};

/// How long a look lasts: longer than the slowest panel takes to look again,
/// also while the engine puts an edit into the mix, renders ahead (2 s at
/// most) and has no answer for it. A look that ran out while its panel is
/// open would empty the picture on screen.
const LOOK_SECONDS: f64 = 3.0;

/// A look's length in frames at `rate`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const fn look_frames(rate: f64) -> u32 {
    (LOOK_SECONDS * rate) as u32
}

/// Frames of measuring left before the audio thread stops.
#[derive(Debug, Default)]
pub struct Watched(AtomicU32);

impl Watched {
    /// Measured for `frames` from the start (0: not until somebody looks).
    #[must_use]
    pub const fn new(frames: u32) -> Self {
        Self(AtomicU32::new(frames))
    }

    /// The reader looked: measure for the next `frames`. Read again before
    /// they run out.
    pub fn look(&self, frames: u32) {
        self.0.store(frames, Ordering::Relaxed);
    }

    /// Whether to measure now (the audio thread's question).
    #[must_use]
    pub fn is_watched(&self) -> bool {
        self.0.load(Ordering::Relaxed) > 0
    }

    /// `frames` were played. A look landing between the load and the store
    /// is lost for a block at most: the reader looks again at its next frame.
    pub fn played(&self, frames: u32) {
        let left = self.0.load(Ordering::Relaxed);
        if left > 0 {
            self.0.store(left.saturating_sub(frames), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Watched;

    #[test]
    fn it_runs_out_when_nobody_looks_again() {
        let watched = Watched::default();
        assert!(!watched.is_watched());
        watched.look(100);
        watched.played(64);
        assert!(watched.is_watched());
        watched.played(64);
        assert!(!watched.is_watched());
        watched.look(100);
        assert!(watched.is_watched());
    }
}
