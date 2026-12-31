use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Mode, Target};
use automation_writing::{Effect, OnStop, Transport, Writer, Writing};
use curve::{Point, Shape};
use parameters::Address;
use track::TrackId;

use super::{AutomationWriter, Written};

automation_writing_conformance::suite!(|| AutomationWriter::new(Writing::default()));

fn volume() -> Address {
    Target::Volume(TrackId(1)).address()
}

/// Track 1's volume, armed, at unity from 0 to 10 s, in `mode`.
fn writer(mode: Mode, settings: Writing) -> AutomationWriter {
    let writer = AutomationWriter::new(settings);
    let envelope = Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(10.0, 1.0)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    writer.follow(Automation::from_envelopes([envelope]), [(volume(), mode)]);
    writer
}

fn actions(writer: &AutomationWriter) -> Vec<AutomationAction> {
    writer
        .take()
        .into_iter()
        .filter_map(|written| match written {
            Written::Action { action, .. } => Some(action),
            Written::Engine { .. } => None,
        })
        .collect()
}

fn engine(written: &[Written]) -> Vec<Effect> {
    written
        .iter()
        .filter_map(|written| match written {
            Written::Engine { effect, .. } => Some(*effect),
            Written::Action { .. } => None,
        })
        .collect()
}

/// A hand riding the fader down from 1 to 0.5 between 2 and 3 s, twenty values.
fn ride(writer: &AutomationWriter) -> automation_writing::Touch {
    let touch = writer.begin(volume(), 2.0).unwrap();
    for n in 0..=20 {
        let at = 2.0 + f64::from(n) * 0.05;
        writer.value(touch, 1.0 - 0.5 * f64::from(n) / 20.0, at).unwrap();
    }
    touch
}

#[test]
fn touch_writes_only_while_held_and_glides_back_in_return() {
    let writer = writer(
        Mode::Touch,
        Writing {
            return_seconds: 0.25,
            ..Writing::default()
        },
    );
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    let written = actions(&writer);
    assert_eq!(written.len(), 1, "one pass, one action: one undo step");
    let AutomationAction::WritePoints { id, points } = &written[0] else {
        panic!("{written:?}")
    };
    assert_eq!(*id, EnvelopeId(1));
    assert_eq!(
        points.first().map(|p| (p.at, p.value)),
        Some((2.0, 1.0)),
        "from the envelope's value where it began"
    );
    assert_eq!(
        points.last().map(|p| (p.at, p.value)),
        Some((3.25, 1.0)),
        "back to the envelope over the return"
    );
    // Thinned in dB: fewer points than the 21 values, and the written curve
    // within 0.1 dB of every value the hand played.
    assert!(points.len() < 21, "thinned: {points:?}");
    for n in 0..=20 {
        let at = 2.0 + f64::from(n) * 0.05;
        let played = 1.0 - 0.5 * f64::from(n) / 20.0;
        let heard = curve::value_at(points, at + 1e-12).unwrap();
        let off_db = 20.0 * (heard / played).log10();
        assert!(off_db.abs() <= 0.1 + 1e-9, "at {at}: {off_db} dB off");
    }
}

/// A slow ride is even in dB in the hand, and the curve between two points
/// is even in amplitude: it's written with the points it takes for the two
/// to be the same, not as one line that bows up over a decibel.
#[test]
fn a_long_slow_ride_is_heard_as_it_was_played() {
    let writer = writer(Mode::Touch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = writer.begin(volume(), 1.0).unwrap();
    let ridden = |n: u32| (1.0 + f64::from(n) * 0.01, 10f64.powf(-12.0 * f64::from(n) / 600.0 / 20.0));
    for (at, value) in (0..=600).map(ridden) {
        writer.value(touch, value, at).unwrap();
    }
    writer.end(touch, 7.0).unwrap();
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert!(points.len() < 20, "a slow ride takes few points: {}", points.len());
    for (at, value) in (0..=600).map(ridden) {
        let off_db = 20.0 * (curve::value_at(points, at + 1e-12).unwrap() / value).log10();
        assert!(off_db.abs() <= 0.1 + 1e-9, "at {at}: {off_db} dB off");
    }
}

#[test]
fn latch_holds_the_last_value_until_stop() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    assert!(actions(&writer).is_empty(), "still writing after release");
    writer.transport(Transport::Stop, 6.0);
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert!(
        points.iter().any(|p| p.at == 6.0 && (p.value - 0.5).abs() < 1e-12),
        "the last value held to stop: {points:?}"
    );
    assert_eq!(points.last().map(|p| (p.at, p.value)), Some((6.0, 1.0)), "then the envelope again");
}

