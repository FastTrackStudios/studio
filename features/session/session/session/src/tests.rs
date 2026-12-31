extern crate std;
use std::{string::ToString, vec};

use timeline::Range;

use super::{SessionAction::*, *};

fn author(person: u64, device: u64) -> Author {
    Author {
        person: PersonId(person),
        device: DeviceId(device),
    }
}

const CODY: Author = Author {
    person: PersonId(1),
    device: DeviceId(10),
};
const CARTER: Author = Author {
    person: PersonId(2),
    device: DeviceId(20),
};
const GUEST: Author = Author {
    person: PersonId(3),
    device: DeviceId(30),
};

fn join(name: &str, role: Role) -> SessionAction {
    Join {
        name: name.to_string(),
        kind: PersonKind::Human,
        role,
        device: DeviceKind::Desktop,
        at_ms: 0.0,
    }
}

fn after(session: &Session, by: Author, action: SessionAction) -> Session {
    session.apply(by, &action).expect("allowed")
}

/// Cody leads, Carter is a member, and a guest has come.
fn room() -> Session {
    let session = after(&Session::default(), CODY, join("Cody", Role::Leader));
    let session = after(&session, CARTER, join("Carter", Role::Member));
    after(&session, GUEST, join("Guest 3f9a1c", Role::Guest))
}

#[test]
fn joining_lists_the_person_and_their_device() {
    let session = room();
    assert_eq!(session.people().len(), 3);
    assert_eq!(session.leader(), Some(PersonId(1)));
    assert_eq!(session.device(CARTER).map(|device| device.kind), Some(DeviceKind::Desktop));
    // A second device of someone here keeps their role.
    let phone = author(2, 21);
    let session = after(
        &session,
        phone,
        Join {
            name: "Carter".to_string(),
            kind: PersonKind::Human,
            role: Role::Member,
            device: DeviceKind::Phone,
            at_ms: 0.0,
        },
    );
    assert_eq!(session.devices_of(PersonId(2)).count(), 2);
    assert_eq!(session.people().len(), 3, "still three people");
}

#[test]
fn joining_is_refused_twice_with_a_second_leader_with_no_name_or_another_role() {
    let session = room();
    assert_eq!(
        session.apply(CARTER, &join("Carter", Role::Member)),
        Err(SessionError::AlreadyHere { author: CARTER })
    );
    assert_eq!(
        session.apply(author(4, 40), &join("Lee", Role::Leader)),
        Err(SessionError::LeaderAlreadyHere { leader: PersonId(1) })
    );
    assert_eq!(session.apply(author(4, 40), &join("  ", Role::Member)), Err(SessionError::NoName));
    assert_eq!(
        session.apply(author(2, 21), &join("Carter", Role::Guest)),
        Err(SessionError::RoleDiffers {
            person: PersonId(2),
            role: Role::Member
        })
    );
    assert!(matches!(
        session.apply(
            author(4, 40),
            &Join {
                name: "Lee".to_string(),
                kind: PersonKind::Human,
                role: Role::Member,
                device: DeviceKind::Browser,
                at_ms: f64::NAN,
            }
        ),
        Err(SessionError::NotATime { .. })
    ));
}

#[test]
fn an_agent_joins_with_its_persons_role_and_goes_with_them() {
    let agent = author(9, 20);
    let joins = |role| Join {
        name: "Claude".to_string(),
        kind: PersonKind::Agent { person: PersonId(2) },
        role,
        device: DeviceKind::Engine,
        at_ms: 0.0,
    };
    let session = after(&room(), agent, joins(Role::Member));
    assert_eq!(session.person(PersonId(9)).map(|person| person.role), Some(Role::Member));
    assert_eq!(
        room().apply(agent, &joins(Role::Leader)),
        Err(SessionError::RoleDiffers {
            person: PersonId(2),
            role: Role::Member
        })
    );
    assert_eq!(
        Session::default().apply(agent, &joins(Role::Member)),
        Err(SessionError::NoSuchPerson { person: PersonId(2) })
    );
    let gone = after(&session, CARTER, Leave);
    assert!(gone.person(PersonId(9)).is_none(), "the agent goes with Carter");
    assert!(gone.device(agent).is_none());
}

