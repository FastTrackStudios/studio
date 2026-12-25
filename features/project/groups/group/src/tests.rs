extern crate std;
use std::{collections::BTreeSet as Set, vec::Vec};

use mixer::{Mix, MixerAction as M};
use routing::Routing;
use track::Track;

use super::{GroupAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn g(n: u32) -> GroupId {
    GroupId(n)
}

/// Six tracks at the top level.
fn tracks() -> Tracks {
    Tracks::from_tracks((1..=6).map(|n| Track::new(t(n), "t")))
}

fn apply(groups: &Groups, action: GroupAction) -> Result<Groups, GroupError> {
    groups.apply(&tracks(), &action)
}

fn ok(groups: &Groups, action: GroupAction) -> Groups {
    apply(groups, action).expect("allowed")
}

/// Group 1, "Drums", linking the default families: 1 leads, 2 and 3 follow.
fn drums() -> Groups {
    let groups = ok(
        &Groups::default(),
        CreateGroup {
            id: g(1),
            name: "Drums".into(),
            linked: None,
        },
    );
    let groups = ok(
        &groups,
        AddMember {
            id: g(1),
            track: t(1),
            role: Role::Lead,
        },
    );
    let groups = ok(
        &groups,
        AddMember {
            id: g(1),
            track: t(2),
            role: Role::Follow,
        },
    );
    ok(
        &groups,
        AddMember {
            id: g(1),
            track: t(3),
            role: Role::Follow,
        },
    )
}

fn mixer(actions: &[M]) -> Mixer {
    actions
        .iter()
        .fold(Mixer::default(), |mixer, action| mixer.apply(&tracks(), action).expect("allowed"))
}

// ── Actions ───────────────────────────────────────────────────────────

#[test]
fn create_a_group_linking_every_family_but_the_vca() {
    let groups = drums();
    let group = groups.get(g(1)).expect("made");
    assert_eq!(group.name, "Drums");
    assert!(group.enabled);
    assert_eq!(group.linked, Family::gang());
    assert!(!group.linked.contains(&Family::Vca));
    let only_volume = ok(
        &Groups::default(),
        CreateGroup {
            id: g(2),
            name: String::new(),
            linked: Some([Family::Volume].into()),
        },
    );
    assert_eq!(only_volume.get(g(2)).expect("made").linked, [Family::Volume].into());
}

#[test]
fn creating_is_refused_outside_the_slots_or_on_a_taken_one() {
    assert_eq!(
        apply(
            &Groups::default(),
            CreateGroup {
                id: g(0),
                name: String::new(),
                linked: None
            }
        ),
        Err(GroupError::SlotOutOfRange { id: g(0) })
    );
    assert_eq!(
        apply(
            &Groups::default(),
            CreateGroup {
                id: g(129),
                name: String::new(),
                linked: None
            }
        ),
        Err(GroupError::SlotOutOfRange { id: g(129) })
    );
    assert_eq!(
        apply(
            &drums(),
            CreateGroup {
                id: g(1),
                name: String::new(),
                linked: None
            }
        ),
        Err(GroupError::GroupExists { id: g(1) })
    );
}

#[test]
fn delete_and_rename() {
    let renamed = ok(
        &drums(),
        RenameGroup {
            id: g(1),
            name: "Kit".into(),
        },
    );
    assert_eq!(renamed.get(g(1)).expect("there").name, "Kit");
    assert!(ok(&drums(), DeleteGroup { id: g(1) }).is_empty());
    assert_eq!(apply(&drums(), DeleteGroup { id: g(2) }), Err(GroupError::NoSuchGroup { id: g(2) }));
    assert_eq!(
        apply(
            &drums(),
            RenameGroup {
                id: g(2),
                name: "x".into()
            }
        ),
        Err(GroupError::NoSuchGroup { id: g(2) })
    );
}

#[test]
fn add_and_remove_members_with_roles() {
    let groups = drums();
    assert_eq!(groups.get(g(1)).expect("there").role(t(1), Family::Volume), Some(Role::Lead));
    assert_eq!(groups.get(g(1)).expect("there").role(t(2), Family::Mute), Some(Role::Follow));
    assert_eq!(groups.get(g(1)).expect("there").role(t(2), Family::Vca), None, "not linked");
    assert_eq!(
        apply(
            &groups,
            AddMember {
                id: g(1),
                track: t(2),
                role: Role::Lead
            }
        ),
        Err(GroupError::MemberExists { id: g(1), track: t(2) })
    );
    assert_eq!(
        apply(
            &groups,
            AddMember {
                id: g(1),
                track: t(9),
                role: Role::Lead
            }
        ),
        Err(GroupError::NoSuchTrack { track: t(9) })
    );
    assert_eq!(
        apply(
            &groups,
            AddMember {
                id: g(5),
                track: t(1),
                role: Role::Lead
            }
        ),
        Err(GroupError::NoSuchGroup { id: g(5) })
    );
    let without = ok(&groups, RemoveMember { id: g(1), track: t(2) });
    assert_eq!(without.get(g(1)).expect("there").role(t(2), Family::Volume), None);
    assert_eq!(
        apply(&without, RemoveMember { id: g(1), track: t(2) }),
        Err(GroupError::NotMember { id: g(1), track: t(2) })
    );
}

#[test]
fn a_role_can_differ_in_one_family() {
    let groups = ok(
        &drums(),
        SetMemberRole {
            id: g(1),
            track: t(2),
            family: Some(Family::Mute),
            role: Some(Role::Lead),
        },
    );
    let group = groups.get(g(1)).expect("there");
    assert_eq!(group.role(t(2), Family::Mute), Some(Role::Lead));
    assert_eq!(group.role(t(2), Family::Volume), Some(Role::Follow));
    let out_of_solo = ok(
        &groups,
        SetMemberRole {
            id: g(1),
            track: t(2),
            family: Some(Family::Solo),
            role: None,
        },
    );
    assert_eq!(out_of_solo.get(g(1)).expect("there").role(t(2), Family::Solo), None);
    // Its role everywhere: the exception that matches it goes.
    let all = ok(
        &groups,
        SetMemberRole {
            id: g(1),
            track: t(2),
            family: None,
            role: Some(Role::Lead),
        },
    );
    assert!(all.get(g(1)).expect("there").members[&t(2)].except.is_empty());
    assert_eq!(
        apply(
            &groups,
            SetMemberRole {
                id: g(1),
                track: t(2),
                family: None,
                role: None
            }
        ),
        Err(GroupError::NoRole)
    );
    assert_eq!(
        apply(
            &groups,
            SetMemberRole {
                id: g(1),
                track: t(2),
                family: Some(Family::Vca),
                role: Some(Role::Lead)
            }
        ),
        Err(GroupError::NotLinked {
            id: g(1),
            family: Family::Vca
        })
    );
    assert_eq!(
        apply(
            &groups,
            SetMemberRole {
                id: g(1),
                track: t(5),
                family: None,
                role: Some(Role::Lead)
            }
        ),
        Err(GroupError::NotMember { id: g(1), track: t(5) })
    );
}

#[test]
fn set_linked_drops_what_isnt_linked() {
    let groups = ok(
        &drums(),
        SetMemberRole {
            id: g(1),
            track: t(2),
            family: Some(Family::Mute),
            role: Some(Role::Lead),
        },
    );
    let volume_only = ok(
        &groups,
        SetLinked {
            id: g(1),
            linked: [Family::Volume].into(),
        },
    );
    let group = volume_only.get(g(1)).expect("there");
    assert_eq!(group.role(t(2), Family::Mute), None);
    assert!(group.members[&t(2)].except.is_empty(), "the mute exception went with mute");
    assert_eq!(
        apply(
            &drums(),
            SetLinked {
                id: g(3),
                linked: Set::new()
            }
        ),
        Err(GroupError::NoSuchGroup { id: g(3) })
    );
}

#[test]
fn enable_disable_and_ganging() {
    let off = ok(&drums(), SetGroupEnabled { id: g(1), enabled: false });
    assert!(off.followers(t(1), Family::Volume).is_empty());
    let no_ganging = ok(&drums(), SetGanging { on: false });
    assert!(!no_ganging.ganging);
    assert!(no_ganging.followers(t(1), Family::Volume).is_empty());
    assert_eq!(
        apply(&drums(), SetGroupEnabled { id: g(7), enabled: false }),
        Err(GroupError::NoSuchGroup { id: g(7) })
    );
}

#[test]
fn modifiers_switch_on_and_off() {
    let on = ok(
        &drums(),
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::VolumeReverse,
            on: true,
        },
    );
    assert!(
        on.get(g(1)).expect("there").members[&t(2)]
            .modifiers
            .contains(&Modifier::VolumeReverse)
    );
    let off = ok(
        &on,
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::VolumeReverse,
            on: false,
        },
    );
    assert!(off.get(g(1)).expect("there").members[&t(2)].modifiers.is_empty());
    assert_eq!(
        apply(
            &on,
            SetModifier {
                id: g(1),
                track: t(6),
                modifier: Modifier::PanReverse,
                on: true
            }
        ),
        Err(GroupError::NotMember { id: g(1), track: t(6) })
    );
}