#[test]
fn latch_at_stop_can_write_on_to_the_next_point() {
    let writer = writer(
        Mode::Latch,
        Writing {
            write_on_stop: OnStop::ToNextPoint,
            ..Writing::default()
        },
    );
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    writer.transport(Transport::Stop, 6.0);
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert!(
        points.iter().any(|p| p.at == 10.0 && (p.value - 0.5).abs() < 1e-12),
        "on to 10 s: {points:?}"
    );
}

#[test]
fn an_unarmed_envelope_is_never_written_and_read_writes_nothing() {
    let read = writer(Mode::Read, Writing::default());
    read.transport(Transport::Play, 0.0);
    let touch = ride(&read);
    read.end(touch, 3.0).unwrap();
    let written = read.take();
    assert!(written.iter().all(|w| matches!(w, Written::Engine { .. })), "only heard");
    assert!(engine(&written).contains(&Effect::Release), "and let go");
    let unarmed = AutomationWriter::new(Writing::default());
    unarmed.follow(
        Automation::from_envelopes([Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))]),
        [(volume(), Mode::Touch)],
    );
    unarmed.transport(Transport::Play, 0.0);
    let touch = ride(&unarmed);
    unarmed.end(touch, 3.0).unwrap();
    assert!(actions(&unarmed).is_empty());
}

