//! The one clock messages are stamped by, coming in and going out.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Instant;

/// Microseconds on one monotonic clock: the engine's, read by the MIDI
/// callback when a message arrives and by the audio thread at each block.
/// Reading it never allocates, locks or waits. A test sets a manual one.
#[derive(Clone)]
pub struct Clock(Arc<Source>);

enum Source {
    Monotonic(Instant),
    Manual(AtomicU64),
}

impl Clock {
    /// Monotonic time from now.
    pub fn monotonic() -> Clock {
        Clock(Arc::new(Source::Monotonic(Instant::now())))
    }

    /// A clock that says `us` until it's [`set`](Self::set).
    pub fn manual(us: u64) -> Clock {
        Clock(Arc::new(Source::Manual(AtomicU64::new(us))))
    }

    /// Set a manual clock; a monotonic one keeps its own time (`false`).
    pub fn set(&self, us: u64) -> bool {
        match &*self.0 {
            Source::Manual(now) => {
                now.store(us, Ordering::Release);
                true
            }
            Source::Monotonic(_) => false,
        }
    }

    pub fn now_us(&self) -> u64 {
        match &*self.0 {
            Source::Monotonic(epoch) => u64::try_from(epoch.elapsed().as_micros()).unwrap_or(u64::MAX),
            Source::Manual(now) => now.load(Ordering::Acquire),
        }
    }
}
