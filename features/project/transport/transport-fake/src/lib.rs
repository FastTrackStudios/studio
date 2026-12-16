//! A transport for tests that behaves like the engine's.
//!
//! The generated `transport::FakeTransport` answers what a test tells it to.
//! This one has behaviour: an action is checked with the contract's rule and
//! applied the moment it's accepted, and its clock moves only when the test
//! calls [`InstantTransport::advance`]. There's no real-time thread, so
//! nothing waits. It keeps the same promises as the engine
//! (`transport-conformance`), so code tested against it is tested against
//! something true.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;
use transport::{Transport, TransportAction, TransportError, TransportState};

pub struct InstantTransport {
    /// The clock, in frames. Locked across a check and its change, so two
    /// actions can't both be checked against the same state.
    now: Mutex<u64>,
    state: watch::Sender<TransportState>,
}

impl InstantTransport {
    /// A transport in `initial`, at frame zero.
    pub fn new(initial: TransportState) -> Self {
        Self {
            now: Mutex::new(0),
            state: watch::Sender::new(initial),
        }
    }

    /// Move the clock on by `frames`.
    pub fn advance(&self, frames: u64) {
        *self.clock() += frames;
    }

    /// Nothing that holds the clock can panic, so a poisoned lock still
    /// holds a good time.
    fn clock(&self) -> MutexGuard<'_, u64> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Transport for InstantTransport {
    fn execute(&self, action: TransportAction) -> Result<(), TransportError> {
        let now = self.clock();
        let next = self.state().apply(action, *now)?;
        self.state.send_if_modified(|state| {
            let changed = *state != next;
            *state = next;
            changed
        });
        Ok(())
    }

    fn state(&self) -> TransportState {
        *self.state.borrow()
    }

    /// Applied at once: what was sent is the state.
    fn sent(&self) -> TransportState {
        self.state()
    }

    fn now(&self) -> u64 {
        *self.clock()
    }

    fn states(&self) -> architect::Subscription<TransportState> {
        Box::pin(WatchStream::new(self.state.subscribe()))
    }
}

#[cfg(test)]
mod tests;
