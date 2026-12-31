//! What moves and what stands each at its own pace, following someone's
//! view, and bringing everyone here.

extern crate std;
use std::{vec, vec::Vec};

use timeline::{Timeline, TimelineAction};

use super::{CARTER, CODY, GUEST, after, join};
use crate::{
    Permission, Pointer, Presence, Role, Session, SessionAction, SessionError,
    follow::{Follower, Looking, Next},
    pace::{Pace, STANDS_EVERY_MS, moves_every_ms},
};

fn doing(pointer: f64, cursor: f64) -> Presence {
    let mut presence = Presence {
        pointer: Some(Pointer {
            seconds: pointer,
            track: None,
            tool: timeline::Tool::Pointer,
            down: 0.0,
        }),
        ..Presence::default()
    };
    presence.timeline.edit_cursor = cursor;
    presence
}

/// How often each is said in a second of changing both at every frame.
fn said_in_a_second(people: usize) -> (usize, usize) {
    let mut pace = Pace::default();
    let mut said: Vec<Presence> = vec![pace.next(&doing(0.0, 0.0), people, 0.0).expect("the first")];
    for frame in 1..=120 {
        let at = f64::from(frame) * 1000.0 / 120.0;
        said.extend(pace.next(&doing(at, at), people, at));
    }
    let count = |of: &dyn Fn(&Presence) -> f64| said.windows(2).filter(|two| of(&two[0]) != of(&two[1])).count();
    (
        count(&|said| said.pointer.expect("a pointer").seconds),
        count(&|said| said.timeline.edit_cursor),
    )
}

#[test]
fn what_moves_and_what_stands_each_keep_their_own_pace() {
    let (moved, stood) = said_in_a_second(2);
    assert!((25..=30).contains(&moved), "{moved} a second");
    assert!((5..=7).contains(&stood), "{stood} a second");
    assert!(said_in_a_second(9).0 <= moved / 2 + 1, "half as often past eight people");
    assert!(said_in_a_second(40).0 <= 5);
    assert!(moves_every_ms(8) < moves_every_ms(9) && moves_every_ms(16) < moves_every_ms(17));
    assert!(moves_every_ms(9) < STANDS_EVERY_MS);
}

#[test]
fn the_playhead_waits_for_no_turn_and_takes_nothing_with_it() {
    let mut pace = Pace::default();
    pace.next(&doing(1.0, 1.0), 40, 0.0);
    let playing = Presence {
        playhead: Some(crate::Playhead {
            playing: true,
            seconds: 4.0,
            at_ms: 1.0,
            rate: 1.0,
        }),
        ..doing(2.0, 2.0)
    };
    let said = pace.next(&playing, 40, 1.0).expect("at once");
    assert_eq!(said.playhead, playing.playhead);
    assert_eq!((said.pointer, &said.timeline), (doing(1.0, 1.0).pointer, &doing(1.0, 1.0).timeline));
    assert_eq!(pace.next(&playing, 40, 1000.0), Some(playing), "the rest in its turn");
}

/// A window `width` wide doing what following says.
struct Window(Timeline, Follower, f64);

impl Window {
    fn follows(&mut self, theirs: Option<Looking>) -> bool {
        let (go, goes_on) = match self.1.next(true, theirs, &self.0.view, self.2) {
            Next::Stay => (Vec::new(), true),
            Next::Go(go) => (go, true),
            Next::LetGo(go) => (go, false),
        };
        self.run(go);
        goes_on
    }

    fn run(&mut self, actions: Vec<TimelineAction>) {
        for action in actions {
            self.0 = self.0.apply(&action).expect("a view");
        }
    }

    fn sees(&self) -> Looking {
        Looking::at(&self.0.view, self.2).expect("laid out")
    }
}

#[test]
fn a_follower_sees_their_view_and_stops_on_their_own_scroll() {
    let theirs = Looking { from: 30.0, to: 50.0 };
    let mut phone = Window(Timeline::default(), Follower::default(), 400.0);
    phone.run(vec![TimelineAction::SetFollow { on: true }]);
    assert!(phone.follows(None), "nothing to look at yet");
    assert!(phone.follows(Some(theirs)));
    assert_eq!(
        (phone.sees(), phone.0.view.follow),
        (theirs, false),
        "the same bars on a small screen"
    );
    let further = Looking { from: 40.0, to: 80.0 };
    assert!(phone.follows(Some(further)));
    assert_eq!(phone.sees(), further);
    // The window made wider keeps to the same bars.
    phone.2 = 800.0;
    assert!(phone.follows(Some(further)));
    assert_eq!(phone.sees(), further);

    phone.run(vec![TimelineAction::ScrollTo { at: 3.0 }]);
    assert!(!phone.follows(Some(theirs)), "their own scroll ends it");
    assert_eq!(
        (phone.0.view.scroll, phone.0.view.follow),
        (3.0, true),
        "and they stay where they went"
    );
}

#[test]
fn letting_go_by_name_gives_the_playhead_back() {
    let mut window = Window(Timeline::default(), Follower::default(), 400.0);
    window.run(vec![TimelineAction::SetFollow { on: true }]);
    window.follows(Some(Looking { from: 1.0, to: 2.0 }));
    let next = window.1.next(false, None, &window.0.view, 400.0);
    assert_eq!(next, Next::Go(vec![TimelineAction::SetFollow { on: true }]));
    assert_eq!(window.1.next(false, None, &window.0.view, 400.0), Next::Stay);
}

#[test]
fn whoever_drives_brings_everyone_here() {
    let mut session = after(&Session::default(), CODY, join("Cody", Role::Leader));
    session = after(&session, CARTER, join("Carter", Role::Member));
    session = after(&session, GUEST, join("Guest", Role::Guest));
    session = after(&session, CODY, SessionAction::Follow { whom: Some(CARTER.person) });
    assert_eq!(
        session.apply(CARTER, &SessionAction::Gather),
        Err(SessionError::NotAllowed {
            person: CARTER.person,
            what: Permission::Transport
        }),
        "there's a leader, and it isn't them"
    );
    session = after(&session, CODY, SessionAction::Gather);
    assert_eq!(session.followers(CODY.person).collect::<Vec<_>>(), [CARTER.person, GUEST.person]);
    assert_eq!(session.follows(CODY.person), None, "nobody goes round in a circle");
    session = after(&session, GUEST, SessionAction::Follow { whom: None });
    assert_eq!(session.follows(GUEST.person), None, "anyone may look elsewhere");
}

#[test]
fn what_someone_has_open_is_said_with_what_stands() {
    let mut pace = Pace::default();
    pace.next(&doing(1.0, 1.0), 2, 0.0);
    let open = Presence {
        open: vec![crate::Open::Effect { block: 7 }],
        ..doing(1.0, 1.0)
    };
    assert_eq!(pace.next(&open, 2, 1.0), None, "not its turn yet");
    assert_eq!(pace.next(&open, 2, STANDS_EVERY_MS), Some(open.clone()));
    assert!(pace.has_said(&open));
}
