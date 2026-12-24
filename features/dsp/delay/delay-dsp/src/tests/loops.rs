//! The loop's own effects ([`crate::loop_fx`], [`crate::loop_filter`]) and
//! the placed taps, on every machine: what they do to each repeat, that the
//! drawn curve is what the filters do, and that no setting runs away.

use core::f64::consts::TAU;

use delay::DelayStyle;
use delay::filters::{BANDS, Band, Routing, SLOPES, Shape};
use dsp_core::audio::{AudioConfig, Processor};

use crate::chain::DelayChain;
use crate::loop_filter::{Bank, response};
use crate::loop_fx::{CEILING, LoopFx, Settings, saturate};
use crate::smear::Smear;
use crate::taps::Placed;

const RATE: f64 = 48_000.0;
const CONFIG: AudioConfig = AudioConfig {
    sample_rate: RATE,
    max_buffer_size: 512,
};

fn off() -> [Band; BANDS] {
    core::array::from_fn(Band::new)
}

fn band(shape: Shape, hz: f64, gain_db: f64, q: f64, slope: usize) -> Band {
    Band {
        on: true,
        shape,
        hz,
        gain_db,
        q,
        slope,
        pan: 0.0,
    }
}

/// How much of `hz` is in `sound`, as an impulse response's gain.
fn gain_at(sound: &[f64], hz: f64) -> f64 {
    let (re, im) = sound.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, x)| {
        let w = TAU * hz * n as f64 / RATE;
        (re + x * w.cos(), im - x * w.sin())
    });
    re.hypot(im)
}

/// How loud a tone at `hz` is in `sound`, 0 to 1 (its amplitude).
fn tone(sound: &[f64], hz: f64) -> f64 {
    let n = sound.len() as f64;
    let windowed: Vec<f64> = sound
        .iter()
        .enumerate()
        .map(|(k, x)| x * (1.0 - (TAU * k as f64 / n).cos()))
        .collect();
    gain_at(&windowed, hz) * 2.0 / n
}

/// The drawn curve is the filters' own: every shape at every slope, alone
/// and together in each routing, on each side.
#[test]
fn the_curve_a_panel_draws_is_what_the_filters_do() {
    let mut cases: Vec<([Band; BANDS], Routing)> = Vec::new();
    for shape in Shape::ALL {
        for slope in 0..SLOPES.len() {
            let mut bands = off();
            bands[2] = band(shape, 900.0, 7.0, 1.3, slope);
            cases.push((bands, Routing::Serial));
        }
    }
    for routing in [Routing::Serial, Routing::Parallel, Routing::PerChannel] {
        let mut bands = off();
        bands[0] = band(Shape::LowCut, 150.0, 0.0, 0.7, 3);
        bands[1] = Band {
            pan: -0.4,
            ..band(Shape::Bell, 1_200.0, -9.0, 2.0, 1)
        };
        bands[2] = Band {
            pan: 0.7,
            ..band(Shape::BandPass, 2_500.0, 0.0, 1.0, 2)
        };
        bands[5] = band(Shape::HighShelf, 6_000.0, 5.0, 0.7, 0);
        cases.push((bands, routing));
    }
    let hz: Vec<f64> = (0..40).map(|k| 30.0 * 600.0_f64.powf(f64::from(k) / 39.0)).collect();
    for (bands, routing) in cases {
        for ch in 0..2 {
            let mut bank = Bank::new(ch);
            bank.set(&bands, routing, RATE);
            bank.reset();
            let heard: Vec<f64> = (0..48_000).map(|n| bank.tick(if n == 0 { 1.0 } else { 0.0 })).collect();
            let mut drawn = vec![0.0; hz.len()];
            response(&bands, routing, ch, RATE, &hz, &mut drawn);
            for (hz, drawn) in hz.iter().zip(drawn) {
                let played = 20.0 * gain_at(&heard, *hz).max(1e-10).log10();
                if played.max(drawn) > -90.0 {
                    assert!(
                        (played - drawn).abs() < 0.05,
                        "{:?} {routing:?} side {ch} at {hz:.0} Hz: plays {played:.2} dB, draws {drawn:.2}",
                        bands[2]
                    );
                }
            }
        }
    }
}

