//! What the arrangement shows that isn't the document, kept apart from it
//! (the guide's `state/kinds.md`):
//!
//! - [`Presence`]: what one person is doing, sent live to the others and
//!   never saved, never undone: the edit cursor, the time selection, the
//!   loop range they've marked, and what they've selected (tracks, items,
//!   markers and regions). In the document's units: seconds and ids.
//! - [`View`]: what belongs to one window and dies with it: zoom, scroll,
//!   which folders are folded, track heights, snap and follow.
//! - [`TimelineAction`]: everything anyone can do to them, and
//!   [`Timeline::apply`]: what each does, and when it's refused.
//!
//! The old engine kept these in `daw-timeline` (edit cursor, selection)
//! and `daw-view`'s window state, and some as actions on the song
//! (`TIME_SELECTION_SET`, `SESSION_SELECT_TRACK`, `ITEMS_SELECT`,
//! `SESSION_FOLD`). None of them is the document's any more.
//!
//! Ids here may outlive what they name (someone else removes a track you
//! had selected): [`Timeline::prune`] drops the ones that are gone.
//!
//! - [`Arrangement`] ([`arrangement`]): items outlined or filled, and the
//!   page of bars a window steps through; [`arrangement::resolve_span`]:
//!   what a view frames.
//!
//! **Not here:** razor areas, the grid and its divisions, zoom history,
//! a drag in progress, peers' pointers, envelope point selection.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod arrangement;
mod gesture;
mod rulers;
pub use rulers::{Clock, FrameRate, RulerMode, Rulers};

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use item::ItemId;
use marker::MarkId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

pub use self::arrangement::{Arrangement, ArrangementAction, ArrangementError, ItemStyle, Page, PageAt, PageFrame, SpanAsk};
pub use self::gesture::{Gesture, Reshape, Spot, Tool};

/// A stretch of the song in seconds, from `start` up to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Range {
    pub start: f64,
    pub end: f64,
}

impl Range {
    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    pub fn contains(&self, at: f64) -> bool {
        (self.start..self.end).contains(&at)
    }

    fn check(&self) -> Result<(), TimelineError> {
        check_time(self.start)?;
        check_time(self.end)?;
        if self.end > self.start {
            Ok(())
        } else {
            Err(TimelineError::EmptyRange {
                start: self.start,
                end: self.end,
            })
        }
    }
}

fn check_time(at: f64) -> Result<(), TimelineError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(TimelineError::NotATime { at })
    }
}

/// What one person is doing in the arrangement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Presence {
    /// Where editing happens, in seconds.
    pub edit_cursor: f64,
    #[serde(default)]
    pub time_selection: Option<Range>,
    /// The stretch they've marked to loop; the transport loops it when
    /// asked to (its own `set_loop`).
    #[serde(default)]
    pub loop_range: Option<Range>,
    /// Selected tracks, in the order they were picked.
    #[serde(default)]
    pub tracks: Vec<TrackId>,
    #[serde(default)]
    pub items: Vec<ItemId>,
    /// Point ids on one envelope. Reordering points keeps the selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope_points: Option<automation::PointSet>,
    /// Selected markers and regions.
    #[serde(default)]
    pub marks: Vec<MarkId>,
    /// Razor areas: stretches of time on single tracks, several at once,
    /// what a razor move or copy takes. Each person's own (REAPER keeps them
    /// in the project; with several people on one project, one person's
    /// razor must not cut another's work), shown to the others as presence.
    #[serde(default)]
    pub razor: Vec<RazorArea>,
}

/// One razor area: a stretch of time on one track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RazorArea {
    pub track: TrackId,
    pub range: Range,
}

/// `areas` with `area` added: areas on the same track that overlap or touch
/// it become one (REAPER's), the rest kept in order.
fn add_razor(areas: &mut Vec<RazorArea>, area: RazorArea) {
    let mut merged = area;
    areas.retain(|other| {
        let touches = other.track == merged.track && other.range.start <= merged.range.end && merged.range.start <= other.range.end;
        if touches {
            merged.range = Range {
                start: merged.range.start.min(other.range.start),
                end: merged.range.end.max(other.range.end),
            };
        }
        !touches
    });
    areas.push(merged);
}

