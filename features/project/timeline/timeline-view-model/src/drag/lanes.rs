//! Which of a track's items a pointer or an area takes, when the track has
//! take lanes: with them shown, the ones on the lanes it's over; with them
//! put away, only what plays there, never a hidden take.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

use comping::{Choice, Comping, LaneId};
use item::Item;
use project::{ProjectState, lanes::Owner};
use timeline::{Range, Timeline};
use track::TrackId;

use super::{lane_band, lane_stack};

/// Where an item lies among those over each other on its row: what's drawn
/// on top, and so what the pointer takes. The clips heard are over the muted
/// ones (a print kept under its takes), then the later start is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Depth {
    /// In its own take lane's band, over what's drawn the row's whole height.
    pub in_band: bool,
    pub muted: bool,
    /// Seconds.
    pub start: f64,
}

impl Depth {
    /// `item`'s, on a row whose take lanes are put away.
    #[must_use]
    pub fn of(item: &Item) -> Depth {
        Depth {
            in_band: false,
            muted: item.muted,
            start: item.position,
        }
    }

    /// `Greater`: over `other`.
    #[must_use]
    pub fn against(self, other: Depth) -> Ordering {
        self.in_band
            .cmp(&other.in_band)
            .then(other.muted.cmp(&self.muted))
            .then(self.start.total_cmp(&other.start))
    }
}

/// The tracks' lanes, each read once.
pub struct TakeLanes<'a> {
    project: &'a ProjectState,
    timeline: &'a Timeline,
    read: RefCell<HashMap<TrackId, Comping>>,
    kinds: RefCell<HashMap<TrackId, Option<Vec<String>>>>,
}

impl<'a> TakeLanes<'a> {
    #[must_use]
    pub fn of(project: &'a ProjectState, timeline: &'a Timeline) -> TakeLanes<'a> {
        TakeLanes {
            project,
            timeline,
            read: RefCell::default(),
            kinds: RefCell::default(),
        }
    }

    fn with<T>(&self, track: TrackId, read: impl FnOnce(&Comping) -> T) -> T {
        read(
            self.read
                .borrow_mut()
                .entry(track)
                .or_insert_with(|| self.project.comping(Owner::Track(track))),
        )
    }

    /// Whether `item` is heard anywhere in `range`, as its track's lanes play.
    #[must_use]
    pub fn plays(&self, item: &Item, range: Range) -> bool {
        let Some(lane) = item.lane else { return true };
        self.with(item.track, |comping| match comping.active() {
            None => true,
            Some(Choice::Lane(playing)) => playing == lane,
            Some(Choice::Comp(comp)) => comping.comp(comp).is_some_and(|comp| {
                comp.areas
                    .iter()
                    .any(|area| area.lane == lane && area.start < range.end && area.end > range.start)
            }),
        })
    }

    /// Whether `item`'s track shows its lanes.
    #[must_use]
    pub fn shown(&self, track: TrackId) -> bool {
        self.timeline.view.lanes_shown.contains(&track)
    }

    /// Whether a pointer in `range` (as wide as it's precise), over `over`
    /// when its track's lanes show, is on `item`'s lane.
    #[must_use]
    pub fn under(&self, item: &Item, over: Option<LaneId>, range: Range) -> bool {
        match (item.lane, over) {
            (Some(own), Some(over)) => own == over,
            _ => self.plays(item, range),
        }
    }

    /// Whether an area down `rows` of its track's row (0 the top, 1 the
    /// foot) and across `range` takes `item`: its lane's band crossed when
    /// they show, or what plays (drawn at the top, or when they don't).
    #[must_use]
    pub fn crossed(&self, item: &Item, rows: (f64, f64), range: Range) -> bool {
        // On its kind's lane, where the track has one for each.
        let band = self
            .kinds
            .borrow_mut()
            .entry(item.track)
            .or_insert_with(|| crate::kind_lanes::on(self.project, &self.timeline.view, item.track))
            .as_ref()
            .and_then(|kinds| crate::kind_lanes::place(kinds, item));
        if band.is_some_and(|(top, height)| rows.0 >= top + height || rows.1 <= top) {
            return false;
        }
        let Some(lane) = item.lane else { return true };
        let heard = || {
            self.plays(
                item,
                Range {
                    start: range.start.max(item.position),
                    end: range.end.min(item.end()),
                },
            )
        };
        if !self.shown(item.track) {
            return heard();
        }
        let mut lanes: Vec<LaneId> = self.with(item.track, |comping| comping.lanes().iter().map(|own| own.id).collect());
        crate::takes::that_show(self.project, &self.timeline.view, item.track, &mut lanes);
        if lanes.is_empty() {
            return heard();
        }
        let in_its_own = lanes.iter().position(|own| *own == lane).is_some_and(|n| {
            let (top, height) = lane_band(1.0, lanes.len(), n);
            rows.0 < top + height && rows.1 > top
        });
        in_its_own || (rows.0 < lane_stack(1.0, lanes.len()).0 && heard())
    }

    /// Whether a razor area across `range` takes `item`: every lane shown,
    /// or what plays.
    #[must_use]
    pub fn razored(&self, item: &Item, range: Range) -> bool {
        self.crossed(item, (0.0, 1.0), range)
    }
}