#[test]
fn a_cut_falls_by_its_slope_and_a_shelf_and_a_bell_reach_their_gain() {
    for (at, slope) in SLOPES.iter().enumerate() {
        for (shape, near, far) in [(Shape::HighCut, 800.0, 1_600.0), (Shape::LowCut, 125.0, 62.5)] {
            let mut bands = off();
            bands[0] = band(
                shape,
                if shape == Shape::HighCut { 100.0 } else { 1_000.0 },
                0.0,
                delay::filters::DEFAULT_Q,
                at,
            );
            let mut db = [0.0; 2];
            response(&bands, Routing::Serial, 0, RATE, &[near, far], &mut db);
            assert!(
                (db[0] - db[1] - f64::from(*slope)).abs() < 0.4,
                "{shape:?} {slope} dB: falls {:.1} an octave",
                db[0] - db[1]
            );
        }
        for (shape, hz) in [(Shape::LowShelf, 20.0), (Shape::HighShelf, 20_000.0), (Shape::Bell, 1_000.0)] {
            let mut bands = off();
            bands[0] = band(shape, 1_000.0, -9.0, 0.7, at);
            let mut db = [0.0];
            response(&bands, Routing::Serial, 0, RATE, &[hz], &mut db);
            assert!((db[0] + 9.0).abs() < 0.3, "{shape:?} {slope} dB reaches {:.2}", db[0]);
        }
    }
}

/// The filters glide: a knob turned hard under a steady tone never clicks.
#[test]
fn turning_a_filter_does_not_click() {
    let mut bank = Bank::new(0);
    let mut bands = off();
    let mut before = [0.0; 2];
    let mut worst = 0.0_f64;
    for n in 0..48_000 {
        match n {
            8_000 => bands[0] = band(Shape::HighCut, 400.0, 0.0, 0.7, 1),
            16_000 => bands[0].hz = 8_000.0,
            24_000 => bands[0].shape = Shape::LowCut,
            32_000 => bands[0].slope = 5,
            40_000 => bands[0].on = false,
            _ => {}
        }
        if n % 512 == 0 || n % 8_000 == 0 {
            bank.set(&bands, Routing::Serial, RATE);
        }
        let y = bank.tick((TAU * 500.0 * f64::from(n) / RATE).sin() * 0.5);
        if n > 2 {
            // A 500 Hz tone's second difference is 0.0021 at most.
            worst = worst.max((y - 2.0 * before[0] + before[1]).abs());
        }
        before = [y, before[0]];
    }
    assert!(worst < 0.02, "a click of {worst}");
    assert!(!bank.active(), "off and faded: out of the way");
}

#[test]
fn the_loop_is_transparent_until_it_is_pushed_and_never_passes_its_ceiling() {
    assert_eq!((saturate(0.5), saturate(-0.79)), (0.5, -0.79));
    for x in [1.0, 5.0, 1e6] {
        assert!(saturate(x) < CEILING + 1e-12 && saturate(x) > 0.8);
        assert_eq!(saturate(-x), -saturate(x));
    }
}

fn chain(style: DelayStyle, time_ms: f64, feedback: f64, set: impl Fn(&mut DelayChain)) -> DelayChain {
    let mut chain = DelayChain::new();
    chain.set_style(style);
    for engine in [&mut chain.delay_l, &mut chain.delay_r] {
        engine.time_ms = time_ms;
        engine.feedback = feedback;
        engine.hicut_freq = 20_000.0;
    }
    chain.mix = 1.0;
    chain.lr_offset_ms = 0.0;
    set(&mut chain);
    chain.update(CONFIG);
    chain.reset();
    chain.update(CONFIG);
    chain
}