/// The fewest and most pixels a second can take: a three-hour song across
/// a narrow window, a single sample across several pixels.
pub const MIN_ZOOM: f64 = 0.01;
pub const MAX_ZOOM: f64 = 200_000.0;
/// How tall the tracks may be drawn, times the look's track height: from a
/// single line (Logic's least) up to one track filling a tall window's
/// lanes. A view keeps inside its own range of these (its lanes' height).
pub const MIN_ROWS: f64 = 0.2;
pub const MAX_ROWS: f64 = 16.0;
/// The tallest a track can be drawn, in pixels.
pub const MAX_HEIGHT: u32 = 4_000;

/// How later material follows edits in this window. Never armed on open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ripple {
    #[default]
    Off,
    Track,
    All,
}

/// Defaults for the next edit. Existing fades stay part of the song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeDefaults {
    pub split_ms: u32,
    pub crossfade_ms: u32,
    pub shape: Option<item::FadeShape>,
    pub automatic: bool,
}
impl Default for FadeDefaults {
    fn default() -> Self {
        Self {
            split_ms: 0,
            crossfade_ms: 10,
            shape: None,
            automatic: true,
        }
    }
}

/// One window's view of the arrangement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct View {
    #[serde(skip)]
    pub ripple: Ripple,
    /// Suspend automatic group expansion in this window only.
    #[serde(skip)]
    pub independent: bool,
    #[serde(skip)]
    pub fades: FadeDefaults,
    /// Pixels a second.
    pub zoom: f64,
    /// The time at the window's left edge, in seconds.
    pub scroll: f64,
    /// How far the tracks are scrolled down, in pixels.
    #[serde(default)]
    pub top: f64,
    /// How tall the tracks are drawn, times the look's track height (the
    /// rows' zoom): 1 is the look's.
    #[serde(default = "one")]
    pub rows: f64,
    /// Folders shown shut.
    #[serde(default)]
    pub folded: Vec<TrackId>,
    /// A recalled layout overrides the song's hidden flags in this window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<track::TrackView>,
    /// A window's name filter, independent of the manager and the mixer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub track_filter: String,
    /// A keyboard delete request. A window consumes it once, never on reload.
    #[serde(skip)]
    pub confirm_tracks: Vec<TrackId>,
    /// Tracks drawn at a height of their own, in pixels.
    #[serde(default)]
    pub heights: Vec<(TrackId, u32)>,
    /// Take lanes with no take of so many stars aren't shown; at 0, all are.
    /// What plays is as it was.
    #[serde(default, skip_serializing_if = "is_none_of_them")]
    pub takes_from: u8,
    /// Tracks whose lanes are shown, each lane under the last; the rest
    /// show only what sounds (`TRACK_SHOW_LANES`).
    #[serde(default)]
    pub lanes_shown: Vec<TrackId>,
    /// Tracks set here to draw each kind of item on a lane of its own, or
    /// all on one. The rest go by the track's kind ([`View::splits_kinds`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds_split: Vec<(TrackId, bool)>,
    /// Snapping to the grid and to marks: on by default.
    #[serde(default = "yes")]
    pub snap: bool,
    /// What snapping snaps to: Smart (follows the zoom) by default.
    #[serde(default)]
    pub grid: Grid,
    #[serde(default)]
    pub rulers: Rulers,
    /// How this window's big clock counts.
    #[serde(default)]
    pub clock: Clock,
    /// The whole song as a strip over the lanes, with the stretch on show.
    #[serde(default)]
    pub overview: bool,
    /// Ruler lanes whose markers and regions aren't shown here (by number;
    /// a mark with no lane is on the first).
    #[serde(default)]
    pub mark_lanes_hidden: Vec<u32>,
    /// Items dragged move in steps of the grid, keeping their distance
    /// from it (Logic's relative snapping); off, their start lands on a
    /// line (absolute).
    #[serde(default)]
    pub snap_relative: bool,
    #[serde(default)]
    pub targets: SnapTargets,
    /// Scrolling to keep the playhead in sight.
    #[serde(default)]
    pub follow: bool,
    /// When following, keep the playhead in the middle instead of turning pages.
    #[serde(default)]
    pub continuous: bool,
    /// Transposing parts shown at concert pitch, every staff in the
    /// song's key (on by default); off, each part as its player reads it.
    #[serde(default = "yes")]
    pub concert: bool,
    /// Automation shown: each track's envelope lanes, and its button for
    /// them. Off by default: the tracks alone (the owner, 2026-12-15).
    #[serde(default)]
    pub automation: bool,
    /// Unset follows existing master lanes until the user chooses a visibility.
    #[serde(default)]
    pub master: Option<bool>,
}

