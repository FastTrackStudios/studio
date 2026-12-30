//! A strip's groups: what its group button says, and the list it opens
//! ([`menu`]): which groups its track is in and its part in each, what each
//! links, a new group or VCA from the tracks picked. Each choice is one
//! `group.*` action, the same an agent sends.

use std::collections::BTreeSet;

use group::{BANDS, Family, Group, GroupAction, GroupId, Member, Modifier, Role, SLOTS};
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

/// `action` as a choice, ticked if it's how things are, or dim with why the
/// groups refuse it.
fn offered(project: &ProjectState, label: &str, checked: bool, action: GroupAction) -> Row {
    match project.groups.apply(&project.tracks, &action) {
        Ok(_) => pick(label, checked, action),
        Err(why) => Row::Dim(format!("{label}: {why}")),
    }
}

/// What `track` does in `group` apart from its VCA: its role there, or none
/// when it's no member, or a member of the VCA alone.
fn part(group: &Group, track: TrackId) -> Option<Role> {
    let member = group.members.get(&track)?;
    let mut ordinary = group.linked.iter().filter(|family| **family != Family::Vca).peekable();
    let gangs = ordinary.peek().is_none() || ordinary.any(|family| group.role(track, *family).is_some());
    gangs.then_some(member.role)
}

/// `track` given `role` in `group` apart from its VCA (none: out of it), its
/// part in the VCA left as it is. In a group with no VCA that is the plain
/// action; in one with both, the group put back with that member changed, in
/// one action, since the plain ones speak for every family at once.
/// One that joins a balance group balances with the others.
fn set_part(id: GroupId, group: &Group, track: TrackId, role: Option<Role>) -> GroupAction {
    let joins = !group.members.contains_key(&track);
    if let (Some(role), true, true) = (role, joins, balances(group)) {
        let mut next = group.clone();
        let mut member = Member::new(role);
        if group.linked.contains(&Family::Vca) {
            member.except.insert(Family::Vca, None);
        }
        next.members.insert(track, member);
        return GroupAction::PutGroup {
            id,
            group: balanced(&next, true),
        };
    }
    if !group.linked.contains(&Family::Vca) {
        return match role {
            None => GroupAction::RemoveMember { id, track },
            Some(role) if group.members.contains_key(&track) => GroupAction::SetMemberRole {
                id,
                track,
                family: None,
                role: Some(role),
            },
            Some(role) => GroupAction::AddMember { id, track, role },
        };
    }
    let vca = group.role(track, Family::Vca);
    let was = part(group, track).and_then(|_| group.members.get(&track)).cloned();
    let modifiers = group.members.get(&track).map(|member| member.modifiers.clone()).unwrap_or_default();
    let mut next = group.clone();
    next.members.remove(&track);
    let member = match (role, vca) {
        (Some(role), _) => {
            let mut member = was.unwrap_or_else(|| Member::new(role));
            member.role = role;
            member.except.insert(Family::Vca, vca);
            Some(member)
        }
        (None, Some(vca)) => {
            let ordinary = group.linked.iter().filter(|family| **family != Family::Vca);
            Some(Member {
                except: ordinary.map(|family| (*family, None)).collect(),
                ..Member::new(vca)
            })
        }
        (None, None) => None,
    };
    next.members.extend(member.map(|member| (track, Member { modifiers, ..member })));
    GroupAction::PutGroup { id, group: next }
}

/// `family` linked in `group` or not, the other way at a press. In a group
/// with a VCA too, a member of the VCA alone stays out of what's linked, and
/// the last family stays linked: with none, the group would be its VCA, and
/// who was in it forgotten.
fn link_row(id: GroupId, group: &Group, family: Family) -> Row {
    let mut linked = group.linked.clone();
    let on = linked.remove(&family);
    let with_vca = linked.contains(&Family::Vca);
    if on && with_vca && linked.len() == 1 {
        return Row::Dim(format!("{}: the last it links besides its VCA", family_name(family)));
    }
    if !on {
        linked.insert(family);
    }
    if on || !with_vca {
        return pick(family_name(family), on, GroupAction::SetLinked { id, linked });
    }
    let mut next = Group { linked, ..group.clone() };
    for (track, member) in &mut next.members {
        if part(group, *track).is_none() {
            member.except.insert(family, None);
        }
    }
    pick(family_name(family), false, GroupAction::PutGroup { id, group: next })
}

