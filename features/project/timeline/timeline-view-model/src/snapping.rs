//! Snapping: the grid's step for the view as it is, and where a time lands
//! on it. Every gesture that snaps asks here, so they all snap alike: an
//! item dragged, an edge trimmed, a stretch of time or a razor marked.

use timeline::{Grid, View};

use crate::Ruler;
use crate::drag::Grab;
use crate::gesture::PointerAt;

/// The narrowest a Smart grid's step may be on screen, pixels: zoomed out,
/// it steps up to coarser note values, then to bars.
pub const SMART_PX: f64 = 14.0;

/// How a gesture snaps now: the grid's step in seconds (none: free), and
/// whether an item keeps its distance from the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snapping {
    pub step: Option<f64>,
    pub relative: bool,
    pub swing: bool,
}

impl Snapping {
    /// No snapping: where the pointer is.
    pub const FREE: Snapping = Snapping {
        step: None,
        relative: false,
        swing: false,
    };

    /// How `view` snaps under `ruler` (its zoom picks Smart's step); none
    /// with the magnet off or `bypass` held (Ctrl, for one drag).
    #[must_use]
    pub fn of(view: &View, ruler: Ruler, bypass: bool) -> Snapping {
        Snapping {
            step: (view.snap && !bypass).then(|| step(view.grid, ruler, view.zoom)),
            relative: view.snap_relative,
            swing: matches!(view.grid, Grid::Swing { .. }),
        }
    }

    /// `at` on the grid: the nearest line, or itself when free.
    #[must_use]
    pub fn time(self, at: f64) -> f64 {
        match self.step.filter(|step| *step > 0.0) {
            Some(step) if self.swing => {
                let first = (at / (2.0 * step)).floor() * 2.0 * step;
                [first, first + 1.2 * step, first + 2.0 * step]
                    .into_iter()
                    .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
                    .unwrap_or(at)
                    .max(0.0)
            }
            Some(step) => ((at / step).round() * step).max(0.0),
            None => at.max(0.0),
        }
    }

    /// Where something that was at `from`, taken to `to`, lands: absolute,
    /// on the line nearest `to`; relative, moved from `from` by whole steps.
    #[must_use]
    pub fn place(self, from: f64, to: f64) -> f64 {
        match self.step.filter(|step| *step > 0.0) {
            Some(_) if self.relative && self.swing => {
                let offset = from - self.time(from);
                (self.time(to - offset) + offset).max(0.0)
            }
            Some(step) if self.relative => (from + ((to - from) / step).round() * step).max(0.0),
            Some(_) => self.time(to),
            None => to.max(0.0),
        }
    }
}

/// A grid's step, seconds, at `pixels_per_second`: Smart, the finest note
/// value at least [`SMART_PX`] wide, a bar at most. A beat is a quarter.
#[must_use]
pub fn step(grid: Grid, ruler: Ruler, pixels_per_second: f64) -> f64 {
    let quarter = 60.0 / ruler.bpm.max(1.0);
    let bar = quarter * f64::from(ruler.beats_per_bar.max(1));
    let note = |value: u16, triplet: bool| quarter * 4.0 / f64::from(value.max(1)) * if triplet { 2.0 / 3.0 } else { 1.0 };
    match grid {
        Grid::Bar => bar,
        Grid::Dotted { value } => note(value, false) * 1.5,
        Grid::Swing { value } => note(value, false),
        Grid::Samples { hz } => 1.0 / f64::from(hz.max(1)),
        Grid::Frames { fps } => 1.0 / f64::from(fps.max(1)),
        Grid::Note { value, triplet } => note(value, triplet),
        Grid::Smart => timeline::NOTE_VALUES
            .iter()
            .rev()
            .map(|value| note(*value, false))
            .find(|seconds| *seconds <= bar && seconds * pixels_per_second >= SMART_PX)
            .unwrap_or(bar),
    }
}

/// What the grid chip says: "Bar", "1/8", "1/16T", or Smart with what it
/// stands at now ("Smart 1/16", "Smart Bar").
#[must_use]
pub fn label(grid: Grid, ruler: Ruler, pixels_per_second: f64) -> String {
    let note = |value: u16, triplet: bool| format!("1/{value}{}", if triplet { "T" } else { "" });
    match grid {
        Grid::Bar => "Bar".into(),
        Grid::Dotted { value } => format!("1/{value}."),
        Grid::Swing { value } => format!("1/{value} swing"),
        Grid::Frames { fps } => format!("{fps} fps"),
        Grid::Samples { hz } => format!("{} kHz", f64::from(hz) / 1000.0),
        Grid::Note { value, triplet } => note(value, triplet),
        Grid::Smart => {
            let now = step(grid, ruler, pixels_per_second);
            let quarter = 60.0 / ruler.bpm.max(1.0);
            let bar = quarter * f64::from(ruler.beats_per_bar.max(1));
            let shown = timeline::NOTE_VALUES
                .iter()
                .find(|value| (quarter * 4.0 / f64::from(**value) - now).abs() < 1e-9 && now < bar - 1e-9);
            match shown {
                Some(value) => format!("Smart {}", note(*value, false)),
                None => "Smart Bar".into(),
            }
        }
    }
}

