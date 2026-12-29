//! The memory a song left behind, given back to the computer.
//!
//! glibc keeps what a closed song frees in its threads' arenas. A big song
//! is gigabytes, and each one opened in place of another left more there.
//!
//! Giving it back (`malloc_trim`) holds each arena's lock for as long as
//! there's something in it to give: 0.1 to 0.2 s for the window's own after
//! a big song, a few milliseconds with little there. So it's done while the
//! song before goes and the next still comes in, and a few times more once
//! that's in. A play pressed can't stop one under way, and a plug-in may
//! allocate as it plays: never while anything sounds.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Between two looks: a start that's sent has reached the device by the next.
const LOOK: Duration = Duration::from_millis(250);

/// How many looks give back while the next song comes in: the one before
/// goes in the first two seconds.
const EARLY: usize = 8;

/// How many do once it's in: a window lets go of the song before a moment
/// after the engine has.
const AFTER: usize = 4;

/// What one look comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Wait,
    Give,
    /// Give back, and that was all.
    Last,
}

/// One asking, from look to look.
#[derive(Default)]
struct Asked {
    looks: usize,
    /// Given back since the song came in.
    after: usize,
}

impl Asked {
    /// `rests`: nothing plays, records or is listened through. `loads`: a
    /// song is coming in.
    fn look(&mut self, rests: bool, loads: bool) -> Look {
        let early = self.looks < EARLY;
        self.looks += 1;
        if loads {
            self.after = 0;
            return if rests && early { Look::Give } else { Look::Wait };
        }
        if !rests {
            return Look::Wait;
        }
        self.after += 1;
        if self.after < AFTER { Look::Give } else { Look::Last }
    }
}

type Asks = Box<dyn Fn() -> bool + Send + Sync>;

pub(crate) struct FreePages {
    rests: Asks,
    loads: Asks,
    /// Asked for, and not all given back yet.
    pending: AtomicBool,
}

impl FreePages {
    pub(crate) fn new(rests: impl Fn() -> bool + Send + Sync + 'static, loads: impl Fn() -> bool + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(FreePages {
            rests: Box::new(rests),
            loads: Box::new(loads),
            pending: AtomicBool::new(false),
        })
    }

    /// Soon, on a thread of its own: once however often it's asked for, and
    /// no longer once the engine is gone.
    pub(crate) fn give_back(self: &Arc<Self>) {
        // Elsewhere the system's own allocator gives them back.
        if !cfg!(all(target_os = "linux", target_env = "gnu")) || self.pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let pages = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("free memory".into()).spawn(move || {
            let mut asked = Asked::default();
            loop {
                std::thread::sleep(LOOK);
                let Some(pages) = pages.upgrade() else { return };
                match asked.look((pages.rests)(), (pages.loads)()) {
                    Look::Wait => {}
                    Look::Give => trim(),
                    Look::Last => {
                        // What's freed from here on is asked for again.
                        pages.pending.store(false, Ordering::Release);
                        trim();
                        return;
                    }
                }
            }
        });
        if let Err(why) = spawned {
            self.pending.store(false, Ordering::Release);
            tracing::warn!(%why, "unable to return the last song's free memory");
        }
    }
}

/// Every arena's free pages given back.
fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim is thread-safe and takes only a padding size.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::{AFTER, Asked, EARLY, Look};

    /// What each look comes to, `(rests, loads)` one after the other.
    fn looks(states: impl IntoIterator<Item = (bool, bool)>) -> Vec<Look> {
        let mut asked = Asked::default();
        states.into_iter().map(|(rests, loads)| asked.look(rests, loads)).collect()
    }

    #[test]
    fn the_song_before_goes_while_the_next_comes_in_and_a_moment_after() {
        let looked = looks([(true, true); 3].into_iter().chain([(true, false); AFTER]));
        assert_eq!(looked[..looked.len() - 1], [Look::Give; 3 + AFTER - 1]);
        assert_eq!(looked.last(), Some(&Look::Last));
    }

    #[test]
    fn nothing_is_given_back_while_anything_sounds() {
        // Played as it still loads, past the load's end: it waits for the stop.
        let played = looks([(true, true), (false, true), (false, false), (false, false), (true, false)]);
        assert_eq!(played, [Look::Give, Look::Wait, Look::Wait, Look::Wait, Look::Give]);
        // However long, and whatever comes in meanwhile.
        assert_eq!(looks((0..500).map(|n| (false, n % 7 == 0))), vec![Look::Wait; 500]);
    }

    #[test]
    fn a_long_load_is_left_alone_till_its_over() {
        let looked = looks([(true, true); EARLY + 40].into_iter().chain([(true, false); AFTER]));
        assert_eq!(looked[..EARLY], [Look::Give; EARLY]);
        assert_eq!(looked[EARLY..EARLY + 40], [Look::Wait; 40]);
        assert_eq!(looked.last(), Some(&Look::Last));
    }
}
