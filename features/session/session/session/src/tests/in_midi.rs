//! What's done in a MIDI item, said to the others.

extern crate std;
use std::{string::ToString, vec};

use super::{CARTER, CODY, after, room};
use crate::{
    Presence, SessionAction, SessionError,
    in_midi::{Draft, InMidi, Looks},
    pace::{Pace, moves_every_ms},
};

fn drawing(length: i64) -> Presence {
    Presence {
        in_midi: Some(InMidi {
            item: item::ItemId(10),
            tool: "Draw".to_string(),
            pitch: Some(60),
            looks: Some(Looks {
                from: 0.0,
                to: 3840.0,
                top: 72.0,
                rows: 24.0,
            }),
            drafts: vec![Draft {
                start: 0,
                length,
                pitch: 60,
            }],
        }),
        ..Presence::default()
    }
}

/// A note being drawn goes with the pointer, not with what stands.
#[test]
fn a_note_being_drawn_is_said_at_the_pointers_pace() {
    let mut pace = Pace::default();
    pace.next(&drawing(1), 2, 0.0).expect("the first");
    assert_eq!(pace.next(&drawing(2), 2, 1.0), None, "not at once again");
    let said = pace.next(&drawing(3), 2, moves_every_ms(2)).expect("its turn");
    assert_eq!(said, drawing(3));
}

/// A peer that doesn't know of it is told nothing of it while there's none.
#[test]
fn nothing_is_said_of_a_midi_editor_that_is_not_open() {
    let said = serde_json::to_string(&Presence::default()).expect("JSON");
    assert!(!said.contains("in_midi"), "{said}");
    let read: Presence = serde_json::from_str(&serde_json::to_string(&drawing(5)).expect("JSON")).expect("read");
    assert_eq!(read, drawing(5));
}

#[test]
fn who_follows_is_told_what_their_midi_editor_shows() {
    let set = SessionAction::SetPresence {
        presence: drawing(1),
        at_ms: 1.0,
    };
    let session = after(&room(), CODY, set);
    let midi = session.in_midi(CODY.person).expect("in the item");
    assert_eq!(midi.item, item::ItemId(10));
    assert_eq!(session.in_midi(CARTER.person), None);
}

#[test]
fn a_roll_showing_nothing_is_refused() {
    let mut presence = drawing(1);
    if let Some(looks) = presence.in_midi.as_mut().and_then(|midi| midi.looks.as_mut()) {
        looks.to = looks.from;
    }
    let refused = room().apply(CODY, &SessionAction::SetPresence { presence, at_ms: 1.0 });
    assert_eq!(refused, Err(SessionError::EmptyRange { start: 0.0, end: 0.0 }));
}
