//! Measurement: how the window is performing (the guide's
//! `observability/screens.md`, daw-lite's `perf.rs`).
//!
//! The window counts its frames, its root's re-renders and the frames it
//! took in from the session, and about once a second turns them into a
//! [`Perf`]. That goes two places: the line at the bottom of the window,
//! and the metrics ([`Perf::report`]).

use telemetry::metric;

/// How often a report is made, in seconds.
const REPORT_EVERY: f64 = 1.0;
/// Longer than this between frames is a pause, not a frame.
const PAUSE_MS: f64 = 250.0;

/// One window's last second or so.
#[derive(Debug, Clone, PartialEq)]
pub struct Perf {
    /// "desktop", or "headless" under test.
    pub platform: &'static str,
    /// How long this covers, in seconds.
    pub seconds: f64,
    pub frames: u32,
    /// The usual time between frames, in milliseconds (the median).
    pub frame_ms: f64,
    pub frame_p99_ms: f64,
    pub frame_max_ms: f64,
    /// Frames that took more than half again as long as usual.
    pub long_frames: u32,
    /// Times the window's root re-rendered.
    pub renders: u32,
    /// Frames taken in from the session.
    pub messages_in: u32,
}

impl Perf {
    pub fn fps(&self) -> f64 {
        if self.seconds > 0.0 { f64::from(self.frames) / self.seconds } else { 0.0 }
    }

    /// As metrics: one event, every number a histogram, split by platform.
    pub fn report(&self) {
        tracing::info!(
            platform = self.platform,
            { metric::UI_FRAMES } = u64::from(self.frames),
            { metric::UI_FRAME_MS } = self.frame_ms,
            { metric::UI_FRAME_P99_MS } = self.frame_p99_ms,
            { metric::UI_FRAME_MAX_MS } = self.frame_max_ms,
            { metric::UI_LONG_FRAMES } = u64::from(self.long_frames),
            { metric::UI_RENDERS } = u64::from(self.renders),
            { metric::UI_MESSAGES_IN } = u64::from(self.messages_in),
            "screen report"
        );
    }

    /// The bottom line of the window.
    pub fn line(&self) -> String {
        format!(
            "{:.0} fps · frame {:.1} ms, 99% under {:.1}, longest {:.1} · {} long · {} renders/s · {} messages/s",
            self.fps(),
            self.frame_ms,
            self.frame_p99_ms,
            self.frame_max_ms,
            self.long_frames,
            self.renders,
            self.messages_in
        )
    }
}

/// Counts what has happened since the last report. Plain fields: a window
/// runs on one thread, and the meter is not reactive state (counting a
/// render must not cause one).
pub struct FrameMeter {
    platform: &'static str,
    since_micros: f64,
    last_frame_micros: Option<f64>,
    intervals_ms: Vec<f64>,
    renders: u32,
    messages_in: u32,
}

impl FrameMeter {
    pub fn new(platform: &'static str, now_micros: f64) -> Self {
        Self {
            platform,
            since_micros: now_micros,
            last_frame_micros: None,
            intervals_ms: Vec::with_capacity(256),
            renders: 0,
            messages_in: 0,
        }
    }

    /// The window's root re-rendered.
    pub fn rendered(&mut self) {
        self.renders += 1;
    }

    /// Frames were taken in from the session.
    pub fn took_in(&mut self, messages: usize) {
        self.messages_in += messages as u32;
    }

    /// Once per screen refresh. A report when one is due, and counting starts again.
    pub fn frame(&mut self, now_micros: f64) -> Option<Perf> {
        if let Some(last) = self.last_frame_micros.replace(now_micros) {
            let interval_ms = (now_micros - last) / 1_000.0;
            // A gap this long isn't a slow frame: nothing was drawn at all.
            if interval_ms < PAUSE_MS {
                self.intervals_ms.push(interval_ms);
            }
        }
        let seconds = (now_micros - self.since_micros) / 1_000_000.0;
        if seconds < REPORT_EVERY || self.intervals_ms.is_empty() {
            return None;
        }
        let report = summarise(self.platform, seconds, &mut self.intervals_ms, self.renders, self.messages_in);
        (self.since_micros, self.renders, self.messages_in) = (now_micros, 0, 0);
        self.intervals_ms.clear();
        Some(report)
    }
}

/// The time between frames as a report: a pure function.
pub fn summarise(platform: &'static str, seconds: f64, intervals_ms: &mut [f64], renders: u32, messages_in: u32) -> Perf {
    intervals_ms.sort_by(f64::total_cmp);
    let at = |share: f64| {
        let index = ((intervals_ms.len() as f64 * share) as usize).min(intervals_ms.len().saturating_sub(1));
        intervals_ms.get(index).copied().unwrap_or(0.0)
    };
    let usual = at(0.5);
    Perf {
        platform,
        seconds,
        frames: intervals_ms.len() as u32,
        frame_ms: usual,
        frame_p99_ms: at(0.99),
        frame_max_ms: intervals_ms.last().copied().unwrap_or(0.0),
        long_frames: intervals_ms.iter().filter(|interval| **interval > usual * 1.5).count() as u32,
        renders,
        messages_in,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_window_reports_its_rate_and_no_long_frames() {
        let mut intervals = vec![16.7; 60];
        let perf = summarise("desktop", 1.002, &mut intervals, 12, 30);
        assert_eq!((perf.frames, perf.long_frames), (60, 0));
        assert!((perf.fps() - 59.88).abs() < 0.01);
    }

    #[test]
    fn a_stutter_is_counted_and_is_the_longest_frame() {
        let mut intervals = vec![16.7; 57];
        intervals.push(50.1);
        let perf = summarise("desktop", 1.0, &mut intervals, 0, 0);
        assert_eq!(perf.long_frames, 1);
        assert_eq!((perf.frame_ms, perf.frame_max_ms), (16.7, 50.1));
    }

    #[test]
    fn the_meter_reports_once_a_second_and_starts_again() {
        let mut meter = FrameMeter::new("desktop", 0.0);
        meter.rendered();
        meter.took_in(3);
        let reports: Vec<Perf> = (1..=125).filter_map(|frame| meter.frame(f64::from(frame) * 16_667.0)).collect();
        assert_eq!(reports.len(), 2);
        assert_eq!((reports[0].frames, reports[0].renders, reports[0].messages_in), (59, 1, 3));
        assert_eq!((reports[1].renders, reports[1].messages_in), (0, 0), "counts start again");
    }

    #[test]
    fn a_hidden_window_is_a_pause_not_a_slow_frame() {
        let mut meter = FrameMeter::new("desktop", 0.0);
        for frame in 1..=30 {
            meter.frame(f64::from(frame) * 16_667.0);
        }
        let report = meter.frame(5_500_000.0).expect("a report is due");
        assert_eq!((report.frames, report.long_frames), (29, 0));
    }
}
