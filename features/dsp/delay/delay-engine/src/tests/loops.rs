//! What a panel draws of the delay is what it plays: the repeats against an
//! impulse through every machine that has single ones, the filters' curve,
//! the meters; and which changes need a new chain.

use audio::Audio;
use delay::{Repeat, id, numbered};
use processor::{Format, Rig};
use time::{Block, SampleRate};

use crate::{Delay, DelayController, DelayProcessor, Values};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// All wet, 200 ms a side, half back, the tone open, `more` on top.
fn set(profile: &str, more: &[(&str, f64)]) -> Values {
    let mut values = Values::default();
    let at = |id: &str| delay::position(id).unwrap_or_else(|| panic!("no {id}"));
    values.0[at(id::PROFILE)] = delay::profiles::profile_index(profile).expect("a profile") as f64;
    let plain = [
        (id::TIME_SYNC, 0.0),
        (id::TIME_LEFT, 200.0),
        (id::TIME_RIGHT, 200.0),
        (id::FEEDBACK, 0.5),
        (id::TONE, 1.0),
        (id::MIX, 1.0),
    ];
    for (id, value) in plain.iter().chain(more) {
        values.0[at(id)] = *value;
    }
    values
}

/// Play `seconds` of `sound` (frame to left and right).
fn play(delay: &mut DelayProcessor, seconds: f64, sound: impl Fn(usize) -> [f32; 2]) -> [Vec<f32>; 2] {
    let mut rig = Rig::new(delay, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    while (out[0].len() as f64) < seconds * 48_000.0 {
        rig.clear_inputs(FRAMES);
        let into = rig.input::<Audio>(0).unwrap();
        for channel in 0..2 {
            for (k, x) in into.channel_mut(channel).iter_mut().enumerate() {
                *x = sound(out[0].len() + k)[channel];
            }
        }
        rig.run(delay, &block);
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(channel)[..FRAMES as usize]);
        }
        block = block.next();
    }
    out
}

/// A soft click: 2 ms of a 1.5 kHz tone, which every machine lets through.
fn click(n: usize) -> [f32; 2] {
    if n >= 96 {
        return [0.0; 2];
    }
    let t = n as f32 / 96.0;
    [(core::f32::consts::TAU * 3.0 * t).sin() * (core::f32::consts::PI * t).sin() * 0.25; 2]
}

fn energy(sound: &[f32], from_ms: f64, to_ms: f64) -> f64 {
    let at = |ms: f64| ((ms * 48.0).max(0.0) as usize).min(sound.len());
    sound[at(from_ms)..at(to_ms)].iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()
}

/// Whether each mark is where the sound is, and as loud: `slack_ms` each
/// side of it, `slack_db` against the loudest mark.
fn marks_are_heard(profile: &str, more: &[(&str, f64)], slack_ms: f64, slack_db: f64) -> Result<(), String> {
    let values = set(profile, more);
    let marks: Vec<Repeat> = crate::repeats(&values, None, 900.0, 64);
    let (_, mut delay) = Delay::with_values(values, RATE, FRAMES);
    let heard = play(&mut delay, 1.0, click);
    if marks.len() < 3 {
        return Err(format!("{profile}: only {} marks", marks.len()));
    }
    let around = |ch: usize, ms: f64| energy(&heard[ch], ms - slack_ms, ms + 2.0 + slack_ms).sqrt();
    // Marks closer than the window are heard together.
    let drawn = |ch: usize, ms: f64| {
        marks
            .iter()
            .filter(|m| (m.time_ms[ch] - ms).abs() < slack_ms)
            .map(|m| m.level[ch] * if m.inverted[ch] { -1.0 } else { 1.0 })
            .sum::<f64>()
            .abs()
    };
    let (loudest, of) = marks
        .iter()
        .flat_map(|m| [0, 1].map(|ch| (drawn(ch, m.time_ms[ch]), around(ch, m.time_ms[ch]))))
        .fold((0.0, 1.0), |best, now| if now.0 > best.0 { now } else { best });
    let mut wrong = String::new();
    let mut all = [0.0; 2];
    for mark in &marks {
        for (ch, all) in all.iter_mut().enumerate() {
            *all += around(ch, mark.time_ms[ch]).powi(2);
            let want = drawn(ch, mark.time_ms[ch]) / loudest;
            let got = around(ch, mark.time_ms[ch]) / of;
            // A twentieth of the loudest either way is nothing to see.
            if (got - want).abs() > 0.05 && (20.0 * (got / want.max(1e-6)).log10()).abs() > slack_db {
                wrong += &format!(
                    "{profile} {more:?} side {ch} at {:.1} ms: drawn {want:.3}, heard {got:.3}\n",
                    mark.time_ms[ch]
                );
            }
        }
    }
    // And nothing much is heard where there's no mark.
    for ch in 0..2 {
        let total = energy(&heard[ch], 0.0, 890.0);
        if total > 1e-9 && all[ch] < 0.9 * total {
            wrong += &format!(
                "{profile} {more:?} side {ch}: {:.0}% of the sound has no mark\n",
                100.0 * (1.0 - all[ch] / total)
            );
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong) }
}

