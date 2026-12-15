//! A clock that moves only when the test moves it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use time::{Clock, Seconds};

/// A [`time::Clock`] that stands still until told to move. Clones share
/// one time, so the test keeps one and hands the others out (as a
/// `time::ClockRef`, `Arc::new(clock.clone())`). Counted in whole
/// nanoseconds, so advancing never drifts.
#[derive(Debug, Clone, Default)]
pub struct ManualClock {
    nanos: Arc<AtomicU64>,
}

impl ManualClock {
    /// A clock at zero.
    #[must_use]
    pub fn new() -> ManualClock {
        ManualClock::default()
    }

    /// Move the clock on by `by`.
    pub fn advance(&self, by: Duration) {
        self.nanos.fetch_add(nanos(by), Ordering::SeqCst);
    }

    /// Move the clock to `to`, if that is later; a clock never goes back.
    pub fn advance_to(&self, to: Duration) {
        self.nanos.fetch_max(nanos(to), Ordering::SeqCst);
    }

    /// How long since zero, exactly.
    #[must_use]
    pub fn now(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::SeqCst))
    }
}

impl Clock for ManualClock {
    fn elapsed(&self) -> Seconds {
        Seconds(self.now().as_secs_f64())
    }
}

/// A duration in nanoseconds; past 584 years it saturates.
fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}
