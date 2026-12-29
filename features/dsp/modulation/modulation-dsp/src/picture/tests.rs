//! The picture against engines that play.

use super::*;
use crate::chorus::chain::ChorusChain;
use crate::phaser::PhaserChain;
use crate::profiles::{Clock, apply, rate_knob_from};
use crate::trem::chain::TremChain;
use crate::wah::chain::WahChain;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::modulation::tempo::TransportInfo;
use dsp_core::time::{Flavour, MusicalTime, NoteValue};
use modulation::EngineType;
use modulation::profiles::{Chain, PROFILES, circuits};

const SR: f64 = 48_000.0;
const BPM: f64 = 120.0;

struct Playing {
    chorus: ChorusChain,
    trem: TremChain,
    wah: WahChain,
    phaser: PhaserChain,
}

fn playing(profile: &Profile, controls: &Controls) -> Playing {
    let mut p = Playing {
        chorus: ChorusChain::new(),
        trem: TremChain::new(),
        wah: WahChain::new(),
        phaser: PhaserChain::new(),
    };
    apply(profile, controls, &mut p.chorus, &mut p.trem, &mut p.wah, &mut p.phaser);
    let config = AudioConfig {
        sample_rate: SR,
        max_buffer_size: 512,
    };
    p.chorus.update(config);
    p.trem.update(config);
    p.wah.update(config);
    p.phaser.update(config);
    p
}

/// The profile as it was designed, its rate and depth a little apart from
/// noon, its four knobs at `knobs`.
fn controls(profile: &Profile, knobs: f32) -> Controls {
    let v = &profile.voicing;
    Controls {
        rate: rate_knob_from(v.rate_hz),
        depth: v.depth,
        mix: v.mix,
        knobs: [knobs; 4],
        clock: Clock::Free,
    }
}

fn of(chain: Chain) -> impl Iterator<Item = &'static Profile> {
    PROFILES.iter().filter(move |p| p.voicing.circuit.chain() == chain)
}

fn engine(profile: &Profile) -> EngineType {
    match profile.voicing.circuit {
        Circuit::Delay { engine, .. } => engine,
        _ => unreachable!("a delay circuit"),
    }
}

fn named(id: &str) -> &'static Profile {
    circuits().find(|p| p.id == id).expect("a profile")
}

/// The first voice's delay as it is drawn is the one the engine reads at,
/// all along its cycle and on three settings of its knobs. The bend of the
/// pitch is that line's slope, so it's held to the same.
#[test]
fn a_drawn_delay_is_the_one_played() {
    for profile in of(Chain::Delay) {
        for knobs in [0.2, 0.5, 0.9] {
            let controls = controls(profile, knobs);
            let picture = Picture::of(profile, &controls, BPM);
            let voice = picture.voices()[0];
            let mut chain = playing(profile, &controls).chorus;
            // The tape adds wow and flutter of its own.
            let own = if engine(profile) == EngineType::Tape { 0.45 } else { 0.0 };
            let mut before: Option<(f64, f64)> = None;
            let (mut l, mut r) = ([0.0; 16], [0.0; 16]);
            let blocks = (SR / 16.0 / picture.rate_hz.max(0.5)) as usize + 200;
            for block in 0..blocks {
                chain.process(&mut l, &mut r);
                let at = chain.moment();
                let (drawn, played) = (voice.delay_ms(at), chain.delay_ms());
                assert!(
                    (drawn - played).abs() < 0.01 + own,
                    "{} ({knobs}): drawn {drawn:.4} ms, played {played:.4} ms at {at:?}",
                    profile.id
                );
                // Pitch, over the block just gone; its line's corners aside.
                if let Some((delay, bent)) = before
                    && own == 0.0
                    && block > 4
                {
                    let slope = (played - delay) / 1000.0 / (16.0 / SR);
                    let cents = 1200.0 * (1.0 - slope).log2();
                    let now = voice.cents(at);
                    let (low, high) = (bent.min(now), bent.max(now));
                    assert!(
                        (low - 1.0..=high + 1.0).contains(&cents),
                        "{} ({knobs}): drawn {low:.2} to {high:.2} cents, played {cents:.2}",
                        profile.id
                    );
                }
                before = Some((played, voice.cents(at)));
            }
        }
    }
}

