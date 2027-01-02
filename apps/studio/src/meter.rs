//! Measurement: how the window is performing (the guide's
//! `observability/screens.md`, daw-lite's `perf.rs`).
//!
//! The window counts the frames it presents, its root's re-renders and the
//! frames it took in from the session, and about once a second turns them
//! into a [`Perf`]. That goes two places: the line at the bottom of the
//! window, and the metrics ([`Perf::report`]).
//!
//! A frame is one the window drew: on the desktop, each redraw the window
//! system asks for (`native.rs`); headless, each tick. The rate is the
//! frames counted over the time they were counted in, so a window drawing
//! three frames a second says 3 fps. (It used to count the gaps between
//! frames, leaving out any longer than a quarter second as a pause, and
//! report only once it had a gap: a window drawing slower than 4 fps then
//! reported almost never, and what it did report said 0 fps.)

use telemetry::metric;

/// How often a report is made, in seconds.
const REPORT_EVERY: f64 = 1.0;
/// Longer than this between frames is a pause, not a frame.
const PAUSE_MS: f64 = 250.0;

/// A local sequence number, never a song, track or author. Only the
/// opt-in edit trace needs a clock or a pending presentation.
#[derive(Clone, Copy)]
pub(crate) struct EditTime {
    id: u64,
    start: std::time::Instant,
}

impl EditTime {
    pub(crate) fn begin(action: &actions::Action) -> Option<Self> {
        if cfg!(target_arch = "wasm32") || !tracing::enabled!(target: "studio::edits", tracing::Level::DEBUG) {
            return None;
        }
        if !matches!(
            action,
            actions::Action::History(_) | actions::Action::Edit(_) | actions::Action::Arrange(_) | actions::Action::EffectSettings(_)
        ) && !action.is_document_edit()
        {
            return None;
        }
        Some(Self::started(std::time::Instant::now()))
    }

    pub(crate) fn started(start: std::time::Instant) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            start,
        }
    }

    pub(crate) fn mark(self, phase: &'static str) {
        tracing::debug!(target: "studio::edits", edit = self.id, phase, elapsed_ms = self.start.elapsed().as_secs_f64()*1000., "edit");
    }
}

/// One window's last second or so.
#[derive(Debug, Clone, PartialEq)]
pub struct Perf {
    /// "desktop", or "headless" under test.
    pub platform: &'static str,
    /// How long this covers, in seconds.
    pub seconds: f64,
    /// Frames drawn in that time.
    pub frames: u32,
    /// The usual time between frames, in milliseconds (the median).
    pub frame_ms: f64,
    pub frame_p95_ms: f64,
    pub frame_p99_ms: f64,
    pub frame_max_ms: f64,
    /// Frames that took more than half again as long as usual.
    pub long_frames: u32,
    /// Times the window's root re-rendered.
    pub renders: u32,
    /// Frames taken in from the session.
    pub messages_in: u32,
    /// What the usual frame cost to draw, milliseconds (medians; none
    /// headless): styling and laying out the page (`resolve`), building its
    /// GPU scene (`encode`: the page's boxes and pictures, the custom
    /// widgets' scenes) and handing it to the GPU (`present`).
    pub cost: Option<Cost>,
    /// What the arrangement did in that time, when one is on screen: its
    /// canvas's frames and the view's own work.
    pub arrangement: Option<timeline_view::ArrangementReport>,
    /// What the mixer's canvas did in that time, when one is on screen.
    pub mixer: Option<mixer_canvas::MixerReport>,
    /// What the MIDI editor's canvas did in that time, when one is on screen.
    pub midi: Option<midi_editor_canvas::EditorReport>,
    /// What the audio editor's lanes cost, meanwhile.
    pub audio: Option<audio_editor_canvas::EditorReport>,
}

/// One frame's cost, split where the window's shell times it (the FTS Blitz
/// fork's `LAST_*_MICROS`), milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cost {
    pub frame: f64,
    pub resolve: f64,
    pub encode: f64,
    pub present: f64,
}

impl Perf {
    pub fn fps(&self) -> f64 {
        self.rate(self.frames)
    }

    fn rate(&self, count: u32) -> f64 {
        if self.seconds > 0.0 { f64::from(count) / self.seconds } else { 0.0 }
    }

