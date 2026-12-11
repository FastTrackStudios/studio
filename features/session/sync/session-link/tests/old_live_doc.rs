//! Old Studio's presence encodings, ported: `6985ad98f
//! crates/studio-core/session/live-doc/src/presence.rs`, its two encoding
//! tests. The other six of that file are `session`'s
//! (`tests/old_live_doc.rs`: the throttle, the trails, the colours) and
//! `apps/studio`'s (`tests/old_live_doc.rs`: two people seeing each other,
//! the state throttle's flush).
//!
//! What changed in the meaning: old presence went on a Loro
//! `EphemeralStore` as three keys per person (`<peer>/state`, `pointer`,
//! `play`), each a `LoroValue` map. Now a person's presence travels as a
//! session frame ([`Frame::Session`]): their author and a `set_presence`
//! action, as JSON. So "survives its encoding" is a frame that decodes to
//! what was encoded.
//!
//! What the new presence doesn't carry, so isn't asserted: the old
//! `PeerState`'s name and colour are the person's (`session::Person`, sent
//! once in `join`), not their presence's; `looking_at` (what view they're
//! in), a text caret (Loro stable cursors) and the app's `extra` values have
//! no field; selections are the arrangement's (`timeline::Presence`:
//! tracks, items, marks, a time selection), not any space's; and a pointer
//! is in the arrangement's units (seconds, a track), not a named space's
//! coordinates (`chart` with `key`, `u`, `v`).

use serde_json::json;
use session::{Author, DeviceId, PersonId, Presence, SessionAction};
use session_link::frame::{Frame, Said};

fn ann() -> Author {
    Author {
        person: PersonId(1),
        device: DeviceId(101),
    }
}

/// A presence with everything set that the new one has.
fn everything() -> Presence {
    serde_json::from_value(json!({
        "timeline": {
            "edit_cursor": 12.5,
            "time_selection": {"start": 1.0, "end": 4.0},
            "loop_range": {"start": 8.0, "end": 16.0},
            "tracks": [3, 4],
            "items": [10],
            "marks": [7],
            "razor": [],
        },
        "pointer": {"seconds": 12.5, "track": 3, "tool": "razor"},
        "playhead": {"playing": true, "seconds": 30.0, "at_ms": 1000.0, "rate": 1.0},
    }))
    .expect("a presence")
}

#[test]
fn a_state_survives_its_encoding() {
    let presence = everything();
    assert!(presence.timeline.time_selection.is_some() && presence.pointer.is_some() && presence.playhead.is_some());
    let frame = Frame::Session(Said {
        by: ann(),
        actions: vec![SessionAction::SetPresence { presence, at_ms: 0.0 }],
    });
    assert_eq!(Frame::decode(&frame.encode()), Some(frame));
}

/// Old: a `Place` in the `chart` space (`key: verse-2, u: 0.25, v: 0.75`)
/// encoded with the sender's clock (42 ms) decodes to both. Now the
/// pointer is in the arrangement's units and the sender's time is the
/// `set_presence`'s `at_ms`.
#[test]
fn a_place_survives_its_encoding_with_the_senders_time() {
    let presence: Presence = serde_json::from_value(json!({
        "pointer": {"seconds": 0.25, "track": 2},
    }))
    .expect("a presence");
    let frame = Frame::Session(Said {
        by: ann(),
        actions: vec![SessionAction::SetPresence { presence, at_ms: 42.0 }],
    });
    let Some(Frame::Session(said)) = Frame::decode(&frame.encode()) else {
        panic!("a session frame")
    };
    let [SessionAction::SetPresence { presence, at_ms }] = said.actions.as_slice() else {
        panic!("one presence")
    };
    assert_eq!(*at_ms, 42.0, "the sender's time");
    let pointer = presence.pointer.expect("the pointer");
    assert_eq!((pointer.seconds, pointer.track.map(|track| track.0)), (0.25, Some(2)));
}
