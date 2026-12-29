//! `process`, called by hand: the drum trigger on the engine finds exactly
//! the hits `drum-trigger-dsp`'s chain finds called directly, through
//! parameter and algorithm changes, and plays each as a note at its onset,
//! the sound and the notes both late by how late a hit is found (its
//! declared latency, measured with an impulse; run by hand it follows the
//! values at once); its sound passes through otherwise untouched; Listen
//! mutes it for a click at each hit; nothing is allocated on the audio
//! thread while another thread changes its parameters; and a slot's list
//! of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Trigger, TriggerError, Values};
use audio::Audio;
use drum_trigger::id;
use midi::Midi;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

pub(super) const RATE: SampleRate = SampleRate::constant(48_000);
pub(super) const FRAMES: u32 = 256;
pub(super) const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 32,
};

/// A drum: a decaying burst every 3,000 frames, each at its own level,
/// a little quieter on the right.
pub(super) fn input(n: usize, channel: usize) -> f32 {
    let (hit, at) = (n / 3_000, n % 3_000);
    if at >= 600 {
        return 0.0;
    }
    let level = 0.1 + 0.8 * ((hit * 37) % 10) as f32 / 10.0;
    let sign = if at % 2 == 0 { 1.0 } else { -1.0 };
    let side = if channel == 0 { 1.0 } else { 0.8 };
    level * side * (-(at as f32) / 80.0).exp() * sign * (0.6 + 0.4 * ((at * 7) % 5) as f32 / 5.0)
}

/// What a run gives: the sound out (left), and each note-on and note-off
/// as (frame from the start, note, velocity).
#[derive(Debug, Default, PartialEq)]
struct Heard {
    sound: Vec<f32>,
    ons: Vec<(usize, u8, u8)>,
    offs: Vec<(usize, u8)>,
}

/// Run `blocks` blocks through the engine, setting `changes` (block,
/// parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> Heard {
    playing(input, blocks, changes)
}

/// [`through_the_engine`], playing `input`.
fn playing(input: impl Fn(usize, usize) -> f32, blocks: usize, changes: &[(usize, &str, f64)]) -> Heard {
    let (controller, mut trigger) = Trigger::new(RATE, FRAMES);
    let mut rig = Rig::new(&trigger, &FORMAT);
    let mut heard = Heard::default();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a trigger parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut trigger, &block);
        heard
            .sound
            .extend_from_slice(rig.output::<Audio>(0).expect("a sound out").channel(0));
        let start = n * FRAMES as usize;
        for event in rig.output::<Midi>(1).expect("a midi out").iter() {
            match event.bytes {
                [0x90, note, velocity] => heard.ons.push((start + event.offset as usize, note, velocity)),
                [0x80, note, _] => heard.offs.push((start + event.offset as usize, note)),
                other => panic!("{other:?}"),
            }
        }
        block = block.next();
        controller.collect();
    }
    heard
}

/// The hits the DSP's chain finds called directly, a new chain where the
/// algorithm changes: each as a note-on at its onset, played as late as a
/// hit is found; and that latency, block by block.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> (Vec<(usize, u8, u8)>, Vec<u32>) {
    let mut values = Values::default();
    let mut chain = crate::chain(&values, RATE, FRAMES);
    let parameters = drum_trigger::parameters();
    let latencies = crate::algorithm_latencies(RATE, FRAMES);
    let mut ons = Vec::new();
    let mut late = Vec::new();
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = drum_trigger::position(name).expect("a trigger parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if crate::rebuilds(&before, &values) {
            chain = crate::chain(&values, RATE, FRAMES);
        } else if values != before {
            crate::sync(&mut chain, &values, RATE, FRAMES);
        }
        let latency = crate::latency_of(&values, RATE, &latencies) as usize;
        late.push(latency as u32);
        for k in 0..FRAMES as usize {
            let at = n * FRAMES as usize + k;
            if let Some(hit) = chain.detect_tick(f64::from(input(at, 0)), f64::from(input(at, 1))) {
                // Found `latency` frames after its onset, and played as late.
                let onset = at - latency;
                ons.push((onset + latency, values.note(), crate::velocity(hit)));
            }
        }
    }
    (ons, late)
}

