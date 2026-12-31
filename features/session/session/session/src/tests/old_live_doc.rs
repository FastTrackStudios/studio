//! Old Studio's presence, the parts that are one person's values: `6985ad98f
//! crates/studio-core/session/live-doc/src/presence.rs`, two of its eight
//! tests (the throttle, the colours). The encodings
//! are `session-link`'s `tests/old_live_doc.rs`; two people seeing each
//! other and the state throttle's flush are `apps/studio`'s
//! `tests/old_live_doc.rs`.
//!
//! Old `Here`'s two throttles are [`Pace`]. Old `PointerTrail` drew a remote
//! pointer 100 ms behind, between samples stamped by the sender. Here the
//! arrangement's canvas glides each from where it was drawn to where it was
//! last heard, every frame (`arrangement_canvas::Overlay::placed`): no
//! clock to agree on, and half as far behind. Its tests are there.
//!
//! What changed in the meaning of the colours: old `color_for(peer)` hashed
//! the presence id (FNV-1a) to a hue; the new [`Person::hue`] is the
//! person's id modulo 360. Both are stable per person and differ between
//! two people.

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use crate::{Person, PersonId, PersonKind, Pointer, Presence, Role, pace::Pace};

/// Old `Throttle::new(33.0)`: the first goes at once, two more inside its
/// time are held, and once it's its turn the last of them goes, not the
/// second; then there's nothing more to say.
#[test]
fn the_throttle_never_drops_the_last_value() {
    let at = |seconds: f64| Presence {
        pointer: Some(Pointer {
            seconds,
            track: None,
            tool: timeline::Tool::Pointer,
            down: 0.0,
        }),
        ..Presence::default()
    };
    let mut pace = Pace::default();
    assert_eq!(pace.next(&at(1.0), 2, 0.0), Some(at(1.0)));
    assert_eq!(pace.next(&at(2.0), 2, 10.0), None);
    assert_eq!(pace.next(&at(3.0), 2, 20.0), None);
    assert_eq!(pace.next(&at(3.0), 2, 25.0), None, "not yet its turn");
    assert_eq!(pace.next(&at(3.0), 2, 40.0), Some(at(3.0)), "the last one, not the second");
    assert_eq!(pace.next(&at(3.0), 2, 100.0), None);
}

fn person(id: u64) -> Person {
    Person {
        id: PersonId(id),
        name: format!("Person {id}"),
        kind: PersonKind::Human,
        role: Role::Member,
    }
}

#[test]
fn colours_are_stable_per_person() {
    assert_eq!(person(1).hue(), person(1).hue());
    assert_ne!(person(1).hue(), person(2).hue());
}
