//! A track's fixed lanes and comps as REAPER 7 keeps them, as the import
//! (`rpp-to-project`'s `carry::lanes`) reads them back:
//!
//! - `FREEMODE 2` and `FIXEDLANES`: the track's items are in fixed lanes
//!   (big lanes, empty ones at the bottom removed: what REAPER gives a
//!   track; how they're shown isn't kept);
//! - `LANESOLO`: the lane that plays, a bit for each lane;
//! - `LANEREC`: the lane new recordings land on;
//! - `LANENAME`: every lane's name, from the top;
//! - `ITEMLANES` and a `LINKEDLANE` line for each area of each comp: from
//!   where to where its lane sounds, from which lane it's taken, onto the
//!   comp lane named as the comp, and its crossfades;
//! - each item's lane, its `YPOS` (its lane's top and height, as fractions
//!   of the track's).
//!
//! REAPER plays the items on the playing lane: its comp lane holds the
//! items REAPER cut from the areas, read as items on that lane. A comp
//! chosen to play rather than a lane (one made here: REAPER's comp is a
//! lane with its own items), a comp no lane is named as, or no choice at
//! all, has no such form: listed, as before.

use std::fmt::Write as _;

use comping::{Choice, Comping, LaneId};
use project::ProjectState;
use project::lanes::Owner;
use track::TrackId;

/// Track `track`'s comping, if it has one REAPER's lines can hold.
fn writable(project: &ProjectState, track: TrackId) -> Option<&Comping> {
    let comping = project.compings.get(Owner::Track(track))?;
    let playing = matches!(comping.active(), Some(Choice::Lane(_)));
    let comps_on_lanes = comping.comps().iter().all(|comp| comp_lane(comping, &comp.name).is_some());
    (playing && comps_on_lanes && !comping.lanes().is_empty() && comping.lanes().len() <= 64).then_some(comping)
}

/// The comp lane named `name`: the first lane so named.
fn comp_lane(comping: &Comping, name: &str) -> Option<usize> {
    comping.lanes().iter().position(|lane| lane.name == name)
}

/// Whether track `track` has lanes and comps that aren't written.
pub(crate) fn unwritten(project: &ProjectState, track: TrackId) -> bool {
    project.compings.get(Owner::Track(track)).is_some() && writable(project, track).is_none()
}

/// Track `track`'s fixed-lane lines, after its strip; empty when it has
/// none written.
pub(crate) fn header(project: &ProjectState, track: TrackId) -> String {
    let Some(comping) = writable(project, track) else {
        return String::new();
    };
    let mut text = String::from("    FREEMODE 2\n    FIXEDLANES 9 0 0 0 0\n");
    if let Some(Choice::Lane(lane)) = comping.active()
        && let Some(index) = comping.lane_index(lane)
    {
        let mask = 1u64 << index;
        let _ = writeln!(text, "    LANESOLO {} {} 0 0 0 0 0 0", mask & 0xffff_ffff, mask >> 32);
    }
    let record = comping
        .record_lane()
        .and_then(|lane| comping.lane_index(lane))
        .map_or(-1, |index| index as i64);
    let _ = writeln!(text, "    LANEREC {record} -1 -1 0");
    let names: Vec<String> = comping.lanes().iter().map(|lane| super::quoted(&lane.name)).collect();
    let _ = writeln!(text, "    LANENAME {}", names.join(" "));
    text
}

/// Track `track`'s `ITEMLANES` and comp areas (`LINKEDLANE`), before its
/// items; empty when it has none written.
pub(crate) fn areas(project: &ProjectState, track: TrackId) -> String {
    let Some(comping) = writable(project, track) else {
        return String::new();
    };
    let mut text = String::new();
    let _ = writeln!(text, "    ITEMLANES {}", comping.lanes().len());
    for comp in comping.comps() {
        let Some(onto) = comp_lane(comping, &comp.name) else { continue };
        for area in &comp.areas {
            let Some(from) = comping.lane_index(area.lane) else { continue };
            let _ = writeln!(
                text,
                "    LINKEDLANE {} {} {from} {onto} -1 {} {}",
                area.start, area.end, area.fade_in, area.fade_out
            );
        }
    }
    text
}

/// An item's `YPOS` on lane `lane` of track `track`, if the track's lanes
/// are written.
pub(crate) fn item_place(project: &ProjectState, track: TrackId, lane: LaneId) -> Option<String> {
    let comping = writable(project, track)?;
    let index = comping.lane_index(lane)?;
    let height = 1.0 / comping.lanes().len() as f64;
    Some(format!("      YPOS {} {height} 2\n", index as f64 * height))
}
