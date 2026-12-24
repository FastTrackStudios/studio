//! A track's own marks: regions that say how a stretch of the track is
//! edited, and named markers. Kept with the track, not a take, so they hold
//! for every take, comp and edit lane of it; a folder's count for every
//! track under it ([`TrackMarks::regions_over`]).
//!
//! Old Studio: `daw-view/src/track_regions.rs` (the values) and
//! `engine-edit/src/track_regions.rs` (the rules and `TRACK_MARKS`,
//! `TRACK_MARKER_ADD`, `TRACK_MARKERS_SET`, `TRACK_MARKS_REMOVE`,
//! `TRACK_REGION_ADD`, `TRACK_REGION_EDIT`) at `6985ad98f`, where they were
//! JSON in the track's extension state (`fts.marks`). Here they are
//! document state of their own, by track.
//!
//! Differs from old Studio: a Grid region must name its grid
//! ([`EditKind::Grid`] holds a [`Division`]); old Studio allowed a Grid
//! with none, and every reader then skipped it (`figure_at`,
//! `part_grid_at` filter `division.is_some()`). Ids are chosen by whoever
//! adds (as the ruler's marks are), unique across every track's marks,
//! instead of a random string unique within one track.

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::MarkId;

/// A grid, as a whole note's division: 16 sixteenths, 3 half-note
/// triplets, 12 eighth triplets, 24 sixteenth triplets. Never 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "u32", into = "u32")]
pub struct Division(u32);

impl Division {
    /// `n` as a grid, unless it is 0.
    pub const fn new(n: u32) -> Option<Division> {
        if n == 0 { None } else { Some(Division(n)) }
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// As a note value: 16 → `1/16`, 3 → `1/2T`, 12 → `1/8T` (old `grid_name`).
    pub fn name(self) -> String {
        if self.0.is_multiple_of(3) {
            format!("1/{}T", self.0 / 3 * 2)
        } else {
            format!("1/{}", self.0)
        }
    }

    /// A grid from how people write one: `1/16`, `1/8T`, `half triplet`,
    /// or a division (`12`). Old `parse_grid`.
    pub fn parse(text: &str) -> Option<Division> {
        let text = text.trim().to_ascii_lowercase();
        if let Ok(n) = text.parse::<u32>() {
            return Division::new(n);
        }
        const WORDS: [(&str, u32); 6] = [
            ("whole", 1),
            ("half", 2),
            ("quarter", 4),
            ("eighth", 8),
            ("sixteenth", 16),
            ("thirty-second", 32),
        ];
        let (value, triplet) = if let Some(rest) = text.strip_prefix("1/") {
            (rest.trim_end_matches('t').trim().parse::<u32>().ok()?, rest.ends_with('t'))
        } else {
            let (_, n) = WORDS.iter().find(|(word, _)| text.starts_with(word))?;
            (*n, text.contains("triplet"))
        };
        Division::new(if triplet { value.saturating_mul(3) / 2 } else { value })
    }
}

impl TryFrom<u32> for Division {
    type Error = &'static str;
    fn try_from(n: u32) -> Result<Division, &'static str> {
        Division::new(n).ok_or("a grid of 0")
    }
}

impl From<Division> for u32 {
    fn from(division: Division) -> u32 {
        division.0
    }
}

/// How a region's stretch is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditKind {
    /// Its hits on a grid of its own.
    Grid { division: Division },
    /// Left as played: no quantize moves a hit in it.
    NoQuantize,
    /// A fill: left as played unless a quantize is asked to edit fills,
    /// then on its own grid if it has one.
    Fill {
        #[serde(default)]
        division: Option<Division>,
    },
    /// Only a note.
    Note,
}

/// Who put a region there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// By hand.
    #[default]
    Manual,
    /// Proposed (from the MIDI, from the hits), not yet decided (old `Auto`).
    Proposed,
    /// Proposed and approved.
    Approved,
    /// Proposed and turned down: kept, so it isn't proposed again.
    Rejected,
}