fn choice(at: usize, count: usize) -> f64 {
    at as f64 / (count - 1) as f64
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    for (at, name) in crate::places() {
        assert_eq!(drum_trigger::position(name), Some(at), "{name}");
    }
    assert_eq!(crate::places().len(), drum_trigger::PARAMETER_COUNT);
}

#[test]
fn it_finds_what_the_dsp_finds_called_directly_and_its_sound_passes_through_late_by_its_latency() {
    let changes = [
        (40, id::THRESHOLD, 0.7),
        (80, id::SENSITIVITY, 0.4),
        (120, id::NOTE, 38.0 / 127.0),
        (160, id::VELOCITY_CURVE, choice(2, 4)),
        (200, id::DYNAMICS, 0.9),
        (240, id::VELOCITY_MIN, 0.2),
        (280, id::SIDECHAIN_HIGH_PASS, 0.08),
        (320, id::SIDECHAIN_LOW_PASS, 0.4),
        (360, id::ALGORITHM, choice(3, 7)),
        (440, id::RETRIGGER, 0.6),
        (480, id::ALGORITHM, 0.0),
        (520, id::VELOCITY_MAX, 0.5),
    ];
    let engine = through_the_engine(600, &changes);
    let (direct, late) = by_hand(600, &changes);
    assert!(direct.len() > 20, "it found hits: {}", direct.len());
    assert!(
        direct.iter().any(|on| on.1 == 38) && direct.iter().any(|on| on.1 == 36),
        "on both notes"
    );
    assert_eq!(engine.ons, direct);
    assert!(
        late.iter().any(|l| *l > late[0]),
        "the latency moved with Sensitivity and the algorithm: {late:?}"
    );
    let sound: Vec<f32> = (0..600 * FRAMES as usize)
        .map(|n| {
            let late = late[n / FRAMES as usize] as usize;
            if n >= late { input(n - late, 0) } else { 0.0 }
        })
        .collect();
    assert!(
        engine.sound.iter().zip(&sound).all(|(a, b)| a.to_bits() == b.to_bits()),
        "the sound passes through, late by the latency"
    );
    // Each note ends 4 ms (192 frames) after it starts, across blocks too.
    let ends: Vec<(usize, u8)> = engine
        .ons
        .iter()
        .map(|(at, note, _)| (at + 192, *note))
        .filter(|(at, _)| *at < 600 * FRAMES as usize)
        .collect();
    assert_eq!(engine.offs, ends);
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    let (_, mut trigger) = Trigger::new(RATE, FRAMES);
    let mut rig = Rig::new(&trigger, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..3 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            rig.input::<Audio>(0).unwrap().channel_mut(0)[100] = 1.0;
        }
        rig.run(&mut trigger, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard.iter().position(|s| *s == 1.0).expect("the impulse");
    assert_eq!(peak as u32 - (FRAMES + 100), trigger.latency());
    // 1 ms of confirmation at 48 kHz (the default Sensitivity), and the
    // peak envelope has no FFT.
    assert_eq!(trigger.latency(), 48);
}

#[test]
fn listen_mutes_the_sound_for_a_click_at_each_hit() {
    let heard = through_the_engine(100, &[(0, id::LISTEN, 1.0)]);
    assert!(heard.ons.len() > 3);
    // Each click is 2 ms (96 frames) from the frame its hit was found.
    let clicking = heard.sound.iter().filter(|s| **s != 0.0).count();
    assert!(
        clicking > 0 && clicking <= heard.ons.len() * 96,
        "{clicking} frames for {} hits",
        heard.ons.len()
    );
    assert!(
        heard.sound[..heard.ons[0].0].iter().all(|s| *s == 0.0),
        "silent before the first hit"
    );
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Trigger::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("shimmer"), Normalized::new(0.5)),
        Err(TriggerError::NoSuchParameter { .. })
    ));
    assert!(
        controller
            .set_index(drum_trigger::PARAMETER_COUNT as u32, Normalized::new(0.5))
            .is_err()
    );
    controller
        .set_index(drum_trigger::position(id::THRESHOLD).unwrap() as u32, Normalized::new(0.5))
        .unwrap();
    assert_eq!(controller.values().get(id::THRESHOLD), -30.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Trigger::new(RATE, FRAMES);
    let (note, threshold) = (
        drum_trigger::position(id::NOTE).unwrap() as u32,
        drum_trigger::position(id::THRESHOLD).unwrap() as u32,
    );
    controller
        .set_all([
            (note, Normalized::new(1.0)),
            (threshold, Normalized::new(1.0)),
            (9_999, Normalized::new(0.1)),
        ])
        .unwrap();
    assert_eq!(
        (controller.values().get(id::NOTE), controller.values().get(id::THRESHOLD)),
        (127.0, 0.0)
    );
    controller.set_all([(threshold, Normalized::new(1.0))]).unwrap();
    assert_eq!(controller.values().get(id::NOTE), 36.0, "the contract's default note");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters_and_algorithm() {
    let (controller, mut trigger) = Trigger::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                // Every parameter, the algorithm among them; a chain that
                // can't be sent yet waits for the next try.
                let _ = controller.set_index(n % drum_trigger::PARAMETER_COUNT as u32, value);
                controller.collect();
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&trigger, &FORMAT);
    let notes = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut notes = 0;
        for n in 0..4_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                    *sample = input(n * FRAMES as usize + k, 0);
                }
            }
            rig.run(&mut trigger, &block);
            notes += rig
                .output::<Midi>(1)
                .map_or(0, |events| events.iter().filter(|e| e.started_note().is_some()).count());
            block = block.next();
        }
        notes
    });
    done.store(true, Ordering::Relaxed);
    let changes = turner.join().unwrap();
    assert!(changes > 0 && notes > 0, "{notes} notes while {changes} changes were made");
}

