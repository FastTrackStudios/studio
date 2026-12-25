//! The chain's controls around the tail: the decay rate over everything,
//! the EQ after the tail (slopes, placement, its level kept), freeze, the
//! ducker and the gate.

use dsp_core::audio::prng::XorShift32;
use dsp_core::audio::{AudioConfig, Processor as _};
use reverb::AlgorithmType;
use reverb::profiles::{PROFILES, Profile};

use crate::ReverbChain;
use crate::chain::{Placement, PostEqBand};
use crate::post_eq::PostEq;

const RATE: f64 = 48_000.0;
const SECOND: usize = 48_000;

fn chain(profile: &Profile, set: impl Fn(&mut ReverbChain)) -> ReverbChain {
    let mut chain = ReverbChain::new();
    chain.set_algorithm_variant(profile.algorithm, profile.variant);
    chain.mix = 1.0;
    chain.params.modulation = 0.2;
    if profile.algorithm == AlgorithmType::Magneto {
        chain.predelay_ms = 80.0;
    }
    set(&mut chain);
    chain.update(AudioConfig {
        sample_rate: RATE,
        max_buffer_size: 512,
    });
    chain.reset();
    chain
}

fn profile(id: &str) -> &'static Profile {
    PROFILES.iter().find(|p| p.id == id).expect("a profile")
}

fn power(x: &[f64]) -> f64 {
    x.iter().map(|x| x * x).sum::<f64>() / x.len().max(1) as f64
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-30).log10()
}

/// `frames` of noise at `level` (silence at 0) through `chain`.
fn play(chain: &mut ReverbChain, noise: &mut XorShift32, frames: usize, level: f64) -> [Vec<f64>; 2] {
    let mut left: Vec<f64> = (0..frames).map(|_| noise.next_bipolar() * level).collect();
    let mut right: Vec<f64> = (0..frames).map(|_| noise.next_bipolar() * level).collect();
    for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
        chain.process(l, r);
    }
    [left, right]
}

#[test]
fn the_decay_rate_multiplies_the_tail() {
    for profile in PROFILES.iter().filter(|p| p.algorithm != AlgorithmType::Reflections) {
        let told = |rate: f64| {
            f64::from(
                chain(profile, |c| {
                    c.params.decay = 0.5;
                    c.decay_rate = rate;
                })
                .tail()
                .overall,
            )
        };
        let (half, as_set, twice) = (told(0.5), told(1.0), told(2.0));
        println!("{:<18} {as_set:6.2} s: x0.5 {half:6.2} s, x2 {twice:6.2} s", profile.id);
        assert!(half <= as_set && as_set <= twice && twice.is_finite(), "{}", profile.id);
        assert!(
            half < 0.85 * as_set || twice > 1.2 * as_set,
            "{}: the rate does nothing",
            profile.id
        );
    }
}

#[test]
fn freeze_holds_the_tail_and_takes_nothing_in() {
    // Every looped engine holds; one with no loop (an impulse response, a
    // handful of reflections, a window) has nothing to hold and dies away.
    for profile in PROFILES {
        let mut chain = chain(profile, |c| c.params.decay = 0.5);
        let mut noise = XorShift32::new(0x77aa_3311);
        play(&mut chain, &mut noise, SECOND, 0.1);
        chain.freeze = true;
        chain.update_params();
        play(&mut chain, &mut noise, SECOND, 0.0);
        let [early, _] = play(&mut chain, &mut noise, SECOND, 0.0);
        play(&mut chain, &mut noise, 6 * SECOND, 0.0);
        let [late, _] = play(&mut chain, &mut noise, SECOND, 0.0);
        println!("{:<18} {:6.1} dB in 7 s", profile.id, db(power(&late) / power(&early)));
        assert!(power(&late) <= power(&early) * 1.6, "{} grows when held", profile.id);
        if profile.decay_bands() {
            // The driven spring loses its top as it goes round.
            assert!(db(power(&late) / power(&early)) > -14.0, "{} doesn't hold", profile.id);
        }
        // Let go, it rings out as before.
        chain.freeze = false;
        chain.update_params();
        play(&mut chain, &mut noise, 20 * SECOND, 0.0);
        let [after, _] = play(&mut chain, &mut noise, SECOND / 2, 0.0);
        assert!(
            power(&after) < power(&early) * 0.3 || power(&after) < 1e-12,
            "{} still holds: {} dB",
            profile.id,
            db(power(&after) / power(&early))
        );
    }
}

/// `eq`'s gain on a sine at `hz` in (`left`, `right`), dB each side.
fn gains(bands: &[PostEqBand], hz: f64, input: (f64, f64)) -> (f64, f64) {
    let mut all = [PostEqBand::default(); crate::chain::POST_EQ_BANDS];
    for (band, set) in all.iter_mut().zip(bands) {
        *band = *set;
    }
    let mut eq = PostEq::new();
    eq.set(&all, RATE);
    let compensation = eq.compensation();
    let (mut left, mut right) = (0.0, 0.0);
    for n in 0..2 * SECOND {
        let x = (core::f64::consts::TAU * hz * n as f64 / RATE).sin();
        let (l, r) = eq.tick(x * input.0, x * input.1);
        if n >= SECOND {
            left += l * l;
            right += r * r;
        }
    }
    let of = |power: f64| db(power / SECOND as f64 * 2.0 / (compensation * compensation));
    (of(left), of(right))
}