/// What `run` does to a click, dB at `hz`.
fn response(run: impl FnOnce(&mut [f64], &mut [f64]), hz: &[f64]) -> [Vec<f64>; 2] {
    let (mut l, mut r) = (vec![0.0; 1 << 15], vec![0.0; 1 << 15]);
    l[0] = 1.0e-3;
    r[0] = 1.0e-3;
    run(&mut l, &mut r);
    [l, r].map(|out| {
        hz.iter()
            .map(|hz| {
                let step = std::f64::consts::TAU * hz / SR;
                let (re, im) = out.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, x)| {
                    let (sin, cos) = (step * n as f64).sin_cos();
                    (re + x * cos, im - x * sin)
                });
                10.0 * ((re * re + im * im) * 1.0e6).log10()
            })
            .collect()
    })
}

/// A flanger held still: its teeth and notches are where they're drawn, and
/// as high and as deep.
#[test]
fn a_flangers_comb_is_drawn_where_it_is_played() {
    for profile in PROFILES.iter().filter(|p| p.id.starts_with("flanger")) {
        let controls = Controls {
            depth: 0.0,
            ..controls(profile, 0.5)
        };
        let picture = Picture::of(profile, &controls, BPM);
        let at = Moment::default();
        let voice = picture.voices()[0];
        // The bucket brigade's own filters close towards the top.
        let teeth = if engine(profile) == EngineType::Bbd { 4 } else { 9 };
        let hz: Vec<f64> = (1..=teeth)
            .flat_map(|tooth| {
                let peak = voice.tooth(tooth, at);
                [peak - 0.5 * voice.tooth(1, at), peak]
            })
            .collect();
        let mut chain = playing(profile, &controls).chorus;
        // The voices it hasn't fade out first.
        chain.process(&mut [0.0; 4800], &mut [0.0; 4800]);
        let [left, right] = response(|l, r| chain.process(l, r), &hz);
        let near = if engine(profile) == EngineType::Bbd { 1.6 } else { 0.4 };
        for (i, hz) in hz.iter().enumerate() {
            for (side, played) in [(Side::First, left[i]), (Side::Second, right[i])] {
                let drawn = picture.comb_db(side, *hz, at);
                assert!(
                    (drawn - played).abs() < near,
                    "{} {side:?} at {hz:.0} Hz: drawn {drawn:.2} dB, played {played:.2} dB",
                    profile.id
                );
            }
        }
        for tooth in 1..teeth {
            assert!(
                left[2 * tooth - 1] > left[2 * tooth] + 6.0,
                "{}: tooth {tooth} stands over its notch",
                profile.id
            );
        }
    }
}

/// The wah's filter as drawn is the filter as played, whatever its shape,
/// its stages and its place.
#[test]
fn a_wahs_filter_is_drawn_as_it_is_played() {
    let hz: Vec<f64> = (0..40).map(|i| 100.0 * 80.0f64.powf(f64::from(i) / 39.0)).collect();
    for (id, knobs) in [
        ("wah_pedal", [0.2, 0.5, 0.5, 0.1]),
        ("wah_pedal", [0.6, 0.9, 1.0, 0.3]),
        ("wah_auto", [0.8, 0.3, 0.5, 0.6]),
        ("wah_auto", [0.5, 0.5, 0.5, 0.9]),
    ] {
        let profile = named(id);
        let controls = Controls {
            depth: 0.0,
            mix: 0.8,
            knobs,
            ..controls(profile, 0.5)
        };
        let picture = Picture::of(profile, &controls, BPM);
        let position = picture.wah_position(0.0);
        let mut wah = playing(profile, &controls).wah;
        let [left, _] = response(|l, r| wah.process(l, r), &hz);
        assert!((wah.position() - position).abs() < 1.0e-6);
        assert!((wah.filter_l.freq() - WahFilter::frequency(position)).abs() < 0.01);
        for (hz, played) in hz.iter().zip(left) {
            let drawn = picture.wah_db(*hz, position);
            if drawn > -60.0 {
                assert!(
                    (drawn - played).abs() < 0.1,
                    "{id} at {hz:.0} Hz: drawn {drawn:.2} dB, played {played:.2} dB"
                );
            }
        }
    }
}

