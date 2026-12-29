//! How urgent a thread serving blocks is.
//!
//! **On macOS one that serves live blocks is real-time**, as the engine's
//! own threads are, which wait for it: at an ordinary priority it waits for
//! a core behind every other program, and the engine with it. A plug-in
//! that hangs would then hold its core against everybody else, so the
//! child's [`Supervisor`] looks at its serving threads and makes one an
//! ordinary thread again once a block has run for [`HUNG`].
//!
//! Elsewhere the threads stay as they are.

use std::{
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use realtime_thread::{Role, Watched, promote_current};

use crate::region::Header;

/// A block running this long hangs: the engine gave up on it long before
/// (it waits half a block).
pub const HUNG: Duration = Duration::from_millis(100);
/// How often the supervisor looks.
const LOOK: Duration = Duration::from_millis(50);
/// How long a thread that hung stays ordinary before it may be real-time
/// again: one that hangs in every block has the core for a small part.
const REST: Duration = Duration::from_secs(10);

/// One serving thread, as the supervisor sees it.
struct Served {
    thread: Watched,
    /// When the live block it's in began, in microseconds of the
    /// supervisor's time and never 0; 0 between blocks.
    since: AtomicU64,
    /// Made ordinary for hanging, which it hasn't noticed yet.
    calmed: AtomicBool,
}

/// Looks after the real-time threads of one child.
pub struct Supervisor {
    started: Instant,
    threads: Mutex<Vec<Arc<Served>>>,
}

impl Supervisor {
    fn new() -> Supervisor {
        Supervisor {
            started: Instant::now(),
            threads: Mutex::default(),
        }
    }

    /// One that looks on a thread of its own, until it's dropped.
    ///
    /// # Errors
    ///
    /// No thread could be started.
    pub fn start() -> io::Result<Arc<Supervisor>> {
        let supervisor = Arc::new(Supervisor::new());
        let looking: Weak<Supervisor> = Arc::downgrade(&supervisor);
        std::thread::Builder::new().name("sandbox supervisor".into()).spawn(move || {
            while let Some(supervisor) = looking.upgrade() {
                supervisor.look(supervisor.started.elapsed());
                drop(supervisor);
                std::thread::sleep(LOOK);
            }
        })?;
        Ok(supervisor)
    }

    fn threads(&self) -> MutexGuard<'_, Vec<Arc<Served>>> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Make each thread that has been in one block for [`HUNG`] at `now`
    /// (its own time) an ordinary one. A thread leaves the list before it
    /// ends, so none here has.
    fn look(&self, now: Duration) {
        for served in self.threads().iter() {
            let since = served.since.load(Ordering::Acquire);
            if since != 0 && now.saturating_sub(Duration::from_micros(since)) >= HUNG && !served.calmed.load(Ordering::Acquire) {
                served.thread.calm();
                served.calmed.store(true, Ordering::Release);
            }
        }
    }
}

/// The serving thread's own side: told of each block as it begins and ends.
pub struct Urgency {
    supervisor: Arc<Supervisor>,
    served: Arc<Served>,
    /// The longest block it was made real-time for (refused, it serves on
    /// as it was).
    given: Duration,
    /// It hung: ordinary until then, in the supervisor's time.
    rests_until: Duration,
}

impl Urgency {
    /// The calling thread's, looked after by `supervisor`.
    #[must_use]
    pub fn of_this_thread(supervisor: &Arc<Supervisor>) -> Urgency {
        let served = Arc::new(Served {
            thread: Watched::current(),
            since: AtomicU64::new(0),
            calmed: AtomicBool::new(false),
        });
        supervisor.threads().push(Arc::clone(&served));
        Urgency {
            supervisor: Arc::clone(supervisor),
            served,
            given: Duration::ZERO,
            rests_until: Duration::ZERO,
        }
    }

    /// A block with `header` begins: real-time for its length from here on,
    /// if it's live and none as long was before.
    pub(crate) fn begin(&mut self, header: &Header) {
        if !cfg!(target_os = "macos") || !header.live {
            return;
        }
        let now = self.supervisor.started.elapsed();
        self.begin_at(
            now,
            Duration::from_secs_f64(f64::from(header.frames) / f64::from(header.rate.max(1))),
        );
    }

    fn begin_at(&mut self, now: Duration, length: Duration) {
        if self.served.calmed.swap(false, Ordering::AcqRel) {
            self.given = Duration::ZERO;
            self.rests_until = now + REST;
        }
        if length > self.given && now >= self.rests_until {
            // Refused, it serves on as it was; it isn't asked again.
            let _ = promote_current(Role::Worker, length, None);
            self.given = length;
        }
        self.served.since.store((now.as_micros() as u64).max(1), Ordering::Release);
    }

    /// The block is done.
    pub(crate) fn end(&self) {
        self.served.since.store(0, Ordering::Release);
    }
}

impl Drop for Urgency {
    fn drop(&mut self) {
        self.supervisor.threads().retain(|served| !Arc::ptr_eq(served, &self.served));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: Duration = Duration::from_micros(5_333);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// Whether the thread is real-time, where threads are made so.
    fn is_realtime(urgency: &Urgency) -> bool {
        urgency.served.thread.is_realtime() || !cfg!(target_os = "macos")
    }

    /// A plug-in that hangs in a block loses its real-time core to the rest
    /// of the machine, while it hangs.
    #[test]
    fn a_plug_in_that_hangs_is_an_ordinary_thread() {
        let supervisor = Arc::new(Supervisor::new());
        let mut urgency = Urgency::of_this_thread(&supervisor);
        urgency.begin_at(ms(10), BLOCK);
        assert!(is_realtime(&urgency));
        supervisor.look(ms(109));
        assert!(is_realtime(&urgency), "a slow block isn't a hung one");
        supervisor.look(ms(110));
        assert!(!urgency.served.thread.is_realtime());
        assert!(urgency.served.calmed.load(Ordering::Acquire));
    }

    /// It answered again: ordinary for a while, then real-time once more.
    #[test]
    fn one_that_hung_rests_before_it_is_real_time_again() {
        let supervisor = Arc::new(Supervisor::new());
        let mut urgency = Urgency::of_this_thread(&supervisor);
        urgency.begin_at(ms(0), BLOCK);
        supervisor.look(ms(200));
        urgency.end();
        urgency.begin_at(ms(300), BLOCK);
        assert!(!urgency.served.thread.is_realtime());
        assert_eq!(urgency.given, Duration::ZERO);
        urgency.end();
        urgency.begin_at(ms(300) + REST, BLOCK);
        assert!(is_realtime(&urgency));
        assert_eq!(urgency.given, BLOCK);
    }

    /// Between blocks a thread waits as long as it likes, and one that
    /// serves no more isn't looked at.
    #[test]
    fn a_thread_between_blocks_is_not_hung() {
        let supervisor = Arc::new(Supervisor::new());
        let mut urgency = Urgency::of_this_thread(&supervisor);
        urgency.begin_at(ms(1), BLOCK);
        urgency.end();
        supervisor.look(ms(60_000));
        assert!(!urgency.served.calmed.load(Ordering::Acquire));
        drop(urgency);
        assert!(supervisor.threads().is_empty());
    }
}