#[test]
fn a_cut_falls_at_its_slope_and_is_3_db_down_at_its_corner() {
    for slope_db in [6, 12, 18, 24, 30, 36, 48, 72, 96] {
        for (shape, corner, octave_down) in [(3, 2000.0, 1000.0), (4, 500.0, 1000.0)] {
            let cut = PostEqBand {
                shape,
                freq_hz: corner,
                slope_db,
                ..PostEqBand::default()
            };
            let (at_corner, _) = gains(&[cut], corner, (1.0, 1.0));
            assert!(
                (at_corner + 3.01).abs() < 0.1,
                "{slope_db} dB/oct shape {shape}: {at_corner} dB at its corner"
            );
            // An octave on, a Butterworth is down 10·log10(1 + 4^order).
            let (down, _) = gains(&[cut], octave_down, (1.0, 1.0));
            let ideal = -db(4.0_f64.powf(f64::from(slope_db) / 6.0) + 1.0);
            assert!(
                (down - ideal).abs() < 0.12 * -ideal,
                "{slope_db} dB/oct shape {shape}: {down} dB an octave on, not {ideal}"
            );
        }
    }
}

#[test]
fn a_band_shapes_only_the_part_it_is_placed_on() {
    let bell = |placement| PostEqBand {
        gain_db: 12.0,
        placement,
        ..PostEqBand::default()
    };
    let close = |got: (f64, f64), want: (f64, f64)| (got.0 - want.0).abs() < 0.05 && (got.1 - want.1).abs() < 0.05;
    let middle = (1.0, 1.0);
    let sides = (1.0, -1.0);
    for (placement, on_middle, on_sides) in [
        (Placement::Stereo, (12.0, 12.0), (12.0, 12.0)),
        (Placement::Left, (12.0, 0.0), (12.0, 0.0)),
        (Placement::Right, (0.0, 12.0), (0.0, 12.0)),
        (Placement::Mid, (12.0, 12.0), (0.0, 0.0)),
        (Placement::Side, (0.0, 0.0), (12.0, 12.0)),
    ] {
        let (m, s) = (gains(&[bell(placement)], 1000.0, middle), gains(&[bell(placement)], 1000.0, sides));
        assert!(
            close(m, on_middle) && close(s, on_sides),
            "{placement:?}: {m:?} in the middle, {s:?} at the sides"
        );
    }
}

#[test]
fn the_reverb_stays_as_loud_whatever_the_bands_do() {
    // Pink noise: the same power in every octave, which is what the
    // compensation assumes.
    let level = |bands: [PostEqBand; 6]| {
        let mut eq = PostEq::new();
        eq.set(&bands, RATE);
        let mut noise = XorShift32::new(0x1357_2468);
        let mut pink = [[0.0_f64; 3]; 2];
        let mut total = 0.0;
        for _ in 0..4 * SECOND {
            let [l, r] = core::array::from_fn(|side| {
                let white = noise.next_bipolar();
                let [a, b, c] = &mut pink[side];
                *a = 0.997_65_f64.mul_add(*a, white * 0.099_046_0);
                *b = 0.963_00_f64.mul_add(*b, white * 0.296_516_4);
                *c = 0.570_00_f64.mul_add(*c, white * 1.052_691_3);
                *a + *b + *c + white * 0.1848
            });
            let (l, r) = eq.tick(l, r);
            total += l.mul_add(l, r * r);
        }
        db(total)
    };
    let flat = level([PostEqBand::default(); 6]);
    let with = |set: &[PostEqBand]| {
        let mut bands = [PostEqBand::default(); 6];
        for (band, set) in bands.iter_mut().zip(set) {
            *band = *set;
        }
        level(bands) - flat
    };
    let bell = PostEqBand {
        gain_db: 6.0,
        q: 0.5,
        ..PostEqBand::default()
    };
    for (what, bands) in [
        ("a bell", vec![bell]),
        (
            "a bell on the sides",
            vec![PostEqBand {
                placement: Placement::Side,
                ..bell
            }],
        ),
        ("a cut bell", vec![PostEqBand { gain_db: -6.0, ..bell }]),
        (
            "a low cut of 48 dB",
            vec![PostEqBand {
                shape: 3,
                freq_hz: 100.0,
                slope_db: 48,
                ..PostEqBand::default()
            }],
        ),
    ] {
        let moved = with(&bands);
        println!("{what}: {moved:+.2} dB");
        // A steep cut's far side is taken as 24 dB down, as the display
        // draws it, so the mean over the octaves gives a little back.
        assert!(moved.abs() < 3.5, "{what} moves the level {moved} dB");
    }
    // Off, it isn't there.
    assert!(with(&[PostEqBand { on: false, ..bell }]).abs() < 1e-9);
}

