//! A strip's groups: what its group button says, and the list it opens
//! ([`menu`]): which groups its track is in and its part in each, what each
//! links, a new group or VCA from the tracks picked. Each choice is one
//! `group.*` action, the same an agent sends.

use std::collections::BTreeSet;

use group::{BANDS, Family, Group, GroupAction, GroupId, Member, Role, SLOTS};
use project::ProjectState;
use track::TrackId;

use crate::Edit;
use crate::list::{MOST, Row, folded};

/// The slots of the groups `track` moves with (every family but the VCA),
/// and of those whose VCA it leads or follows.
#[must_use]
pub fn slots(project: &ProjectState, track: TrackId) -> (Vec<u32>, Vec<u32>) {
    let within = |vca: bool| {
        project
            .groups
            .all()
            .filter(|(_, group)| {
                Family::ALL
                    .into_iter()
                    .any(|family| (family == Family::Vca) == vca && group.role(track, family).is_some())
            })
            .map(|(id, _)| id.0)
            .collect()
    };
    (within(false), within(true))
}

/// What a group's called in a list: its slot and its name.
fn called(id: GroupId, group: &Group) -> String {
    if group.name.trim().is_empty() {
        format!("Group {}", id.0)
    } else {
        format!("{} {}", id.0, group.name)
    }
}

/// What a family's called.
fn family_name(family: Family) -> &'static str {
    match family {
        Family::Volume => "Volume",
        Family::Vca => "VCA",
        Family::Pan => "Pan",
        Family::Width => "Width",
        Family::Mute => "Mute",
        Family::Solo => "Solo",
        Family::RecordArm => "Record arm",
        Family::Polarity => "Polarity",
        Family::AutomationMode => "Automation mode",
        Family::MediaEdit => "Item edits",
    }
}

fn pick(label: impl Into<String>, checked: bool, action: GroupAction) -> Row {
    Row::Pick {
        label: label.into(),
        checked,
        edit: Edit::Project(action.into()),
    }
}

/// `action` as a choice, or dim with why the groups refuse it.
fn offered(project: &ProjectState, label: &str, action: GroupAction) -> Row {
    match project.groups.apply(&project.tracks, &action) {
        Ok(_) => pick(label, false, action),
        Err(why) => Row::Dim(format!("{label}: {why}")),
    }
}

/// One group's rows for `track`: in it or not, its part, what it links.
fn group_rows(id: GroupId, group: &Group, track: TrackId) -> Vec<Row> {
    let member = group.members.get(&track);
    let mut rows = vec![match member {
        Some(_) => pick("In this group", true, GroupAction::RemoveMember { id, track }),
        None => pick(
            "In this group",
            false,
            GroupAction::AddMember {
                id,
                track,
                role: Role::Both,
            },
        ),
    }];
    if let Some(member) = member {
        rows.push(Row::Heading("Its part".into()));
        rows.extend(
            [
                (Role::Both, "Moves the others and is moved"),
                (Role::Lead, "Moves the others"),
                (Role::Follow, "Is moved"),
            ]
            .map(|(role, label)| {
                pick(
                    label,
                    member.role == role,
                    GroupAction::SetMemberRole {
                        id,
                        track,
                        family: None,
                        role: Some(role),
                    },
                )
            }),
        );
    }
    let links = Family::ALL.into_iter().filter(|family| *family != Family::Vca).map(|family| {
        let mut linked = group.linked.clone();
        let on = !linked.remove(&family);
        if on {
            linked.insert(family);
        }
        pick(family_name(family), !on, GroupAction::SetLinked { id, linked })
    });
    rows.push(Row::Sub("Moves together".into(), links.collect()));
    rows.extend([
        Row::Separator,
        pick(
            "On",
            group.enabled,
            GroupAction::SetGroupEnabled {
                id,
                enabled: !group.enabled,
            },
        ),
        pick("Delete the group", false, GroupAction::DeleteGroup { id }),
    ]);
    rows
}

