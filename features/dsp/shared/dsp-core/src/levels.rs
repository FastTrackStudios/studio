//! The peaks into and out of one effect, for a meter on screen.
//!
//! Measured only while someone reads them: each read asks for the next
//! [`WATCH_FRAMES`], and an effect nobody looks at costs one load a block.
//! No message, no node and no change of the graph.

use core::sync::atomic::{AtomicU32, Ordering};

/// How long one read keeps the measuring going, frames.
pub const WATCH_FRAMES: u32 = 48_000;

/// What a silent side reads, dB.
pub const SILENT_DB: f32 = -120.0;

/// Which side of the effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    In = 0,
    Out = 1,
}

/// An effect's peaks, shared by the audio thread that measures them and
/// whoever shows them.
#[derive(Debug, Default)]
pub struct Levels {
    /// Frames still to measure.
    watched: AtomicU32,
    /// Each side's loudest sample since the last read, left and right.
    peaks: [[AtomicU32; 2]; 2],
}

impl Levels {
    /// Whether anyone reads them: the audio thread measures only then.
    #[must_use]
    pub fn watched(&self) -> bool {
        self.watched.load(Ordering::Relaxed) != 0
    }

    /// The audio thread heard `samples` on `side`. A mono sound is both
    /// channels: call it for each. Real-time safe.
    pub fn hear(&self, side: Side, channel: usize, samples: &[f32]) {
        let Some(peak) = self.peaks[side as usize].get(channel) else {
            return;
        };
        // `max` leaves a NaN out, and a positive float's bits sort as it does.
        let loudest = samples.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));
        peak.fetch_max(loudest.to_bits(), Ordering::Relaxed);
    }

    /// The audio thread has measured `frames` more.
    pub fn passed(&self, frames: usize) {
        let left = self.watched.load(Ordering::Relaxed);
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        // A read in between asks again next time it reads: 60 times a second.
        self.watched.store(left.saturating_sub(frames), Ordering::Relaxed);
    }

    /// The loudest samples since the last call, in then out, left and
    /// right (linear), and the measuring kept going.
    pub fn take(&self) -> [[f32; 2]; 2] {
        self.watched.store(WATCH_FRAMES, Ordering::Relaxed);
        self.peaks
            .each_ref()
            .map(|side| side.each_ref().map(|peak| f32::from_bits(peak.swap(0, Ordering::Relaxed))))
    }
}

/// How fast a shown peak falls, dB a second.
pub const FALL_DB_PER_SECOND: f32 = 40.0;

/// Peaks as a meter shows them, in dB: up at once, down at
/// [`FALL_DB_PER_SECOND`], so a read between two blocks doesn't blink.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown(pub [[f32; 2]; 2]);

impl Default for Shown {
    fn default() -> Shown {
        Shown([[SILENT_DB; 2]; 2])
    }
}

impl Shown {
    /// `seconds` later, `peaks` (linear) having been heard since.
    #[must_use]
    pub fn then(self, seconds: f32, peaks: [[f32; 2]; 2]) -> Shown {
        let mut shown = self.0;
        for (side, heard) in shown.iter_mut().zip(peaks) {
            for (db, peak) in side.iter_mut().zip(heard) {
                let heard = if peak > 1e-6 { 20.0 * libm::log10f(peak) } else { SILENT_DB };
                *db = (*db - FALL_DB_PER_SECOND * seconds.max(0.0)).max(heard).max(SILENT_DB);
            }
        }
        Shown(shown)
    }
}

/// [`Levels`] read by a window: several of its panels may read in one
/// frame, and all see the same.
#[cfg(feature = "std")]
#[derive(Debug, Default)]
pub struct Reader {
    levels: alloc::sync::Arc<Levels>,
    last: std::sync::Mutex<Option<(std::time::Instant, Shown)>>,
}

#[cfg(feature = "std")]
impl Reader {
    #[must_use]
    pub fn new(levels: alloc::sync::Arc<Levels>) -> Reader {
        Reader {
            levels,
            last: std::sync::Mutex::new(None),
        }
    }

    /// The levels now, dB: in then out, left and right.
    #[must_use]
    pub fn read(&self) -> [[f32; 2]; 2] {
        let mut last = self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        let (seconds, shown) = last.map_or((0.0, Shown::default()), |(at, shown)| ((now - at).as_secs_f32(), shown));
        let shown = shown.then(seconds, self.levels.take());
        *last = Some((now, shown));
        shown.0
    }
}