/// How sharp the sharpest corner in `x` is.
fn corner(x: &[f64]) -> f64 {
    x.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f64::max)
}

/// A band's gain dragged while the reverb rings: no click at each move, in
/// its own filter or in one that isn't touched.
#[test]
fn an_eq_band_dragged_doesnt_click() {
    let mut bands = [PostEqBand::default(); crate::chain::POST_EQ_BANDS];
    bands[0] = PostEqBand {
        shape: 3,
        freq_hz: 150.0,
        slope_db: 24,
        ..PostEqBand::default()
    };
    bands[1].gain_db = 3.0;
    let mut eq = PostEq::new();
    let mut heard = Vec::new();
    for n in 0..SECOND {
        if n % 480 == 0 {
            // From half way in.
            bands[1].gain_db = 3.0 + (n.saturating_sub(SECOND / 2) / 480) as f64 * 0.1;
            eq.set(&bands, RATE);
        }
        let x = (core::f64::consts::TAU * 200.0 * n as f64 / RATE).sin();
        heard.push(eq.tick(x, x).0);
    }
    let (still, dragged) = (corner(&heard[SECOND / 4..SECOND / 2]), corner(&heard[SECOND / 2..]));
    assert!(dragged < 4.0 * still, "{dragged} against {still}");
}

/// The pre-delay turned while it plays: the tail moves without a click.
#[test]
fn the_pre_delay_turned_doesnt_click() {
    let mut chain = chain(profile("hall_concert"), |c| {
        c.predelay_ms = 20.0;
        c.params.modulation = 0.0;
    });
    let mut n = 0;
    let mut tone = |chain: &mut ReverbChain, frames: usize| {
        let mut left: Vec<f64> = (n..n + frames)
            .map(|n| 0.5 * (core::f64::consts::TAU * 110.0 * n as f64 / RATE).sin())
            .collect();
        n += frames;
        let mut right = left.clone();
        for (left, right) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
            chain.process(left, right);
        }
        left
    };
    tone(&mut chain, 2 * SECOND);
    let still = corner(&tone(&mut chain, SECOND / 2));
    chain.predelay_ms = 93.0;
    chain.update_params();
    let turned = corner(&tone(&mut chain, SECOND / 2));
    assert!(turned < 4.0 * still, "{turned} against {still}");
}

#[test]
fn the_gate_shuts_the_tail_a_hold_after_the_input_stops() {
    let mut chain = chain(profile("hall_concert"), |c| {
        c.gate = true;
        c.gate_hold_ms = 300.0;
        c.predelay_ms = 0.0;
    });
    let mut noise = XorShift32::new(0x0bad_cafe);
    for level in [0.3, 0.01] {
        play(&mut chain, &mut noise, SECOND, level);
        let [tail, _] = play(&mut chain, &mut noise, SECOND, 0.0);
        let at = |ms: usize| power(&tail[ms * 48..(ms + 20) * 48]);
        // The input's own level takes 20 ms to be 12 dB down.
        assert!(db(at(280) / at(20)) > -20.0, "still open at 280 ms: {} dB", db(at(280) / at(20)));
        assert!(db(at(550) / at(20)) < -90.0, "shut by 550 ms: {} dB", db(at(550) / at(20)));
    }
    // It opens again with the next sound.
    let [again, _] = play(&mut chain, &mut noise, SECOND, 0.3);
    assert!(power(&again[SECOND / 2..]) > 1e-6);
}

#[test]
fn a_gate_turned_off_lets_the_tail_back_without_a_step() {
    let mut chain = chain(profile("plate_classic"), |c| {
        c.gate = true;
        c.gate_hold_ms = 10.0;
        c.params.decay = 0.8;
    });
    let mut noise = XorShift32::new(0x5eed_5eed);
    play(&mut chain, &mut noise, SECOND, 0.3);
    play(&mut chain, &mut noise, SECOND / 2, 0.0);
    chain.gate = false;
    chain.update_params();
    let [tail, _] = play(&mut chain, &mut noise, SECOND / 4, 0.0);
    assert!(
        tail[0].abs() < 0.1 * tail.iter().fold(0.0_f64, |p, x| p.max(x.abs())),
        "it starts from shut"
    );
    assert!(power(&tail[4800..]) > 1e-8, "the tail is back");
}

#[test]
fn ducking_takes_the_reverb_down_while_something_plays() {
    let wet = |amount: f64| {
        let mut chain = chain(profile("hall_concert"), |c| c.duck_amount = amount);
        let mut noise = XorShift32::new(0x2222_1111);
        let [l, _] = play(&mut chain, &mut noise, 2 * SECOND, 0.5);
        power(&l[SECOND..])
    };
    let half = db(wet(0.5) / wet(0.0));
    assert!((-7.5..-4.0).contains(&half), "{half} dB at half");
    assert!(db(wet(1.0) / wet(0.0)) < -25.0);
}