fn yes() -> bool {
    true
}

fn is_none_of_them(stars: &u8) -> bool {
    *stars == 0
}

/// Extra magnetic edges. Preserve edge and cursor snapping for older views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SnapTargets {
    pub edges: bool,
    pub cursor: bool,
    pub marks: bool,
    pub razor: bool,
    pub hits: bool,
    pub stretch: bool,
}

impl Default for SnapTargets {
    fn default() -> Self {
        Self {
            edges: true,
            cursor: true,
            marks: false,
            razor: false,
            hits: false,
            stretch: false,
        }
    }
}

/// What the grid snaps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "grid", rename_all = "snake_case")]
pub enum Grid {
    /// Follows the zoom: the finest note value still wide enough on
    /// screen, up to a bar (Logic's Smart).
    #[default]
    Smart,
    /// Whole bars.
    Bar,
    Dotted {
        value: u16,
    },
    Swing {
        value: u16,
    },
    Frames {
        fps: u16,
    },
    Samples {
        hz: u32,
    },
    /// A note value: 4 a quarter (a beat in 4/4), 8 an eighth, up to 64;
    /// `triplet` three in the time of two.
    Note {
        value: u16,
        #[serde(default)]
        triplet: bool,
    },
}

/// The note values a grid can be: a whole note to a sixty-fourth.
pub const NOTE_VALUES: [u16; 7] = [1, 2, 4, 8, 16, 32, 64];

fn one() -> f64 {
    1.0
}

impl Default for View {
    /// 100 pixels a second from the start, snapping on.
    fn default() -> View {
        View {
            zoom: 100.0,
            scroll: 0.0,
            top: 0.0,
            rows: 1.0,
            folded: Vec::new(),
            track_filter: String::new(),
            takes_from: 0,
            confirm_tracks: Vec::new(),
            visibility: None,
            heights: Vec::new(),
            lanes_shown: Vec::new(),
            kinds_split: Vec::new(),
            ripple: Ripple::Off,
            independent: false,
            fades: FadeDefaults::default(),
            snap: true,
            grid: Grid::Smart,
            rulers: Rulers::default(),
            clock: Clock::default(),
            overview: false,
            mark_lanes_hidden: Vec::new(),
            snap_relative: false,
            targets: SnapTargets::default(),
            follow: false,
            continuous: false,
            concert: true,
            automation: false,
            master: None,
        }
    }
}

impl View {
    /// Where `at` seconds is drawn, in pixels from the window's left edge.
    pub fn x_of(&self, at: f64) -> f64 {
        (at - self.scroll) * self.zoom
    }

    /// The time drawn at `x` pixels from the left edge.
    pub fn time_at(&self, x: f64) -> f64 {
        self.scroll + x / self.zoom
    }

    /// Whether a mark on `lane` is shown.
    pub fn shows_mark_on(&self, lane: Option<u32>) -> bool {
        !self.mark_lanes_hidden.contains(&lane.unwrap_or(0))
    }

    pub fn is_folded(&self, track: TrackId) -> bool {
        self.folded.contains(&track)
    }

    /// Whether `track` asks for a lane for each kind of item: as this window
    /// says, else a mixed track does.
    pub fn splits_kinds(&self, track: &track::Track) -> bool {
        self.kinds_split
            .iter()
            .find(|(id, _)| *id == track.id)
            .map_or(track.kind == Some(track::TrackKind::Mixed), |(_, split)| *split)
    }

