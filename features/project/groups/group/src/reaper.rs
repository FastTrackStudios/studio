//! REAPER's grouping matrix, as a `.rpp` holds it: for each track, 25
//! bit masks over the slots (`GROUP_FLAGS` for slots 1–32,
//! `GROUP_FLAGS_HIGH` for 33–64; REAPER keeps 65–128 only live), in the
//! order of the old `TrackGrouping::RPP_FIELDS` (`track/track.rs:443`).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use track::TrackId;

use crate::{Family, Group, GroupId, Member, Modifier, Role, SLOTS};

/// One track's 25 masks, field `n` (1-based) at index `n - 1`; bit `s - 1`
/// of a mask is slot `s`.
pub type Flags = [u128; FIELDS];

/// How many fields `GROUP_FLAGS` has.
pub const FIELDS: usize = 25;

/// A family's (lead, follow) field numbers, 1-based (`family_fields`).
const fn fields(family: Family) -> (usize, usize) {
    match family {
        Family::Volume => (1, 2),
        Family::Pan => (3, 4),
        Family::Mute => (5, 6),
        Family::Solo => (7, 8),
        Family::RecordArm => (9, 10),
        Family::Polarity => (11, 12),
        Family::AutomationMode => (13, 14),
        Family::Width => (19, 20),
        Family::Vca => (21, 22),
        Family::MediaEdit => (24, 25),
    }
}

/// A modifier's field number (`modifier_field`); none for ours alone.
const fn field(modifier: Modifier) -> Option<usize> {
    match modifier {
        Modifier::VolumeReverse => Some(15),
        Modifier::PanReverse => Some(16),
        Modifier::NoLeadWhenFollow => Some(17),
        Modifier::WidthReverse => Some(18),
        Modifier::VcaPreFx => Some(23),
        Modifier::VolumeBalance => None,
    }
}

const MODIFIERS: [Modifier; 5] = [
    Modifier::VolumeReverse,
    Modifier::PanReverse,
    Modifier::WidthReverse,
    Modifier::NoLeadWhenFollow,
    Modifier::VcaPreFx,
];

fn bit(id: GroupId) -> u128 {
    1u128 << (id.0 - 1)
}

/// The groups the tracks' masks describe, named by `names` (slot →
/// `TRACK_GROUP_NAME`). A track is a member of a slot where it has a role
/// in some family; the group links every family any member has a role
/// in; each member's role is the one it has in most of them (ties to
/// both, then lead), the rest exceptions. The pre-FX VCA field is a
/// modifier of following, not following: REAPER 7 writes it alone when
/// only "VCA pre-FX follow" is ticked, and such a track doesn't follow the
/// VCA (measured; the old engine read it as `vca_follow | vca_prefx_follow`).
pub fn from_flags(
    tracks: impl IntoIterator<Item = (TrackId, Flags)>,
    names: impl IntoIterator<Item = (u32, String)>,
) -> Vec<(GroupId, Group)> {
    let tracks: Vec<(TrackId, Flags)> = tracks.into_iter().collect();
    let mut names: BTreeMap<u32, String> = names.into_iter().collect();
    let mut out = Vec::new();
    for id in (1..=SLOTS).map(GroupId) {
        let at = bit(id);
        let role_in = |flags: &Flags, family: Family| {
            let (lead, follow) = fields(family);
            let lead = flags[lead - 1] & at != 0;
            let follow = flags[follow - 1] & at != 0;
            match (lead, follow) {
                (true, true) => Some(Role::Both),
                (true, false) => Some(Role::Lead),
                (false, true) => Some(Role::Follow),
                (false, false) => None,
            }
        };
        let roles: Vec<(TrackId, BTreeMap<Family, Role>, &Flags)> = tracks
            .iter()
            .map(|(track, flags)| {
                (
                    *track,
                    Family::ALL
                        .into_iter()
                        .filter_map(|family| Some((family, role_in(flags, family)?)))
                        .collect(),
                    flags,
                )
            })
            .filter(|(_, roles, _): &(TrackId, BTreeMap<Family, Role>, &Flags)| !roles.is_empty())
            .collect();
        let name = names.remove(&id.0);
        if roles.is_empty() && name.is_none() {
            continue;
        }
        let linked: BTreeSet<Family> = roles.iter().flat_map(|(_, roles, _)| roles.keys().copied()).collect();
        let members = roles
            .into_iter()
            .map(|(track, roles, flags)| {
                let count = |role| roles.values().filter(|has| **has == role).count();
                let role = [Role::Both, Role::Lead, Role::Follow]
                    .into_iter()
                    .max_by_key(|role| {
                        (
                            count(*role),
                            match role {
                                Role::Both => 2,
                                Role::Lead => 1,
                                Role::Follow => 0,
                            },
                        )
                    })
                    .expect("three roles");
                let except = linked
                    .iter()
                    .filter_map(|family| {
                        let has = roles.get(family).copied();
                        (has != Some(role)).then_some((*family, has))
                    })
                    .collect();
                let modifiers = MODIFIERS
                    .into_iter()
                    .filter(|modifier| field(*modifier).is_some_and(|field| flags[field - 1] & at != 0))
                    .collect();
                (track, Member { role, except, modifiers })
            })
            .collect();
        out.push((
            id,
            Group {
                name: name.unwrap_or_default(),
                enabled: true,
                linked,
                members,
            },
        ));
    }
    out
}

/// Each member track's masks, as [`from_flags`] reads them. A pre-FX VCA
/// follower is written in the follow field and the pre-FX field, as REAPER
/// 7 does (the pre-FX field alone doesn't follow).
pub fn to_flags<'a>(groups: impl IntoIterator<Item = (GroupId, &'a Group)>) -> BTreeMap<TrackId, Flags> {
    let mut out: BTreeMap<TrackId, Flags> = BTreeMap::new();
    for (id, group) in groups {
        if !(1..=SLOTS).contains(&id.0) {
            continue;
        }
        let at = bit(id);
        for (track, member) in &group.members {
            let flags = out.entry(*track).or_insert([0; FIELDS]);
            for family in Family::ALL {
                let Some(role) = group.role(*track, family) else { continue };
                let (lead, follow) = fields(family);
                if role.leads() {
                    flags[lead - 1] |= at;
                }
                if role.follows() {
                    flags[follow - 1] |= at;
                }
            }
            let follows_vca = group.role(*track, Family::Vca).is_some_and(Role::follows);
            for modifier in member
                .modifiers
                .iter()
                .filter(|modifier| **modifier != Modifier::VcaPreFx || follows_vca)
            {
                if let Some(field) = field(*modifier) {
                    flags[field - 1] |= at;
                }
            }
        }
    }
    out
}
