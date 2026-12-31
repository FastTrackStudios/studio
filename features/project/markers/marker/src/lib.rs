//! Markers and regions: the names on the song's ruler. A marker is a
//! place; a region is a stretch (a song's sections are regions). Values and
//! pure functions, so the ruler, the navigator, an importer and every test
//! share one set of rules.
//!
//! - [`Marker`], [`Region`] and [`Marks`]: every one, in time order, and
//!   the names of the ruler's lanes.
//! - [`MarkerAction`]: everything anyone can do to them, and
//!   [`Marks::apply`]: what each does, and when it's refused.
//!
//! The fields are the old `daw-proto` `Marker` and `Region`
//! (`marker/marker.rs`, `region/region.rs` at `6985ad98f`), with an id
//! that's chosen by whoever adds one (as tracks' are) instead of a GUID
//! and REAPER's index side by side; REAPER's number is kept as `number`.
//!
//! - [`TrackMarks`] and [`TrackMarkAction`]: each track's own regions (with
//!   how their stretch is edited: [`EditKind`]) and markers (old
//!   `TRACK_MARKS`…), in `track_marks`.
//! - [`PointsOfInterest`] and [`PointOfInterestAction`]: places to check,
//!   each with a note and done (old `POI_*`), in `points`.
//!
//! Each is document state of its own with its own action enum, so the
//! ruler's [`MarkerAction`] is unchanged.
//!
//! - [`roles`]: what a mark is to the song (its start, its end, a section)
//!   and what no edit may break.
//!
//! **Not here** (the old engine has them): the kinds of section, which are
//! the chart's.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod points;
pub mod roles;
mod track_marks;

pub use self::points::{
    PointOfInterest, PointOfInterestAction, PointOfInterestError, PointsOfInterest, SAME_PLACE, point_of_interest_action_schema,
};
pub use self::roles::Role;
pub use self::track_marks::{
    Division, EditKind, OneTrack, Origin, TrackMarkAction, TrackMarkError, TrackMarker, TrackMarks, TrackRegion, track_mark_action_schema,
};

/// A marker or a region. Chosen by whoever adds it, so two people adding
/// at once never pick the same one. Markers and regions share the space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct MarkId(pub u64);

/// A named place on the ruler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Marker {
    pub id: MarkId,
    /// Where, in seconds from the start (negative in a pre-roll).
    pub at: f64,
    #[serde(default)]
    pub name: String,
    /// `0xRRGGBB`, or the ruler's own colour.
    #[serde(default)]
    pub color: Option<u32>,
    /// The ruler lane it's on (REAPER 7.62's lanes), or the first.
    #[serde(default)]
    pub lane: Option<u32>,
    /// The number REAPER shows on it, when it came from REAPER.
    #[serde(default)]
    pub number: Option<u32>,
}

impl Marker {
    pub fn new(id: MarkId, at: f64, name: impl Into<String>) -> Marker {
        Marker {
            id,
            at,
            name: name.into(),
            color: None,
            lane: None,
            number: None,
        }
    }
}

/// A named stretch of the ruler, from `start` up to `end`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Region {
    pub id: MarkId,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: Option<u32>,
    #[serde(default)]
    pub lane: Option<u32>,
    #[serde(default)]
    pub number: Option<u32>,
}

impl Region {
    pub fn new(id: MarkId, start: f64, end: f64, name: impl Into<String>) -> Region {
        Region {
            id,
            start,
            end,
            name: name.into(),
            color: None,
            lane: None,
            number: None,
        }
    }

    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    /// Whether `at` is inside it: from its start, up to its end.
    pub fn contains(&self, at: f64) -> bool {
        (self.start..self.end).contains(&at)
    }
}

/// Every marker and region, each list in time order, and the ruler's lanes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Description")]
pub struct Marks {
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default)]
    regions: Vec<Region>,
    /// The ruler lanes' names, by lane number; unnamed lanes are empty.
    #[serde(default)]
    lanes: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Description {
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default)]
    regions: Vec<Region>,
    #[serde(default)]
    lanes: Vec<String>,
}

impl From<Description> for Marks {
    fn from(description: Description) -> Marks {
        Marks::from_parts(description.markers, description.regions, description.lanes)
    }
}