#[test]
fn assign_and_unassign_a_vca() {
    let groups = ok(
        &Groups::default(),
        CreateGroup {
            id: g(10),
            name: "VCA".into(),
            linked: Some(Set::new()),
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(10),
            track: t(1),
            lead: true,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(10),
            track: t(2),
            lead: false,
        },
    );
    let group = groups.get(g(10)).expect("there");
    assert!(group.linked.contains(&Family::Vca));
    assert_eq!(group.role(t(1), Family::Vca), Some(Role::Lead));
    assert_eq!(group.role(t(2), Family::Vca), Some(Role::Follow));
    assert_eq!(groups.vca_leads(t(2)), [t(1)].into());
    let gone = ok(&groups, UnassignVca { id: g(10), track: t(2) });
    assert!(
        !gone.get(g(10)).expect("there").members.contains_key(&t(2)),
        "in nothing, so no longer a member"
    );
    assert_eq!(
        apply(&gone, UnassignVca { id: g(10), track: t(2) }),
        Err(GroupError::NotMember { id: g(10), track: t(2) })
    );
    assert_eq!(
        apply(
            &gone,
            AssignVca {
                id: g(10),
                track: t(9),
                lead: false
            }
        ),
        Err(GroupError::NoSuchTrack { track: t(9) })
    );
    // In a gang group a VCA follower keeps its gang role.
    let both = ok(
        &drums(),
        AssignVca {
            id: g(1),
            track: t(2),
            lead: false,
        },
    );
    let group = both.get(g(1)).expect("there");
    assert_eq!(group.role(t(2), Family::Volume), Some(Role::Follow));
    assert_eq!(group.role(t(2), Family::Vca), Some(Role::Follow));
    assert_eq!(group.role(t(1), Family::Vca), Some(Role::Lead), "1 leads every linked family");
}

