//! Old `trigger_from_mics/tests.rs` (`6985ad98f`), expectations unchanged.
//! A take marker's hit is an [`Event`] here: `from_trigger`/`from_mic` are
//! its [`Heard`], `bleed` its flag.

use editing::{ClassLabel, Event, EventId, Flag, Heard, Origin};
use track::TrackId;

use super::{CLICK_PEAK, CLICK_SECS, Placed, click_velocity, clicks, dead_key_events, fresh, made_name, merged, sure_events, uncovered};

fn hit(class: &str, at: f64, key: bool, signal: bool, confidence: f64, bleed: bool) -> Event {
    let mut e = Event::new(EventId::new(format!("{class}@{at}")), ClassLabel::new(class), at);
    e.heard = match (key, signal) {
        (true, true) => Heard::Both,
        (true, false) => Heard::Key,
        (false, true) => Heard::Signal,
        (false, false) => Heard::Unknown,
    };
    e.confidence = confidence;
    if bleed {
        e.flags.insert(Flag::Bleed);
    }
    e
}

#[test]
fn a_trigger_that_heard_none_of_its_drum_is_made_from_the_sure_mic_hits() {
    let markers = vec![
        hit("Tom 1", 6.99, false, true, 0.7, false),
        hit("Tom 1", 4.77, false, true, 0.68, false),
        // Doubted, or another drum's bleed: no click.
        hit("Tom 1", 4.56, false, true, 0.53, true),
        hit("Tom 1", 5.0, false, true, 0.3, false),
        // Another drum's hits are not this trigger's.
        hit("Tom 2", 6.99, true, true, 0.95, false),
    ];
    assert_eq!(dead_key_events(&markers, "Tom 1"), Some(vec![4.77, 6.99]));
}

#[test]
fn a_trigger_that_heard_its_drum_once_is_left_alone() {
    let markers = vec![
        hit("Tom 1", 4.77, false, true, 0.9, false),
        hit("Tom 1", 12.9, true, true, 0.95, false),
    ];
    assert_eq!(dead_key_events(&markers, "Tom 1"), None);
    // And nothing heard at all is nothing to make.
    assert_eq!(dead_key_events(&[], "Tom 1"), None);
}

/// The old test asserted a WAV: a ~1 ms click starting at each hit (sample
/// 24 000 and 48 000 at 48 kHz, for 0.5 s and 1.0 s), silence between, no
/// sample over the peak and one reaching it. A made key is MIDI now: the
/// same clicks as notes — at the same times, a millisecond long, at the
/// peak's velocity and none over it.
#[test]
fn each_hit_is_a_short_click_where_it_was_and_silence_between() {
    let rate = 48_000.0;
    let out = clicks(&[0.5, 1.0], TrackId(3), 41);
    let starts: Vec<f64> = out.iter().map(|n| (n.at * rate).round()).collect();
    assert_eq!(starts, [24_000.0, 48_000.0]);
    assert!(out.iter().all(|n| (n.length * rate).round() <= 48.0), "about 1 ms each");
    assert!((out[0].length - CLICK_SECS).abs() < 1e-12);
    let peak = (f64::from(CLICK_PEAK) * 127.0).round() as u8;
    assert!(out.iter().all(|n| n.velocity <= peak));
    assert!(
        out.iter().any(|n| f64::from(n.velocity) > f64::from(peak) * 0.95),
        "a click reaches its peak"
    );
    assert_eq!(click_velocity(), peak);
    assert!(out.iter().all(|n| n.pitch == 41 && n.track == TrackId(3)));
}

#[test]
fn the_made_trigger_is_named_for_the_one_it_stands_for() {
    assert_eq!(
        made_name("78-T1 Trig-260907_1321-01.wav"),
        "78-T1 Trig-260907_1321-01 (from mics).wav"
    );
    // Wherever the recording is, the made one is named for its file alone:
    // it is written into the song's own Media folder.
    assert_eq!(made_name("/elsewhere/Set In Stone/Media/46-Trig.wav"), "46-Trig (from mics).wav");
}