const EIGHTH: MusicalTime = MusicalTime::new(NoteValue::Eighth, Flavour::Straight);

/// A tremolo's gain, dB, free and synced, swung, accented and pushed: what
/// comes out of a steady level against what is drawn.
#[test]
fn a_tremolos_gain_is_drawn_as_it_is_played() {
    for profile in of(Chain::Tremolo) {
        for clock in [Clock::Free, Clock::Synced(EIGHTH)] {
            // Its fourth knob at the left end is the clean drive, or for the
            // harmonic one (whose third is the crossover) too.
            // Free, the accent stays on the song's beats, which aren't drawn.
            let accent = if clock == Clock::Free { 0.5 } else { 0.8 };
            let controls = Controls {
                mix: 0.9,
                knobs: [0.7, 0.8, accent, 0.0],
                clock,
                ..controls(profile, 0.5)
            };
            let picture = Picture::of(profile, &controls, BPM);
            assert_eq!(picture.settings.analog, modulation::AnalogStyle::Clean);
            let harmonic = matches!(profile.voicing.circuit, Circuit::Tremolo { mode: TremMode::Harmonic });
            let mut trem = playing(profile, &controls).trem;
            let level = 0.25;
            for block in 0..3000 {
                let (mut l, mut r) = ([level; 64], [level; 64]);
                let beat = f64::from(block) * 64.0 / SR * BPM / 60.0;
                trem.set_transport(TransportInfo {
                    position_qn: beat,
                    tempo_bpm: BPM,
                    playing: true,
                });
                trem.process(&mut l, &mut r);
                let last = beat + 63.0 / SR * BPM / 60.0;
                let cycles = picture
                    .cycles_at(last)
                    .unwrap_or_else(|| f64::from(block + 1) * 64.0 / SR * picture.rate_hz);
                // The accent takes 10 ms from one beat to the next.
                if block < 40 || (picture.settings.accent != 0.0 && last.fract() * 60.0 / BPM < 0.012) {
                    continue;
                }
                let drawn = picture.gains(cycles);
                // A steady level is all lows.
                let sides = if harmonic { [drawn[0]; 2] } else { drawn };
                for (drawn, played) in sides.into_iter().zip([l[63] / level, r[63] / level]) {
                    let db = |gain: f64| 20.0 * gain.max(1.0e-3).log10();
                    assert!(
                        (db(drawn) - db(played)).abs() < 0.15,
                        "{} on {clock:?} at beat {last:.3}: drawn {:.2} dB, played {:.2} dB",
                        profile.id,
                        db(drawn),
                        db(played)
                    );
                }
            }
        }
    }
}

/// The highs of a harmonic tremolo go the other way: a tone far above its
/// crossover follows the second line.
#[test]
fn a_harmonic_tremolos_highs_follow_their_own_line() {
    let profile = named("trem_harmonic");
    let mut controls = controls(profile, 0.5);
    controls.knobs = [0.5, 0.5, 0.0, 0.0];
    let picture = Picture::of(profile, &controls, BPM);
    let mut trem = playing(profile, &controls).trem;
    let mut seen = [f64::MAX, 0.0f64];
    for block in 0..400 {
        let tone = |n: usize| 0.25 * ((block * 96 + n) as f64 * std::f64::consts::TAU * 12_000.0 / SR).sin();
        let mut l: [f64; 96] = std::array::from_fn(tone);
        let mut r = l;
        trem.process(&mut l, &mut r);
        let played = l.iter().fold(0.0f64, |most, x| most.max(x.abs())) / 0.25;
        let cycles = (block * 96 + 48) as f64 / SR * picture.rate_hz;
        let [_, highs] = picture.gains(cycles);
        if block > 40 {
            assert!((played - highs).abs() < 0.05, "drawn {highs:.3}, played {played:.3}");
            seen = [seen[0].min(played), seen[1].max(played)];
        }
    }
    assert!(seen[1] - seen[0] > 0.6, "it moved: {seen:?}");
}