/// From every algorithm, every parameter set to three values: the audio
/// thread allocates nothing in the blocks after (a new algorithm's chain
/// is made by the controller).
#[test]
fn no_parameter_of_any_algorithm_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for algorithm in 0..drum_trigger::DetectAlgorithm::ALL.len() {
        for index in 0..drum_trigger::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[drum_trigger::position(id::ALGORITHM).unwrap()] = algorithm as f64;
                let (controller, mut trigger) = Trigger::with_values(values, RATE, FRAMES);
                let mut rig = Rig::new(&trigger, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                let mut run = |rig: &mut Rig, block: &mut Block| {
                    rig.clear_inputs(FRAMES);
                    if let Some(sound) = rig.input::<Audio>(0) {
                        for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
                            *sample = input(block.start as usize + k, 0);
                        }
                    }
                    rig.run(&mut trigger, block);
                    *block = block.next();
                };
                run(&mut rig, &mut block);
                controller.set_index(index, Normalized::new(value)).expect("a trigger parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        run(&mut rig, &mut block);
                    }
                });
                if calls > 0 {
                    allocated.push(format!(
                        "{:?} {:?} = {value}: {calls}",
                        drum_trigger::DetectAlgorithm::ALL[algorithm],
                        drum_trigger::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

/// One sample that isn't a number, is infinite or is as large as an `f32`
/// goes: the hits after it are found as they are without it.
#[test]
fn hits_are_found_after_a_broken_sample() {
    const BLOCKS: usize = 300;
    const AT: usize = 20_000;
    let later = |heard: Heard| heard.ons.into_iter().filter(|(at, ..)| *at > AT + 24_000).collect::<Vec<_>>();
    let clean = later(through_the_engine(BLOCKS, &[]));
    assert!(clean.len() > 5, "{clean:?}");
    for broken in dsp_core::golden::BROKEN {
        let heard = playing(|n, channel| if n == AT { broken } else { input(n, channel) }, BLOCKS, &[]);
        assert_eq!(later(heard), clean, "after {broken}");
    }
}
