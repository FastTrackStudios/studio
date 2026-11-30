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
    use super::*;

    #[test]
    fn it_keeps_every_promise_a_clock_makes() {
        time::conformance::clock(&SystemClock::new());
    }

    #[test]
    fn it_starts_from_when_it_was_made() {
        // Generous, so a loaded machine can't fail it: "now", not "hours ago".
        assert!(SystemClock::new().elapsed() < Seconds(5.0));
    }
}
