//! Does the job of `carrier` between machines on one local network: a
//! show's host runs a [`Relay`] on a TCP port, and a controller (a phone)
//! joins it with the show's [`Pass`], twelve characters read off the host's
//! screen and typed once. The pass never crosses the wire: both ends prove
//! they hold it, every frame after is sealed with a key fresh to the
//! connection, and a knock from beyond the local network isn't answered
//! ([`Reach`]). A [`Link`] is a peer that rejoins by itself when the
//! network drops it.
//!
//! The devices doc (`docs/devices-and-modes.md`, section 6) designs an
//! iroh carrier for this; this is the slice built for the first show: the
//! same contract and promises (`carrier-conformance`, `tests/`), the same
//! pass-per-show security minus encryption and NAT traversal, no new
//! dependency beyond BLAKE3.
//!
//! None of it runs on an audio thread: the relay and each peer have
//! threads of their own; `send` writes to a socket (bounded by
//! [`WRITE_WAIT`]) and `receive` takes what has arrived.
//!
//! Only an assembly depends on it.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

mod link;
mod pass;
mod peer;
mod relay;
mod wire;

pub use self::link::{Link, LinkState};
pub use self::pass::{Pass, PassError};
pub use self::peer::{JoinError, LanCarrier, join, join_with};
pub use self::relay::{Reach, Relay, nearby};
pub use self::wire::MAX_MESSAGE;

/// A show's port, unless the host says another.
pub const PORT: u16 = 47_710;
/// Each end pings this often…
pub const PING_EVERY: Duration = Duration::from_secs(1);
/// …and takes this long without a frame as the connection lost.
pub const SILENCE: Duration = Duration::from_secs(3);
/// The longest a write may wait on a peer that stopped reading.
pub const WRITE_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frames written and frames read, for waiting on what's in flight when a
/// relay and its peers are in one process (a test). Pings aren't counted.
/// Clone it to share it.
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
