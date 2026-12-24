//! The shared timeline's gestures as pure functions: where a click seeks
//! to, and the view action a wheel notch asks for (the timeline contract's,
//! so the same rule refuses a zoom out of range here as in Session).

use arrangement_canvas::Camera;
use timeline::{TimelineAction, View};

/// How far one notch of a wheel moves the view across, pixels.
pub const NOTCH_PX: f64 = 48.0;
/// How much one notch zooms in (out, the other way).
pub const NOTCH_ZOOM: f64 = 1.25;

/// The second under `x`, pixels from the lanes' left edge (right of the
/// panel), as `camera` sees it: never before the song's start.
#[must_use]
pub fn seconds_at(camera: &Camera, x: f64) -> f64 {
    (camera.scroll + x / camera.zoom.max(f64::EPSILON)).max(0.0)
}

/// The row (its index in `lanes.rows`) under `y`, pixels from the
/// timeline's top, the rows scrolled down `scrolled`: none over the ruler
/// and the bands, or under the last row.
#[must_use]
pub fn row_at(lanes: &arrangement_canvas::Lanes, scrolled: f64, y: f64) -> Option<usize> {
    if y < lanes.top {
        return None;
    }
    let inside = y - lanes.top + scrolled;
    lanes.rows.iter().position(|row| row.top <= inside && inside < row.top + row.height)
}

/// A wheel turned at `x` pixels into the lanes: `lines` notches down
/// (negative: up), `across` notches right. With `zoom` held (Ctrl), it
/// zooms about the second under the pointer; else down and right scroll
/// the time, up and left back.
#[must_use]
pub fn wheel(view: &View, x: f64, (lines, across): (f64, f64), zoom: bool) -> Option<TimelineAction> {
    let zoom_px = view.zoom.max(f64::EPSILON);
    if zoom {
        if lines == 0.0 {
            return None;
        }
        let at = view.scroll + x / zoom_px;
        return Some(TimelineAction::ZoomAround {
            factor: NOTCH_ZOOM.powf(-lines),
            at,
        });
    }
    let notches = if across != 0.0 { across } else { lines };
    (notches != 0.0).then(|| TimelineAction::ScrollTo {
        at: (view.scroll + notches * NOTCH_PX / zoom_px).max(0.0),
    })
}

/// `view` after `action`, or as it was when the timeline refuses it (a
/// zoom out of range).
#[must_use]
pub fn moved(view: &View, action: &TimelineAction) -> View {
    let timeline = timeline::Timeline {
        view: view.clone(),
        ..timeline::Timeline::default()
    };
    timeline.apply(action).map_or_else(|_| view.clone(), |next| next.view)
}

/// The zoom that shows `seconds` across `width` pixels, inside the
/// timeline's range: a song fitted to the window.
#[must_use]
pub fn fit(seconds: f64, width: f64) -> f64 {
    (width / seconds.max(1.0)).clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(scroll: f64, zoom: f64) -> View {
        View {
            scroll,
            zoom,
            ..View::default()
        }
    }

    #[test]
    fn a_click_is_on_the_lane_under_it_and_on_none_over_the_bands() {
        let lane = |name: &str, height: f64| crate::Lane {
            name: name.into(),
            height,
            colour: None,
            items: Vec::new(),
        };
        let layout = crate::Layout {
            ruler: 20.0,
            band: 10.0,
            panel: 100.0,
        };
        let made = crate::lanes(
            &theme::look::Look::fts(),
            &crate::Song::default(),
            &[lane("Reference", 60.0), lane("Patches", 40.0)],
            layout,
        );
        let top = made.top;
        assert_eq!(row_at(&made, 0.0, top - 1.0), None, "the ruler and the bands");
        assert_eq!(row_at(&made, 0.0, top + 10.0), Some(0));
        assert_eq!(row_at(&made, 0.0, top + 70.0), Some(1));
        assert_eq!(row_at(&made, 0.0, top + 101.0), None, "under the last");
        assert_eq!(row_at(&made, 50.0, top + 20.0), Some(1), "scrolled down");
    }

    #[test]
    fn a_click_seeks_to_the_second_under_it() {
        let camera = Camera {
            scroll: 10.0,
            zoom: 50.0,
            top: 0.0,
            width: 800.0,
            height: 200.0,
            rows: 1.0,
        };
        assert_eq!(seconds_at(&camera, 100.0), 12.0);
        let start = Camera { scroll: 0.0, ..camera };
        assert_eq!(seconds_at(&start, -40.0), 0.0, "never before the start");
    }

    #[test]
    fn a_wheel_scrolls_and_with_ctrl_zooms_about_the_pointer() {
        let at = view(10.0, 100.0);
        assert_eq!(wheel(&at, 0.0, (1.0, 0.0), false), Some(TimelineAction::ScrollTo { at: 10.48 }));
        assert_eq!(
            wheel(&at, 0.0, (0.0, -2.0), false),
            Some(TimelineAction::ScrollTo { at: 10.0 - 0.96 })
        );
        assert_eq!(
            wheel(&view(0.1, 100.0), 0.0, (-1.0, 0.0), false),
            Some(TimelineAction::ScrollTo { at: 0.0 }),
            "not before the start"
        );
        assert_eq!(
            wheel(&at, 200.0, (-1.0, 0.0), true),
            Some(TimelineAction::ZoomAround { factor: 1.25, at: 12.0 })
        );
        assert_eq!(wheel(&at, 0.0, (0.0, 0.0), false), None);
        // Zoomed about 12 s: it stays under the pointer.
        let zoomed = moved(&at, &wheel(&at, 200.0, (-1.0, 0.0), true).expect("a zoom"));
        assert!(
            (zoomed.zoom - 125.0).abs() < 1e-9 && (zoomed.scroll + 200.0 / zoomed.zoom - 12.0).abs() < 1e-9,
            "{zoomed:?}"
        );
    }

    #[test]
    fn a_zoom_out_of_range_leaves_the_view_as_it_was() {
        let at = view(0.0, timeline::MAX_ZOOM);
        assert_eq!(moved(&at, &TimelineAction::ZoomAround { factor: 2.0, at: 0.0 }), at);
        assert_eq!(fit(200.0, 1000.0), 5.0);
        assert_eq!(fit(0.0, 1000.0), 1000.0, "an empty song is a second wide");
    }
}