#[test]
fn latch_preview_writes_nothing_until_punch() {
    let writer = writer(Mode::LatchPreview, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    assert!(actions(&writer).is_empty());
    assert_eq!(writer.previews(), [volume()]);
    writer.punch(volume(), 4.0).unwrap();
    assert!(writer.previews().is_empty());
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert_eq!(
        points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
        [(4.0, 1.0), (4.0, 0.5), (10.0, 0.5), (10.0, 1.0)]
    );
}

#[test]
fn write_overwrites_from_play_to_stop() {
    let writer = writer(Mode::Write, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    writer.transport(Transport::Stop, 5.0);
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert!(
        points.iter().any(|p| p.at == 5.0 && (p.value - 0.5).abs() < 1e-12),
        "held on to stop: {points:?}"
    );
}

#[test]
fn a_pass_across_a_loop_wrap_is_two_passes_and_latch_keeps_writing() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    writer.transport(Transport::Wrap, 4.0);
    assert_eq!(actions(&writer).len(), 1, "the wrap ends the first pass");
    writer.transport(Transport::Stop, 1.0);
    assert_eq!(actions(&writer).len(), 1, "and latch wrote on after it");
}

#[test]
fn a_mode_override_ends_a_pass() {
    let writer = writer(Mode::Touch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let _touch = ride(&writer);
    writer.set_override(Some(Mode::Read));
    assert_eq!(actions(&writer).len(), 1, "the pass so far is written");
}

/// A writer over `points`, playing, ridden at 0.25 from 10 to 20 s in touch
/// (the hand sending nothing between), and the envelope after it.
fn ridden(points: Vec<Point>) -> (Envelope, Envelope) {
    let writer = AutomationWriter::new(Writing {
        return_seconds: 0.25,
        ..Writing::default()
    });
    let before = Envelope {
        points,
        armed: true,
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    let automation = Automation::from_envelopes([before]);
    let before = automation.get(EnvelopeId(1)).unwrap().clone();
    writer.follow(automation.clone(), [(volume(), Mode::Touch)]);
    writer.transport(Transport::Play, 0.0);
    let touch = writer.begin(volume(), 10.0).unwrap();
    writer.value(touch, 0.25, 10.0).unwrap();
    writer.end(touch, 20.0).unwrap();
    let after = actions(&writer)
        .iter()
        .fold(automation, |automation, action| automation.apply(action).unwrap());
    (before, after.get(EnvelopeId(1)).unwrap().clone())
}

#[test]
fn a_ride_leaves_the_automation_either_side_of_it_as_it_was_whatever_its_shape() {
    for shape in [
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ] {
        let first = Point {
            shape,
            tension: if shape == Shape::Bezier { 0.6 } else { 0.0 },
            ..Point::new(0.0, 0.5)
        };
        let (before, after) = ridden(vec![first, Point::new(60.0, 1.0)]);
        for at in [0.0, 1.0, 5.0, 9.9, 20.25, 21.0, 30.0, 40.0, 59.0, 60.0, 70.0] {
            let (was, is) = (before.value_at(at).unwrap(), after.value_at(at).unwrap());
            assert!((was - is).abs() < 0.002, "{shape:?} at {at}: {was}, now {is}");
        }
        assert_eq!(after.value_at(15.0), Some(0.25), "{shape:?}: held where the hand was still");
    }
}

#[test]
fn a_ride_held_round_a_loop_returns_to_what_it_wrote_the_first_time() {
    let writer = writer(
        Mode::Touch,
        Writing {
            return_seconds: 0.25,
            ..Writing::default()
        },
    );
    writer.transport(Transport::Play, 0.0);
    let touch = writer.begin(volume(), 1.0).unwrap();
    writer.value(touch, 0.5, 1.0).unwrap();
    writer.transport(Transport::Wrap, 8.0);
    writer.value(touch, 0.4, 0.5).unwrap();
    writer.end(touch, 2.0).unwrap();
    let written = actions(&writer);
    let Some(AutomationAction::WritePoints { points, .. }) = written.last() else {
        panic!("{written:?}")
    };
    assert_eq!(
        points.last().map(|p| (p.at, p.value)),
        Some((2.25, 0.5)),
        "the first time round's, not the value before it"
    );
}

/// Latched at a half and round the loop again: what's heard from the
/// loop's start is written from there, with no hand on it.
#[test]
fn a_value_held_round_a_loop_is_written_from_the_loops_start() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = writer.begin(volume(), 4.0).unwrap();
    writer.value(touch, 0.5, 4.0).unwrap();
    writer.end(touch, 4.5).unwrap();
    writer.transport(Transport::Wrap, 8.0);
    writer.landed(0.0);
    writer.transport(Transport::Stop, 3.0);
    let written = actions(&writer);
    let Some(AutomationAction::WritePoints { points, .. }) = written.last() else {
        panic!("{written:?}")
    };
    let held: Vec<f64> = points.iter().filter(|point| point.value == 0.5).map(|point| point.at).collect();
    assert_eq!((held.first(), held.contains(&3.0)), (Some(&0.0), true), "{points:?}");
}

#[test]
fn a_track_put_in_read_ends_its_latch_there() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    writer.modes_now(|_| Mode::Latch, 4.0);
    assert!(actions(&writer).is_empty(), "the same mode: written on");
    writer.modes_now(|_| Mode::Read, 5.0);
    let written = writer.take();
    assert!(engine(&written).contains(&Effect::Release));
    assert!(
        written
            .iter()
            .any(|w| matches!(w, Written::Action { action: AutomationAction::WritePoints { points, .. }, .. } if points.last().unwrap().at == 5.0)),
        "{written:?}"
    );
    writer.transport(Transport::Stop, 9.0);
    assert!(actions(&writer).is_empty(), "nothing after it");
}

/// An encoder turned, then the song stopped and played again from the top:
/// its touch ended at the stop, so nothing is written over the start.
#[test]
fn a_value_with_no_touch_sense_ends_where_the_timeline_breaks() {
    for (broken, at) in [(Transport::Stop, 3.0), (Transport::Wrap, 3.0), (Transport::Locate, 3.0)] {
        let writer = writer(Mode::Touch, Writing::default());
        writer.transport(Transport::Play, 0.0);
        writer.untouched(volume(), 0.5, 2.9, 50.0).unwrap();
        writer.transport(broken, at);
        assert!(writer.writing().is_empty(), "{broken:?}: let go");
        assert_eq!(actions(&writer).len(), 1, "{broken:?}: what was turned is written");
        writer.transport(Transport::Play, 0.0);
        writer.expire(1.0, 50.1);
        writer.transport(Transport::Stop, 4.0);
        assert!(actions(&writer).is_empty(), "{broken:?}: and nothing after it");
    }
}

/// Latched at a half, then at a quarter six seconds on: a step where the
/// hand moved again, as it was heard.
#[test]
fn a_value_held_then_moved_is_a_step() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    for (value, at) in [(0.5, 2.0), (0.25, 8.0)] {
        let touch = writer.begin(volume(), at).unwrap();
        writer.value(touch, value, at).unwrap();
        writer.end(touch, at).unwrap();
    }
    writer.transport(Transport::Stop, 9.0);
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    assert_eq!(curve::value_at(points, 7.9), Some(0.5), "{points:?}");
    assert_eq!(curve::value_at(points, 8.5), Some(0.25), "{points:?}");
}