/// A stretch of a track, from `start` up to `end` seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackRegion {
    pub id: MarkId,
    pub start: f64,
    pub end: f64,
    #[serde(flatten)]
    pub kind: EditKind,
    #[serde(default)]
    pub origin: Origin,
    #[serde(default)]
    pub note: String,
}

impl TrackRegion {
    /// Whether it holds hits: anything but one turned down.
    pub fn counts(&self) -> bool {
        self.origin != Origin::Rejected
    }

    /// Whether `at` is in it: from its start, up to its end.
    pub fn contains(&self, at: f64) -> bool {
        (self.start..self.end).contains(&at)
    }
}

/// A named moment on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackMarker {
    pub id: MarkId,
    pub at: f64,
    #[serde(default)]
    pub name: String,
}

/// One track's regions and markers, each in time order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OneTrack {
    #[serde(default)]
    pub regions: Vec<TrackRegion>,
    #[serde(default)]
    pub markers: Vec<TrackMarker>,
}

impl OneTrack {
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty() && self.markers.is_empty()
    }

    fn sort(&mut self) {
        self.regions
            .sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)).then(a.id.cmp(&b.id)));
        self.markers.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.cmp(&b.id)));
    }
}

/// Every track's own marks, by track. A track with none isn't listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TrackMarks {
    tracks: BTreeMap<TrackId, OneTrack>,
}

impl TrackMarks {
    /// The marks a merged document or an importer holds: a repeated id
    /// keeps its first, a place that isn't a number is dropped, a region's
    /// ends are put in order, each list sorted.
    pub fn from_parts(parts: impl IntoIterator<Item = (TrackId, OneTrack)>) -> TrackMarks {
        let mut marks = TrackMarks::default();
        for (track, one) in parts {
            for mut region in one.regions {
                if region.start.is_finite() && region.end.is_finite() && !marks.has(region.id) {
                    if region.end < region.start {
                        core::mem::swap(&mut region.start, &mut region.end);
                    }
                    marks.tracks.entry(track).or_default().regions.push(region);
                }
            }
            for marker in one.markers {
                if marker.at.is_finite() && !marks.has(marker.id) {
                    marks.tracks.entry(track).or_default().markers.push(marker);
                }
            }
        }
        marks.tracks.values_mut().for_each(OneTrack::sort);
        marks
    }

    /// The tracks that have marks, and theirs (old `TRACK_MARKS`).
    pub fn tracks(&self) -> impl Iterator<Item = (TrackId, &OneTrack)> {
        self.tracks.iter().map(|(track, one)| (*track, one))
    }

    /// One track's marks (none for a track without).
    pub fn of(&self, track: TrackId) -> Option<&OneTrack> {
        self.tracks.get(&track)
    }

    /// The regions that count on a track: its own and every folder's above
    /// it. `chain` is the track, then its parent, up to the top.
    pub fn regions_over(&self, chain: impl IntoIterator<Item = TrackId>) -> Vec<&TrackRegion> {
        chain
            .into_iter()
            .filter_map(|track| self.tracks.get(&track))
            .flat_map(|one| one.regions.iter())
            .filter(|region| region.counts())
            .collect()
    }

