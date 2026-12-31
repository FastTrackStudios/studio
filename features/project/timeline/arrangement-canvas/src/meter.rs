//! What the canvas costs, measured on every frame (the guide's
//! `observability/screens.md`: count the causes beside the symptom). The
//! widget tells a [`Meter`] about each frame it draws; whoever reports for
//! the window takes a [`CanvasReport`] about once a second. Plain counts,
//! not reactive state: counting never asks for a render.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::Painted;

/// The canvas's frames since the last report, shared between the widget
/// and whoever reports.
#[derive(Clone, Default)]
pub struct Meter(Rc<RefCell<Counts>>);

impl PartialEq for Meter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
struct Counts {
    reused: u32,
    paint_ms: Vec<f64>,
    recorded: u64,
    pending: u64,
    placed_max: u64,
    columns: u64,
    incomplete: u32,
    undrawn_max: u64,
    fitted: u64,
}

/// The canvas's frames over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CanvasReport {
    /// Frames drawn from what the last one drew (nothing moved).
    pub reused: u32,
    /// Frames painted.
    pub painted: u32,
    /// How long painting usually took, and the longest, milliseconds.
    pub paint_ms: f64,
    pub paint_max_ms: f64,
    /// Pages recorded: what a frame couldn't take from what it kept.
    pub recorded: u64,
    /// Items a frame left for a later one (no time left to fit their page
    /// while the view moved).
    pub pending: u64,
    /// Frames that left something undrawn, and the most one left: what a
    /// person scrolling sees missing.
    pub incomplete: u32,
    pub undrawn_max: u64,
    /// Item pages fitted over a new span of sizes.
    pub fitted: u64,
    /// The most pages one frame placed.
    pub placed_max: u64,
    /// Waveform columns read from peaks.
    pub columns: u64,
}

impl Meter {
    #[must_use]
    pub fn new() -> Meter {
        Meter::default()
    }

    /// A frame drawn as the last was.
    pub fn reused(&self) {
        self.0.borrow_mut().reused += 1;
    }

    /// A frame painted, what it did and how long it took.
    pub fn painted(&self, painted: &Painted, took: Duration) {
        let mut counts = self.0.borrow_mut();
        counts.paint_ms.push(took.as_secs_f64() * 1e3);
        counts.recorded += painted.recorded as u64;
        counts.pending += painted.pending as u64;
        counts.placed_max = counts.placed_max.max(painted.placed as u64);
        counts.columns += painted.columns as u64;
        counts.fitted += painted.fitted as u64;
        if painted.pending > 0 {
            counts.incomplete += 1;
            counts.undrawn_max = counts.undrawn_max.max(painted.pending as u64);
        }
    }

    /// What was counted since the last report, and start again.
    #[must_use]
    pub fn report(&self) -> CanvasReport {
        let mut counts = std::mem::take(&mut *self.0.borrow_mut());
        counts.paint_ms.sort_by(f64::total_cmp);
        let painted = counts.paint_ms.len();
        CanvasReport {
            reused: counts.reused,
            painted: u32::try_from(painted).unwrap_or(u32::MAX),
            paint_ms: counts.paint_ms.get(painted / 2).copied().unwrap_or(0.0),
            paint_max_ms: counts.paint_ms.last().copied().unwrap_or(0.0),
            recorded: counts.recorded,
            pending: counts.pending,
            placed_max: counts.placed_max,
            columns: counts.columns,
            incomplete: counts.incomplete,
            undrawn_max: counts.undrawn_max,
            fitted: counts.fitted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_the_frames_since_the_last_and_starts_again() {
        let meter = Meter::new();
        meter.reused();
        for (ms, recorded) in [(1.0, 3), (3.0, 0), (2.0, 1)] {
            let painted = Painted {
                visited: 0,
                placed: 10 * recorded,
                recorded,
                pending: 1,
                stood_in: 0,
                columns: 256,
                runs: 0,
                fitted: 0,
                sections: [0.0; 5],
                instanced: (0, 0),
            };
            meter.painted(&painted, Duration::from_secs_f64(ms / 1e3));
        }
        let report = meter.report();
        assert_eq!(
            (
                report.reused,
                report.painted,
                report.recorded,
                report.pending,
                report.placed_max,
                report.columns
            ),
            (1, 3, 4, 3, 30, 768)
        );
        assert!(
            (report.paint_ms - 2.0).abs() < 1e-9 && (report.paint_max_ms - 3.0).abs() < 1e-9,
            "{report:?}"
        );
        assert_eq!(meter.report(), CanvasReport::default(), "and starts again");
    }
}
