//! What's in flight between a hub and its peers in one process (a test).

use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// Frames sent and frames dealt with. Clone it to share it.
#[derive(Clone, Default)]
pub struct Traffic {
    counts: Arc<(Mutex<(u64, u64)>, Condvar)>,
}

impl Traffic {
    pub(crate) fn sent(&self) {
        self.counts.0.lock().unwrap_or_else(PoisonError::into_inner).0 += 1;
    }

    pub(crate) fn dealt_with(&self) {
        self.counts.0.lock().unwrap_or_else(PoisonError::into_inner).1 += 1;
        self.counts.1.notify_all();
    }

    /// Wait until everything sent has been dealt with, for at most `bound`.
    /// False when the bound passed first.
    #[cfg(not(target_family = "wasm"))]
    #[must_use]
    pub fn settle(&self, bound: std::time::Duration) -> bool {
        let counts = self.counts.0.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = self.counts.1.wait_timeout_while(counts, bound, |counts| counts.0 != counts.1);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }
}