    /// The marks without a removed track's.
    pub fn without_track(&self, track: TrackId) -> TrackMarks {
        let mut next = self.clone();
        next.tracks.remove(&track);
        next
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    fn has(&self, id: MarkId) -> bool {
        self.tracks
            .values()
            .any(|one| one.regions.iter().any(|r| r.id == id) || one.markers.iter().any(|m| m.id == id))
    }

    fn region_mut(&mut self, track: TrackId, id: MarkId) -> Result<&mut TrackRegion, TrackMarkError> {
        self.tracks
            .get_mut(&track)
            .and_then(|one| one.regions.iter_mut().find(|region| region.id == id))
            .ok_or(TrackMarkError::NoSuchTrackMark { track, id })
    }

    /// The marks after `action`, or why it's refused.
    pub fn apply(&self, action: &TrackMarkAction) -> Result<TrackMarks, TrackMarkError> {
        let mut next = self.clone();
        match action {
            TrackMarkAction::AddTrackMarker { track, marker } => {
                check_time(marker.at)?;
                next.check_free(marker.id)?;
                next.tracks.entry(*track).or_default().markers.push(marker.clone());
            }
            TrackMarkAction::SetTrackMarkers { track, markers, replace } => {
                let one = next.tracks.entry(*track).or_default();
                if let Some(prefix) = replace {
                    one.markers.retain(|marker| !marker.name.starts_with(prefix.as_str()));
                }
                for marker in markers {
                    check_time(marker.at)?;
                    next.check_free(marker.id)?;
                    next.tracks.entry(*track).or_default().markers.push(marker.clone());
                }
            }
            TrackMarkAction::AddTrackRegion { track, region } => {
                check_span(region.start, region.end)?;
                next.check_free(region.id)?;
                next.tracks.entry(*track).or_default().regions.push(region.clone());
            }
            TrackMarkAction::SetTrackRegionBounds { track, id, start, end } => {
                check_span(*start, *end)?;
                let region = next.region_mut(*track, *id)?;
                (region.start, region.end) = (*start, *end);
            }
            TrackMarkAction::SetTrackRegionKind { track, id, kind } => next.region_mut(*track, *id)?.kind = *kind,
            TrackMarkAction::SetTrackRegionNote { track, id, note } => next.region_mut(*track, *id)?.note.clone_from(note),
            TrackMarkAction::SetTrackRegionOrigin { track, id, origin } => next.region_mut(*track, *id)?.origin = *origin,
            TrackMarkAction::RemoveTrackMarks { track, ids } => {
                let one = next.tracks.get_mut(track);
                for id in ids {
                    let on = one
                        .as_ref()
                        .is_some_and(|one| one.regions.iter().any(|r| r.id == *id) || one.markers.iter().any(|m| m.id == *id));
                    if !on {
                        return Err(TrackMarkError::NoSuchTrackMark { track: *track, id: *id });
                    }
                }
                if let Some(one) = one {
                    one.regions.retain(|region| !ids.contains(&region.id));
                    one.markers.retain(|marker| !ids.contains(&marker.id));
                }
            }
        }
        next.tracks.retain(|_, one| !one.is_empty());
        next.tracks.values_mut().for_each(OneTrack::sort);
        Ok(next)
    }

    fn check_free(&self, id: MarkId) -> Result<(), TrackMarkError> {
        if self.has(id) {
            Err(TrackMarkError::TrackMarkExists { id })
        } else {
            Ok(())
        }
    }
}

fn check_time(at: f64) -> Result<(), TrackMarkError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(TrackMarkError::NotATime { at })
    }
}

fn check_span(start: f64, end: f64) -> Result<(), TrackMarkError> {
    check_time(start)?;
    check_time(end)?;
    if end > start {
        Ok(())
    } else {
        Err(TrackMarkError::EmptyTrackRegion { start, end })
    }
}

