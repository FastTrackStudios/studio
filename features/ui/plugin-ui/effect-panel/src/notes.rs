//! The pictures of the MIDI effects, each drawn by the effect itself: what
//! it plays for a bar of notes, how hard, and on which keys.
//!
//! A parameter is given by its place in the effect's list, `p0`, `p1`, …, as
//! its control says it (a share in %).
//!
//! | provider | inputs | series |
//! |---|---|---|
//! | [`HEARD`] | `effect` (its place in `NoteEffect::ALL`), `p0`… | `in`, `out`: a line a note, quarter notes across, keys up |
//! | [`HARDNESS`] | `p0`… of the velocity curve | `curve`: how hard a note plays for how hard it was struck |
//! | [`SCALE_KEYS`] | `root`, `scale` | `lit`: 1 over the keys of the scale, of the twelve from C |
//! | [`CHORD_KEYS`] | `p0`… of the chord | `lit`: 1 over the keys it plays, semitones from the one played |

use frame::surface::runtime::{CurveInputs, Series};
use note_effects::{CHORD_VOICES, NoteEffect, ScaleKind};
use note_effects_dsp::print::{Note, print};
use note_effects_dsp::{Core, Span, Values};
use parameters::Unit;

pub const HEARD: &str = "notes.heard";
pub const HARDNESS: &str = "notes.hardness";
pub const SCALE_KEYS: &str = "notes.scale";
pub const CHORD_KEYS: &str = "notes.chord";

/// A picture's frames: a thousand a second, at 120 quarter notes a minute.
const HZ: f64 = 1_000.0;
const QUARTER: f64 = 500.0;
/// How much is drawn: a bar.
const QUARTERS: f64 = 4.0;

/// What is played: a chord held for half a bar, then four single notes, some
/// harder than others. When each starts and ends (quarter notes), its key
/// and how hard it is struck.
const PLAYED: [(f64, f64, u8, u8); 7] = [
    (0.0, 1.75, 60, 100),
    (0.0, 1.75, 64, 70),
    (0.0, 1.75, 67, 90),
    (2.0, 2.4, 62, 50),
    (2.5, 2.9, 66, 120),
    (3.0, 3.4, 69, 30),
    (3.5, 3.9, 73, 95),
];

/// `effect` with the parameters it is drawn for.
fn core(effect: NoteEffect, inputs: &CurveInputs) -> Core {
    let mut values = Values::of(effect);
    for (n, parameter) in effect.parameters().iter().enumerate() {
        let share = matches!(parameter.unit, Unit::Percent);
        let shown = if share { parameter.default * 100.0 } else { parameter.default };
        let set = inputs.or(&format!("p{n}"), shown);
        values.set(n, if share { set / 100.0 } else { set });
    }
    Core::new(effect, values, HZ)
}

/// What `core` plays for `notes`, until frame `last`.
fn played(core: Core, notes: &[Note], last: u64) -> Vec<Note> {
    print(&mut [core], notes, (0, last, 0), |at, frames, spans| {
        spans.push(Span {
            offset: 0,
            frames,
            quarter: at as f64 / QUARTER,
            per_frame: 1.0 / QUARTER,
            playing: true,
        });
    })
}

/// A line for each of `notes`.
fn lines(notes: &[Note]) -> Vec<(f64, f64)> {
    let line = |note: &Note| {
        let (from, to, key) = (note.start as f64 / QUARTER, note.end as f64 / QUARTER, f64::from(note.key));
        // A little before the next one, so two on one key are two.
        [(from, key), ((to - 0.03).max(from + 0.02), key), (to, f64::NAN)]
    };
    notes.iter().flat_map(line).collect()
}

pub fn heard(inputs: &CurveInputs) -> Vec<Series> {
    let at = |quarters: f64| (quarters * QUARTER) as u64;
    let notes = PLAYED.map(|(from, to, key, velocity)| Note {
        start: at(from),
        end: at(to),
        channel: 0,
        key,
        velocity,
        turn: None,
    });
    let effect = inputs.or("effect", 0.0) as usize;
    let effect = NoteEffect::ALL[effect.min(NoteEffect::ALL.len() - 1)];
    let out = played(core(effect, inputs), &notes, at(QUARTERS));
    vec![Series::new("in", lines(&notes)), Series::new("out", lines(&out))]
}

