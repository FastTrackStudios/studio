//! A strip's groups: its button's slots, and every choice of its list as
//! the one action it is.

use group::{Family, GroupAction, GroupId, Role};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::TrackId;

use super::{BASS, DRUMS, KICK, SNARE, project};
use crate::list::Row;
use crate::{Edit, groups};

fn inside<'a>(rows: &'a [Row], name: &str) -> &'a [Row] {
    let found = rows.iter().find_map(|row| match row {
        Row::Sub(label, inside) if label == name => Some(inside.as_slice()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{name} in {rows:#?}"))
}

/// The row called `label`: whether it's ticked, and what it asks for.
fn choice(rows: &[Row], label: &str) -> (bool, ProjectAction) {
    let found = rows.iter().find_map(|row| match row {
        Row::Pick {
            label: named,
            checked,
            edit: Edit::Project(action),
        } if named == label => Some((*checked, action.clone())),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{label} in {rows:#?}"))
}

fn after(project: &ProjectState, (_, action): (bool, ProjectAction)) -> ProjectState {
    project.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

/// The kick and the snare picked, and a group made of them from the kick's list.
fn drums() -> ProjectState {
    let project = project();
    let list = groups::menu(&project, KICK, &[SNARE, KICK]);
    after(&project, choice(&list, "New group of the 2 selected tracks"))
}

#[test]
fn a_new_group_of_the_selected_tracks_takes_its_folders_name_and_band_and_moves_them() {
    let project = drums();
    let group = project.groups.get(GroupId(1)).expect("the first of the drums' band");
    assert_eq!(group.name, "Drums");
    assert_eq!(group.members.keys().copied().collect::<Vec<_>>(), [KICK, SNARE]);
    let moved = project
        .apply(&ProjectAction::Grouped {
            grouped: MixerAction::SetVolume {
                id: SNARE.into(),
                gain: 0.5,
            },
        })
        .expect("moves");
    assert_eq!([KICK, SNARE].map(|track| moved.mixer.strip(track).gain), [0.25, 0.5]);
    assert_eq!(
        [KICK, SNARE, BASS].map(|track| groups::slots(&project, track).0),
        [vec![1], vec![1], vec![]]
    );
    // Tracks of different folders: a spare slot, no name.
    let mixed = after(
        &project,
        choice(&groups::menu(&project, BASS, &[KICK]), "New group of the 2 selected tracks"),
    );
    assert_eq!(mixed.groups.get(GroupId(121)).expect("a spare slot").name, "");
    assert_eq!(groups::slots(&mixed, KICK).0, [1, 121]);
}

#[test]
fn a_track_joins_a_group_changes_its_part_and_leaves_it() {
    let project = drums();
    let list = |project: &ProjectState| groups::menu(project, BASS, &[]);
    let (within, join) = choice(inside(&list(&project), "1 Drums"), "In this group");
    assert!(!within);
    let joined = after(&project, (within, join));
    let rows = list(&joined);
    let rows = inside(&rows, "1 Drums");
    assert!(choice(rows, "In this group").0 && choice(rows, "Moves the others and is moved").0);
    let followed = after(&joined, choice(rows, "Is moved"));
    assert_eq!(
        followed.groups.get(GroupId(1)).expect("there").role(BASS, Family::Volume),
        Some(Role::Follow)
    );
    let left = after(&joined, choice(rows, "In this group"));
    assert_eq!(groups::slots(&left, BASS), (vec![], vec![]));
    assert!(matches!(&list(&project)[..], [.., Row::Dim(why), Row::Separator, _] if why.contains("select its tracks first")));
}

#[test]
fn what_a_group_links_and_whether_it_is_on_are_switched_one_at_a_time() {
    let project = drums();
    let rows = groups::menu(&project, KICK, &[]);
    let rows = inside(&rows, "1 Drums");
    let (linked, unlink) = choice(inside(rows, "Moves together"), "Pan");
    assert!(linked);
    let without = after(&project, (linked, unlink));
    let group = without.groups.get(GroupId(1)).expect("there");
    assert!(!group.linked.contains(&Family::Pan) && group.linked.contains(&Family::Volume));
    let again = groups::menu(&without, KICK, &[]);
    let back = after(&without, choice(inside(inside(&again, "1 Drums"), "Moves together"), "Pan"));
    assert_eq!(back.groups, project.groups);
    // Linking nothing, it is still a group to link again, or to delete.
    let nothing = GroupAction::SetLinked {
        id: GroupId(1),
        linked: [].into(),
    };
    let empty = project.apply(&nothing.into()).expect("links nothing");
    let left = groups::menu(&empty, KICK, &[]);
    assert!(!choice(inside(inside(&left, "1 Drums"), "Moves together"), "Volume").0);
    assert!(
        after(&empty, choice(inside(&left, "1 Drums"), "Delete the group"))
            .groups
            .is_empty()
    );
    assert!(!after(&project, choice(rows, "On")).groups.get(GroupId(1)).expect("there").enabled);
    let all = groups::menu(&project, KICK, &[]);
    assert!(!after(&project, choice(&all, "Grouping on")).groups.ganging);
}

/// A VCA from the drums' own fader over the kick and the snare: their level
/// follows it, their faders stay; a loop is dim before it's picked.
#[test]
fn a_new_vca_leads_the_selected_tracks_and_a_loop_is_dim() {
    let project = project();
    let list = groups::menu(&project, DRUMS, &[KICK, SNARE]);
    let vca = after(&project, choice(&list, "New VCA: this fader over the others"));
    assert_eq!(
        groups::slots(&vca, DRUMS),
        (vec![], vec![1]),
        "in the drums' band; it gangs nothing"
    );
    let down = vca
        .apply(
            &MixerAction::SetVolume {
                id: DRUMS.into(),
                gain: 0.5,
            }
            .into(),
        )
        .expect("down");
    assert_eq!(down.groups.vca(&down.mixer, SNARE).gain, 0.5);
    assert_eq!(down.mixer.strip(SNARE).gain, 1.0);
    let of = |project: &ProjectState, track: TrackId| groups::menu(project, track, &[]);
    let snares = of(&vca, SNARE);
    let rows = inside(&snares, "1 Drums");
    assert!(choice(rows, "Follows it").0);
    let left = after(&vca, choice(rows, "Follows it"));
    assert_eq!(groups::slots(&left, SNARE), (vec![], vec![]));
    let joined = after(&vca, choice(inside(&of(&vca, BASS), "1 Drums"), "Follows it"));
    assert_eq!(joined.groups.vca_leads(BASS).into_iter().collect::<Vec<_>>(), [DRUMS]);
    assert!(after(&vca, choice(rows, "Delete the VCA")).groups.is_empty());
    // The snare over the drums that already lead it: round and round.
    let loops = groups::menu(&vca, SNARE, &[DRUMS]);
    assert!(
        loops
            .iter()
            .any(|row| matches!(row, Row::Dim(why) if why.starts_with("New VCA") && why.contains("its own VCA lead"))),
        "{loops:#?}"
    );
}
