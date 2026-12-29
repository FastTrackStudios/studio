//! What a saturator's face draws (`Embed::register_curve`): how the sound is
//! bent, what that added to it, and what its modulation sources play.
//!
//! | curve | inputs | series |
//! |---|---|---|
//! | `sat.bend` | the feeds `transfer` (an input of -1 to 1, evenly) and `reach` (how far the sound goes along it, and where its two ends come out) | `curve`; `turned`, it for an axis from right to left; `lit`, the part the sound reaches; `straight`, the line it would be unbent, as far |
//! | `sat.heard` | the feeds `in` and `out`, spectra of the same bins | `in`; `over`, the louder of the two: what is between them was added |
//! | `sat.emphasis` | as `eq.response` | `sum`; `join_1` …, from a band's own gain straight to the sum |
//! | `sat.steps` | `step_1` …, `glide_1` …, `shape_1` … (16 of each), `length`, `phase` (0 to 1) | `steps`, each held to its glide; `now`, the one that plays |
//! | `sat.wave` | `wave` (the contract's `XlfoWave`), `balance` | `wave`, one cycle |
//! | `sat.envelope` | `delay`, `attack`, `hold`, `decay`, `release` (as the contract has them), `sustain`, `neutral`, `bend_1` … | `envelope`, over the axis 0 to 1 |
//!
//! What is a share is read in per cent, as a face's manifest has it.

use std::f64::consts::TAU;

use frame::surface::runtime::curves::eq_response;
use frame::surface::runtime::{CurveInputs, Series};

const STEPS: usize = 16;
/// How much of its place a step's bar takes, and how much is left before it.
const BAR: f64 = 0.68;
const BEFORE: f64 = (1.0 - BAR) / 2.0;

/// Input `name`, a percentage, as a share.
fn share(inputs: &CurveInputs, name: &str, default: f64) -> f64 {
    inputs.or(name, default * 100.0) / 100.0
}

fn values<'a>(inputs: &'a CurveInputs, name: &str) -> &'a [f64] {
    inputs.feeds.get(name).map_or(&[][..], |feed| feed.values.as_slice())
}

/// The curve, the same `turned` for an axis from right to left, and the part
/// of it that is played.
pub fn bend(inputs: &CurveInputs) -> Vec<Series> {
    let curve = values(inputs, "transfer");
    if curve.len() < 2 {
        return ["curve", "turned", "lit", "straight"]
            .map(|name| Series::new(name, Vec::new()))
            .into();
    }
    let last = (curve.len() - 1) as f64;
    let whole: Vec<(f64, f64)> = curve.iter().enumerate().map(|(i, y)| (2.0 * i as f64 / last - 1.0, *y)).collect();
    let (lit, straight) = match *values(inputs, "reach") {
        [far, low, high] if far > 0.0 => {
            let inside = whole.iter().copied().filter(|(x, _)| x.abs() < far);
            let lit: Vec<_> = [(-far, low)].into_iter().chain(inside).chain([(far, high)]).collect();
            let straight = lit.iter().map(|(x, _)| (*x, *x)).collect();
            (lit, straight)
        }
        _ => (Vec::new(), Vec::new()),
    };
    let turned = whole.iter().map(|(x, y)| (-x, *y)).collect();
    vec![
        Series::new("curve", whole),
        Series::new("turned", turned),
        Series::new("lit", lit),
        Series::new("straight", straight),
    ]
}

/// How many points of what is heard make one of its tops.
const TOP: usize = 4;

