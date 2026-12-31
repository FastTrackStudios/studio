//! What every [`SetPlayback`] promises. Each implementation runs these with
//! `set_playback_conformance::suite!(<make one at RATE>, <run it n
//! frames>)` in a test: the fake moves its clock, the engine renders
//! offline.

use set_playback::{Phase, SetAction, SetError, SetPlayback, SetState, SongId};

/// The rate every promise's clock runs at.
pub const RATE: u32 = 48_000;

const A: SongId = SongId(1);
const B: SongId = SongId(2);

/// The next song starts on the very frame the first reaches its point,
/// however the clock is stepped over it.
pub fn it_hands_over_on_the_sample<S: SetPlayback>(new: impl Fn() -> S, run: impl Fn(&S, u64)) {
    for step in [1, 64, 256, 1000] {
        let set = new();
        let start = set.now();
        set.execute(SetAction::PlaySong { song: A, from: 0.0 }).expect("it plays");
        set.execute(SetAction::QueueSong { song: B, at: 1.0 }).expect("it queues");
        assert_eq!(set.state().phase(), Phase::Queued);
        while set.now() < start + 2 * u64::from(RATE) {
            run(&set, step);
        }
        let playing = set.state().playing.expect("the next song plays");
        assert_eq!(playing.song, B);
        assert_eq!(
            playing.since,
            start + u64::from(RATE),
            "stepped by {step}: on the frame A reached 1 s"
        );
        assert_eq!(set.state().queued, None);
    }
}

/// A stop before the moment calls the hand-over off: nothing starts by
/// itself.
pub fn it_calls_off_a_hand_over_on_stop<S: SetPlayback>(new: impl Fn() -> S, run: impl Fn(&S, u64)) {
    let set = new();
    set.execute(SetAction::PlaySong { song: A, from: 0.0 }).unwrap();
    set.execute(SetAction::QueueSong { song: B, at: 1.0 }).unwrap();
    run(&set, u64::from(RATE) * 3 / 4);
    set.execute(SetAction::StopSong).unwrap();
    run(&set, u64::from(RATE));
    assert_eq!(set.state(), SetState::default());
}

/// Each refusal is the rule's, and changes nothing.
pub fn it_refuses_what_the_rule_refuses<S: SetPlayback>(new: impl Fn() -> S, run: impl Fn(&S, u64)) {
    let set = new();
    assert_eq!(set.execute(SetAction::StopSong), Err(SetError::NotPlaying));
    assert_eq!(set.execute(SetAction::QueueSong { song: B, at: 1.0 }), Err(SetError::NotPlaying));
    set.execute(SetAction::PlaySong { song: A, from: 0.0 }).unwrap();
    run(&set, u64::from(RATE) * 2);
    let before = set.state();
    assert_eq!(
        set.execute(SetAction::PlaySong { song: B, from: 0.0 }),
        Err(SetError::AlreadyPlaying)
    );
    assert!(matches!(
        set.execute(SetAction::QueueSong { song: B, at: 1.0 }),
        Err(SetError::PointPassed { .. })
    ));
    assert_eq!(set.execute(SetAction::Unqueue), Err(SetError::NothingQueued));
    assert_eq!(set.state(), before);
}

/// With no set open there's no song to make ready or let go, and what's
/// asked changes nothing that plays.
pub fn it_holds_only_songs_of_the_set<S: SetPlayback>(new: impl Fn() -> S) {
    let set = new();
    assert_eq!(set.prepared().songs, []);
    assert_eq!(set.execute(SetAction::PrepareSong { song: A }), Err(SetError::NotHere { song: A }));
    assert_eq!(set.execute(SetAction::ReleaseSong { song: A }), Err(SetError::NotHere { song: A }));
    set.execute(SetAction::PlaySong { song: A, from: 0.0 }).unwrap();
    set.execute(SetAction::SetMemoryBudget { bytes: Some(1 << 30) }).unwrap();
    assert_eq!(set.prepared().budget, 1 << 30);
    assert_eq!(set.state().phase(), Phase::Playing);
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`.
#[macro_export]
macro_rules! suite {
    ($new:expr, $run:expr) => {
        /// Set playback's promises (`set-playback-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_hands_over_on_the_sample() {
                $crate::it_hands_over_on_the_sample($new, $run);
            }

            #[test]
            fn it_calls_off_a_hand_over_on_stop() {
                $crate::it_calls_off_a_hand_over_on_stop($new, $run);
            }

            #[test]
            fn it_refuses_what_the_rule_refuses() {
                $crate::it_refuses_what_the_rule_refuses($new, $run);
            }

            #[test]
            fn it_holds_only_songs_of_the_set() {
                $crate::it_holds_only_songs_of_the_set($new);
            }
        }
    };
}