#[test]
fn leaving_takes_the_person_and_who_follows_them_with_them() {
    let session = after(&room(), GUEST, Follow { whom: Some(PersonId(1)) });
    let session = after(&session, CODY, Leave);
    assert!(session.person(PersonId(1)).is_none());
    assert_eq!(session.leader(), None, "the room is no longer led");
    assert_eq!(session.follows(PersonId(3)), None, "nobody follows someone who's gone");
    assert_eq!(session.apply(CODY, &Leave), Err(SessionError::NotHere { author: CODY }));
}

#[test]
fn presence_is_set_in_the_documents_units() {
    let mut presence = Presence::default();
    presence.timeline.edit_cursor = 12.5;
    presence.timeline.tracks = vec![TrackId(4)];
    presence.pointer = Some(Pointer {
        seconds: 13.0,
        track: Some(TrackId(4)),
        tool: timeline::Tool::Razor,
        down: 0.5,
    });
    presence.playhead = Some(Playhead {
        playing: true,
        seconds: 2.0,
        at_ms: 1_000.0,
        rate: 1.0,
    });
    let session = after(
        &room(),
        CARTER,
        SetPresence {
            presence: presence.clone(),
            at_ms: 500.0,
        },
    );
    let device = session.device(CARTER).expect("here");
    assert_eq!((&device.presence, device.heard_ms), (&presence, 500.0));
    assert_eq!(device.presence.playhead.map(|playhead| playhead.seconds_at(3_000.0)), Some(4.0));
}

#[test]
fn presence_is_refused_off_the_timeline_from_nobody_or_at_no_rate() {
    let set = |presence: Presence| SetPresence { presence, at_ms: 0.0 };
    let mut presence = Presence::default();
    presence.timeline.edit_cursor = f64::INFINITY;
    assert!(matches!(room().apply(CARTER, &set(presence)), Err(SessionError::NotATime { .. })));
    let mut presence = Presence::default();
    presence.timeline.time_selection = Some(Range { start: 4.0, end: 2.0 });
    assert_eq!(
        room().apply(CARTER, &set(presence)),
        Err(SessionError::EmptyRange { start: 4.0, end: 2.0 })
    );
    let presence = Presence {
        playhead: Some(Playhead {
            playing: true,
            seconds: 0.0,
            at_ms: 0.0,
            rate: 0.0,
        }),
        ..Presence::default()
    };
    assert_eq!(room().apply(CARTER, &set(presence)), Err(SessionError::BadRate { rate: 0.0 }));
    assert_eq!(
        room().apply(author(8, 80), &set(Presence::default())),
        Err(SessionError::NotHere { author: author(8, 80) })
    );
}

#[test]
fn following_someone_and_stopping() {
    let session = after(&room(), GUEST, Follow { whom: Some(PersonId(1)) });
    assert_eq!(session.follows(PersonId(3)), Some(PersonId(1)));
    assert_eq!(session.followers(PersonId(1)).collect::<Vec<_>>(), [PersonId(3)]);
    let session = after(&session, GUEST, Follow { whom: None });
    assert_eq!(session.follows(PersonId(3)), None);
}

#[test]
fn following_is_refused_for_nobody_yourself_and_circles() {
    let session = room();
    assert_eq!(
        session.apply(GUEST, &Follow { whom: Some(PersonId(7)) }),
        Err(SessionError::NoSuchPerson { person: PersonId(7) })
    );
    assert_eq!(
        session.apply(GUEST, &Follow { whom: Some(PersonId(3)) }),
        Err(SessionError::FollowingThemselves)
    );
    let session = after(&session, GUEST, Follow { whom: Some(PersonId(2)) });
    let session = after(&session, CARTER, Follow { whom: Some(PersonId(1)) });
    assert_eq!(
        session.apply(CODY, &Follow { whom: Some(PersonId(3)) }),
        Err(SessionError::FollowLoop { through: PersonId(2) })
    );
    assert_eq!(
        session.apply(author(8, 80), &Follow { whom: None }),
        Err(SessionError::NotHere { author: author(8, 80) })
    );
}

