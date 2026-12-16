//! The `changes` contract in memory: a [`ChangeLog`] behind a lock, and a
//! broadcast to whoever subscribed. It runs `changes-conformance`.

use std::sync::{Mutex, PoisonError};

use changes::{Applied, ChangeLog, Changes, Happened};
use session::Author;
use tokio::sync::broadcast;
use tokio_stream::{StreamExt, wrappers::BroadcastStream};

/// A follower of steps recorded by hand.
pub struct LogChanges {
    log: Mutex<ChangeLog>,
    applied: broadcast::Sender<Applied>,
}

impl Default for LogChanges {
    fn default() -> Self {
        Self::new(ChangeLog::default())
    }
}

impl LogChanges {
    pub fn new(log: ChangeLog) -> Self {
        Self {
            log: Mutex::new(log),
            applied: broadcast::Sender::new(1024),
        }
    }

    /// Record one step by `by` that ran `names`; tell every subscriber.
    pub fn record(&self, by: Author, names: Vec<String>, label: Option<String>) -> Vec<Applied> {
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        let (next, applied) = log.record(by, names, label);
        *log = next;
        for one in &applied {
            // Nobody subscribed is not a failure.
            let _ = self.applied.send(one.clone());
        }
        applied
    }

    /// The revision the next step will have.
    pub fn revision(&self) -> u64 {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).revision()
    }
}

impl Changes for LogChanges {
    fn since(&self, since: Option<u64>) -> Happened {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).since(since)
    }

    fn applied(&self) -> architect::Subscription<Applied> {
        Box::pin(BroadcastStream::new(self.applied.subscribe()).filter_map(Result::ok))
    }
}

#[cfg(test)]
mod tests;