impl Marks {
    /// The marks to show from whatever a merged document or an importer
    /// holds: a repeated id keeps its first (markers before regions), a
    /// place that isn't a number is dropped, a region's ends are put in
    /// order, and each list is sorted by time. Nothing else is refused.
    pub fn from_parts(
        markers: impl IntoIterator<Item = Marker>,
        regions: impl IntoIterator<Item = Region>,
        lanes: impl IntoIterator<Item = String>,
    ) -> Marks {
        let mut marks = Marks {
            lanes: lanes.into_iter().collect(),
            ..Marks::default()
        };
        // Unnamed lanes at the end aren't lanes: naming one "" removes it,
        // so a merged document or an importer's list holds none either.
        while marks.lanes.last().is_some_and(String::is_empty) {
            marks.lanes.pop();
        }
        for marker in markers {
            if marker.at.is_finite() && !marks.has(marker.id) {
                marks.markers.push(marker);
            }
        }
        for mut region in regions {
            if region.start.is_finite() && region.end.is_finite() && !marks.has(region.id) {
                if region.end < region.start {
                    core::mem::swap(&mut region.start, &mut region.end);
                }
                marks.regions.push(region);
            }
        }
        marks.sort();
        marks
    }

    fn sort(&mut self) {
        self.markers.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.cmp(&b.id)));
        self.regions
            .sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)).then(a.id.cmp(&b.id)));
    }

    /// The markers, in time order.
    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// The regions, by start.
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The ruler lanes' names.
    pub fn lanes(&self) -> &[String] {
        &self.lanes
    }

    pub fn marker(&self, id: MarkId) -> Option<&Marker> {
        self.markers.iter().find(|marker| marker.id == id)
    }

    pub fn region(&self, id: MarkId) -> Option<&Region> {
        self.regions.iter().find(|region| region.id == id)
    }

    /// The regions `at` is in, by start.
    pub fn regions_at(&self, at: f64) -> impl Iterator<Item = &Region> {
        self.regions.iter().filter(move |region| region.contains(at))
    }

    pub fn is_empty(&self) -> bool {
        self.markers.is_empty() && self.regions.is_empty() && self.lanes.is_empty()
    }

    fn has(&self, id: MarkId) -> bool {
        self.marker(id).is_some() || self.region(id).is_some()
    }

    fn marker_mut(&mut self, id: MarkId) -> Result<&mut Marker, MarkerError> {
        self.markers
            .iter_mut()
            .find(|marker| marker.id == id)
            .ok_or(MarkerError::NoSuchMarker { id })
    }

    fn region_mut(&mut self, id: MarkId) -> Result<&mut Region, MarkerError> {
        self.regions
            .iter_mut()
            .find(|region| region.id == id)
            .ok_or(MarkerError::NoSuchRegion { id })
    }

    /// The marks after `action`, or why it's refused.
    pub fn apply(&self, action: &MarkerAction) -> Result<Marks, MarkerError> {
        let mut next = self.clone();
        match action {
            MarkerAction::AddMarker { marker } => {
                check_place(marker.at)?;
                if self.has(marker.id) {
                    return Err(MarkerError::MarkExists { id: marker.id });
                }
                next.markers.push(marker.clone());
            }
            MarkerAction::RemoveMarker { id } => {
                next.marker_mut(*id)?;
                next.markers.retain(|marker| marker.id != *id);
            }
            MarkerAction::MoveMarker { id, at } => {
                check_place(*at)?;
                next.marker_mut(*id)?.at = *at;
            }
            MarkerAction::RenameMarker { id, name } => next.marker_mut(*id)?.name.clone_from(name),
            MarkerAction::SetMarkerColor { id, color } => next.marker_mut(*id)?.color = *color,
            MarkerAction::SetMarkerLane { id, lane } => next.marker_mut(*id)?.lane = *lane,
            MarkerAction::SetMarkerNumber { id, number } => next.marker_mut(*id)?.number = *number,
            MarkerAction::AddRegion { region } => {
                check_span(region.start, region.end)?;
                if self.has(region.id) {
                    return Err(MarkerError::MarkExists { id: region.id });
                }
                next.regions.push(region.clone());
            }
            MarkerAction::RemoveRegion { id } => {
                next.region_mut(*id)?;
                next.regions.retain(|region| region.id != *id);
            }
            MarkerAction::SetRegionBounds { id, start, end } => {
                check_span(*start, *end)?;
                let region = next.region_mut(*id)?;
                (region.start, region.end) = (*start, *end);
            }
            MarkerAction::RenameRegion { id, name } => next.region_mut(*id)?.name.clone_from(name),
            MarkerAction::SetRegionColor { id, color } => next.region_mut(*id)?.color = *color,
            MarkerAction::SetRegionLane { id, lane } => next.region_mut(*id)?.lane = *lane,
            MarkerAction::SetRegionNumber { id, number } => next.region_mut(*id)?.number = *number,
            MarkerAction::NameRulerLane { lane, name } => {
                let at = *lane as usize;
                if at > MAX_LANES {
                    return Err(MarkerError::NoSuchLane { lane: *lane });
                }
                if next.lanes.len() <= at {
                    next.lanes.resize(at + 1, String::new());
                }
                next.lanes[at].clone_from(name);
                while next.lanes.last().is_some_and(String::is_empty) {
                    next.lanes.pop();
                }
            }
        }
        next.sort();
        Ok(next)
    }
}

