//! The curves of the effects that hold a level: how a gate opens and
//! closes, a limiter's ceiling, what a de-esser takes away.
//!
//! | provider | inputs | series |
//! |---|---|---|
//! | [`GATE_SHAPE`] | `attack`, `hold`, `release` (ms), `range` (dB), `drum` (0 or 1: `release` is its length), `shift` (ms, where the axis has 0) | `shape` |
//! | [`GATE_HISTORY`] | feed `reduction`, `range`; `threshold`, `hysteresis` | `open` (0 shut to 1), `opens` and `closes` (dB) |
//! | [`LIMITER_CURVE`] | `ceiling` (dB), `character` (%); `level` | `curve`, `unity`, `lit`, `now` |
//! | [`TRANSIENT_HIT`] | `attack`, `sustain` (dB), `attack_time`, `sustain_time` (ms), `shift` (ms, where the axis has the hit), `floor` (dB, where `after` ends) | `gain`, `before`, `after` (dB) |
//! | [`DEESSER_CUT`] | `range` (dB), `split` (Hz), `band` (0 all, 1 over the split), `from`, `to` (Hz); `reduction` (≤ 0), feed `spectrum` | `most`, `now`, `heard`, `caught`, `listens`, `edges` |

use frame::surface::runtime::{CurveInputs, Series};
use transient_dsp::{Settings, TransientDesigner};

pub const GATE_SHAPE: &str = "gate.shape";
pub const GATE_HISTORY: &str = "gate.history";
pub const LIMITER_CURVE: &str = "limiter.curve";
pub const DEESSER_CUT: &str = "deesser.cut";
pub const TRANSIENT_HIT: &str = "transient.hit";

/// Each of them with what draws it.
pub const CURVES: &[(&str, fn(&CurveInputs) -> Vec<Series>)] = &[
    (GATE_SHAPE, gate_shape),
    (GATE_HISTORY, gate_history),
    (LIMITER_CURVE, limiter_curve),
    (DEESSER_CUT, deesser_cut),
    (TRANSIENT_HIT, transient_hit),
    (crate::bands::BASS, crate::bands::bass),
    (crate::bands::CAB, crate::bands::cab),
    (crate::bands::REGION, crate::bands::region),
    (crate::hits::TRIGGER_HITS, crate::hits::trigger_hits),
    (crate::hits::TRIGGER_LOUDNESS, crate::hits::trigger_loudness),
    (crate::microphones::MIC_PATTERN, crate::microphones::mic_pattern),
    (crate::voices::PITCH_SHIFT, crate::voices::pitch_shift),
    (crate::voices::UNISON_VOICES, crate::voices::unison_voices),
    (crate::notes::HEARD, crate::notes::heard),
    (crate::notes::HARDNESS, crate::notes::hardness),
    (crate::notes::SCALE_KEYS, crate::notes::scale_keys),
    (crate::notes::CHORD_KEYS, crate::notes::chord_keys),
];

/// How long a drum gate stays open before it closes, ms.
const DRUM_HOLD: f64 = 50.0;
/// An attack is a time constant: a gate is open after this many (0.2 dB
/// short of it), and a hit drawn that long.
pub const OPENED: f64 = 4.0;
/// Past the edges of any plot, dB.
const FAR: f64 = 1000.0;

fn db(gain: f64) -> f64 {
    20.0 * gain.max(1e-6).log10()
}

/// One opening of a gate over time, dB: shut, open at `shift`, held, and
/// shut again, as the engine's own two gates do it.
pub fn gate_shape(inputs: &CurveInputs) -> Vec<Series> {
    let floor = 10.0_f64.powf(-inputs.or("range", 90.0).abs() / 20.0);
    let drum = inputs.or("drum", 0.0) >= 0.5;
    let attack = inputs.or("attack", 0.5).max(0.01);
    let hold = if drum { DRUM_HOLD } else { inputs.or("hold", 10.0).max(0.0) };
    let release = inputs.or("release", 100.0).max(1.0);
    let begins = inputs.or("shift", 0.0);
    let opened = if drum { 0.0 } else { attack * OPENED };
    let gain = |t: f64| {
        let shut = t - opened - hold;
        if t < 0.0 {
            floor
        } else if drum {
            let left = (1.0 - shut.max(0.0) / release).max(0.0);
            floor + (1.0 - floor) * left.powi(5)
        } else if shut <= 0.0 {
            1.0 + (floor - 1.0) * (-t / attack).exp()
        } else {
            floor + (1.0 - floor) * (-shut / release).exp()
        }
    };
    let mut at = inputs.xs();
    // Its corners, exactly.
    at.extend([begins - 1e-3, begins, begins + opened, begins + opened + hold]);
    at.sort_by(f64::total_cmp);
    vec![Series::new("shape", at.into_iter().map(|x| (x, db(gain(x - begins)))).collect())]
}

