//! Who is working on what, with plain values.

use alloc::vec;

use item::ItemId;
use track::TrackId;

use super::{after, author, join};
use crate::{
    Author, Open, PersonId, Presence, Role, Session,
    SessionAction::{self, BreakClaim, Claim, Leave, ReleaseClaim, SetPresence},
    SessionError,
    claims::{MOST_CLAIMS, Strength, Target, WORKING_FOR_MS},
    in_midi::{Draft, InMidi, Looks},
};

const DRUMS: Target = Target::Track { track: TrackId(1) };
const HIT: Target = Target::Item { item: ItemId(10) };

fn claim(what: Target, strength: Strength, at_ms: f64) -> SessionAction {
    Claim { what, strength, at_ms }
}

/// The item is on the drums.
fn track_of(what: Target) -> Option<TrackId> {
    (what == HIT).then_some(TrackId(1))
}

fn three(first: Role) -> (Session, [Author; 3]) {
    let people = [author(1, 10), author(2, 20), author(3, 30)];
    let session = after(&Session::default(), people[0], join("Ann", first));
    let session = after(&session, people[1], join("Bea", Role::Member));
    (after(&session, people[2], join("Col", Role::Member)), people)
}

fn in_the_way(session: &Session, by: Author, what: Target, strength: Strength) -> Option<PersonId> {
    session.in_the_way(by, what, strength, &track_of).map(|(who, _)| who)
}

#[test]
fn the_tempo_is_one_persons_at_a_time() {
    let (session, [ann, bea, _]) = three(Role::Member);
    let session = after(&session, ann, claim(Target::Tempo, Strength::Hard, 1.0));
    assert_eq!(
        session.apply(bea, &claim(Target::Tempo, Strength::Hard, 2.0)),
        Err(SessionError::Claimed {
            by: PersonId(1),
            what: Target::Tempo
        })
    );
    assert_eq!(in_the_way(&session, bea, Target::Tempo, Strength::Soft), Some(PersonId(1)));
    assert_eq!(
        in_the_way(&session, bea, Target::Key, Strength::Hard),
        None,
        "the key is another thing"
    );
    assert_eq!(in_the_way(&session, ann, Target::Tempo, Strength::Hard), None, "it's hers");
    let session = after(&session, ann, ReleaseClaim { what: Target::Tempo });
    after(&session, bea, claim(Target::Tempo, Strength::Hard, 3.0));
}

#[test]
fn a_whole_track_waits_for_whoever_works_inside_it_and_keeps_others_out() {
    let (session, [ann, bea, _]) = three(Role::Member);
    let inside = after(&session, ann, claim(HIT, Strength::Soft, 1.0));
    assert_eq!(in_the_way(&inside, bea, HIT, Strength::Soft), None, "shown, not kept from anyone");
    assert_eq!(in_the_way(&inside, bea, DRUMS, Strength::Hard), Some(PersonId(1)));
    let whole = after(&session, ann, claim(DRUMS, Strength::Hard, 1.0));
    assert_eq!(in_the_way(&whole, bea, HIT, Strength::Soft), Some(PersonId(1)));
    let song = after(&session, ann, claim(Target::Session, Strength::Hard, 1.0));
    assert_eq!(in_the_way(&song, bea, HIT, Strength::Soft), Some(PersonId(1)));
}

#[test]
fn what_a_screen_shows_is_claimed_while_they_are_at_it() {
    let (session, [ann, bea, _]) = three(Role::Member);
    let presence = Presence {
        open: vec![Open::Clip { item: ItemId(10), clip: 1 }],
        ..Presence::default()
    };
    let says = |at_ms: f64| SetPresence {
        presence: presence.clone(),
        at_ms,
    };
    let session = after(&session, ann, says(1_000.0));
    assert_eq!(in_the_way(&session, bea, DRUMS, Strength::Hard), Some(PersonId(1)));
    // The same, said again: they're here, and do nothing.
    let session = after(&session, ann, says(1_001.0 + WORKING_FOR_MS));
    assert_eq!(in_the_way(&session, bea, DRUMS, Strength::Hard), None);
}

/// A hand on the roll is at work; the roll scrolled for whoever follows, or a
/// seat given, isn't.
#[test]
fn drawing_notes_is_working_and_what_the_roll_shows_is_not() {
    let looks = |from| Looks {
        from,
        to: from + 960.0,
        top: 72.0,
        rows: 24.0,
    };
    let at = |from, drafts| Presence {
        open: vec![Open::Clip { item: ItemId(10), clip: 1 }],
        in_midi: Some(InMidi {
            item: ItemId(10),
            tool: "draw".into(),
            pitch: Some(60),
            looks: Some(looks(from)),
            drafts,
        }),
        ..Presence::default()
    };
    let before = at(0.0, vec![]);
    let mut scrolled = at(480.0, vec![]);
    scrolled.seat = Some(crate::Seat {
        id: "keys".into(),
        name: "Keys".into(),
    });
    assert!(scrolled.is_doing_as(&before));
    let drawn = Draft {
        start: 0,
        length: 240,
        pitch: 60,
    };
    assert!(!at(0.0, vec![drawn]).is_doing_as(&before));
}