/// The rhythmic wah's line is where its filter goes.
#[test]
fn a_rhythmic_wah_goes_where_it_is_drawn() {
    let profile = named("wah_pattern");
    let controls = controls(profile, 0.4);
    let picture = Picture::of(profile, &controls, BPM);
    let mut wah = playing(profile, &controls).wah;
    for block in 1..2000 {
        wah.process(&mut [0.0; 32], &mut [0.0; 32]);
        let drawn = picture.wah_position(f64::from(block) * 32.0 / SR * picture.rate_hz);
        assert!(
            (drawn - wah.position()).abs() < 1.0e-3 || block < 80,
            "drawn {drawn}, played {}",
            wah.position()
        );
    }
}

/// In a free window the crest stands where the rate's knob does: evenly from
/// right to left. The line is at its highest there (a tremolo at its lowest).
#[test]
fn a_hand_on_the_crest_is_a_hand_on_the_rate() {
    for profile in circuits() {
        let across: Vec<f64> = [0.0, 0.25, 0.5, 0.75, 1.0]
            .into_iter()
            .map(|rate| {
                let controls = Controls {
                    rate,
                    ..controls(profile, 0.5)
                };
                let picture = Picture::of(profile, &controls, BPM);
                if picture.moves() {
                    let value = |x: f64| picture.value(0, picture.window.cycles_at(x), 0.0).expect("a line");
                    let crest = value(picture.window.crest);
                    for i in 0..=200 {
                        let there = value(f64::from(i) / 200.0);
                        let near = 0.004 * crest.abs().max(1.0);
                        let beyond = match profile.voicing.circuit {
                            Circuit::Tremolo { .. } => crest - there,
                            _ => there - crest,
                        };
                        assert!(beyond <= near, "{}: {there} is past the crest's {crest}", profile.id);
                    }
                }
                picture.window.crest
            })
            .collect();
        for pair in across.windows(2) {
            assert!((pair[0] - pair[1] - 0.1475).abs() < 1.0e-6, "{}: {across:?}", profile.id);
        }
    }
}

/// Synced, the window is whole bars, the crest is in it, and the light is
/// where the song is.
#[test]
fn a_synced_window_is_whole_bars() {
    for note in MusicalTime::ALL {
        for profile in circuits() {
            // Swung, accented and pushed.
            let controls = Controls {
                clock: Clock::Synced(note),
                ..controls(profile, 0.8)
            };
            let picture = Picture::of(profile, &controls, BPM);
            let window = picture.window;
            let beats = f64::from(window.bars.expect("bars")) * 4.0;
            assert!((window.cycles * note.quarter_notes() - beats).abs() < 1.0e-9);
            assert!((0.0..=1.0).contains(&window.crest), "{} at {}", profile.id, note.label());
            for beat in [0.0, 1.5, 3.9, 17.5] {
                let [(x, bright), (_, none)] = window.lights(picture.cycles_at(beat).expect("synced"));
                assert!((x - (beat / beats).fract()).abs() < 1.0e-9, "beat {beat} at {x}");
                assert!(bright == 1.0 && none == 0.0);
            }
            // It comes round with them: where the light is, the line is as
            // high as the sound, however long the song has played.
            for beat in [0.4, 5.3, 13.7, 29.2, 1_001.6] {
                let now = picture.cycles_at(beat).expect("synced");
                let drawn = window.cycles_at(window.lights(now)[0].0);
                for line in 0..LINES {
                    let [now, drawn] = [now, drawn].map(|at| picture.value(line, at, 0.0));
                    let off = now.zip(drawn).map_or(0.0, |(now, drawn)| (now - drawn).abs() / now.abs().max(1.0));
                    assert!(
                        now.is_some() == drawn.is_some() && off < 1.0e-6,
                        "{} at {}, beat {beat}: the light is at {now:?}, the line at {drawn:?}",
                        profile.id,
                        note.label()
                    );
                }
            }
        }
    }
}

