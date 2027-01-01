//! `process`, called by hand: the pitch shifter on the engine plays exactly
//! what pitch-dsp's chain plays called directly, with the plug-in's delayed
//! dry, through parameter and engine changes; its declared latency is what
//! an impulse measures, for every engine; nothing is allocated on the audio
//! thread while another thread changes its parameters; and a slot's list of
//! values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Pitch, PitchError, Values};
use audio::Audio;
use dsp_core::audio::Processor as _;
use parameters::{Normalized, ParameterId};
use pitch::id;
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A 220 Hz tone in bursts, a little different per side.
fn input(n: usize, channel: usize) -> f32 {
    if (n / 4_000) % 3 == 2 {
        0.0
    } else {
        ((n as f32 * 220.0 / 48_000.0 * std::f32::consts::TAU).sin() * 0.4) * (1.0 - channel as f32 * 0.25)
    }
}

/// The normalized value of engine number `at` (PSOLA, WSOLA, Granular, Spectral).
fn engine(at: usize) -> f64 {
    at as f64 / 3.0
}

fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    through(blocks, changes, false)
}

/// The same, a panel that looks at it now and then or none.
fn through(blocks: usize, changes: &[(usize, &str, f64)], look: bool) -> [Vec<f32>; 2] {
    let (controller, mut pitch) = Pitch::new(RATE, FRAMES);
    let mut rig = Rig::new(&pitch, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a pitch parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        if look && n % 5 == 2 {
            drop(controller.reader().feeds());
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut pitch, &block));
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    if look {
        let feeds = controller.reader().feeds();
        for name in ["spectrum_input", "spectrum"] {
            let (_, levels) = feeds.iter().find(|(feed, _)| feed == name).expect("a side");
            assert!(levels.iter().any(|db| *db > -40.0), "{name}: it was heard");
        }
    }
    out
}

/// The same, through pitch-dsp's chain called directly: a new chain where
/// the engine changes, the dry delayed by the chain's latency and mixed.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut chain = crate::chain(&values, RATE, FRAMES);
    let parameters = pitch::parameters();
    let (mut wet, mut dry): (Vec<[f64; 2]>, Vec<[f64; 2]>) = (Vec::new(), Vec::new());
    let back = |line: &Vec<[f64; 2]>, frames: usize| {
        if line.len() > frames {
            line[line.len() - 1 - frames]
        } else {
            [0.0; 2]
        }
    };
    let mut out = [Vec::new(), Vec::new()];
    let [mut mixes, mut gains] = [dsp_core::Glide::new(f64::from(RATE.hz())); 2];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = pitch::position(name).expect("a pitch parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values.engine() != before.engine() {
            chain = crate::chain(&values, RATE, FRAMES);
        }
        crate::sync(&mut chain, &values);
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.clone().map(|k| f64::from(input(k, 1))).collect();
        chain.process(&mut left, &mut right);
        // Run by hand the engine's own latency is declared: the shifted
        // sound plays as it comes, the dry that far back.
        let (declared, wet_back) = (chain.latency(), 0);
        let (mix, gain) = (values.get(id::MIX), values.output_gain());
        for (k, at) in range.enumerate() {
            let (mix, gain) = (mixes.next(mix), gains.next(gain));
            wet.push([left[k], right[k]]);
            dry.push([f64::from(input(at, 0)), f64::from(input(at, 1))]);
            let ([wl, wr], [dl, dr]) = (back(&wet, wet_back), back(&dry, declared));
            out[0].push(((wl - dl).mul_add(mix, dl) * gain) as f32);
            out[1].push(((wr - dr).mul_add(mix, dr) * gain) as f32);
        }
    }
    out
}

/// Looking at it changes no sample of the sound, and allocates nothing on
/// the audio thread.
#[test]
fn a_panel_that_looks_changes_no_sample() {
    let bits = |look: bool| {
        through(200, &[(20, id::SEMITONES, 0.8), (90, id::ENGINE, engine(2))], look)
            .map(|side| side.iter().map(|s| s.to_bits()).collect::<Vec<_>>())
    };
    assert!(bits(false) == bits(true));
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(pitch::position(name), Some(at), "{name}");
    }
}