fn play(chain: &mut DelayChain, sound: [&[f64]; 2]) -> [Vec<f64>; 2] {
    let [mut left, mut right] = sound.map(<[f64]>::to_vec);
    for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
        chain.process(l, r);
    }
    [left, right]
}

/// `length` samples of silence with 40 ms of a soft-edged tone at `hz`.
fn burst(length: usize, hz: f64) -> Vec<f64> {
    (0..length)
        .map(|n| {
            let n = n as f64;
            if n < 1_920.0 {
                (TAU * hz * n / RATE).sin() * 0.4 * (core::f64::consts::PI * n / 1_920.0).sin()
            } else {
                0.0
            }
        })
        .collect()
}

fn part(sound: &[f64], ms: f64) -> &[f64] {
    let at = (ms * 48.0) as usize;
    &sound[at..at + 1_920]
}

fn loudness(sound: &[f64]) -> f64 {
    sound.iter().map(|x| x * x).sum::<f64>().sqrt()
}

/// Every trip round filters again: a bell 6 dB down at the tone takes 6 dB
/// off the first repeat, 12 off the second, on top of the feedback.
#[test]
fn every_repeat_is_filtered_once_more_than_the_last() {
    let sound = burst(60_000, 1_000.0);
    let mut plain = chain(DelayStyle::Clean, 200.0, 0.8, |_| {});
    let mut cut = chain(DelayStyle::Clean, 200.0, 0.8, |c| {
        c.in_loop.bands[0] = band(Shape::Bell, 1_000.0, -6.0, 0.3, 1)
    });
    let [plain, _] = play(&mut plain, [&sound, &sound]);
    let [cut, _] = play(&mut cut, [&sound, &sound]);
    for trip in 1..=4 {
        let ms = 200.0 * f64::from(trip);
        let down = 20.0 * (tone(part(&cut, ms), 1_000.0) / tone(part(&plain, ms), 1_000.0)).log10();
        assert!((down + 6.0 * f64::from(trip)).abs() < 0.6, "repeat {trip} is {down:.2} dB down");
    }
}

#[test]
fn a_ping_pong_starts_on_its_side_and_only_crosses() {
    let sound = burst(48_000, 700.0);
    for (style, starts_right) in [
        (DelayStyle::Clean, false),
        (DelayStyle::Clean, true),
        (DelayStyle::MultiTap, false),
        (DelayStyle::Filter, true),
    ] {
        let mut chain = chain(style, 200.0, 0.7, |c| {
            c.in_loop.ping_pong = true;
            c.starts_right = starts_right;
        });
        let heard = play(&mut chain, [&sound, &sound]);
        for trip in 0..4 {
            let ms = 200.0 * f64::from(trip + 1);
            let on = (trip as usize + usize::from(starts_right)) % 2;
            let (near, far) = (loudness(part(&heard[on], ms)), loudness(part(&heard[1 - on], ms)));
            // The multi-tap's quarters fill both sides between: its own
            // last tap is still louder on the side the loop is on.
            let clear = if style == DelayStyle::MultiTap { 0.95 } else { 0.05 };
            assert!(
                near > 0.1 && far < near * clear || style == DelayStyle::MultiTap && trip > 0,
                "{style:?} repeat {trip}: {near:.3} on {on}, {far:.3} on the other"
            );
        }
    }
}

#[test]
fn what_comes_back_crosses_and_turns_over() {
    let sound = burst(48_000, 700.0);
    let silence = vec![0.0; sound.len()];
    // Only the left plays: half of each repeat goes over.
    let mut crossed = chain(DelayStyle::Clean, 200.0, 0.8, |c| c.in_loop.cross = 0.25);
    let [left, right] = play(&mut crossed, [&sound, &silence]);
    assert!(loudness(part(&right, 200.0)) < 1e-6);
    let (own, over) = (loudness(part(&left, 400.0)), loudness(part(&right, 400.0)));
    assert!((over / own - 1.0 / 3.0).abs() < 0.01, "a quarter over, three left: {over} of {own}");
    // Turned over, the second repeat is the first one's negative.
    let mut turned = chain(DelayStyle::Clean, 200.0, 0.8, |c| c.in_loop.invert = [true, false]);
    let [left, right] = play(&mut turned, [&sound, &sound]);
    let product = |s: &[f64]| part(s, 200.0).iter().zip(part(s, 400.0)).map(|(a, b)| a * b).sum::<f64>();
    assert!(product(&left) < -0.1 && product(&right) > 0.1);
}

