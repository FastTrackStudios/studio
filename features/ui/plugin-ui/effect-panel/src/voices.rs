//! The curves of the effects that change a sound's pitch: how far it is
//! shifted, and where a unison's voices are.
//!
//! | provider | inputs | series |
//! |---|---|---|
//! | [`PITCH_SHIFT`] | `semitones`, `cents`, `engine` | `shift` (from none to what it plays, semitones) |
//! | [`UNISON_VOICES`] | `voices`, `detune` (cents), `spread` (%) | `each` (a point a voice), `stems` (from the note to each) |

use frame::surface::runtime::{CurveInputs, Series};

pub const PITCH_SHIFT: &str = "pitch.shift";
pub const UNISON_VOICES: &str = "unison.voices";

/// The interval an engine plays when it is asked for this one.
pub fn pitch_shift(inputs: &CurveInputs) -> Vec<Series> {
    let asked = inputs.or("semitones", 0.0) + inputs.or("cents", 0.0) / 100.0;
    let plays = pitch::plays(pitch::engine(inputs.or("engine", 3.0)), asked);
    vec![Series::new("shift", vec![(0.0, 0.5), (plays, 0.5)])]
}

/// Each voice of a unison: how far to a side, %, and out of tune, cents.
pub fn unison_voices(inputs: &CurveInputs) -> Vec<Series> {
    let voices = inputs.or("voices", 2.0).round().clamp(2.0, 8.0) as u32;
    let (detune, spread) = (inputs.or("detune", 0.0), inputs.or("spread", 100.0));
    let at = (0..voices).map(|k| {
        let part = 2.0 * f64::from(k) / f64::from(voices - 1) - 1.0;
        (part * spread, part * detune)
    });
    let gap = |x: f64| (x, f64::NAN);
    // A point is a line long enough not to be rounded away: 0.4 px.
    const POINT: f64 = 0.2;
    vec![
        Series::new("each", at.clone().flat_map(|(x, y)| [(x, y), (x + POINT, y), gap(x)]).collect()),
        Series::new("stems", at.flat_map(|(x, y)| [(x, 0.0), (x, y), gap(x)]).collect()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;

    fn series(all: Vec<Series>, name: &str) -> Vec<(f64, f64)> {
        all.into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
    }

    fn inputs() -> CurveInputs {
        CurveInputs::new(Axis::Linear { min: -26.0, max: 26.0 })
    }

    #[test]
    fn an_octave_engine_is_drawn_at_the_octave_it_plays() {
        let ends = |engine: f64, by: f64| {
            let asked = inputs().with("semitones", by).with("engine", engine);
            series(pitch_shift(&asked), "shift")[1].0
        };
        assert_eq!(ends(3.0, 7.0), 7.0, "any interval");
        assert_eq!(ends(4.0, 7.0), 12.0, "an octave up");
        assert_eq!(ends(5.0, -10.0), -12.0, "an octave down");
        assert_eq!(ends(5.0, 5.0), 0.0, "a divider only goes down");
    }

    #[test]
    fn voices_stand_even_from_side_to_side() {
        let all = unison_voices(&inputs().with("voices", 3.0).with("detune", 20.0).with("spread", 50.0));
        let each: Vec<_> = series(all, "each").into_iter().step_by(3).collect();
        assert_eq!(each, [(-50.0, -20.0), (0.0, 0.0), (50.0, 20.0)]);
    }
}