#[test]
fn a_vca_loop_is_refused() {
    let groups = ok(
        &Groups::default(),
        CreateGroup {
            id: g(1),
            name: "A".into(),
            linked: Some(Set::new()),
        },
    );
    let groups = ok(
        &groups,
        CreateGroup {
            id: g(2),
            name: "B".into(),
            linked: Some(Set::new()),
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(1),
            track: t(1),
            lead: true,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(1),
            track: t(2),
            lead: false,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(2),
            track: t(2),
            lead: true,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(2),
            track: t(3),
            lead: false,
        },
    );
    assert_eq!(groups.vca_leads(t(3)), [t(1), t(2)].into(), "VCAs nest");
    // 1 following 3 closes the loop 1 → 2 → 3 → 1.
    let refused = apply(
        &groups,
        CreateGroup {
            id: g(3),
            name: "C".into(),
            linked: Some(Set::new()),
        },
    )
    .and_then(|groups| {
        groups.apply(
            &tracks(),
            &AssignVca {
                id: g(3),
                track: t(3),
                lead: true,
            },
        )
    })
    .and_then(|groups| {
        groups.apply(
            &tracks(),
            &AssignVca {
                id: g(3),
                track: t(1),
                lead: false,
            },
        )
    });
    assert!(matches!(refused, Err(GroupError::VcaLoop { .. })));
    // Both leading and following one VCA is a loop of one.
    let mutual = ok(
        &drums(),
        SetLinked {
            id: g(1),
            linked: Family::ALL.into(),
        },
    );
    let mutual = ok(
        &mutual,
        AddMember {
            id: g(1),
            track: t(4),
            role: Role::Follow,
        },
    );
    assert_eq!(
        apply(
            &mutual,
            SetMemberRole {
                id: g(1),
                track: t(4),
                family: None,
                role: Some(Role::Both)
            }
        ),
        Err(GroupError::VcaLoop { track: t(4) })
    );
}

// ── The gang rule ─────────────────────────────────────────────────────

#[test]
fn a_leads_volume_moves_its_followers_by_the_same_ratio() {
    let mixer = mixer(&[M::SetVolume {
        id: t(2).into(),
        gain: 0.5,
    }]);
    let ganged = drums().ganged(
        &mixer,
        &M::SetVolume {
            id: t(1).into(),
            gain: 2.0,
        },
    );
    assert_eq!(
        ganged,
        [
            M::SetVolume {
                id: t(1).into(),
                gain: 2.0
            },
            M::SetVolume {
                id: t(2).into(),
                gain: 1.0
            },
            M::SetVolume {
                id: t(3).into(),
                gain: 2.0
            },
        ]
    );
    // A follower moved alone moves only itself.
    assert_eq!(
        drums()
            .ganged(
                &mixer,
                &M::SetVolume {
                    id: t(2).into(),
                    gain: 1.0
                }
            )
            .len(),
        1
    );
}

#[test]
fn reversed_followers_move_the_other_way() {
    let groups = ok(
        &drums(),
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::VolumeReverse,
            on: true,
        },
    );
    let groups = ok(
        &groups,
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::PanReverse,
            on: true,
        },
    );
    let ganged = groups.ganged(
        &Mixer::default(),
        &M::SetVolume {
            id: t(1).into(),
            gain: 2.0,
        },
    );
    assert_eq!(
        ganged[1],
        M::SetVolume {
            id: t(2).into(),
            gain: 0.5
        }
    );
    let ganged = groups.ganged(
        &Mixer::default(),
        &M::SetPan {
            id: t(1).into(),
            pan: 0.25,
        },
    );
    assert_eq!(
        ganged[1..],
        [
            M::SetPan {
                id: t(2).into(),
                pan: -0.25
            },
            M::SetPan {
                id: t(3).into(),
                pan: 0.25
            }
        ]
    );
}

