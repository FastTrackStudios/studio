//! Old Studio's lock ("don't sync"), ported: `6985ad98f
//! crates/studio-core/session/session-sync/src/hold.rs` (3 tests).
//!
//! What changed in the meaning:
//!
//! - Old `Hold` counted *songs* (by index) with something held; the new
//!   [`Hold`] holds the *updates* themselves, each way, in order, and hands
//!   them back on unlock. "Song 0 held twice" is now "two updates held".
//! - Old `set_locked(locked)` was a switch that took any value: locking a
//!   locked hold, or unlocking a live one, handed back nothing and was not
//!   an error. The new rule refuses both ([`SyncError::AlreadyLocked`],
//!   [`SyncError::NotLocked`]), the contract's decision; those lines are
//!   ported as the refusals, with the old expectation quoted.
//! - Old `Hold::new(true)` started a device locked (it remembered the
//!   switch in the file `live-sync-locked`). The new hold starts live and
//!   is locked by its action; a lock remembered across runs isn't kept by
//!   anything in the rewrite, so the third test locks first.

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

use crate::{Held, Hold, SyncAction, SyncError, Update};

fn update(n: u8) -> Update {
    Update(vec![n])
}

#[test]
fn live_applies_both_ways_and_holds_nothing() {
    let mut hold = Hold::default();
    assert_eq!(hold.made(update(0)), Some(update(0)), "an edit here goes out");
    assert_eq!(hold.arrived(update(1)), Some(update(1)), "an edit from them is taken in");
    assert_eq!(hold.waiting(), (0, 0));
    // Old: `assert!(hold.set_locked(false).is_empty())`, unlocking a live
    // hold handed back nothing. Now it's refused, and still hands nothing.
    assert_eq!(hold.apply(&SyncAction::Unlock), Err(SyncError::NotLocked));
}

#[test]
fn locked_holds_both_ways_and_unlocking_hands_them_back_once() {
    let (mut hold, held) = Hold::default().apply(&SyncAction::Lock).expect("locks");
    assert_eq!(held, Held::default(), "locking merges nothing");
    assert_eq!(hold.made(update(0)), None, "an edit here is kept here");
    assert_eq!(hold.arrived(update(10)), None, "the others' edit to the same song waits");
    assert_eq!(hold.arrived(update(12)), None);
    assert_eq!(hold.made(update(1)), None);
    // Old: `held() == 2` songs, `held_remote() == 2`. Now by update.
    assert_eq!(hold.waiting(), (2, 2));

    let (mut hold, held) = hold.apply(&SyncAction::Unlock).expect("unlocks");
    assert_eq!(
        held,
        Held {
            outgoing: vec![update(0), update(1)],
            incoming: vec![update(10), update(12)],
        }
    );
    assert_eq!(hold.waiting(), (0, 0));
    // Old: `assert!(hold.set_locked(false).is_empty(), "handed back once")`.
    assert_eq!(hold.apply(&SyncAction::Unlock), Err(SyncError::NotLocked), "handed back once");
    assert_eq!(
        (hold.made(update(2)), hold.arrived(update(3))),
        (Some(update(2)), Some(update(3))),
        "live again"
    );
}

#[test]
fn a_device_that_starts_locked_holds_from_the_first_change() {
    let (mut hold, _) = Hold::default().apply(&SyncAction::Lock).expect("locks");
    assert!(hold.locked);
    assert_eq!(hold.arrived(update(3)), None);
    // Old: `assert!(hold.set_locked(true).is_empty(), "locking again keeps
    // the hold")`. Now locking again is refused, and the hold is kept.
    assert_eq!(hold.apply(&SyncAction::Lock), Err(SyncError::AlreadyLocked));
    assert_eq!(hold.waiting(), (0, 1));
    let (_, held) = hold.apply(&SyncAction::Unlock).expect("unlocks");
    assert_eq!(held.incoming, [update(3)]);
    assert!(held.outgoing.is_empty());
}
