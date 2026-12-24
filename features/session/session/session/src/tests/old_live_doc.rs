//! Old Studio's presence, the parts that are one person's values: `6985ad98f
//! crates/studio-core/session/live-doc/src/presence.rs`, four of its eight
//! tests (the throttle, the two trail tests, the colours). The encodings
//! are `session-link`'s `tests/old_live_doc.rs`; two people seeing each
//! other and the state throttle's flush are `apps/studio`'s
//! `tests/old_live_doc.rs`.
//!
//! **Not built** (parity walk row 78, "presence timing"): nothing in the
//! rewrite throttles presence or smooths a remote pointer. Old `Here` sent
//! a pointer at most 30 a second (`POINTER_INTERVAL_MS` 33) and a state at
//! most every 150 ms (`STATE_INTERVAL_MS`), never dropping the last value;
//! a receiver kept a `PointerTrail` of samples stamped with the sender's
//! clock, re-anchored to its own on arrival, and drew it 100 ms behind
//! (`INTERPOLATION_DELAY_MS`), interpolated. Today `session-host`'s
//! `set_presence` sends every call at once, and `session::Pointer` is one
//! value with no trail. There's no API for any of it, so those tests are
//! `unimplemented!` with the old scenario in their docs, ignored.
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

use crate::{Person, PersonId, PersonKind, Role};

/// Old `Throttle::new(33.0)`: `offer(1, 0)` goes out at once (`Some(1)`);
/// `offer(2, 10)` and `offer(3, 20)` are held (`None`); `flush(25)` is
/// `None` ("not yet its turn"); `flush(40)` is `Some(3)` ("the last one,
/// not the second"); `flush(100)` is `None`. A rate limit that never drops
/// the last value, so a pointer that stops ends where it stopped.
#[test]
#[ignore = "not built: a presence throttle (old `Throttle`: at most one value per interval, the last one held and sent on flush, never dropped)"]
fn the_throttle_never_drops_the_last_value() {
    unimplemented!("a throttle for presence: offer(value, now_ms) and flush(now_ms)");
}

/// Old `PointerTrail`: the sender's clock is 1000 ms behind the receiver's.
/// Samples `time 0, Kick` sent at 0 (arrived 1000) and `time 10, Kick` sent
/// at 100 (arrived 1100). At 1150 the trail draws the sender's 50 (150 −
/// 1000 offset − 100 delay): halfway, `time 5`, on `Kick`, and it is still
/// moving; at 1300 it isn't (the last sample has been drawn); at 5000 it's
/// at `time 10`.
#[test]
#[ignore = "not built: a remote pointer's trail (samples in the sender's clock, re-anchored on arrival, drawn 100 ms behind and interpolated)"]
fn a_trail_is_drawn_behind_and_between_samples() {
    unimplemented!("a pointer trail: push(pointer, sent_ms, local_ms), at(local_ms), moving(local_ms)");
}

/// Old: a trail from `time 0, Kick` (sent and arrived at 0) to `time 0,
/// Snare` (at 100). At 150 the place is on `Snare` (halfway between two
/// tracks is on neither), but placed in a view's pixels (Kick's row at y 0,
/// Snare's at y 100) it's at `(0, 50)`: the pixels glide. A sample in a
/// space the view doesn't show (`mixer`, at 200) makes the pointer gone at
/// 250, not left where it was.
#[test]
#[ignore = "not built: a remote pointer's trail placed in a view's pixels (interpolated across tracks, gone in a space the view doesn't show)"]
fn across_keys_the_place_jumps_but_the_pixels_glide() {
    unimplemented!("a pointer trail: screen_at(local_ms, place) in a view's pixels");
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