/// How far a gate was open, of its range, and the two levels it opens and
/// closes at.
pub fn gate_history(inputs: &CurveInputs) -> Vec<Series> {
    let range = inputs.or("range", 90.0).abs();
    let values = inputs.feeds.get("reduction").map_or(&[][..], |f| f.values.as_slice());
    let last = (values.len().max(2) - 1) as f64;
    let open = |by: f64| if range < 0.1 { 1.0 } else { (1.0 + by / range).clamp(0.0, 1.0) };
    let points = values.iter().enumerate().map(|(i, by)| (i as f64 / last, open(*by)));
    let opens = inputs.or("threshold", 0.0);
    let closes = opens - inputs.or("hysteresis", 0.0);
    vec![
        Series::new("open", points.collect()),
        Series::new("opens", vec![(0.0, opens), (1.0, opens)]),
        Series::new("closes", vec![(0.0, closes), (1.0, closes)]),
    ]
}

/// How loud a peak comes out of a limiter that goes in `x` loud: held to
/// the ceiling, and rounded off under it as far as its character says.
pub fn limiter_curve(inputs: &CurveInputs) -> Vec<Series> {
    let (ceiling, character) = (inputs.or("ceiling", -0.3), inputs.or("character", 50.0) / 100.0);
    let out = |x: f64| {
        let held = 10.0_f64.powf((x - ceiling) / 20.0).min(1.0);
        ceiling + db(held + (held.sin() - held) * character)
    };
    let mut xs = inputs.xs();
    xs.push(ceiling);
    xs.sort_by(f64::total_cmp);
    let mut series = vec![
        Series::new("curve", xs.iter().map(|x| (*x, out(*x))).collect()),
        Series::new("unity", xs.iter().map(|x| (*x, *x)).collect()),
    ];
    if let Some(level) = inputs.get("level") {
        let lit = xs.iter().copied().filter(|x| *x < level).chain([level]);
        series.push(Series::new("lit", lit.map(|x| (x, out(x))).collect()));
        let ends = [xs.first(), xs.last()].into_iter().flatten();
        series.push(Series::new("now", ends.map(|x| (*x, out(level))).collect()));
    }
    series
}

/// What a de-esser takes away at each frequency, the most it may and what
/// it does now; and the sound it hears, all of it and what it listens to.
pub fn deesser_cut(inputs: &CurveInputs) -> Vec<Series> {
    let xs = inputs.xs();
    let split = inputs.or("split", 5000.0).max(1.0);
    let over = inputs.or("band", 1.0) >= 0.5;
    // All of the sound but what a first-order high-pass gives of it, less.
    let cut = |by: f64| {
        let kept = 10.0_f64.powf(-by.abs() / 20.0);
        let line = xs.iter().map(|&hz| {
            let r = hz / split;
            let gain = if over {
                ((1.0 + (kept * r).powi(2)) / (1.0 + r * r)).sqrt()
            } else {
                kept
            };
            (hz, db(gain))
        });
        line.collect::<Vec<_>>()
    };
    let (a, b) = (inputs.or("from", 4500.0), inputs.or("to", 11_000.0));
    let (from, to) = (a.min(b), a.max(b));
    let (listens, edges) = between(from, to);
    let mut series = vec![
        Series::new("most", cut(inputs.or("range", 6.0))),
        Series::new("now", cut(inputs.or("reduction", 0.0).min(0.0))),
        Series::new("listens", listens),
        Series::new("edges", edges),
    ];
    if let Some(heard) = inputs.feeds.get("spectrum") {
        let step = if xs.len() > 1 { (xs[1] / xs[0]).sqrt() } else { 1.01 };
        let at = |hz: f64| heard.level(hz / step, hz, hz * step).map(|level| (hz, level));
        let inside = xs.iter().copied().filter(|x| *x > from && *x < to);
        let caught = [from].into_iter().chain(inside).chain([to]);
        series.push(Series::new("heard", xs.iter().filter_map(|x| at(*x)).collect()));
        series.push(Series::new("caught", caught.filter_map(at).collect()));
    }
    series
}

/// A line down at each of two places, and what is between them.
pub(crate) fn between(from: f64, to: f64) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
    let edge = |x: f64| [(x, -FAR), (x, FAR), (x, f64::NAN)];
    (vec![(from, FAR), (to, FAR)], [from, to].into_iter().flat_map(edge).collect())
}

