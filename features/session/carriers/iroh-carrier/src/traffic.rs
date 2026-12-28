//! What's in flight between a gate and its devices in one process (a test).

use std::sync::{Arc, Mutex, PoisonError};

/// Frames sent and frames dealt with. Clone it to share it.
#[derive(Clone, Default)]
pub struct Traffic(Arc<Mutex<(u64, u64)>>);

impl Traffic {
    pub(crate) fn sent(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0 += 1;
    }

    pub(crate) fn dealt_with(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1 += 1;
    }

    /// Frames sent, and dealt with.
    #[must_use]
    pub fn counts(&self) -> (u64, u64) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
