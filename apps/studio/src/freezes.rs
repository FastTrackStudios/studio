//! Frames that came late because the window's thread was busy: each told
//! as it happens (a warning naming what ran longest, from
//! `telemetry::hitch`), and counted. A frame late while the thread waited
//! (nothing to draw, the window hidden) isn't one.

use std::time::Duration;

/// How many refreshes late a frame is before it's a freeze.
const LATE: f64 = 3.0;
/// And at least this late, milliseconds: a slow display's frames aren't.
const LATE_MS: f64 = 10.0;
/// The share of the wait the thread was working for it to count.
const BUSY: f64 = 0.5;
/// The longest spans named.
const NAMED: usize = 12;

/// The window thread's late frames.
#[derive(Debug, Default)]
pub struct Freezes {
    /// When the last frame was presented, and the thread's CPU time then
    /// (milliseconds).
    last: Option<(f64, f64)>,
    /// The shortest gap between frames lately: the display's refresh.
    refresh: f64,
    /// Freezes so far.
    pub count: u64,
    /// The longest so far, milliseconds.
    pub worst: f64,
}

impl Freezes {
    /// Watching the thread this is made on (the window's).
    #[must_use]
    pub fn watching() -> Freezes {
        telemetry::hitch::watch_this_thread();
        Freezes { refresh: f64::INFINITY, ..Freezes::default() }
    }

    /// A frame was presented at `now_ms`: a freeze told, when it was one.
    pub fn presented(&mut self, now_ms: f64) {
        let cpu = thread_cpu_ms();
        let Some((was, was_cpu)) = self.last.replace((now_ms, cpu)) else {
            let _ = telemetry::hitch::take(0);
            return;
        };
        let (gap, busy) = (now_ms - was, cpu - was_cpu);
        // The refresh: the shortest gap seen, let drift up slowly (a
        // display that changed rate).
        self.refresh = (self.refresh * 1.001).min(gap.max(1.0));
        let longest = telemetry::hitch::take(NAMED);
        if let Some(hitch) = judge(gap, busy, self.refresh, longest) {
            self.count += 1;
            self.worst = self.worst.max(gap);
            tracing::warn!(
                gap_ms = gap,
                busy_ms = busy,
                refresh_ms = self.refresh,
                spans = %hitch.spans(),
                "a frame came {:.0} ms late, the window busy for {:.0} ms of it",
                gap,
                busy
            );
        }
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
        assert!(judge(200.0, 3.0, 4.17, named()).is_none(), "late, but waiting (nothing to draw): not one");
        assert!(judge(8.0, 8.0, 4.17, named()).is_none(), "two refreshes: not yet");
        assert!(judge(16.0, 16.0, 16.7, named()).is_none(), "a 60 Hz display's frame");
    }
}
