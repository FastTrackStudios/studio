//! The computer's monotonic clock, as a [`time::Clock`]. Only an assembly
//! depends on this crate; everything else holds a `time::ClockRef`.

use std::time::Instant;

use time::{Clock, Seconds};

/// Counts from when it was made. Monotonic: it never goes backwards when
/// the wall clock is changed.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    started: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self { started: Instant::now() }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn elapsed(&self) -> Seconds {
        Seconds(self.started.elapsed().as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    mod conformance;

    use super::*;

    architect::rt::count_allocations!();

    #[test]
    fn it_starts_from_when_it_was_made() {
        // Generous, so a loaded machine can't fail it: "now", not "hours ago".
        assert!(SystemClock::new().elapsed() < Seconds(5.0));
    }

    /// The clock paces threads that must keep time (the DMX forwarder's, once a
    /// period; the audio callback times its blocks with `Instant` itself):
    /// reading it never allocates, through the contract's trait object as the
    /// callers hold it.
    #[test]
    fn reading_the_clock_allocates_nothing() {
        let clock: Box<dyn Clock> = Box::new(SystemClock::new());
        let last = architect::rt::assert_no_alloc(|| {
            let mut last = Seconds(0.0);
            for _ in 0..10_000 {
                let now = clock.elapsed();
                assert!(now >= last, "monotonic: {now:?} after {last:?}");
                last = now;
            }
            last
        });
        assert!(last > Seconds(0.0));
    }
}
