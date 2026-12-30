//! A strip's groups: its button's slots, and every choice of its list as
//! the one action it is.

use group::{Family, Group, GroupAction, GroupId, Member, Role};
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
    let rows = inside(inside(&snares, "VCAs: 1"), "1 Drums");
    assert!(choice(rows, "Follows it").0);
    let left = after(&vca, choice(rows, "Follows it"));
    assert_eq!(groups::slots(&left, SNARE), (vec![], vec![]));
    let joined = after(&vca, choice(inside(inside(&of(&vca, BASS), "VCAs: 1"), "1 Drums"), "Follows it"));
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

/// One group that is both: the drums' fader the VCA over the kick and the
/// snare, which also move together. The bass follows its VCA alone.
fn mixed() -> ProjectState {
    let vca = |role, own| Member {
        except: [(Family::Vca, Some(own))].into(),
        ..Member::new(role)
    };
    let members = [
        (
            DRUMS,
            Member {
                except: Family::gang().into_iter().map(|family| (family, None)).collect(),
                ..Member::new(Role::Lead)
            },
        ),
        (KICK, vca(Role::Both, Role::Follow)),
        (SNARE, vca(Role::Lead, Role::Follow)),
        (
            BASS,
            Member {
                except: Family::gang().into_iter().map(|family| (family, None)).collect(),
                ..Member::new(Role::Follow)
            },
        ),
    ];
    let linked = Family::gang().into_iter().chain([Family::Vca]).collect();
    let group = Group {
        linked,
        members: members.into(),
        ..Group::new("Drums")
    };
    project()
        .apply(&GroupAction::PutGroup { id: GroupId(1), group }.into())
        .expect("no loop")
}

/// In a group with a VCA too, a track's ordinary part changes alone: what
/// leads and follows the VCA is as it was, through joining, every part, and
/// leaving.
#[test]
fn joining_and_changing_part_in_a_group_with_a_vca_leaves_the_vca_as_it_is() {
    let project = mixed();
    let role = |project: &ProjectState, track, family| project.groups.get(GroupId(1)).expect("there").role(track, family);
    let vcas = |project: &ProjectState| [DRUMS, KICK, SNARE, BASS].map(|track| role(project, track, Family::Vca));
    let before = vcas(&project);
    assert_eq!(
        before,
        [Some(Role::Lead), Some(Role::Follow), Some(Role::Follow), Some(Role::Follow)]
    );
    let rows = |project: &ProjectState, track| inside(&groups::menu(project, track, &[]), "1 Drums").to_vec();
    // The bass, in the VCA alone, isn't in the group: it joins, takes each
    // part, and leaves, and follows the VCA all along.
    assert!(!choice(&rows(&project, BASS), "In this group").0);
    let mut now = after(&project, choice(&rows(&project, BASS), "In this group"));
    assert_eq!((role(&now, BASS, Family::Volume), vcas(&now)), (Some(Role::Both), before));
    for (label, part) in [
        ("Moves the others", Role::Lead),
        ("Is moved", Role::Follow),
        ("Moves the others and is moved", Role::Both),
    ] {
        now = after(&now, choice(&rows(&now, BASS), label));
        assert_eq!(
            (role(&now, BASS, Family::Volume), role(&now, BASS, Family::Pan), vcas(&now)),
            (Some(part), Some(part), before),
            "{label}"
        );
        assert!(choice(&rows(&now, BASS), label).0, "{label}: ticked");
    }
    let left = after(&now, choice(&rows(&now, BASS), "In this group"));
    assert_eq!(left.groups, project.groups, "as it was before it joined");
    // The lead of the VCA joins the group it leads, and is no less its lead.
    let lead = after(&project, choice(&rows(&project, DRUMS), "In this group"));
    assert_eq!((role(&lead, DRUMS, Family::Volume), vcas(&lead)), (Some(Role::Both), before));
    // One with a part of its own in one family keeps it.
    let apart = GroupAction::SetMemberRole {
        id: GroupId(1),
        track: KICK,
        family: Some(Family::Mute),
        role: None,
    };
    let apart = project.apply(&apart.into()).expect("allowed");
    let leads = after(&apart, choice(&rows(&apart, KICK), "Moves the others"));
    assert_eq!(
        (role(&leads, KICK, Family::Mute), role(&leads, KICK, Family::Pan)),
        (None, Some(Role::Lead))
    );
}