/// What went in, whichever is louder, and the tops of that: a line for a
/// light that is wider than what is between two points.
pub fn heard(inputs: &CurveInputs) -> Vec<Series> {
    let (Some(before), Some(after)) = (inputs.feeds.get("in"), inputs.feeds.get("out")) else {
        return ["in", "over", "tops"].map(|name| Series::new(name, Vec::new())).into();
    };
    let Some((low, high)) = before.band else {
        return Vec::new();
    };
    let bins = before.values.len().min(after.values.len());
    let at = |i: usize| low * (high / low).powf((i as f64 + 0.5) / bins as f64);
    let series = |name: &str, level: &dyn Fn(usize) -> f64| {
        let inside = (0..bins).map(|i| (at(i), level(i)));
        // To the ends of what is shown.
        let first = bins.checked_sub(1).map(|_| (low, level(0)));
        let last = bins.checked_sub(1).map(|i| (high, level(i)));
        Series::new(name, first.into_iter().chain(inside).chain(last).collect())
    };
    let over = series("over", &|i| before.values[i].max(after.values[i]));
    let highest = |some: &[(f64, f64)]| some.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
    let tops = Series::new("tops", over.points.chunks(TOP).filter_map(highest).collect());
    vec![series("in", &|i| before.values[i]), over, tops]
}

/// The emphasis, and what joins each band's handle to it.
pub fn emphasis(inputs: &CurveInputs) -> Vec<Series> {
    let mut out = eq_response(inputs);
    let Some(sum) = out.iter().find(|s| s.name == "sum").map(|s| s.points.clone()) else {
        return out;
    };
    for n in 1.. {
        let Some(hz) = inputs.get(&format!("b{n}_freq")) else { break };
        let shelf = inputs.or(&format!("b{n}_shape"), 0.0) > 0.0;
        let own = inputs.or(&format!("b{n}_gain"), 0.0) * if shelf { 0.5 } else { 1.0 };
        let near = sum.iter().min_by(|a, b| (a.0 - hz).abs().total_cmp(&(b.0 - hz).abs()));
        let join = near.map_or_else(Vec::new, |(_, y)| vec![(hz, own), (hz, *y)]);
        out.push(Series::new(format!("join_{n}"), join));
    }
    out
}

/// How far a glide is after `t` of it, by the contract's shape.
fn glided(shape: f64, t: f64) -> f64 {
    match shape.round() as i64 {
        1 => t * t,
        2 => t.sqrt(),
        3 => 0.5 - 0.5 * (std::f64::consts::PI * t).cos(),
        _ => t,
    }
}

/// The sixteen steps as bars from the middle: each glides, at its end, to
/// where the next one is.
pub fn steps(inputs: &CurveInputs) -> Vec<Series> {
    let length = (inputs.or("length", 16.0).round().max(1.0) as usize).min(STEPS);
    let of = |name: &str, i: usize| inputs.or(&format!("{name}_{}", i + 1), 0.0);
    let bar = |i: usize| {
        let (here, next) = (of("step", i) / 100.0, of("step", (i + 1) % length) / 100.0);
        let (glide, shape) = ((of("glide", i) / 100.0).clamp(0.0, 1.0), of("shape", i));
        let left = i as f64 + BEFORE;
        let mut points = vec![(left, 0.0), (left, here), (left + BAR * (1.0 - glide), here)];
        if glide > 0.0 {
            points.extend((1..=12).map(|k| {
                let t = f64::from(k) / 12.0;
                (left + BAR * (1.0 - glide * (1.0 - t)), here + (next - here) * glided(shape, t))
            }));
        }
        points.extend([(left + BAR, 0.0), (left + BAR, f64::NAN)]);
        points
    };
    let now = inputs.get("phase").map_or_else(Vec::new, |phase| {
        bar(((phase.clamp(0.0, 1.0) * length as f64) as usize).min(length - 1))
    });
    vec![Series::new("steps", (0..length).flat_map(bar).collect()), Series::new("now", now)]
}