/// One drum in a room through the transient designer itself: what it adds
/// and takes, and how loud the hit was before and is after.
pub fn transient_hit(inputs: &CurveInputs) -> Vec<Series> {
    /// Fine enough for the shortest attack, 1 ms.
    const RATE: f64 = 8000.0;
    let mut shaper = TransientDesigner::new(RATE);
    shaper.set_settings(Settings {
        attack_db: inputs.or("attack", 0.0),
        sustain_db: inputs.or("sustain", 0.0),
        attack_ms: inputs.or("attack_time", 10.0),
        sustain_ms: inputs.or("sustain_time", 150.0),
        ..Settings::default()
    });
    let (begins, floor) = (inputs.or("shift", 0.0), inputs.or("floor", -FAR));
    let hit = |ms: f64| 0.95 * (-ms / 45.0).exp() + 0.05 * (-ms / 420.0).exp();
    let (mut gain, mut before, mut after) = (vec![(begins, 0.0)], vec![(begins, -FAR)], Vec::new());
    // The gain at the two samples a point is between.
    let (mut ticks, mut was, mut is) = (0_u32, 0.0, 0.0);
    for x in inputs.xs().into_iter().filter(|x| *x > begins) {
        let at = (x - begins) * RATE / 1000.0;
        while f64::from(ticks) < at {
            let level = hit(f64::from(ticks) * 1000.0 / RATE);
            shaper.tick(level, level);
            ticks += 1;
            (was, is) = (is, shaper.gain_db());
        }
        let (level, by) = (db(hit(x - begins)), is + (was - is) * (f64::from(ticks) - at));
        gain.push((x, by));
        before.push((x, level));
        let left = level + by;
        after.push((x, if left > floor { left } else { f64::NAN }));
    }
    vec![
        Series::new("gain", gain),
        Series::new("before", before),
        Series::new("after", after),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use dynamics_dsp::gate::classic::{Gate, GateConfig};
    use dynamics_dsp::gate::{DrumGate, Settings as Drum};
    use dynamics_dsp::limiter::{Limiter, Settings as Limits};
    use frame::surface::proto::Axis;

    const SHIFT: f64 = 4.0;

    fn times() -> CurveInputs {
        CurveInputs::new(Axis::Log { f_min: 3.0, f_max: 5000.0 }).with("shift", SHIFT)
    }

    fn series(series: Vec<Series>, name: &str) -> Vec<(f64, f64)> {
        series
            .into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .points
    }

    /// The drawn line's height at `x`.
    fn at(line: &[(f64, f64)], x: f64) -> f64 {
        let i = line.iter().position(|p| p.0 >= x).expect("on the line").max(1);
        let ((x0, y0), (x1, y1)) = (line[i - 1], line[i]);
        y0 + (y1 - y0) * ((x - x0) / (x1 - x0).max(1e-9)).clamp(0.0, 1.0)
    }

    #[test]
    fn a_classic_gate_closes_as_it_is_drawn() {
        const RATE: f64 = 48_000.0;
        let config = GateConfig {
            threshold_db: -20.0,
            hysteresis_db: 4.0,
            attack_ms: 2.0,
            hold_ms: 40.0,
            release_ms: 120.0,
            range_db: -50.0,
        };
        let drawn = times()
            .with("attack", 2.0)
            .with("hold", 40.0)
            .with("release", 120.0)
            .with("range", 50.0);
        let line = series(gate_shape(&drawn), "shape");
        assert!((at(&line, 3.2) + 50.0).abs() < 0.1, "shut before it opens");
        assert!(at(&line, SHIFT + 30.0).abs() < 0.2, "held open");
        let mut gate = Gate::new(RATE, config);
        for _ in 0..4800 {
            gate.process_sample(0.5);
        }
        // From where its hold ends: its own detector takes a moment to fall.
        while gate.gain() > 0.999 {
            gate.process_sample(0.0);
        }
        let mut played = 0;
        for ms in [60.0, 120.0, 240.0, 480.0] {
            let until = (ms * RATE / 1000.0) as usize;
            for _ in played..until {
                gate.process_sample(0.0);
            }
            played = until;
            let shown = at(&line, SHIFT + 2.0 * OPENED + 40.0 + ms);
            assert!((shown - db(gate.gain())).abs() < 0.6, "{ms} ms: {shown} and {}", db(gate.gain()));
        }
    }

    #[test]
    fn a_drum_gate_closes_as_it_is_drawn() {
        const RATE: f64 = 48_000.0;
        let settings = Drum {
            length_ms: 300.0,
            reduction_db: -60.0,
            ..Drum::default()
        };
        let drawn = times().with("drum", 1.0).with("release", 300.0).with("range", 60.0);
        let line = series(gate_shape(&drawn), "shape");
        let mut gate = DrumGate::new(RATE, 2, settings);
        for i in 0..4800 {
            let hit = (f64::from(i) * 0.02).sin();
            gate.process_frame(&mut [hit, hit], None);
        }
        while gate.gain() > 0.9999 {
            gate.process_frame(&mut [0.0, 0.0], None);
        }
        for ms in [30.0, 100.0, 200.0, 290.0] {
            let mut gate = gate.clone();
            for _ in 0..(ms * RATE / 1000.0) as usize {
                gate.process_frame(&mut [0.0, 0.0], None);
            }
            let shown = at(&line, SHIFT + 50.0 + ms);
            assert!((shown - db(gate.gain())).abs() < 0.8, "{ms} ms: {shown} and {}", db(gate.gain()));
        }
    }

    #[test]
    fn a_gate_is_open_as_far_as_its_gain_says() {
        let mut inputs = CurveInputs::new(Axis::Linear { min: 0.0, max: 1.0 })
            .with("range", 40.0)
            .with("threshold", -20.0)
            .with("hysteresis", 5.0);
        let feed = frame::surface::runtime::FeedValues {
            values: vec![0.0, -20.0, -40.0].into(),
            band: None,
        };
        inputs.feeds.insert("reduction".into(), feed);
        let all = gate_history(&inputs);
        assert_eq!(series(all.clone(), "open"), [(0.0, 1.0), (0.5, 0.5), (1.0, 0.0)]);
        assert_eq!(series(all, "closes"), [(0.0, -25.0), (1.0, -25.0)]);
    }

    #[test]
    fn a_limiter_holds_a_steady_peak_where_it_is_drawn() {
        for character in [0.0, 0.5, 1.0] {
            let inputs = CurveInputs::new(Axis::Linear { min: -30.0, max: 12.0 })
                .with("ceiling", -3.0)
                .with("character", character * 100.0);
            let line = series(limiter_curve(&inputs), "curve");
            for level in [-12.0, -4.0, 6.0] {
                let mut limiter = Limiter::new(
                    48_000.0,
                    Limits {
                        ceiling_db: -3.0,
                        character,
                        true_peak: false,
                        ..Limits::default()
                    },
                );
                let peak = 10.0_f64.powf(level / 20.0);
                let (mut left, mut right) = (vec![peak; 9600], vec![peak; 9600]);
                limiter.process(&mut left, &mut right);
                let heard = db(left[9599]);
                assert!((at(&line, level) - heard).abs() < 0.2, "{character}, {level} dB: {heard}");
            }
        }
    }

    #[test]
    fn a_deesser_takes_from_the_highs_only_or_from_all() {
        let hz = || {
            CurveInputs::new(Axis::Log {
                f_min: 100.0,
                f_max: 20_000.0,
            })
            .with("split", 5000.0)
            .with("range", 8.0)
        };
        let split = series(deesser_cut(&hz()), "most");
        assert!(at(&split, 200.0) > -0.1 && at(&split, 19_000.0) < -6.5);
        let whole = series(deesser_cut(&hz().with("band", 0.0)), "most");
        assert!(whole.iter().all(|p| (p.1 + 8.0).abs() < 1e-9));
        let still = series(deesser_cut(&hz()), "now");
        assert!(still.iter().all(|p| p.1.abs() < 1e-9), "nothing is taken while nothing plays");
    }

    #[test]
    fn a_hit_stands_out_and_what_is_left_of_it_goes() {
        let times = CurveInputs::new(Axis::Log { f_min: 1.0, f_max: 2000.0 })
            .with("shift", 1.5)
            .with("attack", 9.0)
            .with("sustain", -12.0);
        let all = transient_hit(&times);
        let gain = series(all.clone(), "gain");
        assert!(at(&gain, 2.5) > 5.0, "the hit: {}", at(&gain, 2.5));
        assert!(at(&gain, 400.0) < -9.0, "what is left of it: {}", at(&gain, 400.0));
        let (before, after) = (series(all.clone(), "before"), series(all, "after"));
        assert!((at(&after, 60.0) - at(&before, 60.0) - at(&gain, 60.0)).abs() < 0.01);
        let still = CurveInputs::new(Axis::Log { f_min: 1.0, f_max: 2000.0 });
        assert!(series(transient_hit(&still), "gain").iter().all(|p| p.1 == 0.0));
    }
}