/// The pointer for `grab`, snapped as `snapping` says: an item's start (the
/// pointer keeps where it held it), an edge, or the moving end of a stretch
/// or a razor. A marquee, a fade and a slip move freely.
#[must_use]
pub fn pointer(grab: Grab, at: PointerAt, snapping: Snapping) -> PointerAt {
    let seconds = match grab {
        Grab::Move { position, offset, .. } => snapping.place(position, at.seconds - offset) + offset,
        // An edit point goes to the grid; a crossfade, like a fade, moves freely.
        Grab::Roll { join, from } if join.touches() => snapping.place(join.start, join.start + at.seconds - from) - join.start + from,
        Grab::Trim { .. } | Grab::Stretch { .. } | Grab::Range { .. } | Grab::Swipe { .. } | Grab::Seam { .. } | Grab::Razor { .. } => {
            snapping.time(at.seconds)
        }
        // By whole steps, wherever in the area it was taken hold of.
        Grab::MoveRazor { from } => Snapping {
            relative: true,
            ..snapping
        }
        .place(from, at.seconds),
        Grab::Marquee { .. }
        | Grab::Fade { .. }
        | Grab::Slip { .. }
        | Grab::Pull { .. }
        | Grab::FadeCurve { .. }
        | Grab::NextFadeShape { .. }
        | Grab::Gain { .. }
        | Grab::Roll { .. } => at.seconds,
    };
    PointerAt { seconds, ..at }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULER: Ruler = Ruler {
        bpm: 120.0,
        beats_per_bar: 4,
    };

    #[test]
    fn exact_and_musical_grids() {
        assert_eq!(step(Grid::Dotted { value: 8 }, RULER, 1.0), 0.375);
        assert_eq!(step(Grid::Frames { fps: 25 }, RULER, 1.0), 0.04);
        assert_eq!(step(Grid::Samples { hz: 48000 }, RULER, 1.0), 1.0 / 48000.0);
        let snap = Snapping {
            step: Some(step(Grid::Swing { value: 8 }, RULER, 1.0)),
            swing: true,
            relative: false,
        };
        assert_eq!(snap.time(0.14), 0.0);
        assert_eq!(snap.time(0.26), 0.3);
        assert_eq!(snap.time(0.42), 0.5);
        assert_eq!(snap.time(0.78), 0.8);
        let relative = Snapping { relative: true, ..snap };
        assert!((relative.place(0.31, 0.52) - 0.51).abs() < 1e-9);
    }

    #[test]
    fn smart_steps_coarser_as_the_view_zooms_out_up_to_a_bar() {
        // 120 bpm: a quarter 0.5 s, a bar 2 s.
        assert_eq!(step(Grid::Smart, RULER, 1000.0), 0.5 / 16.0, "zoomed right in: 1/64");
        assert_eq!(
            step(Grid::Smart, RULER, 100.0),
            0.25,
            "100 px a second: 1/16 is 12.5 px, too narrow: 1/8"
        );
        assert_eq!(step(Grid::Smart, RULER, 30.0), 0.5, "a quarter is 15 px");
        assert_eq!(step(Grid::Smart, RULER, 1.0), 2.0, "zoomed right out: a bar");
        assert_eq!(label(Grid::Smart, RULER, 100.0), "Smart 1/8");
        assert_eq!(label(Grid::Smart, RULER, 1.0), "Smart Bar");
    }

    #[test]
    fn a_grid_of_its_own_is_the_same_at_any_zoom() {
        assert_eq!(step(Grid::Bar, RULER, 1.0), 2.0);
        assert_eq!(step(Grid::Note { value: 8, triplet: false }, RULER, 1.0), 0.25);
        assert!((step(Grid::Note { value: 8, triplet: true }, RULER, 1.0) - 0.25 * 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(label(Grid::Note { value: 16, triplet: true }, RULER, 1.0), "1/16T");
    }

    #[test]
    fn absolute_lands_on_a_line_relative_moves_by_whole_steps_and_off_or_bypassed_is_free() {
        let view = View {
            grid: Grid::Bar,
            ..View::default()
        };
        let snapping = Snapping::of(&view, RULER, false);
        assert_eq!(snapping.place(0.3, 4.9), 4.0, "absolute: the start on bar 3's line");
        let relative = Snapping {
            relative: true,
            ..snapping
        };
        assert_eq!(relative.place(0.3, 4.9), 4.3, "relative: two bars on, still 0.3 s past a line");
        assert_eq!(Snapping::of(&view, RULER, true).place(0.3, 4.9), 4.9, "Ctrl held: free");
        let off = View { snap: false, ..view };
        assert_eq!(Snapping::of(&off, RULER, false).place(0.3, 4.9), 4.9, "the magnet off: free");
        assert_eq!(snapping.place(0.3, -1.0), 0.0, "never before the start");
    }

    #[test]
    fn a_razor_area_goes_by_whole_steps_wherever_its_held() {
        let snapping = Snapping {
            step: Some(2.0),
            swing: false,
            relative: false,
        };
        let to = |seconds| {
            let at = PointerAt {
                seconds,
                track: None,
                across: 0.5,
            };
            pointer(Grab::MoveRazor { from: 4.7 }, at, snapping).seconds
        };
        assert!((to(6.5) - 6.7).abs() < 1e-9, "one step on");
        assert!((to(5.2) - 4.7).abs() < 1e-9, "not yet a step");
    }
}
