use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Mode, Target};
use automation_writing::{Effect, OnStop, Transport, Writer, Writing};
use curve::Point;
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
            Written::Action(action) => Some(action),
            Written::Engine { .. } => None,
        })
        .collect()
}

fn engine(written: &[Written]) -> Vec<Effect> {
    written
        .iter()
        .filter_map(|written| match written {
            Written::Engine { effect, .. } => Some(*effect),
            Written::Action(_) => None,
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
    writer.punch(volume(), 4.0).unwrap();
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