    /// The height `track` is drawn at, if it has its own.
    pub fn height(&self, track: TrackId) -> Option<u32> {
        self.heights.iter().find(|(id, _)| *id == track).map(|(_, height)| *height)
    }
}

/// How a pick changes a selection: a click, Shift, Cmd.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// These and nothing else.
    #[default]
    Only,
    /// These as well.
    Add,
    /// Not these.
    Remove,
    /// Each one in if it was out, out if it was in.
    Toggle,
}

/// Looked up in sets: a big song's 25,000 items picked at once against each
/// other one by one held the window a quarter of a second.
fn pick<T: Copy + Ord>(selected: &mut Vec<T>, these: &[T], how: Pick) {
    match how {
        Pick::Only => {
            selected.clear();
            pick(selected, these, Pick::Add);
        }
        // One click: no set for it.
        Pick::Add if these.len() == 1 => {
            if !selected.contains(&these[0]) {
                selected.push(these[0]);
            }
        }
        Pick::Add => {
            let mut has: BTreeSet<T> = selected.iter().copied().collect();
            selected.extend(these.iter().filter(|one| has.insert(**one)));
        }
        Pick::Remove => {
            let out: BTreeSet<T> = these.iter().copied().collect();
            selected.retain(|one| !out.contains(one));
        }
        Pick::Toggle => {
            let mut had: BTreeSet<T> = selected.iter().copied().collect();
            let out: BTreeSet<T> = these.iter().copied().collect();
            selected.retain(|one| !out.contains(one));
            selected.extend(these.iter().filter(|one| had.insert(**one)));
        }
    }
}

/// One person's presence and one window's view.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Timeline {
    #[serde(default)]
    pub presence: Presence,
    #[serde(default)]
    pub view: View,
}

impl Timeline {
    /// Forget ids that `exists` says are gone: selected tracks, items and
    /// marks, folds and heights.
    pub fn prune(&self, track: impl Fn(TrackId) -> bool, item: impl Fn(ItemId) -> bool, mark: impl Fn(MarkId) -> bool) -> Timeline {
        let mut next = self.clone();
        next.presence.tracks.retain(|id| track(*id));
        next.presence.items.retain(|id| item(*id));
        next.presence.marks.retain(|id| mark(*id));
        next.presence.razor.retain(|area| track(area.track));
        next.view.folded.retain(|id| track(*id));
        next.view.heights.retain(|(id, _)| track(*id));
        next.view.lanes_shown.retain(|id| track(*id));
        next.view.kinds_split.retain(|(id, _)| track(*id));
        next
    }