    /// As metrics: one event, every number a histogram, split by platform.
    pub fn report(&self) {
        tracing::info!(
            platform = self.platform,
            { metric::UI_FRAMES } = u64::from(self.frames),
            { metric::UI_FRAME_MS } = self.frame_ms,
            { metric::UI_FRAME_P95_MS } = self.frame_p95_ms,
            { metric::UI_FPS } = self.fps(),
            { metric::UI_RENDERS_PER_SECOND } = self.rate(self.renders),
            { metric::UI_MESSAGES_PER_SECOND } = self.rate(self.messages_in),
            { metric::UI_FRAME_P99_MS } = self.frame_p99_ms,
            { metric::UI_FRAME_MAX_MS } = self.frame_max_ms,
            { metric::UI_LONG_FRAMES } = u64::from(self.long_frames),
            { metric::UI_RENDERS } = u64::from(self.renders),
            { metric::UI_MESSAGES_IN } = u64::from(self.messages_in),
            cost.frame_ms = self.cost.map(|cost| cost.frame),
            cost.resolve_ms = self.cost.map(|cost| cost.resolve),
            cost.encode_ms = self.cost.map(|cost| cost.encode),
            cost.present_ms = self.cost.map(|cost| cost.present),
            { metric::UI_ARRANGEMENT_PAINTED } = self.arrangement.map(|a| u64::from(a.canvas.painted)),
            { metric::UI_ARRANGEMENT_REUSED } = self.arrangement.map(|a| u64::from(a.canvas.reused)),
            { metric::UI_ARRANGEMENT_PAINT_MS } = self.arrangement.map(|a| a.canvas.paint_ms),
            { metric::UI_ARRANGEMENT_PAINT_MAX_MS } = self.arrangement.map(|a| a.canvas.paint_max_ms),
            { metric::UI_ARRANGEMENT_PAGES_RECORDED } = self.arrangement.map(|a| a.canvas.recorded),
            { metric::UI_ARRANGEMENT_PAGES_STRETCHED } = self.arrangement.map(|a| a.canvas.pending),
            { metric::UI_ARRANGEMENT_WAVE_COLUMNS } = self.arrangement.map(|a| a.canvas.columns),
            { metric::UI_ARRANGEMENT_RENDERS } = self.arrangement.map(|a| u64::from(a.renders)),
            { metric::UI_ARRANGEMENT_RENDER_MS } = self.arrangement.map(|a| a.render_ms),
            { metric::UI_ARRANGEMENT_RENDER_MAX_MS } = self.arrangement.map(|a| a.render_max_ms),
            { metric::UI_ARRANGEMENT_PUBLISH_MAX_MS } = self.arrangement.map(|a| a.publish_max_ms),
            { metric::UI_ARRANGEMENT_LANES_BUILT } = self.arrangement.map(|a| u64::from(a.lanes_built)),
            { metric::UI_MIXER_PAINTED } = self.mixer.map(|m| u64::from(m.painted)),
            { metric::UI_MIXER_REUSED } = self.mixer.map(|m| u64::from(m.reused)),
            { metric::UI_MIXER_PAINT_MS } = self.mixer.map(|m| m.paint_ms),
            { metric::UI_MIXER_PAINT_MAX_MS } = self.mixer.map(|m| m.paint_max_ms),
            { metric::UI_MIXER_PAGES_RECORDED } = self.mixer.map(|m| m.recorded),
            { metric::UI_MIDI_PAINTED } = self.midi.map(|m| u64::from(m.painted)),
            { metric::UI_MIDI_REUSED } = self.midi.map(|m| u64::from(m.reused)),
            { metric::UI_MIDI_PAINT_MS } = self.midi.map(|m| m.paint_ms),
            { metric::UI_MIDI_PAINT_MAX_MS } = self.midi.map(|m| m.paint_max_ms),
            { metric::UI_MIDI_PAGES_RECORDED } = self.midi.map(|m| m.recorded),
            { metric::UI_AUDIO_PAINTED } = self.audio.map(|a| u64::from(a.painted)),
            { metric::UI_AUDIO_PAINT_MS } = self.audio.map(|a| a.paint_ms),
            { metric::UI_AUDIO_PAINT_MAX_MS } = self.audio.map(|a| a.paint_max_ms),
            "screen report"
        );
    }

