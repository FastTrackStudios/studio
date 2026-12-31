//! The colours the ruler's marks take from what they are: a section by its
//! kind (as the chart lays it), a song marker by its role. One renamed
//! takes its new name's colour, unless a person chose the one it has.

use chord_chart::sections::{SectionType, colors_for_section_type};
use marker::{MarkId, Marker, MarkerAction, Marks, Region, Role};
use project::{ProjectAction, ProjectState};

use crate::{SECTIONS_LANE, marker_color, rgb};

/// The colour of a section called `name`, by the kind its name says
/// (`VS 2`, `Chorus`, `CH 1B`), numbers and letters aside.
#[must_use]
pub fn section(name: &str) -> Option<u32> {
    let kind = SectionType::parse(name).ok().or_else(|| {
        let (kind, number) = name.trim().rsplit_once(' ')?;
        let is_number = number.len() <= 3 && number.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
        is_number.then(|| SectionType::parse(kind).ok()).flatten()
    })?;
    Some(rgb(&colors_for_section_type(&kind).bright))
}

/// The colour `region` has of itself: a section's kind's.
fn of_region(region: &Region) -> Option<u32> {
    (region.lane == Some(SECTIONS_LANE)).then(|| section(&region.name)).flatten()
}

/// The colour `marker` has of itself: its role's.
fn of_marker(marker: &Marker) -> Option<u32> {
    Role::of(&marker.name).map(|role| marker_color(role.name()))
}

/// Append the colours marks renamed (or made sections) by `actions` take:
/// in the same step, so one undo has both back.
pub fn follow_renames(state: &ProjectState, actions: &mut Vec<ProjectAction>) {
    let renames = actions.iter().any(|action| {
        matches!(
            action,
            ProjectAction::Marker(
                MarkerAction::RenameMarker { .. }
                    | MarkerAction::RenameRegion { .. }
                    | MarkerAction::SetRegionLane { .. }
                    | MarkerAction::AddRegion { .. }
            )
        )
    });
    if !renames {
        return;
    }
    let mut after: Marks = state.marks.clone();
    for action in actions.iter() {
        if let ProjectAction::Marker(action) = action {
            match after.apply(action) {
                Ok(next) => after = next,
                // Refused where it's made.
                Err(_) => return,
            }
        }
    }
    actions.extend(recolour(&state.marks, &after).into_iter().map(ProjectAction::Marker));
}

fn recolour(before: &Marks, after: &Marks) -> Vec<MarkerAction> {
    // What a mark takes: `had` (its colour, and the one its name gave it)
    // against what it has now and what its name gives it now.
    let takes = |had: Option<(Option<u32>, Option<u32>)>, now: Option<u32>, own: Option<u32>| {
        let (was, was_own) = had.unwrap_or_default();
        let chosen = now != was || (now.is_some() && now != was_own);
        (!chosen && own != was_own && own != now).then_some(own)
    };
    let region = |region: &Region| -> Option<(MarkId, Option<u32>)> {
        let had = before.region(region.id).map(|old| (old.color, of_region(old)));
        takes(had, region.color, of_region(region)).map(|color| (region.id, color))
    };
    let marker = |marker: &Marker| -> Option<(MarkId, Option<u32>)> {
        let old = before.marker(marker.id)?;
        takes(Some((old.color, of_marker(old))), marker.color, of_marker(marker)).map(|color| (marker.id, color))
    };
    let regions = after.regions().iter().filter_map(region);
    let markers = after.markers().iter().filter_map(marker);
    regions
        .map(|(id, color)| MarkerAction::SetRegionColor { id, color })
        .chain(markers.map(|(id, color)| MarkerAction::SetMarkerColor { id, color }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAND: u32 = 0x12_34_56;

    fn song(name: &str, color: Option<u32>) -> ProjectState {
        let mut state = ProjectState::default();
        let verse = Region {
            lane: Some(SECTIONS_LANE),
            color,
            ..Region::new(MarkId(1), 0.0, 8.0, name)
        };
        state.marks = Marks::from_parts([Marker::new(MarkId(2), 0.0, "")], [verse], []);
        state
    }

    fn after(state: &ProjectState, action: MarkerAction) -> Marks {
        let mut actions = vec![action.into()];
        follow_renames(state, &mut actions);
        state.apply_all(&actions).expect("it applies").marks
    }

    fn renamed(state: &ProjectState, name: &str) -> Option<u32> {
        let rename = MarkerAction::RenameRegion {
            id: MarkId(1),
            name: name.into(),
        };
        after(state, rename).region(MarkId(1)).expect("there").color
    }

    #[test]
    fn a_name_as_the_chart_writes_it_has_its_kinds_colour() {
        let verse = section("Verse");
        assert!(verse.is_some());
        for name in ["VS", "VS 1", "VS 1A", "verse 2", "VS B"] {
            assert_eq!(section(name), verse, "{name}");
        }
        assert_ne!(section("CH 1"), verse);
        assert_eq!(section("My own words"), None);
        assert_eq!(section(""), None);
    }

    #[test]
    fn a_section_renamed_takes_its_new_kinds_colour() {
        let verse = song("VS 1", section("VS"));
        assert_eq!(renamed(&verse, "CH 1"), section("CH"));
        assert_eq!(renamed(&verse, "VS 2"), section("VS"));
        assert_eq!(renamed(&verse, "My own words"), None, "no kind, the ruler's colour");
        assert_eq!(renamed(&song("", None), "Bridge"), section("Bridge"));
    }

    #[test]
    fn a_colour_chosen_by_hand_stays() {
        assert_eq!(renamed(&song("VS 1", Some(HAND)), "CH 1"), Some(HAND));
        let mut together = vec![
            MarkerAction::RenameRegion {
                id: MarkId(1),
                name: "CH".into(),
            }
            .into(),
            MarkerAction::SetRegionColor {
                id: MarkId(1),
                color: Some(HAND),
            }
            .into(),
        ];
        follow_renames(&song("VS 1", section("VS")), &mut together);
        assert_eq!(together.len(), 2, "chosen in the same step");
    }

    #[test]
    fn a_marker_given_a_role_takes_its_colour_and_a_plain_region_none() {
        let role = MarkerAction::RenameMarker {
            id: MarkId(2),
            name: Role::SongStart.name().into(),
        };
        let marks = after(&song("", None), role);
        assert_eq!(marks.marker(MarkId(2)).expect("there").color, Some(marker_color("SONGSTART")));
        let plain = MarkerAction::AddRegion {
            region: Region::new(MarkId(3), 0.0, 8.0, "Verse"),
        };
        assert_eq!(after(&song("", None), plain).region(MarkId(3)).expect("there").color, None);
    }
}