    /// The timeline after `action`, or why it's refused.
    pub fn apply(&self, action: &TimelineAction) -> Result<Timeline, TimelineError> {
        let mut next = self.clone();
        let (presence, view) = (&mut next.presence, &mut next.view);
        if matches!(
            action,
            TimelineAction::SelectTracks { .. }
                | TimelineAction::SelectItems { .. }
                | TimelineAction::SelectMarks { .. }
                | TimelineAction::ClearSelection
        ) {
            presence.envelope_points = None;
        }
        match action {
            TimelineAction::SelectEnvelopePoints { set, how } => {
                let mut ids = presence
                    .envelope_points
                    .take()
                    .filter(|old| old.envelope == set.envelope)
                    .map(|old| old.ids)
                    .unwrap_or_default();
                pick(&mut ids, &set.ids, *how);
                presence.envelope_points = (!ids.is_empty()).then_some(automation::PointSet {
                    envelope: set.envelope,
                    ids,
                });
                presence.items.clear();
                presence.marks.clear();
            }
            TimelineAction::SetEditCursor { at } => {
                check_time(*at)?;
                presence.edit_cursor = *at;
            }
            TimelineAction::SetTimeSelection { range } => {
                if let Some(range) = range {
                    range.check()?;
                    // As a drag across the ruler: the cursor goes to its start.
                    presence.edit_cursor = range.start;
                }
                presence.time_selection = *range;
            }
            TimelineAction::MarkLoopRange { range } => {
                if let Some(range) = range {
                    range.check()?;
                }
                presence.loop_range = *range;
            }
            TimelineAction::SelectTracks { tracks, how } => pick(&mut presence.tracks, tracks, *how),
            TimelineAction::SelectItems { items, how } => pick(&mut presence.items, items, *how),
            TimelineAction::SetRazor { areas, how } => {
                for area in areas {
                    area.range.check()?;
                }
                if matches!(how, Pick::Only) {
                    presence.razor.clear();
                }
                for area in areas {
                    match how {
                        Pick::Only | Pick::Add => add_razor(&mut presence.razor, *area),
                        Pick::Toggle => match presence.razor.iter().position(|other| other == area) {
                            Some(at) => drop(presence.razor.remove(at)),
                            None => add_razor(&mut presence.razor, *area),
                        },
                        Pick::Remove => presence.razor.retain(|other| other != area),
                    }
                }
            }
            TimelineAction::ClearRazor => presence.razor.clear(),
            TimelineAction::SelectMarks { marks, how } => pick(&mut presence.marks, marks, *how),
            TimelineAction::ClearSelection => {
                presence.tracks.clear();
                presence.items.clear();
                presence.marks.clear();
            }
            TimelineAction::SetZoom { zoom } => {
                check_zoom(*zoom)?;
                view.zoom = *zoom;
            }
            TimelineAction::ZoomAround { factor, at } => {
                check_time(*at)?;
                let zoom = view.zoom * factor;
                check_zoom(zoom)?;
                // `at` stays under the same pixel.
                let x = view.x_of(*at);
                view.zoom = zoom;
                view.scroll = at - x / zoom;
            }
            TimelineAction::ScrollTo { at } => {
                check_time(*at)?;
                view.scroll = *at;
            }
            TimelineAction::ScrollTracks { top } => {
                if !(top.is_finite() && *top >= 0.0) {
                    return Err(TimelineError::BadScroll { top: *top });
                }
                view.top = *top;
            }
            TimelineAction::SetRows { rows } => {
                if !(MIN_ROWS..=MAX_ROWS).contains(rows) {
                    return Err(TimelineError::RowsOutOfRange { rows: *rows });
                }
                view.rows = *rows;
            }
            TimelineAction::SetTrackFilter { pattern } => {
                view.track_filter = pattern.trim().into();
                view.top = 0.;
            }
            TimelineAction::ShowTakesFrom { stars } => view.takes_from = (*stars).min(5),
            TimelineAction::ConfirmTrackRemoval { tracks } => view.confirm_tracks.clone_from(tracks),
            TimelineAction::ApplyTrackView { layout } => {
                view.visibility.clone_from(layout);
                view.folded = layout.as_ref().map_or_else(Vec::new, |saved| saved.folded.clone());
                view.top = 0.;
            }
            TimelineAction::FoldTrack { track, folded } => {
                view.folded.retain(|id| id != track);
                if *folded {
                    view.folded.push(*track);
                }
            }
            TimelineAction::SetTrackHeight { track, height } => {
                if let Some(height) = height.filter(|height| !(1..=MAX_HEIGHT).contains(height)) {
                    return Err(TimelineError::BadHeight { height });
                }
                view.heights.retain(|(id, _)| id != track);
                if let Some(height) = height {
                    view.heights.push((*track, *height));
                }
            }
            TimelineAction::ShowLanes { track, shown } => {
                view.lanes_shown.retain(|id| id != track);
                if *shown {
                    view.lanes_shown.push(*track);
                }
            }
            TimelineAction::SetGroupFollow { on } => view.independent = !*on,
            TimelineAction::SplitKinds { track, split } => {
                view.kinds_split.retain(|(id, _)| id != track);
                view.kinds_split.push((*track, *split));
                // One layout at a time: its take lanes make way.
                if *split {
                    view.lanes_shown.retain(|id| id != track);
                }
            }
            TimelineAction::CycleRipple => {
                view.ripple = match view.ripple {
                    Ripple::Off => Ripple::Track,
                    Ripple::Track => Ripple::All,
                    Ripple::All => Ripple::Off,
                }
            }
            TimelineAction::SetSnap { on } => view.snap = *on,
            TimelineAction::SetRulers { rulers } => view.rulers = *rulers,
            TimelineAction::SetClock { clock } => {
                if clock.main == clock.second {
                    return Err(TimelineError::SameModeTwice { mode: clock.main });
                }
                view.clock = *clock;
            }
            TimelineAction::ShowOverview { on } => view.overview = *on,
            TimelineAction::ShowMarkLane { lane, shown } => {
                view.mark_lanes_hidden.retain(|hidden| hidden != lane);
                if !*shown {
                    view.mark_lanes_hidden.push(*lane);
                }
            }
            TimelineAction::SetGrid { grid } => {
                if matches!(grid, Grid::Frames { fps: 0 } | Grid::Samples { hz: 0 }) {
                    return Err(TimelineError::ZeroGridRate);
                }
                if let Grid::Note { value, .. } | Grid::Dotted { value } | Grid::Swing { value } = grid
                    && !NOTE_VALUES.contains(value)
                {
                    return Err(TimelineError::NoSuchNote { value: *value });
                }
                view.grid = *grid;
            }
            TimelineAction::SetSnapTargets { targets } => view.targets = *targets,
            TimelineAction::SetSnapRelative { on } => view.snap_relative = *on,
            TimelineAction::SetFollow { on } => view.follow = *on,
            TimelineAction::SetFollowMode { continuous } => {
                view.follow = true;
                view.continuous = *continuous;
            }
            TimelineAction::SetConcertPitch { on } => view.concert = *on,
            TimelineAction::EditAutomationItem { .. } | TimelineAction::CopyEnvelopePoints | TimelineAction::PasteEnvelopePoints => {}
            TimelineAction::ShowLastTouched => view.automation = true,
            TimelineAction::ShowMaster { on } => view.master = Some(*on),
            TimelineAction::ShowAllAutomation { on } => view.automation = *on,
        }
        Ok(next)
    }
}

