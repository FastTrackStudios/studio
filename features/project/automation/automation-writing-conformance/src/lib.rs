//! What every [`automation_writing::Writer`] promises. Each implementation
//! runs these, with `automation_writing_conformance::suite!(<a way to make
//! one>)` in a test.

use automation_writing::{Refused, Touch, Transport, Writer};
use parameters::{Address, Holder};

fn fader(track: u64) -> Address {
    Address::new(Holder::Track(track), "volume")
}

/// Each begin is a touch of its own, listed while it's open and gone once ended.
pub fn a_touch_is_listed_while_it_is_open<W: Writer>(new: impl Fn() -> W) {
    let writer = new();
    let one = writer.begin(fader(1), 0.0).expect("a touch");
    let two = writer.begin(fader(2), 0.0).expect("another parameter");
    assert_ne!(one, two);
    let mut open = writer.writing();
    open.sort();
    assert_eq!(open, [fader(1), fader(2)]);
    writer.end(one, 1.0).expect("its own touch");
    assert_eq!(writer.writing(), [fader(2)]);
}

/// One hand at a time on a parameter: another begin is refused while it's held.
pub fn one_hand_at_a_time<W: Writer>(new: impl Fn() -> W) {
    let writer = new();
    let held = writer.begin(fader(1), 0.0).expect("a touch");
    assert_eq!(writer.begin(fader(1), 0.5), Err(Refused::Held));
    writer.end(held, 1.0).expect("its touch");
    assert!(writer.begin(fader(1), 1.5).is_ok(), "free again");
}

/// A touch nobody began is refused, and so is ending one twice.
pub fn an_unknown_touch_is_refused<W: Writer>(new: impl Fn() -> W) {
    let writer = new();
    assert_eq!(writer.value(Touch(999), 0.5, 0.0), Err(Refused::NoSuchTouch { touch: Touch(999) }));
    let touch = writer.begin(fader(1), 0.0).expect("a touch");
    writer.transport(Transport::Play, 0.0);
    writer.end(touch, 1.0).expect("its touch");
    assert_eq!(writer.end(touch, 2.0), Err(Refused::NoSuchTouch { touch }));
}

/// A controller with no touch sense: its first value begins a touch, and
/// the touch ends once it's been quiet for the timeout (0.5 s by default),
/// not before.
pub fn a_controller_without_touch_ends_after_the_timeout<W: Writer>(new: impl Fn() -> W) {
    let writer = new();
    writer.untouched(fader(1), 0.5, 1.0, 50.0).expect("a first value");
    assert_eq!(writer.writing(), [fader(1)], "touched by its first value");
    writer.untouched(fader(1), 0.4, 1.2, 50.2).expect("one more");
    writer.expire(1.5, 50.5);
    assert_eq!(writer.writing(), [fader(1)], "0.3 s quiet: still touched");
    writer.expire(1.8, 50.8);
    assert!(writer.writing().is_empty(), "0.6 s quiet: let go");
    assert!(writer.begin(fader(1), 2.0).is_ok(), "free for a hand again");
}

/// The timeout is real time: with the song stopped, or gone back to its
/// start, a quiet controller lets go all the same, and no sooner for a jump
/// ahead.
pub fn a_controller_lets_go_wherever_the_playhead_is<W: Writer>(new: impl Fn() -> W) {
    for playhead in [30.0, 0.0] {
        let writer = new();
        writer.untouched(fader(1), 0.5, 30.0, 50.0).expect("a value");
        writer.expire(90.0, 50.1);
        assert_eq!(writer.writing(), [fader(1)], "a jump ahead isn't time");
        writer.expire(playhead, 50.6);
        assert!(writer.writing().is_empty(), "quiet, the playhead at {playhead}");
    }
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Writer`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The writer's promises (`automation-writing-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_touch_is_listed_while_it_is_open() {
                $crate::a_touch_is_listed_while_it_is_open($new);
            }

            #[test]
            fn one_hand_at_a_time() {
                $crate::one_hand_at_a_time($new);
            }

            #[test]
            fn a_controller_without_touch_ends_after_the_timeout() {
                $crate::a_controller_without_touch_ends_after_the_timeout($new);
            }

            #[test]
            fn a_controller_lets_go_wherever_the_playhead_is() {
                $crate::a_controller_lets_go_wherever_the_playhead_is($new);
            }

            #[test]
            fn an_unknown_touch_is_refused() {
                $crate::an_unknown_touch_is_refused($new);
            }
        }
    };
}
