//! The transport contract's promises, as tests any [`Transport`] can run.
//!
//! A transport is checked through a [`Rig`]: the transport, and a way to let
//! its clock run. That's where an implementation hides how it works: the
//! fake moves a number, the real-time pair runs blocks by hand and waits
//! until the state its processor set has reached subscribers. Nothing
//! sleeps, and no promise knows which it was given.
//!
//! An implementation runs them all with one line in a test file:
//!
//! ```ignore
//! transport_conformance::suite!(Engine::new); // Engine::new(TransportState) -> impl Rig
//! ```

use std::time::{Duration, Instant};

use futures_util::{FutureExt, Stream, StreamExt};
use time::{SampleRate, Samples};
use transport::{Transport, TransportAction::*, TransportError, TransportState};

/// One transport under test, and a way to let its clock run.
pub trait Rig {
    type Transport: Transport;

    /// The transport under test.
    fn transport(&self) -> &Self::Transport;

    /// Let at least `frames` of the transport's clock pass, and return once
    /// everything it has accepted has taken effect and `state()` says so.
    /// `advance(0)` only does the second part. It never sleeps.
    fn advance(&mut self, frames: u64);
}

const RATE: SampleRate = SampleRate::constant(48_000);
const SECOND: u64 = 48_000;

/// Where every promise starts: stopped at the start, 120 bpm.
pub const START: TransportState = TransportState::new(RATE, 120.0);

fn next_ready(states: &mut (impl Stream<Item = TransportState> + Unpin)) -> Option<TransportState> {
    states
        .next()
        .now_or_never()
        .map(|state| state.expect("a subscription lasts as long as the transport"))
}

/// The latest state a subscriber has been told of, waiting until it has
/// been told of at least one. A state another thread has just published
/// can be readable a moment before subscribers are woken for it, so a
/// single look can miss it. Gives up after two seconds; never sleeps.
fn latest_arrived(states: &mut (impl Stream<Item = TransportState> + Unpin)) -> Option<TransportState> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let first = loop {
        if let Some(state) = next_ready(states) {
            break state;
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::yield_now();
    };
    Some(std::iter::from_fn(|| next_ready(states)).last().unwrap_or(first))
}

/// Every action does what [`TransportState::apply`] says on the transport's
/// clock, and is refused when it says.
pub fn every_action_does_what_the_rule_says<R: Rig>(new: impl Fn(TransportState) -> R) {
    let mut rig = new(START);
    let script = [
        Play,
        Play,
        SetTempo { bpm: 240.0 },
        SetTempo { bpm: 5.0 },
        Seek { seconds: 8.0 },
        Seek { seconds: -1.0 },
        SetLooping { on: true },
        SetLoopRange { start: 1.0, end: 1.001 },
        SetLoopRange { start: 1.0, end: 3.0 },
        SetLooping { on: true },
        SetMetronome { on: false },
        SetMeter {
            numerator: 7,
            denominator: 8,
        },
        SetMeter {
            numerator: 7,
            denominator: 7,
        },
        Stop,
        Stop,
        Seek { seconds: 2.0 },
        Play,
    ];
    for action in script {
        let transport = rig.transport();
        let expected = transport.state().apply(action, transport.now());
        assert_eq!(transport.execute(action), expected.map(|_| ()), "{action:?}");
        rig.advance(0);
        if let Ok(after) = expected {
            assert_eq!(rig.transport().state(), after, "the state after {action:?}");
        }
        rig.advance(SECOND / 10);
    }
}

/// Each action is checked against the ones accepted before it, even before
/// any of them has taken effect: two Plays in a row can't both be accepted.
pub fn each_action_is_checked_against_the_ones_before<R: Rig>(new: impl Fn(TransportState) -> R) {
    let mut rig = new(START);
    let transport = rig.transport();
    assert_eq!(transport.execute(Play), Ok(()));
    assert_eq!(transport.execute(Play), Err(TransportError::AlreadyPlaying));
    assert_eq!(transport.execute(Stop), Ok(()), "a Stop right behind a Play");
    rig.advance(0);
    assert!(!rig.transport().state().playing, "play, then stop: both happened");
}

