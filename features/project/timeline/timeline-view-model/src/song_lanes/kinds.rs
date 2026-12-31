//! Mark roles use the same lanes and names written by a chart. One batch
//! keeps assigning a lane, naming it and changing the mark together on undo.

use chart_apply::{COUNT_IN, MARKS_LANE, SECTIONS_LANE, SONG_END, SONG_LANE, SONG_START};
use marker::{MarkId, MarkerAction as M, Marks};

use crate::Edit;

pub const REGIONS: &[&str] = &["Sections", "Song", "Plain"];
pub const FLAGS: &[&str] = &[COUNT_IN, SONG_START, SONG_END];

/// A disabled choice says why it could not be applied.
pub fn assign(marks: &Marks, id: MarkId, role: &str) -> Result<Edit, &'static str> {
    let mut edits = Vec::new();
    let (lane, name, action) = if let Some(region) = marks.region(id) {
        if role == "Plain" {
            return Ok(Edit::Project(M::SetRegionLane { id, lane: None }.into()));
        }
        let lane = match role {
            "Sections" => SECTIONS_LANE,
            "Song" => SONG_LANE,
            _ => return Err("Choose a region kind"),
        };
        let mut others = marks.regions().iter().filter(|r| r.id != id && r.lane == Some(lane));
        if lane == SECTIONS_LANE && others.any(|r| region.start < r.end && r.start < region.end) {
            return Err("Sections cannot overlap");
        }
        if lane == SONG_LANE && others.next().is_some() {
            return Err("There is already a song region");
        }
        let song = if lane == SONG_LANE {
            Some(region)
        } else {
            marks.regions().iter().find(|r| r.id != id && r.lane == Some(SONG_LANE))
        };
        if let Some(song) = song
            && marks.regions().iter().any(|r| {
                (if r.id == id {
                    lane == SECTIONS_LANE
                } else {
                    r.lane == Some(SECTIONS_LANE)
                }) && (r.start < song.start || r.end > song.end)
            })
        {
            return Err("Sections must fit in the song");
        }
        (lane, role, M::SetRegionLane { id, lane: Some(lane) })
    } else {
        if marks.marker(id).is_none() || !FLAGS.contains(&role) {
            return Err("Choose a marker kind");
        }
        if marks
            .markers()
            .iter()
            .any(|m| m.id != id && m.name.trim().eq_ignore_ascii_case(role))
        {
            return Err("A marker with this role already exists");
        }
        edits.push(M::RenameMarker { id, name: role.into() }.into());
        (
            MARKS_LANE,
            "Marks",
            M::SetMarkerLane {
                id,
                lane: Some(MARKS_LANE),
            },
        )
    };
    match marks.lanes().get(lane as usize).map(String::as_str) {
        None | Some("") => edits.push(M::NameRulerLane { lane, name: name.into() }.into()),
        Some(old) if !old.eq_ignore_ascii_case(name) => return Err("This lane already has a different name"),
        _ => {}
    }
    edits.push(action.into());
    Ok(Edit::Together(edits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use marker::{Marker, Region};
    #[test]
    fn a_second_song_start_and_an_overlapping_section_are_refused() {
        let mut first = Region::new(MarkId(3), 1., 4., "Verse");
        first.lane = Some(SECTIONS_LANE);
        let marks = Marks::from_parts(
            [Marker::new(MarkId(1), 0., SONG_START), Marker::new(MarkId(2), 1., "")],
            [
                first,
                Region::new(MarkId(4), 3., 6., "Bridge"),
                Region::new(MarkId(5), 4., 6., "Outro"),
            ],
            [],
        );
        assert!(assign(&marks, MarkId(2), SONG_START).is_err());
        assert!(assign(&marks, MarkId(4), "Sections").is_err());
        assert!(assign(&marks, MarkId(5), "Sections").is_ok());
        assert!(assign(&marks, MarkId(5), "Song").is_err());
        let Edit::Together(edits) = assign(&marks, MarkId(2), SONG_END).unwrap() else {
            panic!()
        };
        let mut song = project::ProjectState::default();
        song.marks = marks;
        let after = song.apply_all(&edits).unwrap();
        let end = after.marks.marker(MarkId(2)).unwrap();
        assert_eq!((end.name.as_str(), end.lane), (SONG_END, Some(MARKS_LANE)));
    }
}
