//! `process`, called by hand: the saturator on the engine plays exactly what
//! saturation-dsp's stages play called directly, parameter and profile
//! changes included; its declared latency is what an impulse measures, on
//! every profile; nothing is allocated on the audio thread while another
//! thread changes its parameters and profile; and a slot's list of values
//! is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Saturation, SaturationError, Values};
use audio::Audio;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use saturation::id;
use saturation::profiles::{Engine, PROFILES};
use saturation_dsp::preamp::Makeup;
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Bursts of a ramp and silence, different per side, loud enough to bend.
fn input(n: usize, channel: usize) -> f32 {
    if (n / 2_000) % 3 == 2 {
        0.0
    } else {
        (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 1.4
    }
}

fn profile(name: &str) -> f64 {
    let at = saturation::profiles::profile_index(name).expect("a profile");
    at as f64 / (PROFILES.len() - 1) as f64
}

/// Run `blocks` blocks through the engine's saturator, setting `changes`
/// (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut saturation) = Saturation::new(RATE, FRAMES);
    let mut rig = Rig::new(&saturation, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a saturation parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut saturation, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through saturation-dsp's parts called directly, frame by frame
/// as the old plug-in's `SatStage::process` called them: the values written
/// in where anything changes, each engine as late as it plays (run by hand
/// the saturator switches profile at once, its latency with it).
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut stage = crate::stage(&values, RATE);
    let parameters = saturation::parameters();
    let mut out = [Vec::new(), Vec::new()];
    let glide = dsp_core::Glide::new(f64::from(RATE.hz()));
    let [mut mixes, mut outputs, mut drives, mut biases, mut makeups] = [glide; 5];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = saturation::position(name).expect("a saturation parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before {
            crate::sync(&mut stage, &values);
        }
        let knobs = (stage.pre[0].drive, stage.pre[0].q_point, stage.pre[0].makeup);
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let dry = [input(k, 0), input(k, 1)];
            let output = outputs.next(f64::from(stage.output)) as f32;
            let played = if stage.engine == Engine::Preamp {
                let mix = mixes.next(f64::from(stage.mix)) as f32;
                let mut played = [0.0; 2];
                let on = (drives.next(f64::from(knobs.0)) as f32, biases.next(f64::from(knobs.1)) as f32);
                let makeup = match knobs.2 {
                    Makeup::Matched(gain) => Makeup::Matched(makeups.next(f64::from(gain)) as f32),
                    other => other,
                };
                for pre in &mut stage.pre {
                    (pre.drive, pre.q_point, pre.makeup) = (on.0, on.1, makeup);
                }
                for channel in 0..2 {
                    let mut wet = stage.pre[channel].process_wet(channel, stage.emphasis[channel].pre(dry[channel]));
                    if stage.crushing {
                        wet = stage.quantiser[channel].process(channel, wet);
                    }
                    wet = stage.emphasis[channel].post(wet);
                    played[channel] = (wet - dry[channel]).mul_add(mix, dry[channel]) * output;
                }
                played
            } else {
                let (left, right) = (f64::from(stage.emphasis[0].pre(dry[0])), f64::from(stage.emphasis[1].pre(dry[1])));
                let (left, right) = if matches!(stage.engine, Engine::Deluxe | Engine::DeluxeParallel) {
                    stage.deluxe.process(left, right)
                } else {
                    stage.bluebox.process(left, right)
                };
                [
                    stage.emphasis[0].post(left as f32) * output,
                    stage.emphasis[1].post(right as f32) * output,
                ]
            };
            for channel in 0..2 {
                out[channel].push(played[channel]);
            }
        }
        for pre in &mut stage.pre {
            (pre.drive, pre.q_point, pre.makeup) = knobs;
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    let places = crate::places();
    assert_eq!(places.len(), saturation::PARAMETER_COUNT);
    for (at, name) in places {
        assert_eq!(saturation::position(&name), Some(at), "{name}");
    }
}

#[test]
fn it_plays_what_saturation_dsp_plays_called_directly_through_parameter_and_profile_changes() {
    let changes = [
        (4, id::DRIVE, 0.8),
        (8, id::MIX, 0.6),
        (10, &*saturation::band_id(id::EMPHASIS_GAIN, 2), 0.8),
        (14, id::PROFILE, profile("fuzz")),
        (18, id::CHARACTER_A, 0.1),
        (22, id::PROFILE, profile("crush")),
        (24, id::CHARACTER_B, 0.2),
        (28, id::PROFILE, profile("deluxe")),
        (32, id::SAG, 0.9),
        (36, id::PROFILE, profile("bluebox_alt_low")),
        (40, id::TILT, 0.9),
        (44, id::OUTPUT, 0.4),
        (48, id::PROFILE, profile("tape")),
        (52, &*saturation::band_id(id::EMPHASIS_SHAPE, 0), 1.0),
    ];
    let engine = through_the_engine(60, &changes);
    let direct = by_hand(60, &changes);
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

/// All dry, on every profile: the impulse comes out where the saturator
/// reports for each circuit, including the delayed parallel return.
#[test]
fn its_declared_latency_is_what_an_impulse_measures_on_every_profile() {
    let mut bluebox = None;
    for (at, profile) in PROFILES.iter().enumerate() {
        let mut values = Values::default();
        values.0[0] = at as f64;
        values.0[saturation::position(id::MIX).unwrap()] = 0.0;
        let (_, mut saturation) = Saturation::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&saturation, &FORMAT);
        let mut heard = Vec::new();
        let mut block = Block::new(0, FRAMES, RATE);
        for n in 0..4 {
            rig.clear_inputs(FRAMES);
            if n == 1 {
                for channel in 0..2 {
                    rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 0.5;
                }
            }
            rig.run(&mut saturation, &block);
            heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
            block = block.next();
        }
        let peak = heard
            .iter()
            .enumerate()
            .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
        let measured = peak.0 as u32 - (FRAMES + 100);
        assert_eq!(
            measured,
            saturation.latency(),
            "{}: the impulse lands {measured} frames late",
            profile.id
        );
        match profile.engine {
            Engine::Bluebox { .. } => assert_eq!(*bluebox.get_or_insert(measured), measured, "every Bluebox as late"),
            Engine::DeluxeParallel => assert_eq!(measured, 9),
            _ => assert_eq!(measured, 0, "{} plays at once", profile.id),
        }
    }
    assert!(bluebox.is_some_and(|frames| frames > 0), "the Bluebox oversamples: it plays late");
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Saturation::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("decay"), Normalized::new(0.5)),
        Err(SaturationError::NoSuchParameter { .. })
    ));
    assert!(
        controller
            .set_index(saturation::PARAMETER_COUNT as u32, Normalized::new(0.5))
            .is_err()
    );
    controller
        .set_index(saturation::position(id::MIX).unwrap() as u32, Normalized::new(0.25))
        .unwrap();
    assert_eq!(controller.values().get(id::MIX), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Saturation::new(RATE, FRAMES);
    let (mix, drive) = (
        saturation::position(id::MIX).unwrap() as u32,
        saturation::position(id::DRIVE).unwrap() as u32,
    );
    controller.set_all([
        (mix, Normalized::new(0.5)),
        (drive, Normalized::new(0.9)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!((controller.values().get(id::MIX), controller.values().get(id::DRIVE)), (0.5, 0.9));
    controller.set_all([(drive, Normalized::new(0.9))]);
    assert_eq!(controller.values().get(id::MIX), 1.0, "the contract's default mix");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_profile() {
    let (controller, mut saturation) = Saturation::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the profile among them.
                controller
                    .set_index(n % saturation::PARAMETER_COUNT as u32, value)
                    .expect("a saturation parameter");
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&saturation, &FORMAT);
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut peak = 0.0_f32;
        for n in 0..4_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                    *sample = input(n * FRAMES as usize + k, 0);
                }
            }
            rig.run(&mut saturation, &block);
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

/// Every profile, every parameter, each set to three values: the audio
/// thread allocates nothing in the blocks after.
#[test]
fn no_parameter_of_any_profile_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    let parameters = saturation::parameters();
    for (at, profile) in PROFILES.iter().enumerate() {
        let mut values = Values::default();
        values.0[0] = at as f64;
        let (controller, mut saturation) = Saturation::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&saturation, &FORMAT);
        let mut block = Block::new(0, FRAMES, RATE);
        let mut run = |rig: &mut Rig, saturation: &mut crate::SaturationProcessor| {
            architect::rt::allocator_calls(|| {
                for _ in 0..2 {
                    rig.clear_inputs(FRAMES);
                    rig.run(saturation, &block);
                    block = block.next();
                }
            })
            .1
        };
        run(&mut rig, &mut saturation);
        for index in 1..saturation::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                controller.set_index(index, Normalized::new(value)).expect("a saturation parameter");
                let calls = run(&mut rig, &mut saturation);
                if calls > 0 {
                    allocated.push(format!("{} {:?} = {value}: {calls}", profile.id, parameters[index as usize].id));
                }
            }
            controller
                .set_index(index, parameters[index as usize].default_position())
                .expect("a saturation parameter");
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn multiband_waits_for_compensation_and_reads_midi_without_allocating() {
    use midi::{Midi, MidiEvent};
    use saturation::multiband::*;
    use transport::{Timeline, TimelineEvent};
    let base = saturation::LEGACY_PARAMETER_COUNT;
    let (controller, mut processor) = Saturation::new(RATE, FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    processor.compensate(0);
    let mut values = controller.values();
    values.0[base] = 1.0;
    values.0[base + 1] = 2.0;
    values.0[base + 2] = 1.0;
    values.0[base + 5] = 3.0;
    let src = base + MB_GLOBAL_PARAMETERS + MAX_BANDS * MB_BAND_PARAMETERS;
    values.0[src] = ModSourceKind::Midi as u8 as f64;
    let route = src + MAX_MOD_SOURCES * MOD_SOURCE_PARAMETERS;
    values.0[route + 1] = 9.0;
    values.0[route + 2] = 0.5;
    controller.apply(values);
    let block = Block::new(0, FRAMES, RATE);
    rig.run(&mut processor, &block);
    assert_eq!(processor.latency(), 0);
    assert_eq!(controller.latency(), 1280 + 55);
    rig.clear_inputs(FRAMES);
    rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
        playing: true,
        bpm: 96.0,
        ..Default::default()
    });
    rig.input::<Midi>(2).unwrap().push(MidiEvent::note_on(48, 0, 60, 127));
    let latency = controller.latency();
    architect::rt::assert_no_alloc(|| {
        processor.compensate(latency);
        rig.run(&mut processor, &block);
    });
    assert_eq!(processor.latency(), latency);
    let expected = 1.0 - (-208.0_f32 / (0.005 * 48_000.0)).exp();
    assert!((processor.bands.meters().mod_sources[0] - expected).abs() < 1e-6);
    let (offline, mut export) = Saturation::offline(RATE, FRAMES);
    offline.apply(values);
    export.compensate(offline.latency());
    assert_eq!(export.latency(), 1280 + 151);
    assert!(offline.most_latency() >= export.latency());
}