/// Twice what went in comes back, through every shape boosted, on every
/// machine: it saturates and stays under twice the ceiling (a machine adds
/// up its heads after the loop), and it's still going at the end.
#[test]
fn nothing_runs_away_at_twice_the_feedback() {
    let mut seed = 7_u32;
    let noise: Vec<f64> = (0..24_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 16) / 65_536.0 - 0.5
        })
        .chain(core::iter::repeat_n(0.0, 96_000))
        .collect();
    for style in (0..DelayStyle::COUNT).map(DelayStyle::from_index) {
        for routing in [Routing::Serial, Routing::Parallel, Routing::PerChannel] {
            let mut chain = chain(style, 250.0, 2.0, |c| {
                c.in_loop.pushed = true;
                c.in_loop.routing = routing;
                c.in_loop.cross = 0.3;
                c.in_loop.bands[0] = band(Shape::Bell, 300.0, 24.0, 8.0, 3);
                c.in_loop.bands[1] = band(Shape::HighCut, 3_000.0, 0.0, 24.0, 5);
                c.in_loop.bands[2] = band(Shape::LowShelf, 200.0, 24.0, 0.7, 2);
                c.in_loop.diffusion = 0.7;
            });
            let heard = play(&mut chain, [&noise, &noise]);
            let peak = heard.iter().flatten().fold(0.0_f64, |p, x| p.max(x.abs()));
            assert!(
                heard.iter().flatten().all(|x| x.is_finite()) && peak < 12.0,
                "{style:?} {routing:?} reaches {peak}"
            );
            if style != DelayStyle::Reverb {
                assert!(loudness(&heard[0][96_000..]) > 1.0, "{style:?} {routing:?} died");
            }
        }
    }
}

/// Frozen, the loop holds what it has however it was coloured: filters,
/// shift, cross and turn-over all stand aside, and its level stays.
#[test]
fn a_frozen_loop_keeps_its_sound() {
    for ping_pong in [false, true] {
        let mut chain = chain(DelayStyle::Clean, 200.0, 0.7, |c| {
            c.in_loop.ping_pong = ping_pong;
            c.in_loop.bands[0] = band(Shape::HighCut, 900.0, 0.0, 0.7, 3);
            c.in_loop.pitch = 7.0;
            c.in_loop.invert = [true, false];
        });
        let sound = burst(4_800, 500.0);
        play(&mut chain, [&sound, &sound]);
        chain.freeze = true;
        chain.update(CONFIG);
        let hush = vec![0.0; 19_200];
        // Two trips to settle, then 20 more; what goes in is ignored.
        play(&mut chain, [&hush, &hush]);
        let level = |heard: &[Vec<f64>; 2]| loudness(&heard[0]).hypot(loudness(&heard[1]));
        let first = level(&play(&mut chain, [&hush, &hush]));
        for _ in 0..10 {
            let loud = burst(19_200, 1_000.0);
            play(&mut chain, [&loud, &loud]);
        }
        let last = level(&play(&mut chain, [&hush, &hush]));
        let drift = 20.0 * (last / first).log10();
        assert!(
            first > 0.5 && drift.abs() < 0.5,
            "ping-pong {ping_pong}: {first:.2} drifts {drift:.2} dB"
        );
    }
}

