//! Two people in one song, and what one's work keeps the other from: a held
//! fader, the tempo, a track somebody works on.

use std::{cell::RefCell, rc::Rc};

use actions::Refusal;
use item::{Item, ItemId};
use mixer::{MixerAction, StripId};
use project::Project;
use session::{
    PersonId, Role, SessionAction, SessionError,
    claims::{Strength, Target},
};
use tempo_map::TempoAction;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, engine, run};
use crate::studio::Studio;

const DRUMS: TrackId = TrackId(1);
const HIT: ItemId = ItemId(10);

fn room(lose_one_in: u64) -> Room {
    let engine = engine();
    let song = project::ProjectState::from_parts(
        [Track::new(DRUMS, "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(HIT, DRUMS, "audio", 1.0, 2.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, lose_one_in)
}

type Someone = Rc<RefCell<Studio>>;

/// Everyone's presence goes out, and in.
fn say(room: &mut Room, people: &[&Someone]) {
    room.now_ms += 200.0;
    for who in people {
        who.borrow_mut().send_presence(room.now_ms);
    }
    room.pump();
}

fn at(room: &Room, who: &Someone, action: impl Into<actions::Action>) -> Result<(), Refusal> {
    let by = who.borrow().who().author;
    let request = actions::Request { by, action: action.into() };
    who.borrow_mut().execute(request, room.now_ms).map(drop)
}

fn level(gain: f64) -> MixerAction {
    MixerAction::SetVolume { id: DRUMS.into(), gain }
}

fn hand(gain: f64) -> Vec<automation_writing::UnderWay> {
    vec![automation_writing::UnderWay {
        address: parameters::Address::new(parameters::Holder::Track(DRUMS.0), parameters::strip::VOLUME),
        pass: None,
        held: Some(gain),
        values: Vec::new(),
    }]
}

#[test]
fn a_held_fader_refuses_another_hand_and_frees_on_release() {
    let mut room = room(0);
    let (ann, bea) = (room.join(1, "Ann"), room.join(2, "Bea"));
    room.pump();
    ann.borrow_mut().hold_mixer(hand(0.7));
    say(&mut room, &[&ann, &bea]);
    let refused = run(&bea, level(0.2)).expect_err("Ann holds it");
    assert_eq!(refused, SessionError::Held { by: PersonId(1) }.into());
    assert_eq!(bea.borrow().in_words(&refused), "Ann is holding this control.");
    // Hers to move, and any other of its controls anyone's.
    run(&ann, level(0.7)).expect("her own");
    run(
        &bea,
        MixerAction::SetPan {
            id: StripId::Track(DRUMS),
            pan: 0.5,
        },
    )
    .expect("the pan");
    ann.borrow_mut().hold_mixer(Vec::new());
    say(&mut room, &[&ann, &bea]);
    run(&bea, level(0.2)).expect("let go");
    room.pump();
    assert_eq!(ann.borrow().state(), bea.borrow().state());
}

#[test]
fn the_tempo_is_one_editor_at_a_time() {
    let mut room = room(0);
    let (ann, bea) = (room.join(1, "Ann"), room.join(2, "Bea"));
    room.pump();
    let tempo = |bpm| TempoAction::SetSongTempo { bpm };
    at(&room, &ann, tempo(100.0)).expect("nobody's");
    say(&mut room, &[&ann, &bea]);
    let refused = at(&room, &bea, tempo(140.0)).expect_err("Ann is at it");
    assert_eq!(
        bea.borrow().in_words(&refused),
        "Ann is changing the tempo. Try again when they're done."
    );
    let here = session_people::here(&bea.borrow().session(), PersonId(2));
    assert!(
        here.others
            .iter()
            .any(|other| other.name == "Ann" && other.claim.is_some_and(|claim| claim.may_end))
    );
    // Everything else goes on, and her next change is hers.
    run(&bea, level(0.2)).expect("a fader");
    at(&room, &ann, tempo(101.0)).expect("hers");
    // Done with it a few seconds after the last.
    room.now_ms += 4_000.0;
    say(&mut room, &[&ann, &bea]);
    at(&room, &bea, tempo(140.0)).expect("anyone's again");
}

#[test]
fn a_track_is_not_taken_out_while_somebody_works_inside_it() {
    let mut room = room(0);
    let (ann, bea) = (room.join(1, "Ann"), room.join(2, "Bea"));
    room.pump();
    let take_out = TrackAction::RemoveTrack { id: DRUMS };
    ann.borrow_mut().show_open(vec![session::Open::Clip { item: HIT, clip: 1 }]);
    say(&mut room, &[&ann, &bea]);
    let refused = run(&bea, take_out.clone()).expect_err("Ann works on its item");
    assert_eq!(
        bea.borrow().in_words(&refused),
        "Ann is working on an item. Try again when they're done."
    );
    run(&bea, TrackAction::RemoveTrack { id: TrackId(2) }).expect("another track");
    ann.borrow_mut().show_open(Vec::new());
    ann.borrow_mut().hold_mixer(hand(0.5));
    say(&mut room, &[&ann, &bea]);
    run(&bea, take_out.clone()).expect_err("her hand is on its fader");
    ann.borrow_mut().hold_mixer(Vec::new());
    say(&mut room, &[&ann, &bea]);
    run(&bea, take_out).expect("nobody is in it");
}

#[test]
fn a_leader_ends_a_claim_and_the_other_hears_of_it() {
    let mut room = room(0);
    let (ann, bea) = (room.join_as(1, "Ann", Role::Leader), room.join(2, "Bea"));
    room.pump();
    let drums = Target::Track { track: DRUMS };
    let claim = SessionAction::Claim {
        what: drums,
        strength: Strength::Hard,
        at_ms: 1.0,
    };
    run(&bea, claim).expect("nobody's");
    room.pump();
    // It's there with her next heartbeat too.
    room.heartbeat();
    run(&ann, level(0.2)).expect_err("Bea's for now");
    let end = SessionAction::BreakClaim {
        person: PersonId(2),
        what: drums,
    };
    run(&ann, end).expect("the leader may");
    run(&ann, level(0.2)).expect("ended");
    room.pump();
    say(&mut room, &[&ann, &bea]);
    assert!(bea.borrow().presence().claims.is_empty(), "she claims it no more");
}

#[test]
fn alone_every_claim_is_ones_own_and_one_who_goes_quiet_holds_nothing() {
    let mut room = room(0);
    let (ann, bea) = (room.join(1, "Ann"), room.join(2, "Bea"));
    at(&room, &ann, TempoAction::SetSongTempo { bpm: 100.0 }).expect("alone");
    room.pump();
    say(&mut room, &[&ann, &bea]);
    at(&room, &bea, TempoAction::SetSongTempo { bpm: 90.0 }).expect_err("Ann is at it");
    // Ann's line goes: her copy says nothing for longer than the timeout.
    for _ in 0..4 {
        room.now_ms += 2_000.0;
        bea.borrow_mut().heartbeat(room.now_ms);
    }
    at(&room, &bea, TempoAction::SetSongTempo { bpm: 90.0 }).expect("nobody is there to wait for");
}