#[test]
fn the_leader_hands_out_roles_and_hands_over_the_lead() {
    let session = after(
        &room(),
        CODY,
        SetRole {
            person: PersonId(3),
            role: Role::Member,
        },
    );
    assert!(session.allows(PersonId(3), Permission::Edit), "the guest may edit now");
    let session = after(
        &session,
        CODY,
        SetRole {
            person: PersonId(2),
            role: Role::Leader,
        },
    );
    assert_eq!(session.leader(), Some(PersonId(2)));
    assert_eq!(
        session.person(PersonId(1)).map(|person| person.role),
        Some(Role::Member),
        "Cody hands over"
    );
}

#[test]
fn only_the_leader_hands_out_roles_and_only_to_someone_here() {
    let promote = SetRole {
        person: PersonId(3),
        role: Role::Member,
    };
    assert_eq!(
        room().apply(CARTER, &promote),
        Err(SessionError::NotAllowed {
            person: PersonId(2),
            what: Permission::SetRoles
        })
    );
    assert_eq!(
        room().apply(
            CODY,
            &SetRole {
                person: PersonId(7),
                role: Role::Member
            }
        ),
        Err(SessionError::NoSuchPerson { person: PersonId(7) })
    );
    let agent = author(9, 20);
    let session = after(
        &room(),
        agent,
        Join {
            name: "Claude".to_string(),
            kind: PersonKind::Agent { person: PersonId(2) },
            role: Role::Member,
            device: DeviceKind::Engine,
            at_ms: 0.0,
        },
    );
    assert_eq!(
        session.apply(
            CODY,
            &SetRole {
                person: PersonId(9),
                role: Role::Guest
            }
        ),
        Err(SessionError::RoleDiffers {
            person: PersonId(2),
            role: Role::Member
        })
    );
    let demoted = after(
        &session,
        CODY,
        SetRole {
            person: PersonId(2),
            role: Role::Guest,
        },
    );
    assert_eq!(
        demoted.person(PersonId(9)).map(|person| person.role),
        Some(Role::Guest),
        "the agent follows its person"
    );
}

#[test]
fn renaming_yourself() {
    let session = after(&room(), CARTER, Rename { name: "C.".to_string() });
    assert_eq!(session.person(PersonId(2)).map(|person| person.name.as_str()), Some("C."));
    assert_eq!(room().apply(CARTER, &Rename { name: String::new() }), Err(SessionError::NoName));
    assert_eq!(
        room().apply(author(8, 80), &Rename { name: "X".to_string() }),
        Err(SessionError::NotHere { author: author(8, 80) })
    );
}

#[test]
fn playing_together_is_the_leaders_call_and_anyones_without_one() {
    let session = after(&room(), CODY, SetTogether { together: true });
    assert!(session.together);
    assert_eq!(
        room().apply(CARTER, &SetTogether { together: true }),
        Err(SessionError::NotAllowed {
            person: PersonId(2),
            what: Permission::Transport
        })
    );
    let unled = after(&room(), CODY, Leave);
    assert!(
        after(&unled, CARTER, SetTogether { together: true }).together,
        "with no leader, a member may"
    );
    assert_eq!(
        unled.apply(GUEST, &SetTogether { together: true }),
        Err(SessionError::NotAllowed {
            person: PersonId(3),
            what: Permission::Transport
        })
    );
}

#[test]
fn what_each_role_may_do() {
    for (role, led, edit, load, transport, roles) in [
        (Role::Leader, true, true, true, true, true),
        (Role::Member, true, true, false, false, false),
        (Role::Member, false, true, true, true, false),
        (Role::Guest, true, false, false, false, false),
        (Role::Guest, false, false, false, false, false),
    ] {
        assert_eq!(
            [Permission::Edit, Permission::Load, Permission::Transport, Permission::SetRoles].map(|what| role.may(what, led)),
            [edit, load, transport, roles],
            "{role:?}, led: {led}"
        );
    }
    let session = room();
    assert_eq!(
        session.check(GUEST, Permission::Edit),
        Err(SessionError::NotAllowed {
            person: PersonId(3),
            what: Permission::Edit
        })
    );
    assert_eq!(session.check(CARTER, Permission::Edit), Ok(()));
    assert_eq!(
        session.check(author(8, 80), Permission::Edit),
        Err(SessionError::NotHere { author: author(8, 80) })
    );
}