#[test]
fn automated_band_drive_reaches_the_shaper_without_allocating() {
    let mut values = Values::default();
    let base = saturation::LEGACY_PARAMETER_COUNT;
    values.0[base] = 1.0;
    let (_, mut processor) = Saturation::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    let drive = base + saturation::multiband::MB_GLOBAL_PARAMETERS + 1;
    architect::rt::assert_no_alloc(|| {
        processor.automate(0, drive as u32, 0.9);
        for i in 0..32 {
            rig.run(&mut processor, &Block::new(i * 256, FRAMES, RATE));
        }
    });
    assert!((processor.bands.meters().bands[0].effective_drive - 0.9).abs() < 1e-4);
}

/// The bias turned while nothing plays: its step is no click.
#[test]
fn turning_the_bias_is_heard_as_no_step() {
    let mut values = Values::default();
    let mut stage = crate::stage(&values, RATE);
    let mut last = 0.0_f32;
    let mut jump = 0.0_f32;
    for block in 0..40 {
        values.0[2] = if block < 10 { 0.0 } else { 1.0 };
        crate::sync(&mut stage, &values);
        let (mut left, mut right) = ([0.0_f32; 64], [0.0_f32; 64]);
        stage.process(&mut left, &mut right);
        for sample in left {
            jump = jump.max((sample - last).abs());
            last = sample;
        }
    }
    assert!(jump > 0.0, "the bias moves the circuit");
    assert!(jump < 0.02, "a step of {jump}");
}