/// Everything anyone can do to tracks' own marks. As JSON
/// `{"action": "add_track_region", "track": 4, "region": {…}}`.
///
/// Old `TRACK_REGION_EDIT` changed several fields at once; here each is
/// its own action, and an edit of several is those actions as one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TrackMarkAction {
    /// Put a named marker on a track (old `TRACK_MARKER_ADD`).
    AddTrackMarker { track: TrackId, marker: TrackMarker },
    /// Put many markers on a track at once; `replace` first removes the
    /// track's markers whose names start with it, so a set written again
    /// replaces itself (old `TRACK_MARKERS_SET`).
    SetTrackMarkers {
        track: TrackId,
        markers: Vec<TrackMarker>,
        #[serde(default)]
        replace: Option<String>,
    },
    /// Put a region on a track (old `TRACK_REGION_ADD`). It must end after
    /// it starts.
    AddTrackRegion { track: TrackId, region: TrackRegion },
    /// Set where a track region starts and ends.
    SetTrackRegionBounds { track: TrackId, id: MarkId, start: f64, end: f64 },
    /// Change how a track region's stretch is edited.
    SetTrackRegionKind { track: TrackId, id: MarkId, kind: EditKind },
    /// Change a track region's note.
    SetTrackRegionNote { track: TrackId, id: MarkId, note: String },
    /// Approve or reject a proposed track region (or say who put it there).
    SetTrackRegionOrigin { track: TrackId, id: MarkId, origin: Origin },
    /// Remove markers and regions from a track (old `TRACK_MARKS_REMOVE`).
    /// Every id must be on that track.
    RemoveTrackMarks { track: TrackId, ids: Vec<MarkId> },
}

/// Why a track mark action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TrackMarkError {
    #[error("track {} has no mark {}", track.0, id.0)]
    NoSuchTrackMark { track: TrackId, id: MarkId },
    #[error("track mark {} already exists", id.0)]
    TrackMarkExists { id: MarkId },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("a track region from {start} s to {end} s has no length")]
    EmptyTrackRegion { start: f64, end: f64 },
}

