//! Set playback for tests that behaves like the engine's: an action is
//! checked with the contract's rule and applies at once, and the clock moves
//! only when the test calls [`InstantSet::advance`], making every hand-over
//! that comes due on its frame. It keeps the same promises as the engine
//! (`set-playback-conformance`).

use std::sync::{Mutex, MutexGuard, PoisonError};

use set_playback::{SetAction, SetError, SetPlayback, SetState};

pub struct InstantSet {
    rate: u32,
    /// The clock, in frames, and the state as of it: locked together so an
    /// action is checked against the state at its own frame.
    inner: Mutex<(u64, SetState)>,
}

impl InstantSet {
    /// Nothing playing, at frame zero of a clock running at `rate` Hz.
    pub fn new(rate: u32) -> Self {
        InstantSet {
            rate,
            inner: Mutex::new((0, SetState::default())),
        }
    }

    /// Move the clock on by `frames`.
    pub fn advance(&self, frames: u64) {
        let mut inner = self.lock();
        inner.0 += frames;
        inner.1 = inner.1.tick(inner.0, self.rate);
    }

    /// Nothing that holds it can panic halfway through a change.
    fn lock(&self) -> MutexGuard<'_, (u64, SetState)> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SetPlayback for InstantSet {
    fn execute(&self, action: SetAction) -> Result<(), SetError> {
        let mut inner = self.lock();
        let now = inner.0;
        inner.1 = inner.1.apply(&action, now, self.rate)?;
        Ok(())
    }

    fn state(&self) -> SetState {
        self.lock().1
    }

    fn now(&self) -> u64 {
        self.lock().0
    }
}

#[cfg(test)]
mod tests;