fn check_zoom(zoom: f64) -> Result<(), TimelineError> {
    if (MIN_ZOOM..=MAX_ZOOM).contains(&zoom) {
        Ok(())
    } else {
        Err(TimelineError::ZoomOutOfRange { zoom })
    }
}

/// Operations which need the song tempo, the current selection or several
/// pool and item edits in a single history step. Times are song seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemCurve {
    Capture {
        envelope: automation::EnvelopeId,
        points: bool,
    },
    Glue {
        id: automation::AutomationItemId,
    },
    Stretch {
        id: automation::AutomationItemId,
        end: f64,
    },
    Shape {
        id: automation::AutomationItemId,
        wave: ItemWave,
        denominator: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemWave {
    Sine,
    Triangle,
    Saw,
    Square,
    Ramp,
}

/// Everything anyone can do to their presence and their window's view.
/// As JSON an action is `{"action": "set_edit_cursor", "at": 12.5}`.
///
/// Covers the old `TIME_SELECTION_SET` (set_time_selection),
/// `SESSION_SELECT_TRACK` (select_tracks: `add` is `how: add`),
/// `ITEMS_SELECT`'s edits (select_items, clear_selection), `SESSION_FOLD`
/// (fold_track), `TRACK_SHOW_LANES` (show_lanes), and the window's zoom, scroll, snap and follow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TimelineAction {
    /// Put the edit cursor at `at` seconds.
    SetEditCursor { at: f64 },
    /// Select a stretch of time, the edit cursor at its start; none clears it.
    SetTimeSelection {
        #[serde(default)]
        range: Option<Range>,
    },
    /// Mark a stretch to loop, or none.
    MarkLoopRange {
        #[serde(default)]
        range: Option<Range>,
    },
    /// Select tracks, or add or remove them (`how`).
    SelectTracks {
        tracks: Vec<TrackId>,
        #[serde(default)]
        how: Pick,
    },
    /// Select points on one lane. Changing lanes starts a new selection.
    SelectEnvelopePoints {
        set: automation::PointSet,
        #[serde(default)]
        how: Pick,
    },
    /// Select items, or add or remove them (`how`).
    SelectItems {
        items: Vec<ItemId>,
        #[serde(default)]
        how: Pick,
    },
    /// Razor areas: these only (`Only`, the default), added to the others
    /// (`Add`: overlapping areas on a track become one), toggled or removed.
    SetRazor {
        areas: Vec<RazorArea>,
        #[serde(default)]
        how: Pick,
    },
    /// No razor areas.
    ClearRazor,
    /// Select markers and regions.
    SelectMarks {
        marks: Vec<MarkId>,
        #[serde(default)]
        how: Pick,
    },
    /// Select nothing: no tracks, items or marks.
    ClearSelection,
    /// Set the zoom, in pixels a second.
    SetZoom { zoom: f64 },
    /// Zoom by `factor`, keeping `at` seconds under the same pixel.
    ZoomAround { factor: f64, at: f64 },
    /// Put `at` seconds at the window's left edge.
    ScrollTo { at: f64 },
    /// Scroll the tracks down to `top` pixels.
    ScrollTracks { top: f64 },
    /// Draw the tracks `rows` times the look's track height.
    SetRows { rows: f64 },
    /// Shut a folder, or open it.
    FoldTrack { track: TrackId, folded: bool },
    /// Recall a layout here only. None returns to the song's visibility.
    ApplyTrackView { layout: Option<track::TrackView> },
    /// A case-insensitive name or wildcard pattern. Empty shows all visible rows.
    SetTrackFilter { pattern: String },
    /// Show only the take lanes with a take of so many stars, 1 to 5. 0 shows
    /// them all. What plays doesn't change.
    ShowTakesFrom { stars: u8 },
    /// Open the track deletion preview. Empty acknowledges the request.
    ConfirmTrackRemoval { tracks: Vec<TrackId> },
    /// Draw a track at a height of its own, or the default.
    SetTrackHeight {
        track: TrackId,
        #[serde(default)]
        height: Option<u32>,
    },
    /// Show a track's lanes, or only what sounds.
    ShowLanes { track: TrackId, shown: bool },
    /// Give each kind of item on a track (audio, MIDI, lighting, video) a
    /// lane of its own in this window, or draw them all on one.
    SplitKinds { track: TrackId, split: bool },
    /// Snapping on or off.
    SetSnap { on: bool },
    /// Keep linked edits together in this window.
    SetGroupFollow { on: bool },
    /// Cycle off, per track, all tracks.
    CycleRipple,
    /// What snapping snaps to.
    SetGrid { grid: Grid },
    /// Change the primary ruler, companion rulers or timecode rate in this window.
    SetRulers { rulers: Rulers },
    /// How the big clock counts: its main line and the one under it.
    SetClock { clock: Clock },
    /// Show or hide the overview strip over the lanes.
    ShowOverview { on: bool },
    /// Show the markers and regions on a ruler lane in this window, or not.
    ShowMarkLane { lane: u32, shown: bool },
    /// Items dragged snap relative to where they were (in grid steps) or
    /// absolutely (their start on a line).
    SetSnapRelative { on: bool },
    /// Choose the extra points that attract items and edges during a drag.
    SetSnapTargets { targets: SnapTargets },
    /// The arrangement following the playhead, or not.
    SetFollow { on: bool },
    /// Follow the playhead continuously or a page at a time.
    SetFollowMode { continuous: bool },
    /// Show transposing parts at concert pitch, or as their players read them.
    SetConcertPitch { on: bool },
    /// Show every track's automation (its envelope lanes and its button for
    /// them), or hide it all.
    ShowAllAutomation { on: bool },
    /// Show or hide the master independently of its lanes.
    ShowMaster { on: bool },
    /// The host shows the lane for the control this window last moved.
    ShowLastTouched,
    /// Apply an edit to the automation item in the arrangement.
    EditAutomationItem { edit: ItemCurve },
    /// Copy the selected points into this window's clipboard.
    CopyEnvelopePoints,
    /// Paste the window's copied points at the edit cursor.
    PasteEnvelopePoints,
}

