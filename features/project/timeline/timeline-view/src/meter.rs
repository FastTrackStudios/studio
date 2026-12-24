//! What the arrangement costs, measured always (the guide's
//! `observability/screens.md`): its canvas's frames
//! ([`arrangement_canvas::Meter`]), and the view's own work between them,
//! how often it rendered, published its geometry and laid its lanes out
//! again, and how long each took. Whoever reports for the window takes an
//! [`ArrangementReport`] about once a second. Plain counts, never reactive
//! state, so counting can't ask for a render.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// The arrangement's meter, handed to [`crate::ArrangementView`].
#[derive(Clone, Default, PartialEq)]
pub struct ArrangementMeter {
    pub canvas: arrangement_canvas::Meter,
    view: Rc<RefCell<ViewCounts>>,
}

#[derive(Default, PartialEq)]
struct ViewCounts {
    render_ms: Vec<f64>,
    publish_ms: Vec<f64>,
    lanes_built: u32,
}

/// The arrangement over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArrangementReport {
    pub canvas: arrangement_canvas::CanvasReport,
    /// Times the view rendered, how long one usually took and the longest,
    /// milliseconds.
    pub renders: u32,
    pub render_ms: f64,
    pub render_max_ms: f64,
    /// Times it published its geometry, and the longest, milliseconds.
    pub publishes: u32,
    pub publish_max_ms: f64,
    /// Times its canvas's lanes were laid out again (an edit, never a move
    /// of the view).
    pub lanes_built: u32,
}

impl ArrangementMeter {
    #[must_use]
    pub fn new() -> ArrangementMeter {
        ArrangementMeter::default()
    }

    /// A render begun: it's counted, and timed until the returned guard
    /// drops (as the render returns).
    pub(crate) fn rendering(&self) -> Rendering {
        Rendering {
            view: self.view.clone(),
            started: web_time::Instant::now(),
        }
    }

    pub(crate) fn published(&self, took: Duration) {
        self.view.borrow_mut().publish_ms.push(took.as_secs_f64() * 1e3);
    }

    pub(crate) fn lanes_built(&self) {
        self.view.borrow_mut().lanes_built += 1;
    }

    /// What was counted since the last report, and start again.
    #[must_use]
    pub fn report(&self) -> ArrangementReport {
        let mut view = std::mem::take(&mut *self.view.borrow_mut());
        view.render_ms.sort_by(f64::total_cmp);
        let renders = view.render_ms.len();
        ArrangementReport {
            canvas: self.canvas.report(),
            renders: u32::try_from(renders).unwrap_or(u32::MAX),
            render_ms: view.render_ms.get(renders / 2).copied().unwrap_or(0.0),
            render_max_ms: view.render_ms.last().copied().unwrap_or(0.0),
            publishes: u32::try_from(view.publish_ms.len()).unwrap_or(u32::MAX),
            publish_max_ms: view.publish_ms.iter().copied().fold(0.0, f64::max),
            lanes_built: view.lanes_built,
        }
    }
}

/// A render being timed: counted when it drops.
pub(crate) struct Rendering {
    view: Rc<RefCell<ViewCounts>>,
    started: web_time::Instant,
}

impl Drop for Rendering {
    fn drop(&mut self) {
        self.view.borrow_mut().render_ms.push(self.started.elapsed().as_secs_f64() * 1e3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_publishes_and_lanes_are_counted_until_a_report() {
        let meter = ArrangementMeter::new();
        drop(meter.rendering());
        drop(meter.rendering());
        meter.published(Duration::from_millis(2));
        meter.lanes_built();
        let report = meter.report();
        assert_eq!((report.renders, report.publishes, report.lanes_built), (2, 1, 1));
        assert!((report.publish_max_ms - 2.0).abs() < 1e-9);
        assert_eq!(meter.report(), ArrangementReport::default(), "and starts again");
    }
}