#[test]
fn a_claim_goes_with_its_holder() {
    let (session, [ann, bea, _]) = three(Role::Member);
    let session = after(&session, ann, claim(Target::Tempo, Strength::Hard, 1.0));
    let left = after(&session, ann, Leave);
    assert_eq!(in_the_way(&left, bea, Target::Tempo, Strength::Hard), None);
    let says = |at_ms| SetPresence {
        presence: Presence::default(),
        at_ms,
    };
    let quiet = after(&session, bea, says(7_000.0)).expire(7_000.0);
    assert_eq!(
        in_the_way(&quiet, bea, Target::Tempo, Strength::Hard),
        None,
        "six seconds of silence"
    );
}

#[test]
fn of_two_claims_taken_at_once_every_copy_keeps_the_same() {
    let (session, [ann, bea, _]) = three(Role::Member);
    let has = |at_ms: f64| Presence {
        claims: vec![crate::claims::Claim {
            what: Target::Tempo,
            strength: Strength::Hard,
            since_ms: at_ms,
        }],
        ..Presence::default()
    };
    // As their copies hear of each other: whole presences, in either order.
    let said = |first: (Author, f64), then: (Author, f64)| {
        [first, then].into_iter().fold(session.clone(), |session, (who, since)| {
            after(
                &session,
                who,
                SetPresence {
                    presence: has(since),
                    at_ms: 10.0,
                },
            )
        })
    };
    for (anns, beas, stands) in [(5.0, 4.0, bea), (4.0, 5.0, ann), (4.0, 4.0, ann)] {
        for session in [said((ann, anns), (bea, beas)), said((bea, beas), (ann, anns))] {
            for who in [ann, bea] {
                let kept_out = in_the_way(&session, who, Target::Tempo, Strength::Hard).is_some();
                assert_eq!(kept_out, who != stands, "{anns} {beas} {who:?}");
            }
        }
    }
}

#[test]
fn the_leader_ends_a_claim_and_it_counts_no_more() {
    let (session, [ann, bea, col]) = three(Role::Leader);
    let session = after(&session, bea, claim(Target::Tempo, Strength::Hard, 1.0));
    let end = BreakClaim {
        person: PersonId(2),
        what: Target::Tempo,
    };
    assert!(matches!(session.apply(col, &end), Err(SessionError::NotAllowed { .. })));
    let ended = after(&session, ann, end.clone());
    assert_eq!(in_the_way(&ended, col, Target::Tempo, Strength::Hard), None);
    assert!(matches!(ended.apply(ann, &end), Err(SessionError::NotClaimed { .. })));
    // Said again, as it was, before its holder has heard: still ended.
    let presence = session.device(bea).unwrap().presence.clone();
    let again = after(&ended, bea, SetPresence { presence, at_ms: 5.0 });
    assert_eq!(in_the_way(&again, col, Target::Tempo, Strength::Hard), None);
    // Let go of and taken anew, it's theirs again.
    let gone = after(
        &again,
        bea,
        SetPresence {
            presence: Presence::default(),
            at_ms: 6.0,
        },
    );
    let anew = after(&gone, bea, claim(Target::Tempo, Strength::Hard, 7.0));
    assert_eq!(in_the_way(&anew, col, Target::Tempo, Strength::Hard), Some(PersonId(2)));
}

#[test]
fn a_person_ends_their_own_agents_claim() {
    let (session, [_, bea, col]) = three(Role::Leader);
    let agent = author(9, 90);
    let join = SessionAction::Join {
        name: "Bea's agent".into(),
        kind: crate::PersonKind::Agent { person: PersonId(2) },
        role: Role::Member,
        device: crate::DeviceKind::Engine,
        at_ms: 0.0,
    };
    let session = after(&session, agent, join);
    let session = after(&session, agent, claim(DRUMS, Strength::Hard, 1.0));
    assert_eq!(in_the_way(&session, bea, HIT, Strength::Soft), Some(PersonId(9)));
    let end = BreakClaim {
        person: PersonId(9),
        what: DRUMS,
    };
    assert!(session.apply(col, &end).is_err());
    assert_eq!(in_the_way(&after(&session, bea, end), bea, HIT, Strength::Soft), None);
}

#[test]
fn a_claim_is_refused_to_a_guest_and_past_the_most() {
    let (session, [ann, ..]) = three(Role::Member);
    let guest = author(4, 40);
    let session = after(&session, guest, join("Dee", Role::Guest));
    assert!(matches!(
        session.apply(guest, &claim(HIT, Strength::Soft, 1.0)),
        Err(SessionError::NotAllowed { .. })
    ));
    let item = |n: usize| Target::Item { item: ItemId(n as u64) };
    let full = (0..MOST_CLAIMS).fold(session, |session, n| after(&session, ann, claim(item(n), Strength::Soft, 1.0)));
    assert_eq!(
        full.apply(ann, &claim(item(MOST_CLAIMS), Strength::Soft, 1.0)),
        Err(SessionError::TooManyClaims)
    );
    after(&full, ann, claim(item(0), Strength::Hard, 2.0));
    assert!(matches!(
        full.apply(ann, &ReleaseClaim { what: DRUMS }),
        Err(SessionError::NotClaimed { .. })
    ));
}