impl TimelineAction {
    /// Whether it changes what a person is doing ([`Presence`]: their edit
    /// cursor, time selection, loop range, what they've selected, their
    /// razor areas), sent live to the others and shown to them; rather than
    /// one window's [`View`] (zoom, scroll, folds, heights, lanes shown,
    /// snap, follow), which never leaves the window.
    pub fn is_presence(&self) -> bool {
        match self {
            TimelineAction::SetEditCursor { .. }
            | TimelineAction::SetTimeSelection { .. }
            | TimelineAction::MarkLoopRange { .. }
            | TimelineAction::SelectTracks { .. }
            | TimelineAction::SelectEnvelopePoints { .. }
            | TimelineAction::SelectItems { .. }
            | TimelineAction::SetRazor { .. }
            | TimelineAction::ClearRazor
            | TimelineAction::SelectMarks { .. }
            | TimelineAction::ClearSelection => true,
            TimelineAction::SetZoom { .. }
            | TimelineAction::ZoomAround { .. }
            | TimelineAction::ScrollTo { .. }
            | TimelineAction::ScrollTracks { .. }
            | TimelineAction::SetRows { .. }
            | TimelineAction::SetTrackFilter { .. }
            | TimelineAction::ShowTakesFrom { .. }
            | TimelineAction::ConfirmTrackRemoval { .. }
            | TimelineAction::ApplyTrackView { .. }
            | TimelineAction::FoldTrack { .. }
            | TimelineAction::SetTrackHeight { .. }
            | TimelineAction::ShowLanes { .. }
            | TimelineAction::SetGroupFollow { .. }
            | TimelineAction::SplitKinds { .. }
            | TimelineAction::CycleRipple
            | TimelineAction::SetSnap { .. }
            | TimelineAction::SetGrid { .. }
            | TimelineAction::SetRulers { .. }
            | TimelineAction::SetClock { .. }
            | TimelineAction::ShowOverview { .. }
            | TimelineAction::ShowMarkLane { .. }
            | TimelineAction::SetSnapTargets { .. }
            | TimelineAction::SetSnapRelative { .. }
            | TimelineAction::SetFollow { .. }
            | TimelineAction::SetFollowMode { .. }
            | TimelineAction::SetConcertPitch { .. }
            | TimelineAction::CopyEnvelopePoints
            | TimelineAction::PasteEnvelopePoints
            | TimelineAction::EditAutomationItem { .. }
            | TimelineAction::ShowLastTouched
            | TimelineAction::ShowMaster { .. }
            | TimelineAction::ShowAllAutomation { .. } => false,
        }
    }
}