/// A balance group: what one takes the others give back, in equal shares of
/// dB; one pulled out takes no share, and coming back moves nobody.
#[test]
fn a_balance_group_makes_room_for_the_one_turned_up() {
    let gains = |actions: &[M]| -> Vec<f64> {
        let mut gains: Vec<(StripId, f64)> = actions
            .iter()
            .map(|action| match action {
                M::SetVolume { id, gain } => (*id, *gain),
                other => panic!("a volume: {other:?}"),
            })
            .collect();
        gains.sort_by_key(|(id, _)| *id);
        gains.into_iter().map(|(_, gain)| gain).collect()
    };
    let near = |got: Vec<f64>, want: &[f64]| {
        assert!(
            got.len() == want.len() && got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1e-9),
            "{got:?}, want {want:?}"
        )
    };
    let balance = (1..=3).fold(
        ok(
            &Groups::default(),
            CreateGroup {
                id: g(1),
                name: "Colours".into(),
                linked: Some([Family::Volume].into()),
            },
        ),
        |groups, n| {
            let groups = ok(
                &groups,
                AddMember {
                    id: g(1),
                    track: t(n),
                    role: Role::Both,
                },
            );
            ok(
                &groups,
                SetModifier {
                    id: g(1),
                    track: t(n),
                    modifier: Modifier::VolumeBalance,
                    on: true,
                },
            )
        },
    );
    let set = |id: u64, gain: f64| M::SetVolume { id: t(id).into(), gain };
    // Four times as loud (12 dB): each of the two others halves (6 dB).
    near(gains(&balance.ganged(&mixer(&[set(1, 0.5)]), &set(1, 2.0))), &[2.0, 0.5, 0.5]);
    near(
        gains(&balance.ganged(&mixer(&[set(1, 2.0), set(2, 0.5), set(3, 0.5)]), &set(1, 0.5))),
        &[0.5, 1.0, 1.0],
    );
    // With 3 out, 2 makes all the room.
    near(gains(&balance.ganged(&mixer(&[set(3, 0.0)]), &set(1, 2.0))), &[2.0, 0.5]);
    // Back from silence: only itself.
    near(gains(&balance.ganged(&mixer(&[set(3, 0.0)]), &set(3, 1.0))), &[1.0]);
    // Making up for one pulled out boosts nobody past unity, and making room
    // silences nobody.
    near(gains(&balance.ganged(&Mixer::default(), &set(1, 0.0))), &[0.0, 1.0, 1.0]);
    near(
        gains(&balance.ganged(&mixer(&[set(1, 0.002), set(2, 0.01)]), &set(1, 4.0))),
        &[4.0, 0.001, 1.0 / 2000_f64.sqrt()],
    );
}

/// The first fader at the top stops them all, so the balance between them
/// is still there when they come down again.
#[test]
fn a_group_pushed_into_the_top_stops_together_and_keeps_its_offsets() {
    let gain = |action: &M| match action {
        M::SetVolume { gain, .. } => *gain,
        other => panic!("a volume: {other:?}"),
    };
    let near = mixer(&[
        M::SetVolume {
            id: t(2).into(),
            gain: 2.0,
        },
        M::SetVolume {
            id: t(3).into(),
            gain: 0.5,
        },
    ]);
    let up = drums().ganged(
        &near,
        &M::SetVolume {
            id: t(1).into(),
            gain: 3.0,
        },
    );
    assert_eq!(
        up.iter().map(gain).collect::<Vec<_>>(),
        [2.0, MAX_GAIN, 1.0],
        "twice as loud is as far as 2 goes"
    );
    let there = mixer(&up);
    let stuck = drums().ganged(
        &there,
        &M::SetVolume {
            id: t(1).into(),
            gain: 3.0,
        },
    );
    assert_eq!(stuck, up, "no further");
    let down = drums().ganged(
        &there,
        &M::SetVolume {
            id: t(1).into(),
            gain: 1.0,
        },
    );
    assert_eq!(down.iter().map(gain).collect::<Vec<_>>(), [1.0, 2.0, 0.5], "back where they were");
    // A reversed one goes up as the lead comes down: it stops them too.
    let reversed = ok(
        &drums(),
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::VolumeReverse,
            on: true,
        },
    );
    let down = reversed.ganged(
        &near,
        &M::SetVolume {
            id: t(1).into(),
            gain: 0.25,
        },
    );
    assert_eq!(down.iter().map(gain).collect::<Vec<_>>(), [0.5, MAX_GAIN, 0.25]);
    // Silence is silence: nothing goes up on the way there, and all of it
    // comes back from there as it was.
    let silent = reversed.ganged(
        &near,
        &M::SetVolume {
            id: t(1).into(),
            gain: 0.0,
        },
    );
    let gains: Vec<f64> = silent.iter().map(gain).collect();
    assert!(gains[0] == 0.0 && gains[1..].iter().all(|gain| *gain < 1e-4), "{gains:?}");
    let back = reversed.ganged(
        &mixer(&silent),
        &M::SetVolume {
            id: t(1).into(),
            gain: 1.0,
        },
    );
    let gains: Vec<f64> = back.iter().map(gain).collect();
    assert!(
        gains.iter().zip([1.0, 2.0, 0.5]).all(|(is, was)| (is - was).abs() < 1e-9),
        "{gains:?}"
    );
}