#[test]
fn a_loop_ringing_by_itself_is_faded_out_once_its_input_is_silent() {
    let ring = |auto_mute: bool| {
        let mut chain = chain(DelayStyle::Clean, 100.0, 0.9, |c| {
            c.in_loop.auto_mute = auto_mute;
            c.in_loop.bands[0] = band(Shape::Bell, 1_000.0, 18.0, 4.0, 1);
        });
        let mut sound = burst(48_000 * 4, 1_000.0);
        // The input comes back for the last second.
        for (n, x) in burst(48_000, 1_000.0).into_iter().enumerate() {
            sound[48_000 * 3 + n] = x;
        }
        let [left, _] = play(&mut chain, [&sound, &sound]);
        (loudness(&left[48_000 * 2..48_000 * 3]), loudness(&left[48_000 * 3..]))
    };
    assert!(ring(false).0 > 50.0, "left alone it rings");
    let (silent, back) = ring(true);
    assert!(silent < 1e-3, "muted: {silent}");
    assert!(back > 1.0, "and it opens for the next sound: {back}");
}

/// The loudest frequency in `sound`, to a hundredth.
fn loudest_hz(sound: &[f64]) -> f64 {
    (0..350)
        .map(|k| 100.0 * 1.01_f64.powi(k))
        .map(|hz| (tone(sound, hz), hz))
        .fold((0.0, 0.0), |best, now| if now.0 > best.0 { now } else { best })
        .1
}

/// The tone's frequency in `sound`, from its zero crossings.
fn pitch(sound: &[f64]) -> f64 {
    let ups: Vec<f64> = sound
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(n, w)| n as f64 - w[0] / (w[1] - w[0]))
        .collect();
    (ups.len() - 1) as f64 * RATE / (ups[ups.len() - 1] - ups[0])
}

/// In the loop every trip shifts again; after it, every repeat is shifted
/// once. The first repeat of a one-tap machine is still on time.
#[test]
fn a_shift_adds_up_in_the_loop_and_not_after_it() {
    // A long burst: the shifter's grains need a few of the tone's cycles.
    let mut sound = vec![0.0; 120_000];
    for (n, x) in sound.iter_mut().enumerate().take(9_600) {
        *x = (TAU * 220.0 * n as f64 / RATE).sin() * 0.3;
    }
    let middle = |heard: &[f64], trip: usize| loudest_hz(&heard[24_000 * trip + 2_400..24_000 * trip + 8_400]) / 220.0;
    let mut inside = chain(DelayStyle::Clean, 500.0, 0.9, |c| c.in_loop.pitch = 12.0);
    let [left, _] = play(&mut inside, [&sound, &sound]);
    for (trip, times) in [(1, 2.0), (2, 4.0), (3, 8.0)] {
        assert!(
            (middle(&left, trip) / times - 1.0).abs() < 0.04,
            "repeat {trip} is {} times the tone",
            middle(&left, trip)
        );
    }
    let start = left.iter().position(|x| x.abs() > 0.03).unwrap() as f64 / 48.0;
    assert!((start - 500.0).abs() < 25.0, "the first repeat starts at {start} ms");
    let mut after = chain(DelayStyle::Clean, 500.0, 0.9, |c| c.after.2 = 12.0);
    let [left, _] = play(&mut after, [&sound, &sound]);
    for trip in 1..=3 {
        assert!((middle(&left, trip) / 2.0 - 1.0).abs() < 0.04);
    }
}

/// A changed time bends a tone while it glides, or fades across and never
/// does.
#[test]
fn a_changed_time_bends_or_keeps_the_pitch() {
    let sound: Vec<f64> = (0..96_000).map(|n| (TAU * 440.0 * f64::from(n) / RATE).sin() * 0.4).collect();
    let farthest = |jumps: bool| {
        let mut chain = chain(DelayStyle::Clean, 200.0, 0.0, |c| c.time_jumps = jumps);
        let [first, _] = play(&mut chain, [&sound[..38_400], &sound[..38_400]]);
        for engine in [&mut chain.delay_l, &mut chain.delay_r] {
            engine.time_ms = 330.0;
        }
        chain.update(CONFIG);
        let [then, _] = play(&mut chain, [&sound[38_400..], &sound[38_400..]]);
        assert!(first[..9_000].iter().all(|x| x.abs() < 1e-9));
        // Twenty milliseconds at a time, leaving out the fade itself.
        then.chunks(960)
            .filter(|c| c.len() == 960 && c.chunks(120).all(|half| half.iter().fold(0.0_f64, |p, x| p.max(x.abs())) > 0.38))
            .map(|c| (pitch(c) / 440.0 - 1.0).abs())
            .fold(0.0, f64::max)
    };
    assert!(farthest(false) > 0.05, "a glide bends it");
    let kept = farthest(true);
    assert!(kept < 0.001, "a jump keeps it: {kept}");
}