/// Why a timeline action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TimelineError {
    #[error("The grid rate must be positive")]
    ZeroGridRate,
    #[error("Move a fader, send or effect control first")]
    NoTouchedControl,
    #[error("Select and copy envelope points first")]
    NoEnvelopePoints,
    #[error("Select an envelope range or a pair of points, or choose an automation item with valid bounds")]
    NoItemCurve,
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("from {start} s to {end} s is no stretch of time")]
    EmptyRange { start: f64, end: f64 },
    #[error("a zoom of {zoom} pixels a second is outside {MIN_ZOOM} to {MAX_ZOOM}")]
    ZoomOutOfRange { zoom: f64 },
    #[error("tracks can't be scrolled to {top}")]
    BadScroll { top: f64 },
    #[error("tracks can't be drawn {rows} times their height: {MIN_ROWS} to {MAX_ROWS}")]
    RowsOutOfRange { rows: f64 },
    #[error("a track can't be {height} pixels tall")]
    BadHeight { height: u32 },
    #[error("The clock counts {} on its other line already", mode.name())]
    SameModeTwice { mode: RulerMode },
    #[error("a grid of 1/{value} notes isn't one: 1, 2, 4, 8, 16, 32 or 64")]
    NoSuchNote { value: u16 },
}

/// The JSON Schema of [`TimelineAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TimelineAction)
}

#[cfg(test)]
mod tests;