/// The JSON Schema of [`TrackMarkAction`].
pub fn track_mark_action_schema() -> schemars::Schema {
    schemars::schema_for!(TrackMarkAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::{string::ToString, vec};

    use super::{TrackMarkAction::*, *};

    const KIT: TrackId = TrackId(1);
    const SNARE: TrackId = TrackId(2);

    fn grid(n: u32) -> EditKind {
        EditKind::Grid {
            division: Division::new(n).unwrap(),
        }
    }

    fn region(id: u64, start: f64, end: f64, kind: EditKind) -> TrackRegion {
        TrackRegion {
            id: MarkId(id),
            start,
            end,
            kind,
            origin: Origin::Manual,
            note: String::new(),
        }
    }

    fn marker(id: u64, at: f64, name: &str) -> TrackMarker {
        TrackMarker {
            id: MarkId(id),
            at,
            name: name.to_string(),
        }
    }

    /// The kit folder: a triplet figure (1) from 10 to 12, a no-quantize
    /// fill (2) from 20 to 22, a marker (3) at 5.
    fn kit() -> TrackMarks {
        TrackMarks::from_parts([(
            KIT,
            OneTrack {
                regions: vec![region(2, 20.0, 22.0, EditKind::NoQuantize), region(1, 10.0, 12.0, grid(3))],
                markers: vec![marker(3, 5.0, "hit 1")],
            },
        )])
    }

    fn ids(one: &OneTrack) -> (Vec<u64>, Vec<u64>) {
        (
            one.regions.iter().map(|r| r.id.0).collect(),
            one.markers.iter().map(|m| m.id.0).collect(),
        )
    }

    #[test]
    fn divisions_read_and_write_as_note_values() {
        assert_eq!(Division::new(3).unwrap().name(), "1/2T");
        assert_eq!(Division::new(12).unwrap().name(), "1/8T");
        assert_eq!(Division::new(16).unwrap().name(), "1/16");
        assert_eq!(Division::parse("1/8T"), Division::new(12));
        assert_eq!(Division::parse("half triplet"), Division::new(3));
        assert_eq!(Division::parse("24"), Division::new(24));
        assert_eq!(
            (Division::parse("0"), Division::parse("1/0"), Division::parse("loud")),
            (None, None, None)
        );
        assert!(serde_json::from_str::<Division>("0").is_err(), "a grid of 0 isn't read");
    }

    #[test]
    fn from_parts_orders_drops_repeats_and_swaps_backwards_regions() {
        let marks = TrackMarks::from_parts([
            (
                KIT,
                OneTrack {
                    regions: vec![region(1, 12.0, 10.0, grid(3)), region(1, 0.0, 1.0, EditKind::Note)],
                    markers: vec![marker(4, f64::NAN, "x")],
                },
            ),
            (SNARE, OneTrack::default()),
        ]);
        let one = marks.of(KIT).unwrap();
        assert_eq!((one.regions.len(), one.regions[0].start, one.markers.len()), (1, 10.0, 0));
        assert!(marks.of(SNARE).is_none(), "a track with none isn't listed");
    }

    #[test]
    fn add_track_marker() {
        let added = kit()
            .apply(&AddTrackMarker {
                track: SNARE,
                marker: marker(9, 1.0, "x"),
            })
            .unwrap();
        assert_eq!(ids(added.of(SNARE).unwrap()), (vec![], vec![9]));
        assert_eq!(
            kit().apply(&AddTrackMarker {
                track: SNARE,
                marker: marker(1, 1.0, "x")
            }),
            Err(TrackMarkError::TrackMarkExists { id: MarkId(1) }),
            "ids are unique across every track's marks"
        );
        assert!(matches!(
            kit().apply(&AddTrackMarker {
                track: KIT,
                marker: marker(9, f64::INFINITY, "x")
            }),
            Err(TrackMarkError::NotATime { .. })
        ));
    }

    #[test]
    fn set_track_markers_replaces_those_it_names() {
        let set = kit()
            .apply(&SetTrackMarkers {
                track: KIT,
                markers: vec![marker(10, 7.0, "hit 2"), marker(11, 6.0, "hit 3")],
                replace: Some("hit".to_string()),
            })
            .unwrap();
        assert_eq!(ids(set.of(KIT).unwrap()).1, [11, 10], "hit 1 is replaced, the new in time order");
        let kept = kit()
            .apply(&SetTrackMarkers {
                track: KIT,
                markers: vec![marker(10, 7.0, "x")],
                replace: None,
            })
            .unwrap();
        assert_eq!(ids(kept.of(KIT).unwrap()).1, [3, 10]);
        assert_eq!(
            kit().apply(&SetTrackMarkers {
                track: KIT,
                markers: vec![marker(10, 7.0, "a"), marker(10, 8.0, "b")],
                replace: None,
            }),
            Err(TrackMarkError::TrackMarkExists { id: MarkId(10) }),
            "two markers in one set can't share an id"
        );
    }

    #[test]
    fn add_track_region() {
        let added = kit()
            .apply(&AddTrackRegion {
                track: KIT,
                region: region(9, 0.0, 4.0, EditKind::Fill { division: None }),
            })
            .unwrap();
        assert_eq!(ids(added.of(KIT).unwrap()).0, [9, 1, 2]);
        assert_eq!(
            kit().apply(&AddTrackRegion {
                track: KIT,
                region: region(9, 4.0, 4.0, EditKind::Note)
            }),
            Err(TrackMarkError::EmptyTrackRegion { start: 4.0, end: 4.0 })
        );
        assert_eq!(
            kit().apply(&AddTrackRegion {
                track: KIT,
                region: region(3, 0.0, 1.0, EditKind::Note)
            }),
            Err(TrackMarkError::TrackMarkExists { id: MarkId(3) })
        );
    }

    #[test]
    fn set_track_region_bounds() {
        let moved = kit()
            .apply(&SetTrackRegionBounds {
                track: KIT,
                id: MarkId(2),
                start: 1.0,
                end: 2.0,
            })
            .unwrap();
        assert_eq!(ids(moved.of(KIT).unwrap()).0, [2, 1]);
        assert!(matches!(
            kit().apply(&SetTrackRegionBounds {
                track: KIT,
                id: MarkId(2),
                start: 3.0,
                end: 2.0
            }),
            Err(TrackMarkError::EmptyTrackRegion { .. })
        ));
        assert_eq!(
            kit().apply(&SetTrackRegionBounds {
                track: SNARE,
                id: MarkId(2),
                start: 1.0,
                end: 2.0
            }),
            Err(TrackMarkError::NoSuchTrackMark {
                track: SNARE,
                id: MarkId(2)
            }),
            "a region is changed on its own track"
        );
    }

    #[test]
    fn set_track_region_kind_note_and_origin() {
        let marks = kit()
            .apply(&SetTrackRegionKind {
                track: KIT,
                id: MarkId(1),
                kind: grid(12),
            })
            .and_then(|m| {
                m.apply(&SetTrackRegionNote {
                    track: KIT,
                    id: MarkId(1),
                    note: "8th triplets".to_string(),
                })
            })
            .and_then(|m| {
                m.apply(&SetTrackRegionOrigin {
                    track: KIT,
                    id: MarkId(1),
                    origin: Origin::Rejected,
                })
            })
            .unwrap();
        let region = &marks.of(KIT).unwrap().regions[0];
        assert_eq!(
            (region.kind, region.note.as_str(), region.origin),
            (grid(12), "8th triplets", Origin::Rejected)
        );
        assert_eq!(
            kit().apply(&SetTrackRegionNote {
                track: KIT,
                id: MarkId(3),
                note: String::new()
            }),
            Err(TrackMarkError::NoSuchTrackMark { track: KIT, id: MarkId(3) }),
            "3 is a marker, not a region"
        );
    }

    #[test]
    fn remove_track_marks() {
        let removed = kit()
            .apply(&RemoveTrackMarks {
                track: KIT,
                ids: vec![MarkId(1), MarkId(3)],
            })
            .unwrap();
        assert_eq!(ids(removed.of(KIT).unwrap()), (vec![2], vec![]));
        let emptied = removed
            .apply(&RemoveTrackMarks {
                track: KIT,
                ids: vec![MarkId(2)],
            })
            .unwrap();
        assert!(emptied.is_empty(), "a track left with none isn't listed");
        assert_eq!(
            kit().apply(&RemoveTrackMarks {
                track: KIT,
                ids: vec![MarkId(1), MarkId(8)]
            }),
            Err(TrackMarkError::NoSuchTrackMark { track: KIT, id: MarkId(8) }),
            "all or nothing"
        );
    }

    #[test]
    fn a_folders_regions_count_under_it_and_rejected_ones_dont() {
        let marks = kit()
            .apply(&AddTrackRegion {
                track: SNARE,
                region: region(5, 30.0, 31.0, EditKind::Note),
            })
            .and_then(|m| {
                m.apply(&SetTrackRegionOrigin {
                    track: KIT,
                    id: MarkId(2),
                    origin: Origin::Rejected,
                })
            })
            .unwrap();
        let over: Vec<u64> = marks.regions_over([SNARE, KIT]).iter().map(|r| r.id.0).collect();
        assert_eq!(over, [5, 1]);
        assert!(marks.without_track(SNARE).of(SNARE).is_none());
    }

    #[test]
    fn as_json() {
        let action: TrackMarkAction = serde_json::from_str(
            r#"{"action": "add_track_region", "track": 1, "region": {"id": 9, "start": 1, "end": 2, "kind": "grid", "division": 12}}"#,
        )
        .unwrap();
        assert_eq!(
            action,
            AddTrackRegion {
                track: KIT,
                region: region(9, 1.0, 2.0, grid(12))
            }
        );
        let back = serde_json::to_value(kit()).unwrap();
        assert_eq!(serde_json::from_value::<TrackMarks>(back).unwrap(), kit());
        assert!(
            TrackMarkError::NoSuchTrackMark { track: KIT, id: MarkId(4) }
                .to_string()
                .contains('4')
        );
        assert!(track_mark_action_schema().as_object().is_some());
    }
}