/// An effect's knob moved a twentieth of its range and back is written so:
/// the fader's tenth of a dB is a tenth of its whole range.
#[test]
fn a_small_ride_of_an_effects_knob_is_kept() {
    let knob = Address::new(parameters::Holder::Slot(7), "threshold");
    let writer = AutomationWriter::new(Writing::default());
    let envelope = Envelope {
        points: vec![Point::new(0.0, 0.5)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), knob.clone())
    };
    writer.follow(Automation::from_envelopes([envelope]), [(knob.clone(), Mode::Touch)]);
    writer.transport(Transport::Play, 0.0);
    let touch = writer.begin(knob, 1.0).unwrap();
    for n in 0..=20 {
        let off = f64::from(10 - (10_i32 - n).abs()) / 10.0;
        writer.value(touch, 0.5 + 0.05 * off, 1.0 + f64::from(n) * 0.05).unwrap();
    }
    writer.end(touch, 2.0).unwrap();
    let written = actions(&writer);
    let [AutomationAction::WritePoints { points, .. }] = written.as_slice() else {
        panic!("{written:?}")
    };
    let there = curve::value_at(points, 1.5).unwrap();
    assert!((there - 0.55).abs() < 0.003, "{there}: {points:?}");
}

/// The song left with a hand on the fader: the pass ends there, whole, and
/// nothing after it writes or is held.
#[test]
fn a_song_left_ends_every_pass_and_lets_go_of_every_hand() {
    for mode in [Mode::Touch, Mode::Latch, Mode::Write] {
        for let_go in [false, true] {
            if let_go && mode == Mode::Touch {
                continue;
            }
            let writer = writer(mode, Writing::default());
            writer.transport(Transport::Play, 1.0);
            let touch = ride(&writer);
            if let_go {
                writer.end(touch, 3.0).unwrap();
            }
            writer.close(4.0);
            let written = writer.take();
            assert_eq!(engine(&written).last(), Some(&Effect::Release), "{mode:?}: {written:?}");
            let passes = written.iter().filter_map(|written| match written {
                Written::Action {
                    action: AutomationAction::WritePoints { points, .. },
                    ..
                } => Some(points),
                _ => None,
            });
            let passes: Vec<_> = passes.collect();
            let [points] = passes.as_slice() else {
                panic!("{mode:?}: {passes:?}")
            };
            assert!(
                points.iter().any(|point| point.at == 4.0 && point.value == 0.5),
                "{mode:?}: held till it was left: {points:?}"
            );
            assert!(!writer.is_open() && writer.writing().is_empty(), "{mode:?}");
            assert!(writer.value(touch, 0.1, 5.0).is_err(), "{mode:?}: that hand is of the song before");
            writer.transport(Transport::Stop, 6.0);
            assert_eq!(writer.take(), []);
        }
    }
    // Previewed and let go of: held until the song is left.
    let writer = writer(Mode::LatchPreview, Writing::default());
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    writer.take();
    writer.close(4.0);
    assert_eq!(engine(&writer.take()), [Effect::Release]);
}

