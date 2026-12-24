//! A drag held at the lanes' edge: the view follows it there. By default
//! it pans (continuously, faster the further past the edge the pointer
//! is); with the window's Zoom preferences it zooms out instead, the
//! time axis and the rows each on its own switch (the owner, 2026-12-17:
//! a drag never zooms unless asked to).

use timeline::{TimelineAction, View};

/// How far inside the lanes' edge a held pointer starts to push, px.
pub const MARGIN_PX: f64 = 24.0;
/// The most the view moves in one step, px.
pub const MOST_PX: f64 = 40.0;
/// How many pixels deeper the pointer goes for each pixel the view moves.
const DEPTH_PER_PX: f64 = 4.0;

/// Whether a drag at the edge zooms out to keep going, the time axis and
/// the rows each (off: it pans).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragZoom {
    pub time: bool,
    pub rows: bool,
}

/// Where the lanes are on screen, one axis: from `start` to `end` px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub start: f64,
    pub end: f64,
}

/// How hard a pointer at `at` pushes past `reach`'s edge, px a step:
/// negative toward its start, positive toward its end, 0 clear of both.
/// A reach too narrow for two margins never pushes.
#[must_use]
pub fn push(at: f64, reach: Reach) -> f64 {
    if reach.end - reach.start <= 2.0 * MARGIN_PX {
        return 0.0;
    }
    let past_end = at - (reach.end - MARGIN_PX);
    let before_start = (reach.start + MARGIN_PX) - at;
    let speed = |depth: f64| (depth / DEPTH_PER_PX).clamp(1.0, MOST_PX);
    match (past_end > 0.0, before_start > 0.0) {
        (true, _) => speed(past_end),
        (_, true) => -speed(before_start),
        _ => 0.0,
    }
}

/// The lanes as the view shows them: `width` px across, `height` down,
/// and the furthest the rows scroll down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lanes {
    pub width: f64,
    pub height: f64,
    pub furthest_top: f64,
}

/// How hard the pointer pushes on each axis, px a step ([`push`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Push {
    pub across: f64,
    pub down: f64,
}

impl Push {
    /// Whether it pushes at all.
    #[must_use]
    pub fn any(self) -> bool {
        self.across != 0.0 || self.down != 0.0
    }
}

/// What one step at the edge does to the view.
#[derive(Debug, Clone, PartialEq)]
pub enum Follow {
    /// Scroll or zoom the time axis, or scroll the rows.
    View(TimelineAction),
    /// The rows drawn `factor` times as tall, `held` still.
    Rows { factor: f64, held: Held },
}

/// Which edge of the lanes stays put as the rows shrink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Top,
    Bottom,
}

/// The view's steps for a pointer pushing `push` at `view` over `lanes`: a pan, or with `zooming` a zoom out,
/// on each axis pushed that has somewhere to go.
#[must_use]
pub fn follow(view: &View, push: Push, zooming: DragZoom, lanes: Lanes) -> Vec<Follow> {
    [
        time_step(view, push.across, zooming.time, lanes.width),
        rows_step(view, push.down, zooming.rows, lanes),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The time axis's step: past the end, on (or wider, about the left edge);
/// before the start, back (or wider, about the right edge) until the song's
/// start shows.
fn time_step(view: &View, across: f64, zooms: bool, width: f64) -> Option<Follow> {
    let zoom = view.zoom.max(f64::EPSILON);
    if across == 0.0 || (across < 0.0 && view.scroll <= 0.0) {
        return None;
    }
    if !zooms {
        return Some(Follow::View(TimelineAction::ScrollTo {
            at: (view.scroll + across / zoom).max(0.0),
        }));
    }
    let factor = width / (width + across.abs());
    let held_edge = if across > 0.0 { view.scroll } else { view.scroll + width / zoom };
    let floor = timeline::MIN_ZOOM / zoom;
    (factor > floor).then_some(Follow::View(TimelineAction::ZoomAround { factor, at: held_edge }))
}

/// The rows' step: down past the bottom, up past the top, while there are
/// rows that way; with `zooms`, the rows shrunk instead, the other edge held.
fn rows_step(view: &View, down: f64, zooms: bool, lanes: Lanes) -> Option<Follow> {
    let more_that_way = if down > 0.0 {
        view.top < lanes.furthest_top
    } else {
        view.top > 0.0
    };
    if down == 0.0 || !more_that_way {
        return None;
    }
    if !zooms {
        return Some(Follow::View(TimelineAction::ScrollTracks {
            top: (view.top + down).clamp(0.0, lanes.furthest_top),
        }));
    }
    let factor = lanes.height / (lanes.height + down.abs());
    let held = if down > 0.0 { Held::Top } else { Held::Bottom };
    Some(Follow::Rows { factor, held })
}

#[cfg(test)]
mod tests;