/// One much louder than its lead goes to silence with it and comes back.
#[test]
fn a_follower_far_above_its_lead_comes_back_from_silence_with_it() {
    let set = |id, gain| M::SetVolume { id: t(id).into(), gain };
    let quiet = mixer(&[set(1, 0.05), set(2, 2.0)]);
    let silent = drums().ganged(&quiet, &set(1, 0.0));
    let back = drums().ganged(&mixer(&silent), &set(1, 0.05));
    let M::SetVolume { gain, .. } = back[1] else { panic!("{back:?}") };
    assert!((gain - 2.0).abs() < 1e-9, "{back:?}");
}

#[test]
fn a_lead_coming_up_from_silence_leaves_those_that_are_heard() {
    let silent = mixer(&[M::SetVolume {
        id: t(1).into(),
        gain: 0.0,
    }]);
    let ganged = drums().ganged(
        &silent,
        &M::SetVolume {
            id: t(1).into(),
            gain: 0.7,
        },
    );
    assert_eq!(
        ganged,
        [M::SetVolume {
            id: t(1).into(),
            gain: 0.7
        }]
    );
}

#[test]
fn buttons_and_width_gang_and_results_stay_in_range() {
    let near = mixer(&[
        M::SetPan { id: t(2).into(), pan: 0.9 },
        M::SetVolume {
            id: t(2).into(),
            gain: 3.0,
        },
    ]);
    let ganged = drums().ganged(&near, &M::SetPan { id: t(1).into(), pan: 0.5 });
    assert_eq!(ganged[1], M::SetPan { id: t(2).into(), pan: 1.0 });
    let ganged = drums().ganged(
        &near,
        &M::SetWidth {
            id: t(1).into(),
            width: 0.5,
        },
    );
    assert_eq!(
        ganged[1],
        M::SetWidth {
            id: t(2).into(),
            width: 0.5
        }
    );
    for (action, follower) in [
        (
            M::SetMute {
                id: t(1).into(),
                muted: true,
            },
            M::SetMute {
                id: t(2).into(),
                muted: true,
            },
        ),
        (M::SetSolo { id: t(1), soloed: true }, M::SetSolo { id: t(2), soloed: true }),
        (M::SetRecordArm { id: t(1), armed: true }, M::SetRecordArm { id: t(2), armed: true }),
        (
            M::SetPolarity {
                id: t(1).into(),
                inverted: true,
            },
            M::SetPolarity {
                id: t(2).into(),
                inverted: true,
            },
        ),
    ] {
        let ganged = drums().ganged(&Mixer::default(), &action);
        assert_eq!(ganged.len(), 3, "{action:?}");
        assert_eq!(ganged[1], follower);
    }
    // Not grouped: the master, and what no group links.
    assert_eq!(
        drums()
            .ganged(
                &Mixer::default(),
                &M::SetVolume {
                    id: StripId::MASTER,
                    gain: 0.5
                }
            )
            .len(),
        1
    );
    assert_eq!(drums().ganged(&Mixer::default(), &M::ClearSolo).len(), 1);
}

#[test]
fn mutual_members_move_each_other_but_not_onwards() {
    let groups = ok(
        &Groups::default(),
        CreateGroup {
            id: g(1),
            name: String::new(),
            linked: None,
        },
    );
    let groups = [1, 2, 3].into_iter().fold(groups, |groups, n| {
        ok(
            &groups,
            AddMember {
                id: g(1),
                track: t(n),
                role: Role::Both,
            },
        )
    });
    let followers: Vec<TrackId> = groups
        .followers(t(2), Family::Mute)
        .into_iter()
        .map(|follower| follower.track)
        .collect();
    assert_eq!(followers, [t(1), t(3)]);
    let quiet = ok(
        &groups,
        SetModifier {
            id: g(1),
            track: t(2),
            modifier: Modifier::NoLeadWhenFollow,
            on: true,
        },
    );
    assert!(quiet.followers(t(2), Family::Mute).is_empty(), "following, it doesn't lead");
}

// ── The VCA rule ──────────────────────────────────────────────────────

fn vca() -> Groups {
    let groups = ok(
        &Groups::default(),
        CreateGroup {
            id: g(20),
            name: "VCA".into(),
            linked: Some(Set::new()),
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(20),
            track: t(5),
            lead: true,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(20),
            track: t(1),
            lead: false,
        },
    );
    ok(
        &groups,
        AssignVca {
            id: g(20),
            track: t(2),
            lead: false,
        },
    )
}