pub fn hardness(inputs: &CurveInputs) -> Vec<Series> {
    // One note after another, each struck harder than the last.
    let notes: Vec<Note> = (1..=127_u8)
        .map(|velocity| Note {
            start: u64::from(velocity) * 4,
            end: u64::from(velocity) * 4 + 2,
            channel: 0,
            key: 60,
            velocity,
            turn: None,
        })
        .collect();
    let out = played(core(NoteEffect::Velocity, inputs), &notes, 1_000);
    let point = |note: &Note| (note.start as f64 / 4.0, f64::from(note.velocity));
    vec![Series::new("curve", out.iter().map(point).collect())]
}

/// 1 over each of `keys` that is `lit`, and 0 over the others.
fn over(keys: impl Iterator<Item = i32>, lit: impl Fn(i32) -> bool) -> Vec<Series> {
    let step = |key: i32| {
        let high = if lit(key) { 1.0 } else { 0.0 };
        [(f64::from(key), high), (f64::from(key + 1), high)]
    };
    vec![Series::new("lit", keys.flat_map(step).collect())]
}

pub fn scale_keys(inputs: &CurveInputs) -> Vec<Series> {
    let root = inputs.or("root", 0.0) as u8;
    let scale = ScaleKind::from_index(inputs.or("scale", 0.0) as usize);
    over(0..12, |key| scale.holds(root, key as u8))
}

pub fn chord_keys(inputs: &CurveInputs) -> Vec<Series> {
    let voices: Vec<i32> = (0..CHORD_VOICES).map(|n| inputs.or(&format!("p{n}"), 0.0).round() as i32).collect();
    over(-24..25, |key| key == 0 || voices.contains(&key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;

    fn inputs() -> CurveInputs {
        CurveInputs::new(Axis::Linear { min: 0.0, max: QUARTERS })
    }

    fn series(all: Vec<Series>, name: &str) -> Vec<(f64, f64)> {
        all.into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
    }

    fn place(effect: NoteEffect) -> f64 {
        NoteEffect::ALL.iter().position(|each| *each == effect).expect("one of them") as f64
    }

    #[test]
    fn a_transposed_bar_is_drawn_higher() {
        let up = heard(&inputs().with("effect", place(NoteEffect::Transpose)).with("p0", 5.0));
        let keys = |name: &str| -> Vec<f64> { series(up.clone(), name).iter().step_by(3).map(|(_, key)| *key).collect() };
        let moved: Vec<f64> = keys("in").iter().map(|key| key + 5.0).collect();
        assert_eq!(keys("out"), moved);
    }

    /// A share is given in %, as its knob says it.
    #[test]
    fn an_arpeggio_is_drawn_note_by_note_and_as_long_as_its_gate() {
        let drawn = |gate: f64| {
            let of = inputs().with("effect", place(NoteEffect::Arpeggiator)).with("p3", gate);
            series(heard(&of), "out")
        };
        let short = drawn(50.0);
        assert!(short.len() / 3 >= 7, "sixteenths over half a bar: {}", short.len() / 3);
        let long = |points: &[(f64, f64)]| points[1].0 - points[0].0;
        assert!(long(&drawn(100.0)) > 1.5 * long(&short));
    }

    #[test]
    fn a_level_curve_is_a_line_and_a_bent_one_isnt() {
        let straight = series(hardness(&inputs()), "curve");
        assert_eq!(straight.len(), 127);
        assert!(straight.iter().all(|(struck, plays)| (struck - plays).abs() <= 1.0), "{straight:?}");
        let bent = series(hardness(&inputs().with("p0", 0.6)), "curve");
        assert!((bent[62].1 - straight[62].1).abs() > 10.0);
    }

    #[test]
    fn the_keys_of_a_scale_and_of_a_chord_are_lit() {
        let lit = |all: Vec<Series>| -> Vec<f64> {
            let points = series(all, "lit");
            points
                .iter()
                .step_by(2)
                .filter(|(_, high)| *high == 1.0)
                .map(|(key, _)| *key)
                .collect()
        };
        // D major.
        assert_eq!(lit(scale_keys(&inputs().with("root", 2.0))), [1.0, 2.0, 4.0, 6.0, 7.0, 9.0, 11.0]);
        assert_eq!(lit(chord_keys(&inputs().with("p0", 3.0).with("p1", 7.0))), [0.0, 3.0, 7.0]);
    }
}