/// What was sent is readable before any block runs: each action counts
/// at once in `sent`, as `execute` checks the next against it.
pub fn what_was_sent_is_readable_before_any_block_runs<R: Rig>(new: impl Fn(TransportState) -> R) {
    let rig = new(START);
    assert_eq!(rig.transport().sent(), START);
    rig.transport()
        .execute(SetMetronome { on: !START.metronome })
        .expect("the metronome switches");
    rig.transport().execute(Play).expect("a stopped transport plays");
    let sent = rig.transport().sent();
    assert_eq!(sent.metronome, !START.metronome, "no block ran, and the switch is there");
    assert!(sent.playing, "and so is the play");
}

/// The clock moves the position, not the state: the state changes only
/// when something happens, and the playhead moves a sample a frame.
pub fn time_moves_the_position_not_the_state<R: Rig>(new: impl Fn(TransportState) -> R) {
    let mut rig = new(START);
    rig.transport().execute(Play).expect("a stopped transport plays");
    rig.advance(0);
    let (state, then) = (rig.transport().state(), rig.transport().now());

    rig.advance(SECOND);

    let now = rig.transport().now();
    assert!(now >= then + SECOND, "the clock moved at least a second: from {then} to {now}");
    assert_eq!(rig.transport().state(), state, "time alone doesn't change the state");
    let moved = state.position_at(now).0 - state.position_at(then).0;
    assert_eq!(
        moved,
        i64::try_from(now - then).expect("a test runs for seconds"),
        "a sample a frame"
    );
}

/// Looping brings the playhead back to the loop's start on the frame it
/// reaches the end, without changing the state.
pub fn a_loop_brings_the_playhead_back<R: Rig>(new: impl Fn(TransportState) -> R) {
    let mut rig = new(START);
    for action in [SetLoopRange { start: 0.0, end: 0.5 }, SetLooping { on: true }, Play] {
        rig.transport().execute(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    rig.advance(0);
    let state = rig.transport().state();

    rig.advance(SECOND);

    let now = rig.transport().now();
    assert_eq!(rig.transport().state(), state, "going round isn't a change of state");
    let ran = i64::try_from(now - state.anchor_clock).expect("a test runs for seconds");
    assert_eq!(
        state.position_at(now),
        Samples(ran % (SECOND as i64 / 2)),
        "round a half-second loop"
    );
}

/// A subscriber gets the state at once, then the changes, and always ends
/// on the latest. Nothing arrives while nothing changes.
pub fn subscribers_hear_every_change<R: Rig>(new: impl Fn(TransportState) -> R) {
    let mut rig = new(START);
    let mut states = rig.transport().states();
    assert_eq!(next_ready(&mut states), Some(START), "the state at once, on subscribing");
    assert_eq!(next_ready(&mut states), None, "then nothing until something changes");

    rig.transport().execute(Play).expect("a stopped transport plays");
    rig.advance(0);
    assert_eq!(latest_arrived(&mut states), Some(rig.transport().state()), "the change arrived");
    rig.advance(SECOND);
    assert_eq!(next_ready(&mut states), None, "time passing isn't a change");

    rig.transport().execute(Seek { seconds: 8.0 }).expect("a seek on the timeline");
    rig.transport().execute(Stop).expect("a playing transport stops");
    rig.advance(0);
    let latest = latest_arrived(&mut states).expect("the changes arrived");
    assert_eq!(latest, rig.transport().state(), "subscribers end on the latest");
    assert!(
        !latest.playing && latest.anchor == Samples(8 * SECOND as i64),
        "stopped where it was sought to: {latest:?}"
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn(TransportState) -> impl Rig`. One call per
/// test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The transport contract's promises (`transport-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_action_does_what_the_rule_says() {
                $crate::every_action_does_what_the_rule_says($new);
            }

            #[test]
            fn each_action_is_checked_against_the_ones_before() {
                $crate::each_action_is_checked_against_the_ones_before($new);
            }

            #[test]
            fn what_was_sent_is_readable_before_any_block_runs() {
                $crate::what_was_sent_is_readable_before_any_block_runs($new);
            }

            #[test]
            fn time_moves_the_position_not_the_state() {
                $crate::time_moves_the_position_not_the_state($new);
            }

            #[test]
            fn a_loop_brings_the_playhead_back() {
                $crate::a_loop_brings_the_playhead_back($new);
            }

            #[test]
            fn subscribers_hear_every_change() {
                $crate::subscribers_hear_every_change($new);
            }
        }
    };
}