#[test]
fn a_vca_leads_level_reaches_its_followers_and_not_its_pan_or_their_controls() {
    // REAPER 7, measured: a lead panned hard left leaves its followers centred.
    let mixer = mixer(&[
        M::SetVolume {
            id: t(5).into(),
            gain: 0.5,
        },
        M::SetPan {
            id: t(5).into(),
            pan: 0.25,
        },
        M::SetVolume {
            id: t(1).into(),
            gain: 0.8,
        },
    ]);
    let groups = vca();
    assert_eq!(groups.vca(&mixer, t(1)), Vca { gain: 0.5, pre_fx: false });
    assert_eq!(groups.vca(&mixer, t(3)), Vca::NONE);
    let routing = Routing::default();
    assert_eq!(groups.mix(&mixer, &tracks(), &routing, t(1)), Mix::of(0.4, 0.0));
    assert_eq!(mixer.strip(t(1)).gain, 0.8, "the follower's fader doesn't move");
    // The matrix agrees with the mix at the default panning.
    let matrix = groups.matrix(&mixer, &tracks(), &routing, t(1));
    let mix = groups.mix(&mixer, &tracks(), &routing, t(1));
    assert_eq!((matrix.ll as f32, matrix.rr as f32), (mix.left, mix.right));
}

#[test]
fn a_vca_lead_s_mute_button_leaves_its_followers_playing() {
    // REAPER 7, measured: a muted lead is silent itself; its followers play.
    let mixer = mixer(&[M::SetMute {
        id: t(5).into(),
        muted: true,
    }]);
    let routing = Routing::default();
    assert_eq!(vca().mix(&mixer, &tracks(), &routing, t(2)), Mix::UNITY);
    assert_eq!(vca().mix(&mixer, &tracks(), &routing, t(3)), Mix::UNITY);
}

#[test]
fn a_vca_applies_while_its_group_is_disabled_and_ganging_is_off() {
    let mixer = mixer(&[M::SetVolume {
        id: t(5).into(),
        gain: 0.5,
    }]);
    let off = ok(&ok(&vca(), SetGroupEnabled { id: g(20), enabled: false }), SetGanging { on: false });
    assert_eq!(off.vca(&mixer, t(1)).gain, 0.5);
}

#[test]
fn nested_vcas_multiply() {
    let groups = ok(
        &vca(),
        CreateGroup {
            id: g(21),
            name: "Top".into(),
            linked: Some(Set::new()),
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(21),
            track: t(6),
            lead: true,
        },
    );
    let groups = ok(
        &groups,
        AssignVca {
            id: g(21),
            track: t(5),
            lead: false,
        },
    );
    let groups = ok(
        &groups,
        SetModifier {
            id: g(20),
            track: t(1),
            modifier: Modifier::VcaPreFx,
            on: true,
        },
    );
    let mixer = mixer(&[
        M::SetVolume {
            id: t(5).into(),
            gain: 0.5,
        },
        M::SetVolume {
            id: t(6).into(),
            gain: 0.5,
        },
    ]);
    let vca = groups.vca(&mixer, t(1));
    assert_eq!(vca.gain, 0.25);
    assert!(vca.pre_fx);
}

#[test]
fn removing_a_track_takes_it_out_of_every_group() {
    let groups = vca().without_track(t(5));
    assert!(groups.vca_leads(t(1)).is_empty());
}

#[test]
fn the_first_free_slot_in_a_band() {
    let groups = drums();
    let (_, first, last) = BANDS[0];
    assert_eq!(groups.first_free(first, last), Some(g(2)));
    let full = (1..=10).fold(Groups::default(), |groups, n| {
        ok(
            &groups,
            CreateGroup {
                id: g(n),
                name: String::new(),
                linked: None,
            },
        )
    });
    assert_eq!(full.first_free(first, last), None);
}

// ── REAPER's matrix ───────────────────────────────────────────────────

#[test]
fn groups_round_trip_through_reapers_flags() {
    let groups = ok(
        &vca(),
        SetModifier {
            id: g(20),
            track: t(1),
            modifier: Modifier::VcaPreFx,
            on: true,
        },
    );
    let groups = groups.all().fold(drums(), |mut all, (id, group)| {
        all.groups.insert(id, group.clone());
        all
    });
    let groups = ok(
        &groups,
        SetMemberRole {
            id: g(1),
            track: t(2),
            family: Some(Family::Solo),
            role: Some(Role::Lead),
        },
    );
    let groups = ok(
        &groups,
        SetModifier {
            id: g(1),
            track: t(3),
            modifier: Modifier::PanReverse,
            on: true,
        },
    );
    let flags = to_flags(groups.all());
    // Track 2 follows volume in slot 1: field 2, bit 0.
    assert_eq!(flags[&t(2)][1] & 1, 1);
    // Track 1 follows the VCA of slot 20 pre-FX: fields 22 and 23, as
    // REAPER 7 writes it.
    assert_eq!(flags[&t(1)][22], 1 << 19);
    assert_eq!(flags[&t(1)][21] & (1 << 19), 1 << 19);
    let names = groups.all().map(|(id, group)| (id.0, group.name.clone()));
    let back = Groups::from_parts(from_flags(flags, names), true, &tracks());
    for (id, group) in groups.all() {
        let read = back.get(id).expect("read back");
        for track in group.members.keys() {
            for family in Family::ALL {
                assert_eq!(
                    read.role(*track, family),
                    group.role(*track, family),
                    "slot {}, track {}, {family:?}",
                    id.0,
                    track.0
                );
            }
            assert_eq!(read.members[track].modifiers, group.members[track].modifiers);
        }
        assert_eq!(read.name, group.name);
    }
}