/// The placed taps come at their shares of the time, on their sides, and
/// again on every trip round.
#[test]
fn placed_taps_play_at_their_time_level_and_side() {
    let sound = burst(48_000, 900.0);
    let mut chain = chain(DelayStyle::Clean, 400.0, 0.5, |c| {
        c.taps.on = true;
        c.taps.main = Placed {
            on: true,
            share: 1.0,
            level: 0.5,
            pan: 0.0,
        };
        c.taps.placed[0] = Placed {
            on: true,
            share: 0.25,
            level: 1.0,
            pan: -1.0,
        };
        c.taps.placed[6] = Placed {
            on: true,
            share: 0.6,
            level: 0.5,
            pan: 1.0,
        };
    });
    let one = loudness(part(&sound, 0.0));
    let [left, right] = play(&mut chain, [&sound, &sound]);
    let at = |ms: f64| [loudness(part(&left, ms)) / one, loudness(part(&right, ms)) / one];
    let full = core::f64::consts::SQRT_2;
    for (ms, want) in [
        (100.0, [full, 0.0]),
        (240.0, [0.0, 0.5 * full]),
        (400.0, [0.5, 0.5]),
        (500.0, [0.5 * full, 0.0]),
        (640.0, [0.0, 0.25 * full]),
        (800.0, [0.25, 0.25]),
    ] {
        let heard = at(ms);
        assert!(
            (heard[0] - want[0]).abs() < 0.02 && (heard[1] - want[1]).abs() < 0.02,
            "at {ms} ms: {heard:?}, not {want:?}"
        );
    }
}

/// Everything back where it was is the plain chain again, bit for bit in
/// its path: nothing keeps running.
#[test]
fn a_loop_set_back_to_nothing_steps_aside() {
    let mut fx = LoopFx::new();
    assert!(!fx.active(false));
    fx.set(
        &Settings {
            cross: 0.5,
            pitch: 3.0,
            ..Settings::default()
        },
        RATE,
        200.0,
    );
    assert!(fx.active(false));
    fx.set(&Settings::default(), RATE, 200.0);
    for _ in 0..4_800 {
        fx.active(false);
        fx.begin(0.0);
        for ch in 0..2 {
            fx.record(ch, 0.1, 0.0, 0.0, 0.0);
        }
    }
    assert!(!fx.active(false));
}

/// The smear moves sound about in time and nothing else: every frequency
/// comes out as loud as it went in, at every size, on both sides.
#[test]
fn the_smear_leaves_every_frequency_as_loud_as_it_was() {
    let mut worst = 0.0_f64;
    for right in [false, true] {
        for size in [0.0, 0.5, 1.0] {
            let mut smear = Smear::new(right, RATE);
            smear.set_size(size, false);
            let heard: Vec<f64> = (0..480_000).map(|n| smear.tick(if n == 0 { 1.0 } else { 0.0 })).collect();
            for hz in [0.0, 20.0, 57.0, 103.0, 440.0, 1_000.0, 2_900.0, 6_000.0, 15_000.0] {
                let db = 20.0 * gain_at(&heard, hz).log10();
                worst = worst.max(db.abs());
                assert!(db.abs() < 0.01, "size {size}, right {right}: {db:.2} dB at {hz} Hz");
            }
        }
    }
    eprintln!("the smear is within {worst:.3} dB of level");
}
