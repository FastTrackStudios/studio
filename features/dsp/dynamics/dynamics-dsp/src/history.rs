//! What a dynamics panel's trace is drawn from: the last [`SECONDS`] of
//! levels in and out and the gain change between, in [`POINTS`] points. A
//! point covers the same time whatever the block size and the sample rate.

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Points across a panel's trace. Faces bind to this many.
pub const POINTS: usize = 128;
/// The time they cover together: long enough to see a phrase and its
/// releases, short enough that one hit is several points wide. A point is
/// 31.25 ms.
pub const SECONDS: f64 = 4.0;
/// The same for a panel that draws its trace across a whole window: a point
/// is 15 ms, about two pixels.
pub const FINE_POINTS: usize = 480;
pub const FINE_SECONDS: f64 = 7.2;
/// No level at all, dB.
pub const NO_LEVEL_DB: f32 = -96.0;

/// Says when a point is full, by the frames played. The audio thread's own.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Frames a point covers, and those the newest has so far.
    point: f64,
    filled: f64,
}

impl Pace {
    #[must_use]
    pub fn new(rate: f64) -> Self {
        Self::over(rate, SECONDS, POINTS)
    }

    /// Of a trace of `points` over `seconds`.
    #[must_use]
    pub fn over(rate: f64, seconds: f64, points: usize) -> Self {
        Self {
            point: (rate * seconds / points as f64).max(1.0),
            filled: 0.0,
        }
    }

    /// `frames` more are played: how many points begin with them. None while
    /// they still go into the newest; several when a block is longer than a
    /// point. What a block is over by counts towards the next point, so a
    /// long run of blocks keeps exact time.
    #[must_use]
    pub fn begun(&mut self, frames: usize) -> usize {
        let mut begun = 0;
        while self.filled >= self.point {
            self.filled -= self.point;
            begun += 1;
        }
        self.filled += frames as f64;
        begun
    }
}

/// One point, dB: the loudest in and out, and the largest gain change
/// (positive is turned down, negative up) in its time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub input_db: f32,
    pub output_db: f32,
    pub reduction_db: f32,
}

impl Default for Point {
    fn default() -> Self {
        Self {
            input_db: NO_LEVEL_DB,
            output_db: NO_LEVEL_DB,
            reduction_db: 0.0,
        }
    }
}

impl Point {
    /// Both in one.
    #[must_use]
    fn and(self, other: Self) -> Self {
        Self {
            input_db: self.input_db.max(other.input_db),
            output_db: self.output_db.max(other.output_db),
            reduction_db: if other.reduction_db.abs() >= self.reduction_db.abs() {
                other.reduction_db
            } else {
                self.reduction_db
            },
        }
    }
}

/// The points, written by the audio thread and read by a panel, both
/// without waiting.
pub struct History<const N: usize = POINTS> {
    points: [[AtomicU32; 3]; N],
    newest: AtomicUsize,
}

impl<const N: usize> Default for History<N> {
    fn default() -> Self {
        let Point {
            input_db,
            output_db,
            reduction_db,
        } = Point::default();
        Self {
            points: core::array::from_fn(|_| [input_db, output_db, reduction_db].map(|db| AtomicU32::new(db.to_bits()))),
            newest: AtomicUsize::new(0),
        }
    }
}

impl<const N: usize> History<N> {
    /// The place of the newest point. A place is a point's for ever; it is
    /// kept at the place's remainder by `N`.
    #[must_use]
    pub fn newest(&self) -> usize {
        self.newest.load(Ordering::Acquire)
    }

    /// The places a block with `begun` new points ([`Pace::begun`]) covers.
    #[must_use]
    pub fn places(&self, begun: usize) -> core::ops::RangeInclusive<usize> {
        let newest = self.newest.load(Ordering::Relaxed);
        let last = newest + begun;
        (newest + begun.min(1)).max((last + 1).saturating_sub(N))..=last
    }

    /// Take in a block that began `begun` points. For the audio thread.
    pub fn play(&self, begun: usize, block: Point) {
        let places = self.places(begun);
        let last = *places.end();
        let point = if begun == 0 { self.at(last).and(block) } else { block };
        for place in places {
            let values = [point.input_db, point.output_db, point.reduction_db];
            for (to, db) in self.points[place % N].iter().zip(values) {
                to.store(db.to_bits(), Ordering::Relaxed);
            }
        }
        self.newest.store(last, Ordering::Release);
    }

    /// The newest point, still being played.
    #[must_use]
    pub fn latest(&self) -> Point {
        self.at(self.newest())
    }

    fn at(&self, place: usize) -> Point {
        let [input_db, output_db, reduction_db] = self.points[place % N]
            .each_ref()
            .map(|db| f32::from_bits(db.load(Ordering::Relaxed)));
        Point {
            input_db,
            output_db,
            reduction_db,
        }
    }

    /// The points, the oldest first. The newest is still being played.
    #[must_use]
    pub fn read(&self) -> [Point; N] {
        let oldest = self.newest() + 1;
        core::array::from_fn(|i| self.at(oldest + i))
    }
}