#[test]
fn bypass_rest_resets_the_saturator_without_allocating() {
    let (_control, mut effect) = Saturation::new(RATE, FRAMES);
    let mut rig = Rig::new(&effect, &FORMAT);
    rig.run(&mut effect, &Block::new(0, FRAMES, RATE));
    assert!(architect::rt::assert_no_alloc(|| effect.skip_bypassed(true)));
    assert!(architect::rt::assert_no_alloc(|| effect.skip_bypassed(false)));
}

#[test]
fn play_after_stop_matches_the_first_pass() {
    for name in ["tape", "crush", "fuzz", "bluebox_alt_low", "deluxe"] {
        let (controller, mut stage) = Saturation::new(RATE, FRAMES);
        controller
            .set(&ParameterId::name(id::PROFILE), Normalized::new(profile(name)))
            .unwrap();
        let mut rig = Rig::new(&stage, &FORMAT);
        let mut pass = |stage: &mut crate::SaturationProcessor| {
            rig.clear_inputs(FRAMES);
            let audio = rig.input::<Audio>(0).unwrap();
            for (k, sample) in audio.channel_mut(0).iter_mut().enumerate() {
                *sample = input(k, 0);
            }
            rig.run(stage, &Block::new(0, FRAMES, RATE));
            rig.output::<Audio>(0).unwrap().channel(0).to_vec()
        };
        let first = pass(&mut stage);
        pass(&mut stage);
        stage.restart_dynamics(false);
        assert_eq!(pass(&mut stage), first, "{name}");
    }
}
