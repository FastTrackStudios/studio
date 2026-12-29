//! From where microphones hear: [`MIC_PATTERN`].
//!
//! Its inputs are the mic modeller's own (`pattern_1`, `axis_1` in degrees,
//! `pattern_2`, `axis_2`, `dual`, `stereo`, `link`, `solo`). The sound is
//! ahead, at the top; a point is as far from the middle as the microphone
//! takes of what comes from there, 1 at most. A series for each of the two
//! while it is heard (`first`, `second`), another while it isn't
//! (`first_quiet`, `second_quiet`), and how much of the sound itself it
//! takes (`first_hears`, `second_hears`: a point).

use frame::surface::runtime::{CurveInputs, Series};

pub const MIC_PATTERN: &str = "mic.pattern";

/// From all round to a figure of eight, in as many steps.
const STEPS: f64 = 8.0;

/// What pattern `step` takes of a sound `turned` radians from its front.
fn takes(step: f64, turned: f64) -> f64 {
    let part = (step.round() / STEPS).clamp(0.0, 1.0);
    (1.0 - part + part * turned.cos()).abs()
}

fn round(step: f64, axis: f64) -> Vec<(f64, f64)> {
    (0..=120)
        .map(|k| {
            let from = f64::from(k) * std::f64::consts::TAU / 120.0;
            let (far, way) = (takes(step, from), from + axis);
            (far * way.sin(), far * way.cos())
        })
        .collect()
}

/// The two microphones.
pub fn mic_pattern(inputs: &CurveInputs) -> Vec<Series> {
    let on = |name: &str, or: f64| inputs.or(name, or) >= 0.5;
    let of = |n: u8| {
        (
            inputs.or(&format!("pattern_{n}"), 4.0),
            inputs.or(&format!("axis_{n}"), 0.0).to_radians(),
        )
    };
    let stereo = on("stereo", 0.0);
    let mixed = on("dual", 0.0) && !stereo;
    let solo = if mixed { inputs.or("solo", 0.0).round() } else { 0.0 };
    let first = of(1);
    // Back to back, the second faces away; linked, it is as the first is.
    let (step, axis) = if stereo && on("link", 1.0) { first } else { of(2) };
    let second = (step, if stereo { axis + std::f64::consts::PI } else { axis });
    let one = |name: &str, (step, axis): (f64, f64), heard: bool| {
        let quiet = if heard { "" } else { "_quiet" };
        let mut all = vec![Series::new(format!("{name}{quiet}"), round(step, axis))];
        if heard {
            let far = takes(step, axis);
            all.push(Series::new(format!("{name}_hears"), vec![(0.0, far), (4e-3, far)]));
        }
        all
    };
    let mut all = one("first", first, solo != 2.0);
    all.extend(one("second", second, stereo || (mixed && solo != 1.0)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;

    fn drawn(of: &[(&str, f64)]) -> Vec<Series> {
        let inputs = CurveInputs::new(Axis::Linear { min: -1.1, max: 1.1 });
        mic_pattern(&of.iter().fold(inputs, |inputs, (name, value)| inputs.with(name, *value)))
    }

    fn series(all: &[Series], name: &str) -> Option<Vec<(f64, f64)>> {
        all.iter().find(|s| s.name == name).map(|s| s.points.clone())
    }

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn a_pattern_is_what_its_name_says() {
        let at = |step: f64, quarter: usize| series(&drawn(&[("pattern_1", step)]), "first").unwrap()[quarter * 30];
        assert!(near(at(0.0, 2), (0.0, -1.0)), "all round");
        assert!(
            near(at(4.0, 0), (0.0, 1.0)) && near(at(4.0, 1), (0.5, 0.0)) && near(at(4.0, 2), (0.0, 0.0)),
            "a heart"
        );
        assert!(near(at(8.0, 1), (0.0, 0.0)) && near(at(8.0, 2), (0.0, -1.0)), "an eight");
    }

    #[test]
    fn turned_away_it_takes_less_of_the_sound() {
        let hears = |axis: f64| series(&drawn(&[("axis_1", axis)]), "first_hears").unwrap()[0].1;
        assert!((hears(0.0) - 1.0).abs() < 1e-9 && (hears(90.0) - 0.5).abs() < 1e-9 && hears(180.0) < 1e-9);
    }

    #[test]
    fn the_second_is_lit_only_while_it_is_heard() {
        let has = |of: &[(&str, f64)], name: &str| series(&drawn(of), name).is_some();
        assert!(has(&[], "second_quiet") && !has(&[], "second"));
        assert!(has(&[("dual", 1.0)], "second"));
        assert!(has(&[("dual", 1.0), ("solo", 1.0)], "second_quiet"));
        assert!(has(&[("dual", 1.0), ("solo", 2.0)], "first_quiet"));
        let back = drawn(&[("stereo", 1.0), ("pattern_1", 4.0), ("pattern_2", 0.0)]);
        assert!(
            near(series(&back, "second").unwrap()[0], (0.0, -1.0)),
            "as the first, the other way"
        );
        let own = drawn(&[("stereo", 1.0), ("link", 0.0), ("pattern_2", 0.0)]);
        assert!(near(series(&own, "second").unwrap()[60], (0.0, 1.0)), "all round, as itself");
    }
}