#[test]
fn from_parts_drops_bad_slots_and_missing_tracks() {
    let group = Group {
        members: [(t(1), Member::new(Role::Lead)), (t(9), Member::new(Role::Follow))].into(),
        ..Group::new("x")
    };
    let groups = Groups::from_parts([(g(0), group.clone()), (g(3), group)], true, &tracks());
    assert!(groups.get(g(0)).is_none());
    assert_eq!(groups.get(g(3)).expect("kept").members.len(), 1);
}

#[test]
fn put_group_and_building_actions_make_the_groups_again() {
    let groups = ok(
        &ok(&vca(), SetGanging { on: false }),
        SetModifier {
            id: g(20),
            track: t(1),
            modifier: Modifier::VcaPreFx,
            on: true,
        },
    );
    let built = groups
        .building_actions()
        .into_iter()
        .fold(Groups::default(), |built, action| ok(&built, action));
    assert_eq!(built, groups);
    let group = groups.get(g(20)).expect("there").clone();
    assert_eq!(
        apply(
            &Groups::default(),
            PutGroup {
                id: g(0),
                group: group.clone()
            }
        ),
        Err(GroupError::SlotOutOfRange { id: g(0) })
    );
    let stray = Group {
        members: [(t(9), Member::new(Role::Lead))].into(),
        ..Group::new("x")
    };
    assert_eq!(
        apply(&Groups::default(), PutGroup { id: g(1), group: stray }),
        Err(GroupError::NoSuchTrack { track: t(9) })
    );
    let mutual_vca = Group {
        linked: [Family::Vca].into(),
        members: [(t(1), Member::new(Role::Both))].into(),
        ..Group::new("x")
    };
    assert_eq!(
        apply(
            &Groups::default(),
            PutGroup {
                id: g(1),
                group: mutual_vca
            }
        ),
        Err(GroupError::VcaLoop { track: t(1) })
    );
}

#[test]
fn json_reads_as_written() {
    let action: GroupAction = serde_json::from_str(r#"{"action":"add_member","id":3,"track":7,"role":"follow"}"#).expect("reads");
    assert_eq!(
        action,
        AddMember {
            id: g(3),
            track: t(7),
            role: Role::Follow
        }
    );
    let groups = drums();
    let json = serde_json::to_string(&groups).expect("writes");
    assert_eq!(serde_json::from_str::<Groups>(&json).expect("reads"), groups);
    assert!(serde_json::to_string(&action_schema()).expect("writes").contains("assign_vca"));
}

// ── Properties ────────────────────────────────────────────────────────

/// A small seeded generator, so the properties run the same every time
/// with no new dependency.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn role(&mut self) -> Role {
        [Role::Lead, Role::Follow, Role::Both][self.below(3) as usize]
    }

    fn family(&mut self) -> Family {
        Family::ALL[self.below(10) as usize]
    }

    fn action(&mut self) -> GroupAction {
        let id = g(1 + self.below(4) as u32);
        let track = t(1 + self.below(6));
        match self.below(10) {
            0 => CreateGroup {
                id,
                name: String::new(),
                linked: if self.below(2) == 0 { None } else { Some(Family::ALL.into()) },
            },
            1 => DeleteGroup { id },
            2 | 3 => AddMember {
                id,
                track,
                role: self.role(),
            },
            4 => RemoveMember { id, track },
            5 => SetMemberRole {
                id,
                track,
                family: Some(self.family()),
                role: Some(self.role()),
            },
            6 | 7 => AssignVca {
                id,
                track,
                lead: self.below(2) == 0,
            },
            8 => SetModifier {
                id,
                track,
                modifier: Modifier::NoLeadWhenFollow,
                on: self.below(2) == 0,
            },
            _ => SetGroupEnabled {
                id,
                enabled: self.below(3) != 0,
            },
        }
    }
}

/// An independent check: a depth-first search over "follows the VCA of"
/// edges finds no cycle.
fn acyclic(groups: &Groups) -> bool {
    fn visit(at: TrackId, path: &mut Vec<TrackId>, edges: &dyn Fn(TrackId) -> Vec<TrackId>) -> bool {
        if path.contains(&at) {
            return false;
        }
        path.push(at);
        let fine = edges(at).into_iter().all(|next| visit(next, path, edges));
        path.pop();
        fine
    }
    let edges = |track: TrackId| -> Vec<TrackId> {
        groups
            .all()
            .filter(|(_, group)| group.role(track, Family::Vca).is_some_and(Role::follows))
            .flat_map(|(_, group)| {
                group
                    .members
                    .keys()
                    .copied()
                    .filter(move |lead| group.role(*lead, Family::Vca).is_some_and(Role::leads))
            })
            .collect()
    };
    (1..=6).all(|n| visit(t(n), &mut Vec::new(), &edges))
}