/// One cycle of a wave.
pub fn wave(inputs: &CurveInputs) -> Vec<Series> {
    let (kind, middle) = (
        inputs.or("wave", 0.0).round() as i64,
        share(inputs, "balance", 0.5).clamp(0.01, 0.99),
    );
    let at = |u: f64| {
        let phase = if u < middle {
            0.5 * u / middle
        } else {
            0.5 + 0.5 * (u - middle) / (1.0 - middle)
        };
        match kind {
            0 => (phase * TAU).sin(),
            1 if phase < 0.25 => phase * 4.0,
            1 if phase < 0.75 => 2.0 - phase * 4.0,
            1 => phase * 4.0 - 4.0,
            2 => phase * 2.0 - 1.0,
            3 => 1.0 - phase * 2.0,
            4 => {
                if phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            // Any four levels will do: it picks new ones as it goes.
            _ => [0.5, -0.7, 0.9, -0.2][((phase * 4.0) as usize).min(3)],
        }
    };
    let count = inputs.samples.max(2);
    let across = (0..count).map(|i| i as f64 / (count - 1) as f64);
    vec![Series::new("wave", across.map(|u| (u, at(u))).collect())]
}

/// An envelope as the engine plays it: how long each part takes, and its
/// bend, are the engine's own (`saturation-dsp`'s `ModulationEngine`).
pub fn envelope(inputs: &CurveInputs) -> Vec<Series> {
    let slope = |n: usize, y: f64| 2_f64.powf((share(inputs, &format!("bend_{n}"), 0.5) - 0.5) * 6.0 * (2.0 * y - 1.0));
    let sustain = share(inputs, "sustain", 1.0).clamp(0.0, 1.0);
    let attack = 0.5 * 1000_f64.powf(share(inputs, "attack", 0.15));
    let release = 5.0 * 400_f64.powf(share(inputs, "release", 0.35));
    let decay = inputs.or("decay", 120.0).max(0.01);
    let (delay, hold) = (inputs.or("delay", 0.0), inputs.or("hold", 0.0));
    // Each part as wide as its time, but none so short that it can't be seen.
    let wide = |ms: f64| (ms / 40.0 + 1.0).ln();
    let parts = [
        wide(delay),
        0.35 + wide(attack),
        wide(hold),
        0.35 + wide(decay),
        1.6,
        0.35 + wide(release),
    ];
    let whole: f64 = parts.iter().sum();
    let mut points = vec![(0.0, 0.0), (parts[0], 0.0)];
    let mut from = parts[0];
    // Towards `to`, as a circuit gets there, in its own part of the width.
    let mut glide = |points: &mut Vec<(f64, f64)>, wide: f64, to: f64, n: usize| {
        const PER: usize = 40;
        let start = points.last().map_or(0.0, |p| p.1);
        let mut y = start;
        for i in 1..=PER {
            y += (to - y) * (1.0 - (-5.0 / (PER as f64 * slope(n, y))).exp());
            points.push((from + wide * i as f64 / PER as f64, y));
        }
        points.push((from + wide, to));
        from += wide;
    };
    glide(&mut points, parts[1], 1.0, 1);
    glide(&mut points, parts[2], 1.0, 1);
    glide(&mut points, parts[3], sustain, 2);
    glide(&mut points, parts[4], sustain, 2);
    glide(&mut points, parts[5], 0.0, 3);
    let down = if inputs.or("neutral", 0.0) >= 0.5 { sustain } else { 0.0 };
    vec![Series::new(
        "envelope",
        points.into_iter().map(|(x, y)| (x / whole, y - down)).collect(),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;
    use frame::surface::runtime::FeedValues;
    use std::sync::Arc;

    fn inputs() -> CurveInputs {
        CurveInputs::new(Axis::Linear { min: 0.0, max: 1.0 })
    }

    fn fed(feeds: &[(&str, Vec<f64>)]) -> CurveInputs {
        let mut inputs = inputs();
        for (name, values) in feeds {
            let values = FeedValues {
                values: Arc::new(values.clone()),
                band: Some((20.0, 20_000.0)),
            };
            inputs.feeds.insert((*name).into(), values);
        }
        inputs
    }

    fn series(all: Vec<Series>, name: &str) -> Vec<(f64, f64)> {
        all.into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
    }

    #[test]
    fn the_lit_part_is_as_far_as_the_sound_reaches() {
        let curve: Vec<f64> = (0..5).map(|i| f64::from(i) / 2.0 - 1.0).collect();
        let played = fed(&[("transfer", curve.clone()), ("reach", vec![0.6, -0.7, 0.8])]);
        assert_eq!(
            series(bend(&played), "lit"),
            [(-0.6, -0.7), (-0.5, -0.5), (0.0, 0.0), (0.5, 0.5), (0.6, 0.8)]
        );
        assert_eq!(series(bend(&played), "straight").last(), Some(&(0.6, 0.6)));
        assert_eq!(series(bend(&played), "turned").first(), Some(&(1.0, -1.0)), "from right to left");
        let silent = fed(&[("transfer", curve), ("reach", vec![0.0, 0.0, 0.0])]);
        assert!(series(bend(&silent), "lit").is_empty());
        assert_eq!(series(bend(&silent), "curve").len(), 5, "the curve is there without a sound");
        assert!(series(bend(&inputs()), "curve").is_empty(), "nothing has come yet");
    }

    #[test]
    fn what_was_added_is_never_under_what_went_in() {
        let played = fed(&[("in", vec![-10.0, -40.0]), ("out", vec![-20.0, -30.0])]);
        let levels: Vec<f64> = series(heard(&played), "over").iter().map(|p| p.1).collect();
        assert_eq!(levels, [-10.0, -10.0, -30.0, -30.0], "from edge to edge");
        assert_eq!(series(heard(&played), "in").first(), Some(&(20.0, -10.0)));
    }

    #[test]
    fn a_handle_is_joined_to_the_sum_at_its_frequency() {
        let mut eq = CurveInputs::new(Axis::Log {
            f_min: 20.0,
            f_max: 20_000.0,
        });
        eq.exact = true;
        let eq = eq
            .with("b1_freq", 1000.0)
            .with("b1_gain", 6.0)
            .with("b2_freq", 1000.0)
            .with("b2_gain", -2.0);
        let join = series(emphasis(&eq), "join_2");
        assert_eq!(join[0], (1000.0, -2.0));
        assert!((join[1].1 - 4.0).abs() < 0.2, "both together: {join:?}");
    }

    #[test]
    fn a_step_is_held_and_then_glides_to_the_next() {
        let two = inputs()
            .with("length", 2.0)
            .with("step_1", 100.0)
            .with("step_2", -50.0)
            .with("glide_1", 50.0);
        let drawn = series(steps(&two), "steps");
        assert_eq!(drawn[1], (BEFORE, 1.0));
        assert_eq!(drawn[2], (BEFORE + BAR / 2.0, 1.0));
        assert!((drawn[14].1 + 0.5).abs() < 1e-9, "it arrives: {:?}", drawn[14]);
        assert!(drawn.iter().all(|p| p.0 < 2.0), "two steps");
        assert!(series(steps(&two), "now").is_empty());
        let now = series(steps(&two.with("phase", 0.75)), "now");
        assert_eq!(now[1], (1.0 + BEFORE, -0.5));
    }

    #[test]
    fn every_wave_and_envelope_stays_in_its_picture() {
        for kind in 0..6 {
            for balance in [0.0, 50.0, 100.0] {
                let drawn = series(wave(&inputs().with("wave", f64::from(kind)).with("balance", balance)), "wave");
                assert!(drawn.iter().all(|p| p.1.abs() <= 1.0 + 1e-9), "{kind}");
            }
        }
        for bent in [0.0, 50.0, 100.0] {
            let shaped = inputs()
                .with("sustain", 40.0)
                .with("bend_1", bent)
                .with("bend_2", bent)
                .with("bend_3", bent);
            let drawn = series(envelope(&shaped), "envelope");
            assert!(
                drawn
                    .iter()
                    .all(|p| (0.0..=1.0 + 1e-9).contains(&p.0) && (0.0..=1.0 + 1e-9).contains(&p.1))
            );
            assert!(drawn.windows(2).all(|p| p[0].0 <= p[1].0 + 1e-9), "left to right");
        }
    }
}
