//! The zones as marks, and a drag of one as steps.

use tool::{Button, Hit, Input, Mark, Point, Rect, Value};

use crate::shape::{Capture, Pt, Taper, Zone, apply};

/// The page of the look that draws a zone.
const PAGE: &str = "tool.multi.zone";
/// The smallest box the zones fit in.
const LEAST: (f64, f64) = (72.0, 32.0);

/// What's selected, at the press and again at each step: `owner` tells an
/// editor's selections apart (an envelope, an item).
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub owner: u64,
    pub values: Capture,
}

/// Where `zone` is in `bounds`: the sides wide enough to take hold of,
/// never growing with a long selection.
fn placed(zone: Zone, bounds: Rect) -> Rect {
    let side = (bounds.w * 0.16).clamp(14.0, 44.0);
    let row = bounds.h * 0.17;
    let across = bounds.w - 2.0 * side;
    let (x, y, w, h) = match zone {
        Zone::TiltLeft => (0.0, 0.0, side, 2.0 * row),
        Zone::TiltRight => (bounds.w - side, 0.0, side, 2.0 * row),
        Zone::StretchLeft => (0.0, 2.0 * row, side, bounds.h - 2.0 * row),
        Zone::StretchRight => (bounds.w - side, 2.0 * row, side, bounds.h - 2.0 * row),
        Zone::CompressTop => (side, 0.0, across, row),
        Zone::ScaleTop => (side, row, across, row),
        Zone::Move => (side, 2.0 * row, across / 2.0, bounds.h - 4.0 * row),
        Zone::Warp => (side + across / 2.0, 2.0 * row, across / 2.0, bounds.h - 4.0 * row),
        Zone::ScaleBottom => (side, bounds.h - 2.0 * row, across, row),
        Zone::CompressBottom => (side, bounds.h - row, across, row),
    };
    Rect {
        x: bounds.x + x,
        y: bounds.y + y,
        w,
        h,
    }
}

/// `owner`'s zones over `bounds`: what's drawn and what a press lands on,
/// from one layout. None where they wouldn't fit.
#[must_use]
pub fn marks(owner: u64, bounds: Rect) -> Vec<Mark> {
    if bounds.w < LEAST.0 || bounds.h < LEAST.1 {
        return Vec::new();
    }
    Zone::ALL
        .into_iter()
        .map(|zone| {
            let rect = placed(zone, bounds);
            let fits = rect.h >= 10.0 && rect.w >= zone.label().len() as f64 * 6.0 + 6.0;
            let cursor = if zone.is_in_time() { "ew-resize" } else { "ns-resize" };
            Mark {
                name: format!("{owner}:{}", zone.name()),
                page: PAGE.into(),
                rect,
                fields: vec![("zone.label".into(), Value::Text(if fits { zone.label() } else { "" }.into()))],
                hit: Some(Hit {
                    cursor: cursor.into(),
                    order: 10,
                }),
            }
        })
        .collect()
}

/// A mark's name as its selection's owner and its zone.
fn named(mark: &str) -> Option<(u64, Zone)> {
    let (owner, zone) = mark.split_once(':')?;
    Some((owner.parse().ok()?, Zone::ALL.into_iter().find(|known| known.name() == zone)?))
}

/// What an input came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Taken hold of; nothing has changed yet.
    Held,
    /// The points as `zone` leaves them, in the selection's order; `done`
    /// when it was let go: one edit.
    Shape {
        zone: Zone,
        points: Vec<Pt>,
        readout: String,
        done: bool,
    },
    /// Over, and nothing written.
    Cancel,
}

/// The drag under way, if any.
#[derive(Debug, Default)]
pub struct Gesture(Option<Held>);

#[derive(Debug)]
struct Held {
    zone: Zone,
    selection: Selection,
    /// The box the drag is measured by, and where it started.
    bounds: Rect,
    from: Point,
    at: Point,
    middle: bool,
    taper: Taper,
}

impl Held {
    fn amount(&self) -> f64 {
        if self.zone.is_in_time() {
            (self.at.x - self.from.x) / self.bounds.w
        } else {
            (self.from.y - self.at.y) / self.bounds.h
        }
    }

    fn step(&self, done: bool) -> Step {
        let amount = self.amount();
        let points = apply(self.zone, &self.selection.values, amount, self.taper, self.middle);
        if done && points == self.selection.values.points {
            return Step::Cancel;
        }
        Step::Shape {
            zone: self.zone,
            points,
            readout: format!("{} {:+.0} %", self.zone.label(), amount * 100.0),
            done,
        }
    }
}

impl Gesture {
    /// Whose zone is held.
    #[must_use]
    pub fn owner(&self) -> Option<u64> {
        self.0.as_ref().map(|held| held.selection.owner)
    }

    /// `input`, when it's the multi-tool's (None: the editor's own). A
    /// press is on a zone of `selection(owner)`, whose box is given with
    /// it; one that has changed since (someone else's edit) stops the drag.
    pub fn input(&mut self, input: &Input, selection: impl Fn(u64) -> Option<(Selection, Rect)>) -> Option<Step> {
        if let Input::Press {
            at,
            mark: Some(mark),
            button: Button::Left,
            held,
            ..
        } = input
        {
            let (owner, zone) = named(mark)?;
            let (selection, bounds) = selection(owner)?;
            self.0 = Some(Held {
                zone,
                selection,
                bounds,
                from: *at,
                at: *at,
                middle: held.shift,
                taper: Taper::default(),
            });
            return Some(Step::Held);
        }
        let held = self.0.as_mut()?;
        match input {
            Input::Move { at, held: keys } | Input::Release { at, held: keys } => (held.at, held.middle) = (*at, keys.shift),
            Input::Wheel { lines, .. } => held.taper = held.taper.turned(*lines),
            Input::Cancel => {
                self.0 = None;
                return Some(Step::Cancel);
            }
            Input::Press { .. } | Input::Hover { .. } | Input::Key { .. } => return Some(Step::Held),
        }
        let done = matches!(input, Input::Release { .. });
        let unchanged = selection(held.selection.owner).is_some_and(|(now, _)| now == held.selection);
        let step = if unchanged { held.step(done) } else { Step::Cancel };
        if done || !unchanged {
            self.0 = None;
        }
        Some(step)
    }
}