/// There's always a light to follow, and never a jump in how much there is.
#[test]
fn the_lights_hand_over() {
    let picture = Picture::of(named("cubic"), &controls(named("cubic"), 0.5), BPM);
    let mut before = None;
    for step in 0..4000 {
        let lights = picture.window.lights(f64::from(step) / 500.0);
        let whole: f64 = lights.iter().map(|(_, bright)| bright).sum();
        assert!(whole > 0.5, "dark at {step}: {lights:?}");
        assert!(before.is_none_or(|before: f64| (before - whole).abs() < 0.05), "a jump at {step}");
        before = Some(whole);
        assert!(lights.iter().all(|(x, _)| (0.0..=1.0).contains(x)));
    }
}

#[test]
fn a_scale_reads_both_ways() {
    for profile in circuits() {
        let picture = Picture::of(profile, &controls(profile, 0.5), BPM);
        for height in [0.0, 0.3, 1.0] {
            assert!((picture.scale.height(picture.scale.at(height)) - height).abs() < 1.0e-9);
        }
        for line in 0..LINES {
            assert_eq!(
                picture.value(line, 0.3, 0.1).is_some(),
                picture.lines()[line].is_some(),
                "{} line {line}",
                profile.id
            );
        }
        // What it does is on the picture, with every knob at noon.
        if !matches!(picture.scale, Scale::Hertz(..)) {
            for i in 0..100 {
                let height = picture.scale.height(picture.value(0, f64::from(i) / 100.0, 0.2).expect("a line"));
                assert!((0.0..=1.0).contains(&height), "{}: {height}", profile.id);
            }
        }
    }
}

/// Every line of a phaser is a notch that is played: standing still at each
/// place of its sweep, its response is the one drawn, silent where its lines
/// are.
#[test]
fn a_phasers_notches_are_drawn_where_they_are_played() {
    let hz: Vec<f64> = (0..60).map(|i| 60.0 * 260.0f64.powf(f64::from(i) / 59.0)).collect();
    for id in ["phaser", "phaser_deep"] {
        for (centre, mix) in [(0.3, 1.0), (0.8, 0.7)] {
            let profile = named(id);
            let mut controls = controls(profile, 0.5);
            // Its second knob is where it stands.
            controls.knobs[1] = centre;
            (controls.depth, controls.mix) = (0.0, mix);
            let picture = Picture::of(profile, &controls, BPM);
            let notches: Vec<f64> = (0..picture.notches()).filter_map(|n| picture.value(n, 0.0, 0.0)).collect();
            let all: Vec<f64> = notches.iter().chain(&hz).copied().collect();
            let mut chain = playing(profile, &controls).phaser;
            let [left, right] = response(|l, r| chain.process(l, r), &all);
            for (i, hz) in all.iter().enumerate() {
                for (side, played) in [(Side::First, left[i]), (Side::Second, right[i])] {
                    let drawn = picture.phaser_db(side, *hz, 0.0);
                    // As deep as a click that small still measures.
                    if drawn > -50.0 {
                        assert!(
                            (drawn - played).abs() < 0.1,
                            "{id} {side:?} at {hz:.0} Hz: drawn {drawn:.2} dB, played {played:.2} dB"
                        );
                    }
                }
            }
            for n in 0..notches.len() {
                assert!(left[n] < -9.0, "{id}: a notch at {:.0} Hz is {:.1} dB", notches[n], left[n]);
                assert!(mix < 1.0 || left[n] < -50.0, "{id}: {:.1} dB at {:.0} Hz", left[n], notches[n]);
            }
        }
    }
}

/// Its right side is as far ahead in the picture as it is in the sound.
#[test]
fn a_phasers_sides_are_as_far_apart_as_they_are_drawn() {
    let profile = named("phaser");
    let mut controls = controls(profile, 0.5);
    controls.knobs[3] = 1.0;
    let picture = Picture::of(profile, &controls, BPM);
    let quarter = [Side::First, Side::Second].map(|side| picture.filters_hz(side, 0.25));
    assert!(
        quarter[0] > 1_500.0 && quarter[1] < 330.0,
        "at its top the other is at its foot: {quarter:?}"
    );
    controls.knobs[3] = 0.0;
    let lines = Picture::of(profile, &controls, BPM).lines();
    assert_eq!(lines.iter().flatten().count(), 2, "with no width there is one side");
}