/// What a group with a VCA links is switched off and on: who is in the VCA
/// alone is in nothing more for it, and the last family can't be switched
/// off, which would leave no way back.
#[test]
fn linking_a_family_again_leaves_a_track_of_the_vca_alone_out_of_it() {
    let project = mixed();
    let links = |project: &ProjectState| inside(inside(&groups::menu(project, KICK, &[]), "1 Drums"), "Moves together").to_vec();
    let mut now = project.clone();
    for family in ["Pan", "Volume", "Mute"] {
        let off = after(&now, choice(&links(&now), family));
        assert!(!choice(&links(&off), family).0, "{family} off");
        now = after(&off, choice(&links(&off), family));
        assert_eq!(now.groups, project.groups, "{family} off and on: as it was");
    }
    let others = [
        "Pan",
        "Width",
        "Mute",
        "Solo",
        "Record arm",
        "Polarity",
        "Automation mode",
        "Item edits",
    ];
    let volume = others
        .into_iter()
        .fold(project.clone(), |project, family| after(&project, choice(&links(&project), family)));
    let last: Vec<Row> = links(&volume).into_iter().filter(|row| matches!(row, Row::Dim(_))).collect();
    assert_eq!(last, [Row::Dim("Volume: the last it links besides its VCA".into())]);
    // And all of them back: the drums and the bass still only in the VCA.
    let back = others
        .into_iter()
        .fold(volume, |project, family| after(&project, choice(&links(&project), family)));
    assert_eq!(back.groups, project.groups);
}

/// A balance group from the tracks picked: a fader up takes the others down,
/// and the list turns that off and on.
#[test]
fn a_balance_group_is_made_from_the_tracks_picked_and_switched_in_its_list() {
    let project = project();
    let unity = [KICK, SNARE].into_iter().fold(project, |project, track| {
        project
            .apply(
                &MixerAction::SetVolume {
                    id: track.into(),
                    gain: 1.0,
                }
                .into(),
            )
            .expect("sets")
    });
    let made = after(
        &unity,
        choice(&groups::menu(&unity, KICK, &[KICK, SNARE]), "New balance group of them"),
    );
    let gains = |project: &ProjectState| {
        let moved = project
            .apply(&ProjectAction::Grouped {
                grouped: MixerAction::SetVolume {
                    id: KICK.into(),
                    gain: 2.0,
                },
            })
            .expect("moves");
        [KICK, SNARE].map(|track| (moved.mixer.strip(track).gain * 1e6).round() / 1e6)
    };
    assert_eq!(gains(&made), [2.0, 0.5]);
    // One that joins balances with them: both others share the move.
    let joined = after(
        &made,
        choice(&inside(&groups::menu(&made, BASS, &[]), "1 Drums").to_vec(), "In this group"),
    );
    let bass = |project: &ProjectState| project.mixer.strip(BASS).gain;
    let up = joined
        .apply(&ProjectAction::Grouped {
            grouped: MixerAction::SetVolume {
                id: KICK.into(),
                gain: 2.0,
            },
        })
        .expect("moves");
    assert!(bass(&up) < bass(&joined), "down as the snare is");
    // In one that has a VCA too, it joins the balance alone.
    let mut led = made.groups.get(GroupId(1)).expect("there").clone();
    led.linked.insert(Family::Vca);
    for (track, role) in [(KICK, Role::Lead), (SNARE, Role::Follow)] {
        let member = led.members.get_mut(&track).expect("in it");
        member.except.insert(Family::Vca, Some(role));
    }
    let led = after(
        &made,
        (
            false,
            GroupAction::PutGroup {
                id: GroupId(1),
                group: led,
            }
            .into(),
        ),
    );
    let joined = after(
        &led,
        choice(&inside(&groups::menu(&led, BASS, &[]), "1 Drums").to_vec(), "In this group"),
    );
    let group = joined.groups.get(GroupId(1)).expect("there");
    assert_eq!(
        [Family::Volume, Family::Vca].map(|family| group.role(BASS, family)),
        [Some(Role::Both), None]
    );
    let list = |project: &ProjectState| inside(&groups::menu(project, KICK, &[]), "1 Drums").to_vec();
    let (on, off) = choice(&list(&made), "Balance the volumes");
    assert!(on);
    assert_eq!(gains(&after(&made, (on, off))), [2.0, 2.0], "together again");
}

#[test]
fn spill_distinguishes_vca_from_folder_and_bus_inputs() {
    let song = project();
    let list = groups::menu(&song, DRUMS, &[KICK, SNARE]);
    let song = after(&song, choice(&list, "New VCA: this fader over the others"));
    assert_eq!(crate::spill::members(&song, DRUMS, true), [DRUMS, KICK, SNARE].into());
    assert_eq!(crate::spill::members(&song, DRUMS, false), [DRUMS, KICK, SNARE, BASS].into());
}

#[test]
fn the_matrix_edits_only_the_link_pressed() {
    let song = drums();
    let links = groups::matrix(&song).pop().unwrap().1;
    let pan = links.into_iter().find(|link| link.name == "Pan").unwrap();
    let Edit::Project(change) = pan.toggle.unwrap() else { panic!() };
    let changed = song.apply(&change).unwrap();
    let before = song.groups.get(GroupId(1)).unwrap();
    let mut expected = before.clone();
    expected.linked.remove(&Family::Pan);
    assert_eq!(changed.groups.get(GroupId(1)), Some(&expected));
    assert!(pan.linked);
}