/// The comp plays a take with no trigger (its toms recorded in another
/// session) from 72.3 s for 18.7 s, in slices on the EDIT lane (35), and
/// its whole take on the COMP lane (0): those, and only those, have no
/// trigger item. A slice the trigger covers but for a seam's hair has one.
#[test]
fn the_mic_items_with_no_trigger_item_on_their_lane_are_found() {
    let edit = Some(35);
    let comp = Some(0);
    let mic: Vec<Placed> = vec![
        (edit, 60.0, 72.3),  // a take with its trigger
        (edit, 72.3, 80.0),  // the take with none…
        (edit, 80.0, 91.0),  // …in two slices
        (comp, 72.3, 91.0),  // and on the comp lane
        (edit, 91.0, 100.0), // a trigger again
    ];
    let trig: Vec<Placed> = vec![
        (edit, 60.0, 72.3),
        // On another lane: not the EDIT lane's trigger.
        (Some(7), 72.3, 91.0),
        (edit, 91.002, 100.0),
    ];
    assert_eq!(uncovered(&mic, &trig), [1, 2, 3]);
    assert_eq!(merged(&[(72.3, 80.0), (80.0, 91.0)]), [(72.3, 91.0)]);
    assert_eq!(
        merged(&[(1.0, 2.0), (5.0, 5.85)]),
        [(1.0, 2.0), (5.0, 5.85)],
        "stretches apart stay apart"
    );
}

/// A take with no trigger clicks at its mic's sure hits and at every hit
/// a hand placed or checked; not at bleed, doubted hits or other drums'.
#[test]
fn a_take_with_no_trigger_clicks_at_its_sure_and_hand_placed_hits() {
    let mut placed = hit("Tom 3", 9.0, false, false, 1.0, false);
    placed.origin = Origin::Manual;
    let markers = vec![
        hit("Tom 3", 8.0, false, true, 0.8, false),
        hit("Tom 3", 7.0, false, true, 0.6, true),
        hit("Tom 3", 6.0, false, true, 0.2, false),
        hit("Tom 2", 5.0, false, true, 0.9, false),
        placed,
    ];
    assert_eq!(sure_events(&markers, "Tom 3"), [8.0, 9.0]);
}

/// A made trigger never writes over one already there: an older version
/// of the song, gone back to through its history, plays the one it was
/// made with.
#[test]
fn a_made_trigger_never_writes_over_one_there() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let name = "52-T3-260906_1705 (from mics).wav";
    assert_eq!(fresh(dir.path(), name), dir.path().join(name));
    std::fs::write(dir.path().join(name), b"older").expect("written");
    let next = fresh(dir.path(), name);
    assert_eq!(next, dir.path().join("52-T3-260906_1705 (from mics) 2.wav"));
    std::fs::write(&next, b"old").expect("written");
    assert_eq!(fresh(dir.path(), name), dir.path().join("52-T3-260906_1705 (from mics) 3.wav"));
}

/// Two click tracks, no drum word: the `Click` key track heard nothing on
/// one take, so its key is made from the signal track's sure events.
#[test]
fn a_click_class_with_a_dead_key_gets_its_key_from_the_signal_track() {
    let events = vec![
        hit("Click", 1.0, false, true, 0.9, false),
        hit("Click", 2.0, false, true, 0.9, false),
        hit("Click", 1.5, false, true, 0.1, false),
        hit("Other Click", 1.7, true, true, 0.9, false),
    ];
    let at = dead_key_events(&events, "Click").expect("a dead key");
    assert_eq!(at, [1.0, 2.0]);
    let notes = clicks(&at, TrackId(8), 60);
    assert_eq!(notes.iter().map(|n| n.at).collect::<Vec<_>>(), [1.0, 2.0]);
    assert_eq!(dead_key_events(&events, "Other Click"), None, "its key works");
}