/// One group's rows for `track`: in it or not, its part, what it links. Its
/// part in the group's VCA, if it has one, is the VCA's list's.
fn group_rows(project: &ProjectState, id: GroupId, group: &Group, track: TrackId) -> Vec<Row> {
    let part = part(group, track);
    let to = |label: &str, checked: bool, role: Option<Role>| offered(project, label, checked, set_part(id, group, track, role));
    let mut rows = vec![to(
        "In this group",
        part.is_some(),
        if part.is_some() { None } else { Some(Role::Both) },
    )];
    if let Some(part) = part {
        rows.push(Row::Heading("Its part".into()));
        let parts = [
            (Role::Both, "Moves the others and is moved"),
            (Role::Lead, "Moves the others"),
            (Role::Follow, "Is moved"),
        ];
        rows.extend(parts.map(|(role, label)| to(label, part == role, Some(role))));
    }
    let links = Family::ALL
        .into_iter()
        .filter(|family| *family != Family::Vca)
        .map(|family| link_row(id, group, family));
    rows.push(Row::Sub("Moves together".into(), links.collect()));
    if group.linked.contains(&Family::Volume) {
        let on = balances(group);
        rows.push(pick(
            "Balance the volumes",
            on,
            GroupAction::PutGroup {
                id,
                group: balanced(group, !on),
            },
        ));
    }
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

/// Whether every member's volume makes room for the others'.
fn balances(group: &Group) -> bool {
    !group.members.is_empty()
        && group
            .members
            .values()
            .all(|member| member.modifiers.contains(&Modifier::VolumeBalance))
}

/// `group` with its members' volumes balancing each other, or moving
/// together again.
fn balanced(group: &Group, on: bool) -> Group {
    let mut next = group.clone();
    for member in next.members.values_mut() {
        if on {
            member.modifiers.insert(Modifier::VolumeBalance);
        } else {
            member.modifiers.remove(&Modifier::VolumeBalance);
        }
    }
    next
}

/// A balance group of `tracks`: one turned up, the others come down by as
/// much between them. Only the volumes are linked.
#[must_use]
pub fn new_balance(project: &ProjectState, tracks: &[TrackId]) -> Option<GroupAction> {
    let Some(GroupAction::PutGroup { id, group }) = new_group(project, tracks) else {
        return None;
    };
    let group = Group {
        linked: [Family::Volume].into(),
        ..group
    };
    Some(GroupAction::PutGroup {
        id,
        group: balanced(&group, true),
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
/// whether grouping is on at all. No list in it is taller than a mixer
/// short enough to still show the button.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId, selected: &[TrackId]) -> Vec<Row> {
    let mut rows = vec![Row::Heading("Groups".into())];
    // A VCA alone is listed below; a group that links nothing now is still one.
    let vca_alone = |group: &Group| group.linked.len() == 1 && group.linked.contains(&Family::Vca);
    let groups: Vec<Row> = project
        .groups
        .all()
        .filter(|(_, group)| !vca_alone(group))
        .map(|(id, group)| Row::Sub(called(id, group), group_rows(project, id, group, track)))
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
        rows.extend(new_group(project, &picked).map(|action| offered(project, &with, false, action)));
        rows.extend(new_balance(project, &picked).map(|action| offered(project, "New balance group of them", false, action)));
        let over = "New VCA: this fader over the others";
        rows.extend(new_vca(project, track, &picked).map(|action| offered(project, over, false, action)));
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
                    offered(project, label, false, GroupAction::AssignVca { id, track, lead })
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
        rows.push(Row::Separator);
        rows.push(Row::Sub(format!("VCAs: {}", vcas.len()), folded(vcas, MOST)));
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

/// One parameter in the overview. VCA routing has distinct lead and
/// follow roles, edited from the strip menu, never switched wholesale.
pub struct Link {
    pub name: &'static str,
    pub linked: bool,
    pub toggle: Option<Edit>,
}

/// The same edits as “Moves together”, across all groups at once.
pub fn matrix(project: &ProjectState) -> Vec<(String, Vec<Link>)> {
    project
        .groups
        .all()
        .map(|(id, group)| {
            let only_vca = group.linked.len() == 1 && group.linked.contains(&Family::Vca);
            let links = Family::ALL
                .into_iter()
                .map(|family| {
                    let toggle = if only_vca || family == Family::Vca {
                        None
                    } else if let Row::Pick { edit, .. } = link_row(id, group, family) {
                        Some(edit)
                    } else {
                        None
                    };
                    Link {
                        name: family_name(family),
                        linked: group.linked.contains(&family),
                        toggle,
                    }
                })
                .collect();
            (called(id, group), links)
        })
        .collect()
}