#[test]
fn the_quiet_expire() {
    let session = after(
        &room(),
        CARTER,
        SetPresence {
            presence: Presence::default(),
            at_ms: 5_000.0,
        },
    );
    let later = session.expire(PRESENCE_TIMEOUT_MS + 4_000.0);
    assert_eq!(
        later.people().iter().map(|person| person.id).collect::<Vec<_>>(),
        [PersonId(2)],
        "only Carter spoke lately"
    );
}

#[test]
fn an_author_is_a_person_on_a_device_and_each_has_its_own_peer() {
    let peers: Vec<u64> = [author(1, 10), author(1, 11), author(2, 10), Author::LOCAL]
        .iter()
        .map(Author::peer)
        .collect();
    for (n, peer) in peers.iter().enumerate() {
        assert!(!peers[n + 1..].contains(peer), "{peers:?}");
    }
    assert_eq!(author(1, 10).peer(), author(1, 10).peer());
}

#[test]
fn an_action_reads_as_json() {
    let action: SessionAction = serde_json::from_str(r#"{"action": "follow", "whom": 2}"#).unwrap();
    assert_eq!(action, Follow { whom: Some(PersonId(2)) });
    let action: SessionAction =
        serde_json::from_str(r#"{"action": "join", "name": "Lee", "role": "guest", "device": "browser", "at_ms": 0}"#).unwrap();
    assert!(matches!(
        action,
        Join {
            kind: PersonKind::Human,
            role: Role::Guest,
            ..
        }
    ));
    let refused = serde_json::to_value(SessionError::FollowingThemselves).unwrap();
    assert_eq!(refused, serde_json::json!({"error": "following_themselves"}));
}

mod claims;
mod in_midi;
mod looking;
mod old_live_doc;

fn seat(person: u64, id: &str, name: &str) -> SessionAction {
    SessionAction::Seat {
        person: PersonId(person),
        seat: Some(super::Seat {
            id: id.to_string(),
            name: name.to_string(),
        }),
    }
}

#[test]
fn a_late_sub_is_seated_by_the_leader_and_can_get_up_again() {
    let session = after(&room(), CODY, seat(3, "bass", "Bass"));
    assert_eq!(
        session.seat_of(PersonId(3)).map(|seat| seat.name.as_str()),
        Some("Bass"),
        "a guest too"
    );
    assert_eq!(session.seat_of(PersonId(2)), None);
    // Their own seat is their own to take, as another's is the leader's to give.
    let session = after(&session, CARTER, seat(2, "guitar", "Guitar 2"));
    assert_eq!(session.seat_of(PersonId(2)).map(|seat| seat.id.as_str()), Some("guitar"));
    assert_eq!(
        session.apply(CARTER, &seat(3, "keys", "Keys")),
        Err(SessionError::NotAllowed {
            person: PersonId(2),
            what: Permission::Load
        })
    );
    let up = SessionAction::Seat {
        person: PersonId(3),
        seat: None,
    };
    assert_eq!(after(&session, CODY, up).seat_of(PersonId(3)), None);
}

#[test]
fn a_seat_needs_someone_here_and_a_name() {
    assert_eq!(
        room().apply(CODY, &seat(7, "bass", "Bass")),
        Err(SessionError::NoSuchPerson { person: PersonId(7) })
    );
    assert_eq!(room().apply(CODY, &seat(3, "bass", " ")), Err(SessionError::NoName));
}

#[test]
fn a_presence_from_before_seats_is_read_and_one_without_is_written_as_before() {
    let old = serde_json::to_string(&Presence::default()).expect("plain data");
    assert!(!old.contains("seat"), "{old}");
    assert_eq!(serde_json::from_str::<Presence>(&old).expect("read").seat, None);
}