    /// The bottom line of the window.
    pub fn line(&self) -> String {
        if self.frames == 0 {
            return format!("nothing to draw · {} renders/s · {} messages/s", self.renders, self.messages_in);
        }
        if self.frame_ms == 0.0 {
            // Every gap between frames was a pause: there's no frame time to give.
            return format!(
                "{:.0} fps · frames too far apart to time · {} renders/s · {} messages/s",
                self.fps(),
                self.renders,
                self.messages_in
            );
        }
        let cost = self.cost.map_or_else(String::new, |cost| {
            format!(
                " · drawn in {:.1} ms (layout {:.1}, scene {:.1}, GPU {:.1})",
                cost.frame, cost.resolve, cost.encode, cost.present
            )
        });
        // The arrangement's part, when it painted or rendered, in a window
        // (headless, its times are the machine's: a filmed line would
        // differ between two runs of one script; the metrics still have it).
        let arrangement = self
            .arrangement
            .filter(|a| self.platform != "headless" && (a.canvas.painted > 0 || a.renders > 0))
            .map_or_else(String::new, |a| {
                format!(
                    " · arrangement: paint {:.1} ms (longest {:.1}), {} pages recorded, {} renders (longest {:.1} ms)",
                    a.canvas.paint_ms, a.canvas.paint_max_ms, a.canvas.recorded, a.renders, a.render_max_ms
                )
            });
        let mixer = self
            .mixer
            .filter(|m| self.platform != "headless" && m.painted > 0)
            .map_or_else(String::new, |m| {
                format!(
                    " · mixer: paint {:.1} ms (longest {:.1}), {} pages recorded",
                    m.paint_ms, m.paint_max_ms, m.recorded
                )
            });
        let midi = self
            .midi
            .filter(|m| self.platform != "headless" && m.painted > 0)
            .map_or_else(String::new, |m| {
                format!(
                    " · MIDI editor: paint {:.1} ms (longest {:.1}), {} pages recorded",
                    m.paint_ms, m.paint_max_ms, m.recorded
                )
            });
        let audio = self
            .audio
            .filter(|a| self.platform != "headless" && a.painted > 0)
            .map_or_else(String::new, |a| {
                format!(" · audio editor: paint {:.1} ms (longest {:.1})", a.paint_ms, a.paint_max_ms)
            });
        format!(
            "{:.0} fps · frame {:.1} ms, 99% under {:.1}, longest {:.1} · {} long · {} renders/s · {} messages/s{cost}{arrangement}{mixer}{midi}{audio}",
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
    /// When this report's counting began: the first frame drawn, then each report.
    since_micros: Option<f64>,
    frames: u32,
    last_frame_micros: Option<f64>,
    intervals_ms: Vec<f64>,
    renders: u32,
    messages_in: u32,
    /// Each frame's cost this report, where the host told it.
    costs: Vec<Cost>,
    edits: Vec<EditTime>,
    drawing: Vec<EditTime>,
}

impl FrameMeter {
    pub fn new(platform: &'static str, _now_micros: f64) -> Self {
        Self {
            platform,
            since_micros: None,
            frames: 0,
            last_frame_micros: None,
            intervals_ms: Vec::with_capacity(256),
            renders: 0,
            messages_in: 0,
            costs: Vec::with_capacity(256),
            edits: Vec::new(),
            drawing: Vec::new(),
        }
    }

    pub(crate) fn edited(&mut self, edit: EditTime) {
        if self.edits.len() < 256 {
            self.edits.push(edit);
        } else {
            edit.mark("presentation queue full");
        }
    }

    pub(crate) fn redraw_requested(&mut self, cost: Option<Cost>, current: bool) {
        // The shell reports the previous draw at the following request.
        // The gap to that request is not the cost of drawing this edit.
        for edit in self.drawing.drain(..) {
            tracing::debug!(target: "studio::edits", edit = edit.id, phase = "previous draw",
                resolve_ms = cost.map(|v| v.resolve), encode_ms = cost.map(|v| v.encode),
                present_ms = cost.map(|v| v.present), "edit");
        }
        if current {
            for edit in &self.edits {
                edit.mark("redraw requested");
            }
            std::mem::swap(&mut self.edits, &mut self.drawing);
        }
    }

    /// What the frame just drawn cost (the host's shell timed it).
    pub fn cost(&mut self, cost: Cost) {
        self.costs.push(cost);
    }

    /// The window's root re-rendered.
    pub fn rendered(&mut self) {
        self.renders += 1;
    }

    /// Frames were taken in from the session.
    pub fn took_in(&mut self, messages: usize) {
        self.messages_in += messages as u32;
    }

    /// A frame was drawn. A report when one is due, and counting starts again.
    pub fn frame(&mut self, now_micros: f64) -> Option<Perf> {
        if let Some(last) = self.last_frame_micros.replace(now_micros) {
            let interval_ms = (now_micros - last) / 1_000.0;
            // A gap this long isn't a slow frame's time: nothing changed, so
            // nothing was drawn. (The frame after it still counts.)
            if interval_ms < PAUSE_MS {
                self.intervals_ms.push(interval_ms);
            }
        }
        if self.since_micros.is_none() {
            // The first frame starts the count: the time before it was
            // the window opening, not drawing.
            self.since_micros = Some(now_micros);
            return None;
        }
        self.frames += 1;
        self.due(now_micros)
    }

    /// The window's clock moved (a tick, drawn or not): a report when one
    /// is due, frames or none, so a window with nothing to draw says so
    /// instead of showing its last busy second.
    pub fn due(&mut self, now_micros: f64) -> Option<Perf> {
        let since = self.since_micros?;
        let seconds = (now_micros - since) / 1_000_000.0;
        if seconds < REPORT_EVERY {
            return None;
        }
        let mut report = summarise(self.platform, seconds, &mut self.intervals_ms, self.renders, self.messages_in);
        report.frames = self.frames;
        report.cost = median_cost(&mut self.costs);
        self.costs.clear();
        (self.since_micros, self.frames, self.renders, self.messages_in) = (Some(now_micros), 0, 0, 0);
        self.intervals_ms.clear();
        Some(report)
    }
}

/// The median of each part of the frames' costs: none for none.
fn median_cost(costs: &mut [Cost]) -> Option<Cost> {
    if costs.is_empty() {
        return None;
    }
    let median = |costs: &mut [Cost], part: fn(&Cost) -> f64| {
        costs.sort_by(|a, b| part(a).total_cmp(&part(b)));
        part(&costs[costs.len() / 2])
    };
    Some(Cost {
        frame: median(costs, |cost| cost.frame),
        resolve: median(costs, |cost| cost.resolve),
        encode: median(costs, |cost| cost.encode),
        present: median(costs, |cost| cost.present),
    })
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
        frame_p95_ms: at(0.95),
        frame_p99_ms: at(0.99),
        frame_max_ms: intervals_ms.last().copied().unwrap_or(0.0),
        long_frames: intervals_ms.iter().filter(|interval| **interval > usual * 1.5).count() as u32,
        renders,
        messages_in,
        cost: None,
        arrangement: None,
        mixer: None,
        midi: None,
        audio: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_current_redraw_can_take_the_pending_edits_and_costs_follow_one_draw_later() {
        let mut meter = FrameMeter::new("desktop", 0.);
        for id in 1..=300 {
            meter.edited(EditTime {
                id,
                start: std::time::Instant::now(),
            });
        }
        meter.redraw_requested(None, false);
        assert_eq!(meter.edits.len(), 256);
        assert!(meter.drawing.is_empty());
        meter.redraw_requested(None, true);
        assert_eq!(meter.drawing.len(), 256);
        assert!(meter.edits.is_empty());
        meter.redraw_requested(Some(Cost::default()), true);
        assert!(meter.drawing.is_empty());
    }

    #[test]
    fn the_report_uses_elapsed_seconds_and_separates_the_slow_tail() {
        let mut samples = [10.; 100];
        samples[..6].fill(20.);
        samples[0] = 42.;
        let report = summarise("headless", 2., &mut samples, 4, 14);
        assert_eq!(
            (report.fps(), report.rate(report.renders), report.rate(report.messages_in)),
            (50., 2., 7.)
        );
        assert_eq!((report.frame_ms, report.frame_p95_ms, report.frame_p99_ms), (10., 20., 42.));
    }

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
        assert_eq!((reports[0].frames, reports[0].renders, reports[0].messages_in), (60, 1, 3));
        assert!((reports[0].fps() - 60.0).abs() < 0.1, "60 frames in a second: {}", reports[0].fps());
        assert_eq!((reports[1].renders, reports[1].messages_in), (0, 0), "counts start again");
    }

    #[test]
    fn a_hidden_window_is_a_pause_not_a_slow_frame() {
        let mut meter = FrameMeter::new("desktop", 0.0);
        for frame in 1..=30 {
            meter.frame(f64::from(frame) * 16_667.0);
        }
        let report = meter.frame(5_500_000.0).expect("a report is due");
        assert_eq!((report.frames, report.long_frames), (30, 0));
        assert!(report.frame_max_ms < 20.0, "the gap isn't a frame's time");
    }

    /// What the window showed while playing in a slow session: frames 300 ms
    /// apart. It said 0 fps (and almost never said anything).
    #[test]
    fn a_window_drawing_three_frames_a_second_says_3_fps() {
        let mut meter = FrameMeter::new("desktop", 0.0);
        let reports: Vec<Perf> = (0..=20).filter_map(|frame| meter.frame(f64::from(frame) * 333_334.0)).collect();
        assert!(!reports.is_empty(), "it reports");
        for report in &reports {
            assert!((report.fps() - 3.0).abs() < 0.2, "3 fps: {}", report.line());
            assert!(
                report.line().starts_with("3 fps · frames too far apart to time"),
                "{}",
                report.line()
            );
        }
    }

    #[test]
    fn a_window_with_nothing_to_draw_says_so() {
        let mut meter = FrameMeter::new("desktop", 0.0);
        meter.frame(0.0);
        meter.frame(16_667.0);
        let report = (1..=90)
            .find_map(|tick| meter.due(f64::from(tick) * 16_667.0))
            .expect("a report a second, drawn or not");
        assert_eq!(report.frames, 1);
        let quiet = (91..=200)
            .find_map(|tick| meter.due(f64::from(tick) * 16_667.0))
            .expect("and the next second");
        assert_eq!(quiet.frames, 0);
        assert!(quiet.line().starts_with("nothing to draw"), "{}", quiet.line());
    }
}