#[test]
fn the_repeats_drawn_are_the_repeats_heard() {
    let on = |id: &str, n: usize| numbered(id, n);
    let (tap_on, time, level, pan) = (on(id::TAP_ON, 3), on(id::TAP_TIME, 3), on(id::TAP_LEVEL, 3), on(id::TAP_PAN, 3));
    let taps: [(&str, f64); 5] = [(id::TAPS, 1.0), (&tap_on, 1.0), (&time, 0.4), (&level, 0.7), (&pan, -0.6)];
    let sides: [(&str, f64); 4] = [(id::CROSS, 0.3), (id::INVERT_LEFT, 1.0), (id::PAN, 0.4), (id::WIDTH, 1.5)];
    let mut wrong = String::new();
    for (profile, slack_ms, slack_db) in [
        ("digital", 1.0, 1.0),
        // Its filter sweeps over the repeats: their times, and roughly.
        ("filter", 3.0, 20.0),
        ("tape", 6.0, 6.0),
        // Its compander presses its own repeats, not the taps beside them.
        ("bbd", 6.0, 12.0),
        ("lofi", 4.0, 6.0),
        ("multitap", 3.0, 3.0),
        ("rhythm", 3.0, 3.0),
        ("drum", 6.0, 6.0),
    ] {
        for more in [
            &[][..],
            &taps,
            &sides,
            &[(id::STEREO, 1.0)],
            &[(id::STEREO, 2.0), (id::LINK, 0.0), (id::TIME_RIGHT, 130.0)],
        ] {
            if let Err(why) = marks_are_heard(profile, more, slack_ms, slack_db) {
                wrong += &why;
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// The repeats a delay is asked for with a tempo follow it.
#[test]
fn the_repeats_drawn_follow_the_tempo() {
    let values = Values::default();
    let first = |bpm| crate::repeats(&values, Some(bpm), 2_000.0, 1)[0].time_ms[0];
    assert!((first(120.0) - 250.0).abs() < 1e-6 && (first(90.0) - 333.333).abs() < 0.01);
}

#[test]
fn the_curve_is_the_filters_set() {
    let (on, gain) = (numbered(id::FILTER_ON, 3), numbered(id::FILTER_GAIN, 3));
    let values = set("digital", &[(&on, 1.0), (&gain, -12.0)]);
    let mut db = [0.0; 2];
    crate::filter_curve(&values, 0, 48_000.0, &[1_000.0, 20.0], &mut db);
    assert!((db[0] + 12.0).abs() < 0.05 && db[1].abs() < 0.1, "{db:?}");
    crate::filter_curve(&set("digital", &[]), 0, 48_000.0, &[1_000.0, 20.0], &mut db);
    assert_eq!(db, [0.0; 2]);
}

fn metered(more: &[(&str, f64)]) -> (DelayController, DelayProcessor) {
    Delay::with_values(set("digital", more), RATE, FRAMES)
}

/// The wet signal's level, spectrum and what went in, while somebody looks.
#[test]
fn the_meters_show_the_repeats_and_what_went_in() {
    let (controller, mut delay) = metered(&[(id::MIX, 0.0), (id::FEEDBACK, 0.0)]);
    let meters = controller.meters();
    // Nobody has looked yet: nothing is written.
    play(&mut delay, 0.5, |n| {
        [(core::f32::consts::TAU * 1_000.0 * n as f32 / 48_000.0).sin() * 0.5; 2]
    });
    assert_eq!(meters.wet(), [0.0; 2]);
    // A left-only tone, then 100 ms of nothing: the repeat is still on.
    play(&mut delay, 0.5, |n| {
        [
            if n < 19_200 {
                (core::f32::consts::TAU * (n % 48) as f32 / 48.0).sin() * 0.5
            } else {
                0.0
            },
            0.0,
        ]
    });
    let [left, right] = meters.wet();
    assert!(
        (left - 0.5).abs() < 0.03 && right < 0.52,
        "wet even with the mix all dry: {left} {right}"
    );
    let spectrum = meters.spectrum();
    let top = (0..spectrum.len()).max_by(|a, b| spectrum[*a].total_cmp(&spectrum[*b])).unwrap();
    assert!(
        (crate::meters::bin_hz(top) / 1_000.0 - 1.0).abs() < 0.06,
        "loudest at {} Hz: {spectrum:?}",
        crate::meters::bin_hz(top)
    );
    // Half of a left tone at a half: a quarter, -12 dB.
    assert!((spectrum[top] + 12.0).abs() < 1.0, "{} dB", spectrum[top]);
    assert!(meters.input_ago(50.0)[0] < 0.01 && (meters.input_ago(200.0)[0] - 0.5).abs() < 0.03);
    assert_eq!(meters.input_ago(1e9), [0.0; 2]);
}

/// Only another profile takes a new chain (and drops its repeats).
#[test]
fn only_a_new_machine_drops_the_repeats() {
    for profile in ["digital", "tape", "reverb_delay", "drum", "multitap", "spectral"] {
        let plain = set(profile, &[]);
        for (at, parameter) in delay::parameters().iter().enumerate().skip(1) {
            let mut turned = plain;
            turned.0[at] = parameter.plain(parameters::Normalized::new(0.9));
            assert!(!crate::rebuilds(&plain, &turned), "{profile} {:?}", parameter.id);
        }
    }
}
