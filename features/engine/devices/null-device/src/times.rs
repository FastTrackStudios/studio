//! How long each block took the engine, as the device saw it: every
//! callback's time into a histogram of one-microsecond buckets, and the
//! blocks that missed their deadline (woken late plus the time taken came
//! to more than the block lasts). Counted with atomics on the device's
//! thread; read, and reset, from any other.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Buckets of one microsecond: blocks up to this long are told apart, a
/// longer one counts in the last.
pub const BUCKETS: usize = 100_000;

/// The device's blocks, timed.
pub struct BlockTimes {
    buckets: Box<[AtomicU64]>,
    blocks: AtomicU64,
    missed: AtomicU64,
    incidents: AtomicU64,
    catching_up: AtomicBool,
    worst_ns: AtomicU64,
    busy_ns: AtomicU64,
    late_worst_ns: AtomicU64,
}

impl Default for BlockTimes {
    fn default() -> Self {
        Self {
            buckets: (0..BUCKETS).map(|_| AtomicU64::new(0)).collect(),
            blocks: AtomicU64::new(0),
            missed: AtomicU64::new(0),
            incidents: AtomicU64::new(0),
            catching_up: AtomicBool::new(false),
            worst_ns: AtomicU64::new(0),
            busy_ns: AtomicU64::new(0),
            late_worst_ns: AtomicU64::new(0),
        }
    }
}

/// What the blocks took, summed up: nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub blocks: u64,
    /// Blocks whose lateness and time together ran past the block's length.
    pub missed: u64,
    /// Runs of consecutive misses. One stall can leave many callbacks late.
    pub incidents: u64,
    pub p50_ns: u64,
    pub p99_ns: u64,
    pub p999_ns: u64,
    pub worst_ns: u64,
    pub mean_ns: u64,
    /// The latest a block was woken.
    pub late_worst_ns: u64,
}

impl BlockTimes {
    /// One block: woken `late_ns` after it was due, it took `took_ns`, and
    /// lasts `block_ns`. Real-time safe.
    pub fn record(&self, late_ns: u64, took_ns: u64, block_ns: u64) {
        let bucket = usize::try_from(took_ns / 1_000).unwrap_or(usize::MAX).min(BUCKETS - 1);
        self.buckets[bucket].fetch_add(1, Relaxed);
        self.blocks.fetch_add(1, Relaxed);
        self.busy_ns.fetch_add(took_ns, Relaxed);
        self.worst_ns.fetch_max(took_ns, Relaxed);
        self.late_worst_ns.fetch_max(late_ns, Relaxed);
        if late_ns.saturating_add(took_ns) > block_ns {
            self.missed.fetch_add(1, Relaxed);
            if !self.catching_up.swap(true, Relaxed) {
                self.incidents.fetch_add(1, Relaxed);
            }
        } else {
            self.catching_up.store(false, Relaxed);
        }
    }

    /// Forget every block so far (a warm-up). From the control side; a
    /// block recorded meanwhile may be half kept.
    pub fn reset(&self) {
        for bucket in &*self.buckets {
            bucket.store(0, Relaxed);
        }
        self.catching_up.store(false, Relaxed);
        for counter in [
            &self.incidents,
            &self.blocks,
            &self.missed,
            &self.worst_ns,
            &self.busy_ns,
            &self.late_worst_ns,
        ] {
            counter.store(0, Relaxed);
        }
    }

    /// Missed callbacks and distinct runs of misses, without scanning the histogram.
    #[must_use]
    pub fn deadline_counts(&self) -> (u64, u64) {
        (self.missed.load(Relaxed), self.incidents.load(Relaxed))
    }

    /// The blocks so far, summed up.
    #[must_use]
    pub fn summary(&self) -> Summary {
        let counts: Vec<u64> = self.buckets.iter().map(|bucket| bucket.load(Relaxed)).collect();
        let blocks = self.blocks.load(Relaxed);
        Summary {
            blocks,
            missed: self.missed.load(Relaxed),
            incidents: self.incidents.load(Relaxed),
            p50_ns: percentile_us(&counts, 0.5) * 1_000,
            p99_ns: percentile_us(&counts, 0.99) * 1_000,
            p999_ns: percentile_us(&counts, 0.999) * 1_000,
            worst_ns: self.worst_ns.load(Relaxed),
            mean_ns: self.busy_ns.load(Relaxed).checked_div(blocks).unwrap_or(0),
            late_worst_ns: self.late_worst_ns.load(Relaxed),
        }
    }
}

/// The microsecond under which a fraction `q` of the blocks fell, from a
/// histogram of one-microsecond buckets: the upper edge of the bucket
/// holding the `ceil(q · n)`-th block. 0 with no blocks.
#[must_use]
pub fn percentile_us(counts: &[u64], q: f64) -> u64 {
    let n: u64 = counts.iter().sum();
    if n == 0 {
        return 0;
    }
    // A count of blocks: far inside f64's exact integers.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rank = ((q.clamp(0.0, 1.0) * n as f64).ceil() as u64).max(1);
    let mut seen = 0;
    for (us, count) in counts.iter().enumerate() {
        seen += count;
        if seen >= rank {
            return us as u64 + 1;
        }
    }
    counts.len() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentile_is_the_upper_edge_of_its_bucket() {
        // 1,000 blocks: 990 in 0..1 µs, 9 in 5..6 µs, 1 in 40..41 µs.
        let mut counts = vec![0u64; 64];
        counts[0] = 990;
        counts[5] = 9;
        counts[40] = 1;
        assert_eq!(percentile_us(&counts, 0.5), 1);
        assert_eq!(percentile_us(&counts, 0.99), 1);
        assert_eq!(percentile_us(&counts, 0.999), 6);
        assert_eq!(percentile_us(&counts, 1.0), 41);
        assert_eq!(percentile_us(&[0; 4], 0.99), 0, "no blocks");
    }

    #[test]
    fn one_stall_and_its_late_wakes_count_as_one_incident() {
        let times = BlockTimes::default();
        for (late, took) in [(0, 3500), (2500, 100), (1600, 100), (700, 300), (0, 1001)] {
            times.record(late, took, 1000);
        }
        let summary = times.summary();
        assert_eq!((summary.incidents, summary.missed), (2, 4));
        assert_eq!(times.deadline_counts(), (4, 2));
        times.reset();
        times.record(1001, 0, 1000);
        assert_eq!(times.summary().incidents, 1);
    }

    #[test]
    fn a_block_late_and_slow_together_is_missed() {
        let times = BlockTimes::default();
        times.record(0, 900, 1_000);
        times.record(200, 900, 1_000);
        times.record(0, 1_500, 1_000);
        let summary = times.summary();
        assert_eq!((summary.blocks, summary.missed), (3, 2));
        assert_eq!(summary.worst_ns, 1_500);
        assert_eq!(summary.late_worst_ns, 200);
        assert_eq!(summary.mean_ns, 1_100);
        times.reset();
        assert_eq!(times.summary(), Summary::default());
    }
}
