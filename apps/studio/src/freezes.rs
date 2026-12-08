//! Frames that came late because the window's thread was busy: each told
//! as it happens (a warning naming what ran longest, from
//! `telemetry::hitch`), and counted. A frame late while the thread waited
//! (nothing to draw, the window hidden) isn't one.
//!
//! Timed by the thread, not the window: the windows of one process share
//! one thread, and a window the desktop isn't showing (KWin asks one it
//! covers for a frame about once a second) presents seldom while the
//! others present on, the thread free. Timed per window, that window's
//! gaps (1 s, 2 s) read as freezes, with the CPU the others' frames took
//! as "busy" (the stage desk, 2026-12-07). The gap since any of the
//! thread's windows last presented is the thread's.

use std::{cell::Cell, time::Duration};

/// How many refreshes late a frame is before it's a freeze.
const LATE: f64 = 3.0;
/// And at least this late, milliseconds: a slow display's frames aren't.
const LATE_MS: f64 = 10.0;
/// The share of the wait the thread was working for it to count.
const BUSY: f64 = 0.5;
/// The longest spans named.
const NAMED: usize = 12;

/// The thread's frames: when one was last presented, by any of its
/// windows, and the thread's CPU time then (milliseconds); freezes so far
/// and the longest.
#[derive(Debug, Clone, Copy)]
struct Thread {
    last: Option<(f64, f64)>,
    count: u64,
    worst: f64,
}

thread_local! {
    static THREAD: Cell<Thread> = const { Cell::new(Thread { last: None, count: 0, worst: 0.0 }) };
}

/// A window's view of its thread's late frames, and its own display's
/// refresh: the shortest gap between its own frames lately (the windows'
/// frames interleave on the thread, closer than any display's refresh).
#[derive(Debug)]
pub struct Freezes {
    last: Option<f64>,
    refresh: f64,
}

impl Freezes {
    /// Watching the thread this is made on (the window's).
    #[must_use]
    pub fn watching() -> Freezes {
        telemetry::hitch::watch_this_thread();
        Freezes {
            last: None,
            refresh: f64::INFINITY,
        }
    }

    /// Freezes on this thread so far, and the longest, milliseconds.
    #[must_use]
    pub fn so_far(&self) -> (u64, f64) {
        let thread = THREAD.with(Cell::get);
        (thread.count, thread.worst)
    }

    /// A frame was presented at `now_ms` (by any window on this thread): a
    /// freeze told, when it was one.
    pub fn presented(&mut self, now_ms: f64) {
        let cpu = thread_cpu_ms();
        // The refresh: this window's shortest gap, let drift up slowly (a
        // display that changed rate).
        if let Some(was) = self.last.replace(now_ms) {
            self.refresh = (self.refresh * 1.001).min((now_ms - was).max(1.0));
        }
        let mut thread = THREAD.with(Cell::get);
        let told = thread.presented(now_ms, cpu, self.refresh);
        THREAD.with(|cell| cell.set(thread));
        if let Some((gap, busy, refresh, hitch)) = told {
            tracing::warn!(
                gap_ms = gap,
                busy_ms = busy,
                refresh_ms = refresh,
                spans = %hitch.spans(),
                "a frame came {:.0} ms late, the window busy for {:.0} ms of it",
                gap,
                busy
            );
        }
    }
}

impl Thread {
    /// A frame presented at `now_ms` by a window refreshed every
    /// `refresh` ms, the thread's CPU at `cpu`: the freeze it ended, if it
    /// ended one (its gap, busy, the refresh, and what ran longest).
    fn presented(&mut self, now_ms: f64, cpu: f64, refresh: f64) -> Option<(f64, f64, f64, telemetry::hitch::Hitch)> {
        let Some((was, was_cpu)) = self.last.replace((now_ms, cpu)) else {
            let _ = telemetry::hitch::take(0);
            return None;
        };
        let (gap, busy) = (now_ms - was, cpu - was_cpu);
        let hitch = judge(gap, busy, refresh, telemetry::hitch::take(NAMED))?;
        self.count += 1;
        self.worst = self.worst.max(gap);
        Some((gap, busy, refresh, hitch))
    }
}

/// Whether a gap of `gap` ms, `busy` of it working, at a refresh of
/// `refresh` ms, was a freeze; and then what ran longest.
fn judge(gap: f64, busy: f64, refresh: f64, longest: Vec<(&'static str, Duration)>) -> Option<telemetry::hitch::Hitch> {
    let late = gap > (refresh * LATE).max(LATE_MS);
    (late && busy >= gap * BUSY).then(|| telemetry::hitch::Hitch {
        gap: Duration::from_secs_f64(gap / 1e3),
        busy: Duration::from_secs_f64(busy / 1e3),
        longest,
    })
}

/// This thread's CPU time, milliseconds (0 where there's no such clock).
fn thread_cpu_ms() -> f64 {
    #[cfg(unix)]
    {
        let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `at` is a valid timespec for the call to write.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut at) } == 0 {
            return at.tv_sec as f64 * 1e3 + at.tv_nsec as f64 / 1e6;
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_frame_is_a_freeze_only_when_the_thread_was_busy_for_it() {
        let named = || vec![("arrangement.render", Duration::from_millis(180))];
        let freeze = judge(200.0, 190.0, 4.17, named()).expect("200 ms late, busy: a freeze");
        assert_eq!(freeze.spans(), "arrangement.render 180.0 ms");
        assert!(
            judge(200.0, 3.0, 4.17, named()).is_none(),
            "late, but waiting (nothing to draw): not one"
        );
        assert!(judge(8.0, 8.0, 4.17, named()).is_none(), "two refreshes: not yet");
        assert!(judge(16.0, 16.0, 16.7, named()).is_none(), "a 60 Hz display's frame");
    }

    /// Two windows on one thread at 60 Hz, one hidden (presenting once a
    /// second, as KWin asks a covered window), the thread busy with the
    /// shown one's frames: no freeze, though the hidden one's own gaps are
    /// a second long. A thread that stops for 300 ms is one.
    #[test]
    fn a_hidden_window_presenting_seldom_beside_a_shown_one_is_no_freeze() {
        let mut thread = Thread {
            last: None,
            count: 0,
            worst: 0.0,
        };
        let (shown, hidden) = (16.7, 1_000.0);
        let (mut now, mut cpu) = (0.0, 0.0);
        for frame in 0..240 {
            now += 16.7;
            cpu += 12.0;
            assert!(thread.presented(now, cpu, shown).is_none(), "the shown window's frame {frame}");
            if frame % 60 == 59 {
                assert!(
                    thread.presented(now + 0.5, cpu + 0.4, hidden).is_none(),
                    "the hidden window's frame, a second after its last"
                );
            }
        }
        now += 300.0;
        cpu += 290.0;
        assert!(thread.presented(now, cpu, shown).is_some(), "the thread stopped: a freeze");
        assert_eq!(thread.count, 1);
    }
}
