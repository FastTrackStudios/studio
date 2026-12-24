//! Hearing a voice whose pitch is known.

use super::voice::{Part, RATE, hold, sing};
use crate::{CURVE_HOP, Heard, shape};

const REST: Part = Part::Rest { seconds: 0.2 };

#[test]
fn the_curve_is_the_pitch_sung_to_a_few_cents() {
    let sung = sing(&[
        REST,
        Part::Sing {
            pitch: 57.3,
            vibrato: 0.5,
            drift: 0.4,
            seconds: 1.5,
        },
        Part::Glide { to: 62.0, seconds: 0.2 },
        hold(62.0, 0.6),
        REST,
    ]);
    let heard = Heard::listen(&sung.samples, RATE);
    let mut off: Vec<f64> = heard
        .curve
        .iter()
        .enumerate()
        .filter(|(_, pitch)| !pitch.is_nan())
        .filter_map(|(n, pitch)| {
            sung.pitch
                .get((n as f64 * CURVE_HOP * RATE) as usize)
                .map(|sung| (f64::from(*pitch) - sung).abs() * 100.0)
        })
        .filter(|off| !off.is_nan())
        .collect();
    off.sort_by(f64::total_cmp);
    assert!(off.len() > 400, "heard {} points of 460", off.len());
    let (middle, most) = (off[off.len() / 2], off[off.len() * 95 / 100]);
    assert!(middle < 2.0 && most < 8.0, "median {middle:.2}, 95th {most:.2} cents");
}

#[test]
fn a_mark_is_a_period_from_the_next() {
    let sung = sing(&[REST, hold(50.0, 0.5), hold(74.0, 0.5), REST]);
    let heard = Heard::listen(&sung.samples, RATE);
    for (at, pitch) in [(0.45, 50.0), (0.95, 74.0)] {
        let period = RATE / crate::to_hz(pitch);
        let marks: Vec<_> = heard
            .runs
            .iter()
            .flat_map(|run| &run.marks)
            .filter(|mark| (mark.at / RATE - at).abs() < 0.1)
            .collect();
        assert!(marks.len() > 20);
        for pair in marks.windows(2) {
            assert!(
                (pair[1].at - pair[0].at - period).abs() < 0.015 * period,
                "{} at {}",
                pair[1].at - pair[0].at,
                pair[0].at
            );
            assert!(pair[0].clarity > 0.95);
        }
    }
}

#[test]
fn notes_are_what_was_sung() {
    // A semitone step without a break, the same note sung twice, and a
    // vibrato that isn't notes.
    let sung = sing(&[
        REST,
        hold(57.2, 0.4),
        Part::Glide { to: 58.1, seconds: 0.04 },
        hold(58.1, 0.4),
        Part::Hiss { seconds: 0.1 },
        hold(58.1, 0.3),
        REST,
        Part::Sing {
            pitch: 64.9,
            vibrato: 0.6,
            drift: 0.0,
            seconds: 1.2,
        },
        REST,
    ]);
    let notes = Heard::listen(&sung.samples, RATE).notes();
    let expected = [(0.2, 0.62, 57.2), (0.62, 1.04, 58.1), (1.14, 1.44, 58.1), (1.64, 2.84, 64.9)];
    assert_eq!(notes.len(), expected.len(), "{notes:#?}");
    for (note, (start, end, pitch)) in notes.iter().zip(expected) {
        assert!(
            (note.start - start).abs() < 0.035 && (note.end - end).abs() < 0.035,
            "{note:?}: {start} to {end}"
        );
        assert!((note.sung - pitch).abs() < 0.05 && note.confidence > 0.7, "{note:?}: {pitch}");
    }
}

#[test]
fn a_notes_pitch_comes_apart_into_drift_and_vibrato() {
    let sung = sing(&[
        REST,
        Part::Sing {
            pitch: 60.0,
            vibrato: 0.5,
            drift: 0.6,
            seconds: 2.0,
        },
        REST,
    ]);
    let heard = Heard::listen(&sung.samples, RATE);
    let notes = heard.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    let shape = shape(&heard.curve, &notes[0]);
    let count = shape.drift.len();
    let most = |of: &[f32]| of.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    let middle = count / 4..count * 3 / 4;
    assert!(
        (most(&shape.vibrato[middle.clone()]) - 0.5).abs() < 0.08,
        "vibrato {}",
        most(&shape.vibrato[middle])
    );
    let (early, late) = (shape.drift[count / 4], shape.drift[count * 3 / 4]);
    assert!((early + 0.15).abs() < 0.06 && (late - 0.15).abs() < 0.06, "drift {early} to {late}");
}

#[test]
fn nothing_sung_is_nothing_heard() {
    for take in [vec![], vec![0.0; 48_000], sing(&[Part::Hiss { seconds: 1.0 }]).samples] {
        let heard = Heard::listen(&take, RATE);
        assert!(
            heard.runs.is_empty() && heard.notes().is_empty(),
            "{} runs in {} samples",
            heard.runs.len(),
            take.len()
        );
    }
}