/// The most ruler lanes there are.
pub const MAX_LANES: usize = 64;

fn check_place(at: f64) -> Result<(), MarkerError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(MarkerError::NotATime { at })
    }
}

/// A region must have length: an end at or before its start is refused
/// (the plan's check for markers: "region end < start refused").
fn check_span(start: f64, end: f64) -> Result<(), MarkerError> {
    check_place(start)?;
    check_place(end)?;
    if end > start {
        Ok(())
    } else {
        Err(MarkerError::EmptyRegion { start, end })
    }
}

/// Everything anyone can do to markers and regions. As JSON an action is
/// `{"action": "move_marker", "id": 3, "at": 12.5}`.
///
/// Covers the Markers and Regions services' setters, `ARRANGE_MARKERS`'s
/// edits (`marker_add`, `marker_move`, `marker_remove`, `region_add`,
/// `region_bounds`, `region_remove`) and what `SECTION_INSERT` and
/// `MARKER_INSERT` commit (an added region or marker).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MarkerAction {
    /// Add a marker. Its id mustn't be taken by a marker or a region.
    AddMarker { marker: Marker },
    /// Remove a marker.
    RemoveMarker { id: MarkId },
    /// Move a marker to `at` seconds.
    MoveMarker { id: MarkId, at: f64 },
    /// Rename a marker.
    RenameMarker { id: MarkId, name: String },
    /// Colour a marker `0xRRGGBB`, or give it the ruler's colour.
    SetMarkerColor {
        id: MarkId,
        #[serde(default)]
        color: Option<u32>,
    },
    /// Put a marker on a ruler lane, or the first.
    SetMarkerLane {
        id: MarkId,
        #[serde(default)]
        lane: Option<u32>,
    },
    /// Add a region. It must end after it starts.
    AddRegion { region: Region },
    /// Remove a region.
    RemoveRegion { id: MarkId },
    /// Set where a region starts and ends, in seconds.
    SetRegionBounds { id: MarkId, start: f64, end: f64 },
    /// Rename a region.
    RenameRegion { id: MarkId, name: String },
    /// Colour a region `0xRRGGBB`, or give it the ruler's colour.
    SetRegionColor {
        id: MarkId,
        #[serde(default)]
        color: Option<u32>,
    },
    /// Put a region on a ruler lane, or the first.
    SetRegionLane {
        id: MarkId,
        #[serde(default)]
        lane: Option<u32>,
    },
    /// Give a marker the number it shows (REAPER's marker index), or none.
    SetMarkerNumber {
        id: MarkId,
        #[serde(default)]
        number: Option<u32>,
    },
    /// Give a region the number it shows, or none.
    SetRegionNumber {
        id: MarkId,
        #[serde(default)]
        number: Option<u32>,
    },
    /// Name a ruler lane (from 0); an empty name unnames it.
    NameRulerLane { lane: u32, name: String },
}

/// Why a marker action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MarkerError {
    #[error("there's no marker {}", id.0)]
    NoSuchMarker { id: MarkId },
    #[error("there's no region {}", id.0)]
    NoSuchRegion { id: MarkId },
    #[error("marker or region {} already exists", id.0)]
    MarkExists { id: MarkId },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("a region from {start} s to {end} s has no length")]
    EmptyRegion { start: f64, end: f64 },
    #[error("there's no ruler lane {lane}")]
    NoSuchLane { lane: u32 },
    #[error("the song has a {} already (marker {})", role.label(), id.0)]
    RoleTaken { role: Role, id: MarkId },
    #[error("sections {} and {} would overlap", first.0, second.0)]
    SectionsOverlap { first: MarkId, second: MarkId },
}

/// The JSON Schema of [`MarkerAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MarkerAction)
}

#[cfg(test)]
mod tests;