#[test]
fn no_accepted_action_ever_makes_a_vca_loop() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut accepted, mut loops) = (0, 0);
    for _ in 0..200 {
        let mut groups = Groups::default();
        for _ in 0..30 {
            let action = dice.action();
            match groups.apply(&tracks(), &action) {
                Ok(next) => {
                    assert!(acyclic(&next), "after {action:?}");
                    groups = next;
                    accepted += 1;
                }
                Err(GroupError::VcaLoop { .. }) => loops += 1,
                Err(_) => {}
            }
        }
    }
    assert!(
        accepted > 1000 && loops > 10,
        "the dice reached both cases: {accepted} accepted, {loops} loops refused"
    );
}

#[test]
fn a_grouped_edit_touches_exactly_the_members_that_follow_what_it_moves() {
    let mut dice = Dice(0xD1B5_4A32_D192_ED03);
    let mut moved = 0;
    for _ in 0..300 {
        let mut groups = Groups::default();
        for _ in 0..60 {
            if let Ok(next) = groups.apply(&tracks(), &dice.action()) {
                groups = next;
            }
        }
        let origin = t(1 + dice.below(6));
        for (family, action) in [
            (
                Family::Volume,
                M::SetVolume {
                    id: origin.into(),
                    gain: 0.5,
                },
            ),
            (
                Family::Pan,
                M::SetPan {
                    id: origin.into(),
                    pan: 0.5,
                },
            ),
            (
                Family::Mute,
                M::SetMute {
                    id: origin.into(),
                    muted: true,
                },
            ),
            (Family::Solo, M::SetSolo { id: origin, soloed: true }),
            (Family::RecordArm, M::SetRecordArm { id: origin, armed: true }),
            (
                Family::Polarity,
                M::SetPolarity {
                    id: origin.into(),
                    inverted: true,
                },
            ),
            (
                Family::Width,
                M::SetWidth {
                    id: origin.into(),
                    width: 0.5,
                },
            ),
        ] {
            let touched: Set<TrackId> = groups
                .ganged(&Mixer::default(), &action)
                .iter()
                .skip(1)
                .map(|action| match action {
                    M::SetVolume {
                        id: StripId::Track(track), ..
                    }
                    | M::SetPan {
                        id: StripId::Track(track), ..
                    }
                    | M::SetMute {
                        id: StripId::Track(track), ..
                    }
                    | M::SetPolarity {
                        id: StripId::Track(track), ..
                    }
                    | M::SetWidth {
                        id: StripId::Track(track), ..
                    }
                    | M::SetSolo { id: track, .. }
                    | M::SetRecordArm { id: track, .. } => *track,
                    other => panic!("a follower's action is the same kind: {other:?}"),
                })
                .collect();
            // Straight from the definition: enabled groups where the origin
            // leads the family (and isn't quietened), members who follow it.
            let expected: Set<TrackId> = groups
                .all()
                .filter(|(_, group)| {
                    let quiet = group
                        .members
                        .get(&origin)
                        .is_some_and(|member| member.modifiers.contains(&Modifier::NoLeadWhenFollow));
                    group.enabled
                        && group
                            .role(origin, family)
                            .is_some_and(|role| role == Role::Lead || (role == Role::Both && !quiet))
                })
                .flat_map(|(_, group)| {
                    group
                        .members
                        .keys()
                        .copied()
                        .filter(move |track| group.role(*track, family).is_some_and(Role::follows))
                })
                .filter(|track| *track != origin)
                .collect();
            assert_eq!(touched, expected, "{family:?} from {}", origin.0);
            moved += touched.len();
        }
    }
    assert!(moved > 100, "the dice made groups that gang: {moved} followers moved");
}

#[test]
fn reapers_pre_fx_field_alone_doesnt_follow_the_vca() {
    // REAPER 7: ticking only "VCA pre-FX follow" saves field 23 alone, and
    // that track doesn't follow (measured: a lead at 0.5 left it at 1).
    let field = |n: usize, slot: u32| {
        let mut flags = [0; crate::reaper::FIELDS];
        flags[n - 1] = 1 << (slot - 1);
        flags
    };
    let read = |follower: Flags| Groups::from_parts(from_flags([(t(5), field(21, 1)), (t(1), follower)], []), true, &tracks());
    assert!(read(field(23, 1)).vca_leads(t(1)).is_empty(), "field 23 alone");
    let mut both = field(22, 1);
    both[22] = 1;
    let groups = read(both);
    assert_eq!(groups.vca_leads(t(1)), [t(5)].into(), "fields 22 and 23");
    assert!(groups.vca(&Mixer::default(), t(1)).pre_fx);
}