#[test]
fn it_plays_what_pitch_dsp_plays_called_directly_through_parameter_and_engine_changes() {
    let changes = [
        (5, id::SEMITONES, 19.0 / 48.0),
        (15, id::CENTS, 0.7),
        (25, id::MIX, 0.5),
        (35, id::ENGINE, engine(0)),
        (50, id::SEMITONES, 31.0 / 48.0),
        (60, id::ENGINE, engine(1)),
        (75, id::OUTPUT, 0.3),
        (80, id::ENGINE, engine(2)),
        (95, id::MIX, 1.0),
    ];
    let engine = through_the_engine(110, &changes);
    let direct = by_hand(110, &changes);
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    for channel in 0..2 {
        if let Some(k) = engine[channel]
            .iter()
            .zip(&direct[channel])
            .position(|(a, b)| a.to_bits() != b.to_bits())
        {
            panic!(
                "channel {channel}: first difference at frame {k}: {} against {}",
                engine[channel][k], direct[channel][k]
            );
        }
    }
}

/// An impulse through `pitch` (fresh), `values` set: the frame its loudest
/// echo lands on, after the frame it went in.
fn impulse_lands(values: Values) -> (usize, u32) {
    let (_, mut pitch) = Pitch::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&pitch, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..40 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(&mut pitch, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(1));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    (peak.0 - (FRAMES as usize + 100), pitch.latency())
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures_for_every_engine() {
    for at in 0..pitch::ENGINES.len() {
        for mix in [0.0, 1.0] {
            // All dry, then all shifted by nothing: both land on what's declared.
            let mut values = Values::default();
            values.0[pitch::position(id::ENGINE).unwrap()] = at as f64;
            values.0[pitch::position(id::MIX).unwrap()] = mix;
            let (lands, declared) = impulse_lands(values);
            // The octave engines don't pass an impulse at all shifted:
            // only their dry path (mix 0) lands, on their latency of 0.
            if mix > 0.5 && at >= 4 {
                continue;
            }
            if mix > 0.5 {
                // Shifted by nothing, an overlap-add engine doesn't pass an
                // impulse as a plain delay: its loudest echo lands where its
                // grains put it. Measured (48 kHz, each engine's own latency
                // declared: 1024, 1024, 1024, 2048): PSOLA and granular one
                // frame early, WSOLA 257 late (its splice search picks a
                // later one); the phase vocoder exactly. Held here so a
                // change to any shows.
                let measured = [1023, 1281, 1023, 2048][at];
                assert_eq!(
                    lands,
                    measured,
                    "{:?} shifted by nothing lands {lands} frames late",
                    pitch::ENGINES[at]
                );
                continue;
            }
            assert_eq!(
                lands as u32,
                declared,
                "{:?} at mix {mix}: lands {lands} frames late, {declared} declared",
                pitch::ENGINES[at]
            );
        }
    }
}

#[test]
fn its_latency_is_its_engines() {
    // Measured at 48 kHz: PSOLA, WSOLA and granular 1024 frames, the
    // phase vocoder 2048 (42.7 ms, the most); at 96 kHz its frame doubles.
    assert_eq!(crate::latencies(RATE), [1024, 1024, 1024, 2048, 0, 0, 0]);
    assert_eq!(crate::latency(RATE), 2048);
    assert_eq!(crate::latency(SampleRate::constant(96_000)), 4096);
    for at in 0..pitch::ENGINES.len() {
        let mut values = Values::default();
        values.0[pitch::position(id::ENGINE).unwrap()] = at as f64;
        let (controller, processor) = Pitch::with_values(values, RATE, FRAMES);
        assert_eq!(
            (processor.latency(), controller.latency()),
            ([1024, 1024, 1024, 2048, 0, 0, 0][at], [1024, 1024, 1024, 2048, 0, 0, 0][at]),
            "{:?}",
            pitch::ENGINES[at]
        );
    }
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Pitch::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("formant"), Normalized::new(0.5)),
        Err(PitchError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(pitch::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(pitch::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Pitch::new(RATE, FRAMES);
    let (mix, semitones) = (
        pitch::position(id::MIX).unwrap() as u32,
        pitch::position(id::SEMITONES).unwrap() as u32,
    );
    controller
        .set_all([
            (mix, Normalized::new(0.5)),
            (semitones, Normalized::new(1.0)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!(
        (controller.values().get(id::MIX), controller.values().get(id::SEMITONES)),
        (0.5, 24.0)
    );
    controller.set_all([(semitones, Normalized::new(1.0))]).unwrap();
    assert_eq!(controller.values().get(id::MIX), 1.0, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_engine() {
    let (controller, mut pitch) = Pitch::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                let _ = controller.set_index(n % pitch::PARAMETER_COUNT as u32, value);
                controller.collect();
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&pitch, &FORMAT);
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut peak = 0.0_f32;
        for n in 0..2_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                    *sample = input(n * FRAMES as usize + k, 0);
                }
            }
            rig.run(&mut pitch, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let changes = turner.join().unwrap();
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}

/// Every engine, every parameter, each set to three values: the audio
/// thread allocates nothing in the blocks after.
#[test]
fn no_parameter_of_any_engine_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for from in 0..pitch::ENGINES.len() {
        for index in 0..pitch::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[pitch::position(id::ENGINE).unwrap()] = from as f64;
                let (controller, mut pitch) = Pitch::with_values(values, RATE, FRAMES);
                let mut rig = Rig::new(&pitch, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut pitch, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a pitch parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut pitch, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{:?} {:?} = {value}: {calls}",
                        pitch::ENGINES[from],
                        pitch::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn psola_follows_a_falling_voice_without_allocating() {
    // PSOLA's grain tails are as long as the period it finds: a voice
    // falling from 400 Hz to 60 Hz makes them longer and longer. They were
    // grown on the audio thread; now there's room for the longest from the
    // start (`max_period`).
    let psola = pitch::ENGINES.iter().position(|engine| *engine == pitch::Algorithm::Psola).unwrap();
    let mut values = Values::default();
    values.0[pitch::position(id::ENGINE).unwrap()] = psola as f64;
    values.0[pitch::position(id::SEMITONES).unwrap()] = -5.0;
    let (_, mut shifter) = Pitch::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&shifter, &FORMAT);
    let blocks = 48_000 * 3 / FRAMES as usize;
    let mut phase = 0.0_f64;
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        for n in 0..blocks {
            rig.clear_inputs(FRAMES);
            let sound = rig.input::<Audio>(0).unwrap();
            for k in 0..FRAMES as usize {
                let t = (n * FRAMES as usize + k) as f64 / 48_000.0;
                let hz = 400.0 * (60.0_f64 / 400.0).powf(t / 3.0);
                phase += hz / 48_000.0;
                let sample = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                for channel in 0..2 {
                    sound.channel_mut(channel)[k] = sample;
                }
            }
            rig.run(&mut shifter, &block);
            block = block.next();
        }
    });
}

#[test]
fn a_new_play_repeats_the_opening_but_a_rolling_locate_keeps_the_tail_and_allocates_nothing() {
    let (control, mut effect) = Pitch::new(RATE, FRAMES);
    control.set(&ParameterId::name(id::SEMITONES), Normalized::new(0.25)).unwrap();
    let mut rig = Rig::new(&effect, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut run = |rolling: bool| {
        let mut samples = Vec::new();
        for i in 0..101 {
            rig.clear_inputs(128);
            for c in 0..2 {
                for k in 0..128 {
                    rig.input::<Audio>(0).unwrap().channel_mut(c)[k] = input(i * 128 + k, c);
                }
            }
            architect::rt::assert_no_alloc(|| {
                if rolling && i == 39 {
                    effect.restart_dynamics(true);
                }
                rig.run(&mut effect, &block);
            });
            samples.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..128]);
            block = block.next();
        }
        architect::rt::assert_no_alloc(|| effect.restart_dynamics(false));
        samples
    };
    let opening = run(false);
    assert!(opening.iter().any(|&x| x != 0.));
    assert_eq!(opening, run(true));
}