/// Asked every frame, a ride adds what's new of it and says nothing when the
/// hand rests; let go of in Latch it's still held there, and stopped it's gone.
#[test]
fn a_ride_under_way_is_told_as_it_grows() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let mut seen = Vec::new();
    assert!(!writer.under_way(&mut seen), "nobody rides");

    let touch = writer.begin(volume(), 2.0).unwrap();
    writer.value(touch, 0.8, 2.0).unwrap();
    assert!(writer.under_way(&mut seen));
    let first = seen[0].values.len();
    assert_eq!((seen.len(), &seen[0].address, seen[0].held), (1, &volume(), Some(0.8)));
    assert!(seen[0].pass.is_some() && first > 0);
    assert!(!writer.under_way(&mut seen), "nothing moved since");

    writer.value(touch, 0.6, 2.5).unwrap();
    assert!(writer.under_way(&mut seen));
    assert!(seen[0].values.len() > first && seen[0].held == Some(0.6), "{seen:?}");

    writer.end(touch, 3.0).unwrap();
    writer.under_way(&mut seen);
    assert_eq!(seen[0].held, Some(0.6), "a latch keeps it");
    let whole = seen[0].clone();
    let mut late = Vec::new();
    writer.under_way(&mut late);
    assert_eq!(late, [whole], "one that asks late has all of it");

    writer.transport(Transport::Stop, 4.0);
    assert!(writer.under_way(&mut seen));
    assert_eq!(seen, []);
}

/// Another control's lane shown while a ride goes on has the number the
/// ridden one had: the ride is still its own control's, on its own lane.
#[test]
fn a_ride_stays_on_its_control_when_the_lanes_are_numbered_again() {
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.0).unwrap();
    let lane = |id, target: Target| Envelope {
        points: vec![Point::new(0.0, 1.0)],
        armed: true,
        ..Envelope::new(EnvelopeId(id), target)
    };
    let lanes = [lane(1, Target::Pan(TrackId(1))), lane(2, Target::Volume(TrackId(1)))];
    writer.follow(Automation::from_envelopes(lanes), [(volume(), Mode::Latch)]);
    writer.transport(Transport::Stop, 4.0);
    let passes: Vec<_> = writer
        .take()
        .into_iter()
        .filter_map(|written| match written {
            Written::Action {
                address,
                action: AutomationAction::WritePoints { id, .. },
            } => Some((address, id)),
            _ => None,
        })
        .collect();
    assert_eq!(passes, [(volume(), EnvelopeId(2))]);
}

/// Dropped in the middle: nothing is written, the control is let go of, and
/// what the hand still does is heard but not written. Its next touch is.
#[test]
fn an_abandoned_pass_writes_nothing_and_the_next_one_does() {
    for mode in [Mode::Touch, Mode::Latch, Mode::Write] {
        let writer = writer(mode, Writing::default());
        writer.transport(Transport::Play, 0.0);
        let touch = ride(&writer);
        writer.take();
        assert!(writer.abandon(&volume()), "{mode:?}: it was being written");
        assert!(!writer.abandon(&volume()), "{mode:?}: only once");
        assert_eq!(engine(&writer.take()), [Effect::Release], "{mode:?}");
        writer.value(touch, 0.3, 3.5).expect("still its touch");
        writer.end(touch, 3.6).expect("let go of");
        writer.transport(Transport::Stop, 4.0);
        assert_eq!(actions(&writer), [], "{mode:?}: nothing written");

        writer.transport(Transport::Play, 0.0);
        let touch = ride(&writer);
        writer.end(touch, 3.1).expect("let go of");
        writer.transport(Transport::Stop, 4.0);
        assert_eq!(actions(&writer).len(), 1, "{mode:?}: the next ride is");
    }
    // A latched value goes on being written with no hand on it.
    let writer = writer(Mode::Latch, Writing::default());
    writer.transport(Transport::Play, 0.0);
    let touch = ride(&writer);
    writer.end(touch, 3.1).expect("let go of");
    assert!(writer.abandon(&volume()));
    assert!(!writer.is_open(), "nothing goes on");
    writer.transport(Transport::Stop, 4.0);
    assert_eq!(actions(&writer), []);
}
