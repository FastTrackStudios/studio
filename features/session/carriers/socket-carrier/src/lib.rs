//! Does the job of `carrier` between processes on one machine, safely: a
//! session's [`Relay`] listens on a Unix socket (`0600`) in the user's
//! private runtime folder (`0700`, [`door::runtime_folder`]), and lets a
//! connection in only when its process runs as the same user and it brings
//! the session's pass ([`door::Pass`]); every other is told why, typed
//! ([`carrier::Refusal`]), and closed. Nothing here listens on a network.
//!
//! - [`SocketNetwork`]: what a session host shares and connects over.
//! - [`lock`]: who hosts a session folder, so a second Studio started on it
//!   joins the first instead of opening it twice; a stale lock (its host
//!   died) is taken over.
//! - The pass reaches a window the host didn't start through a ticket file
//!   picked up once ([`door`]); never a command line, an environment
//!   variable or a log.
//!
//! The relay's work after the door is the loopback carrier's: it keeps the
//! contract's promises (`carrier-conformance`, `tests/conformance.rs`).
//! None of it runs on an audio thread: the relay and each peer's reader
//! have threads of their own, and a session host calls `send` and
//! `receive` from its frame loop.
//!
//! Only an assembly depends on it.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

pub mod door;
pub mod lock;
mod network;
mod peer;
mod relay;
mod wire;

pub use self::network::{SocketNetwork, clear_dead};
pub use self::peer::{SocketCarrier, join, join_with};
pub use self::relay::{Admit, Relay};
pub use self::wire::MAX_MESSAGE;

/// Raised once, when a host stops a session under a joined window: read,
/// or waited on (never on an audio thread). Clone it to share it.
#[derive(Clone, Default)]
pub struct HostGone {
    gone: Arc<(Mutex<bool>, Condvar)>,
}

impl HostGone {
    pub(crate) fn raise(&self) {
        *guard(&self.gone.0) = true;
        self.gone.1.notify_all();
    }

    /// Whether the host has stopped the session.
    pub fn is_raised(&self) -> bool {
        *guard(&self.gone.0)
    }

    /// Wait until the host stops the session, for at most `bound` (none:
    /// for as long as it takes). False when the bound passed first.
    pub fn wait(&self, bound: Option<Duration>) -> bool {
        let until = bound.map(|bound| Instant::now() + bound);
        let mut gone = guard(&self.gone.0);
        while !*gone {
            gone = match until {
                None => self.gone.1.wait(gone).unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return false;
                    }
                    self.gone.1.wait_timeout(gone, left).unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
        true
    }
}

pub(crate) fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frames written and frames read, for waiting on what's in flight when a
/// relay and its peers are in one process (a test). Clone it to share it.
#[derive(Clone, Default)]
pub struct Traffic {
    counts: Arc<(Mutex<(u64, u64)>, Condvar)>,
}

impl Traffic {
    pub(crate) fn wrote(&self) {
        guard(&self.counts.0).0 += 1;
    }

    pub(crate) fn read(&self) {
        guard(&self.counts.0).1 += 1;
        self.counts.1.notify_all();
    }

    /// Wait until everything written has been read, for at most `bound`.
    /// False when the bound passed first.
    pub fn settle(&self, bound: Duration) -> bool {
        let until = Instant::now() + bound;
        let mut counts = guard(&self.counts.0);
        while counts.0 != counts.1 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            counts = self.counts.1.wait_timeout(counts, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

#[cfg(test)]
mod tests;