/// What a new group of `tracks` is called: the folder they're all in, else
/// nothing (its slot names it).
fn name_for(project: &ProjectState, tracks: &[TrackId]) -> String {
    let parents: BTreeSet<Option<TrackId>> = tracks
        .iter()
        .map(|track| project.tracks.get(*track).and_then(|track| track.parent))
        .collect();
    match parents.into_iter().collect::<Vec<_>>()[..] {
        [Some(folder)] => project.tracks.get(folder).map(|folder| folder.name.clone()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The slot a new group goes in: the first free one of the band its name
/// is (`Drums`, 1 to 10), else the first past the bands, else any.
fn slot_for(project: &ProjectState, name: &str) -> Option<GroupId> {
    let band = BANDS
        .iter()
        .find(|(band, ..)| band.eq_ignore_ascii_case(name.trim()))
        .and_then(|(_, first, last)| project.groups.first_free(*first, *last));
    let spare = BANDS.last().and_then(|(_, first, last)| project.groups.first_free(*first, *last));
    band.or(spare).or_else(|| project.groups.first_free(1, SLOTS))
}

/// A group of `tracks`, each moving the others, in one action.
#[must_use]
pub fn new_group(project: &ProjectState, tracks: &[TrackId]) -> Option<GroupAction> {
    let name = name_for(project, tracks);
    let id = slot_for(project, &name)?;
    let members = tracks.iter().map(|track| (*track, Member::new(Role::Both))).collect();
    Some(GroupAction::PutGroup {
        id,
        group: Group {
            members,
            ..Group::new(name)
        },
    })
}

/// A VCA `lead` turns up and down over `tracks`, in one action.
#[must_use]
pub fn new_vca(project: &ProjectState, lead: TrackId, tracks: &[TrackId]) -> Option<GroupAction> {
    let name = project.tracks.get(lead).map(|track| track.name.clone()).unwrap_or_default();
    let id = slot_for(project, &name)?;
    let followers = tracks
        .iter()
        .filter(|track| **track != lead)
        .map(|track| (*track, Member::new(Role::Follow)));
    let members = followers.chain([(lead, Member::new(Role::Lead))]).collect();
    Some(GroupAction::PutGroup {
        id,
        group: Group {
            linked: [Family::Vca].into(),
            members,
            ..Group::new(name)
        },
    })
}

/// The list strip `track`'s group button opens, with these tracks
/// `selected`: every group, what it can start with them, its VCAs, and
/// whether grouping is on at all.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId, selected: &[TrackId]) -> Vec<Row> {
    let mut rows = vec![Row::Heading("Groups".into())];
    // A VCA alone is listed below; a group that links nothing now is still one.
    let vca_alone = |group: &Group| group.linked.len() == 1 && group.linked.contains(&Family::Vca);
    let groups: Vec<Row> = project
        .groups
        .all()
        .filter(|(_, group)| !vca_alone(group))
        .map(|(id, group)| Row::Sub(called(id, group), group_rows(id, group, track)))
        .collect();
    if groups.is_empty() {
        rows.push(Row::Dim("None".into()));
    }
    rows.extend(folded(groups, MOST / 2));
    // In track order, however they were picked, the strip's own with them.
    let picked: Vec<TrackId> = project
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| *id == track || selected.contains(id))
        .collect();
    if picked.len() > 1 {
        let with = format!("New group of the {} selected tracks", picked.len());
        rows.extend(new_group(project, &picked).map(|action| offered(project, &with, action)));
        let over = "New VCA: this fader over the others";
        rows.extend(new_vca(project, track, &picked).map(|action| offered(project, over, action)));
    } else {
        rows.push(Row::Dim("New group: select its tracks first".into()));
    }
    let vcas: Vec<Row> = project
        .groups
        .all()
        .filter(|(_, group)| group.linked.contains(&Family::Vca))
        .map(|(id, group)| {
            let role = group.role(track, Family::Vca);
            let assign = |label: &str, is: bool, lead: bool| {
                if is {
                    pick(label, true, GroupAction::UnassignVca { id, track })
                } else {
                    offered(project, label, GroupAction::AssignVca { id, track, lead })
                }
            };
            let leads = role.is_some_and(Role::leads);
            let mut rows = vec![
                assign("This fader leads it", leads, true),
                assign("Follows it", role.is_some() && !leads, false),
            ];
            if vca_alone(group) {
                rows.extend([Row::Separator, pick("Delete the VCA", false, GroupAction::DeleteGroup { id })]);
            }
            Row::Sub(called(id, group), rows)
        })
        .collect();
    if !vcas.is_empty() {
        rows.extend([Row::Separator, Row::Heading("VCAs".into())]);
        rows.extend(folded(vcas, MOST / 2 - 2));
    }
    rows.extend([
        Row::Separator,
        pick(
            "Grouping on",
            project.groups.ganging,
            GroupAction::SetGanging {
                on: !project.groups.ganging,
            },
        ),
    ]);
    rows
}
