//! `process`, called by hand: FTS Unison on the engine plays exactly what
//! `pitch-dsp`'s unison plays called directly (voiced as the plug-in voiced
//! it, its output trim in `f32`), through every parameter's change, the
//! engine's included; its latency is its engine's; nothing is allocated on
//! the audio thread while another thread changes its parameters; and a
//! slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Unison, UnisonError, Values};
use audio::Audio;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};
use unison::id;

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A voice-like line, different per side.
fn input(n: usize, channel: usize) -> f32 {
    let t = n as f32 / 48_000.0;
    ((t * 220.0 * std::f32::consts::TAU).sin() * 0.3 + (t * 331.0 * std::f32::consts::TAU).sin() * 0.1)
        * if channel == 0 { 1.0 } else { 0.8 }
}

const CHANGES: [(usize, &str, f64); 8] = [
    (20, id::VOICES, 1.0),
    (40, id::DETUNE, 0.6),
    (60, id::SPREAD, 0.3),
    (80, id::DELAY, 0.25),
    (100, id::DRY, 0.0),
    (120, id::WET, 1.0),
    (140, id::ENGINE, 0.5),
    (160, id::OUTPUT, 0.4),
];

fn through_the_engine(blocks: usize) -> [Vec<f32>; 2] {
    through(blocks, false)
}

/// The same, a panel that looks at it now and then or none.
fn through(blocks: usize, look: bool) -> [Vec<f32>; 2] {
    let (controller, mut unison) = Unison::new(RATE, FRAMES);
    let mut rig = Rig::new(&unison, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            controller.set(&ParameterId::name(*name), Normalized::new(*value)).unwrap();
        }
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        if look && n % 5 == 2 {
            drop(controller.reader().feeds());
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut unison, &block));
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(channel));
        }
        block = block.next();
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

/// The same through `pitch-dsp`'s unison, voiced every block as the
/// plug-in voiced it.
fn by_hand(blocks: usize) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut engine = crate::engine(&values, RATE, FRAMES);
    let parameters = unison::parameters();
    // The output gain glides to where it's set.
    let mut level = [dsp_core::Glide::new(f64::from(RATE.hz())); 2];
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            let at = unison::position(name).unwrap();
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        engine.config = crate::config(&values);
        engine.update_voicing();
        let gain = crate::output_gain(&values);
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        engine.process(&mut left, &mut right);
        for (side, heard) in [left, right].iter().enumerate() {
            out[side].extend(heard.iter().map(|s| (s * level[side].next(gain)) as f32));
        }
    }
    out
}

/// Looking at it changes no sample of the sound, and allocates nothing on
/// the audio thread.
#[test]
fn a_panel_that_looks_changes_no_sample() {
    let bits = |look: bool| through(200, look).map(|side| side.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    assert!(bits(false) == bits(true));
}

#[test]
fn the_places_it_reads_are_the_contracts_and_its_voices_are_pitch_dsps() {
    for (at, name) in crate::places() {
        assert_eq!(unison::position(name), Some(at), "{name}");
    }
    assert_eq!(crate::places().len(), unison::PARAMETER_COUNT);
    assert_eq!(unison::MAX_VOICES as usize, pitch_dsp::unison::MAX_VOICES);
}

#[test]
fn it_plays_what_pitch_dsp_plays_called_directly_through_every_parameter() {
    let (engine, direct) = (through_the_engine(200), by_hand(200));
    assert!(engine[0].iter().any(|s| s.abs() > 0.1), "it sounds");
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

#[test]
fn its_latency_is_its_engines() {
    let latencies = crate::latencies(RATE, FRAMES);
    for (n, _) in unison::ENGINES.iter().enumerate() {
        let mut values = Values::default();
        values.0[unison::position(id::ENGINE).unwrap()] = n as f64;
        let (controller, unison) = Unison::with_values(values, RATE, FRAMES);
        let direct = crate::engine(&values, RATE, FRAMES);
        assert_eq!(unison.latency() as usize, direct.latency(), "engine {n}");
        assert_eq!(controller.latency(), latencies[n]);
    }
    let (controller, _) = Unison::new(RATE, FRAMES);
    assert_eq!(controller.most_latency(), latencies.iter().copied().max().unwrap());
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters() {
    let (controller, mut unison) = Unison::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let _ = controller.set_index(n % unison::PARAMETER_COUNT as u32, Normalized::new(f64::from(n % 11) / 10.0));
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&unison, &FORMAT);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        for n in 0..2_000 {
            rig.clear_inputs(FRAMES);
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, 0);
            }
            rig.run(&mut unison, &block);
            block = block.next();
        }
    });
    done.store(true, Ordering::Relaxed);
    assert!(turner.join().unwrap() > 100, "the other thread changed it");
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_and_a_slots_values_are_the_whole_truth() {
    let (controller, _) = Unison::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("formant"), Normalized::new(0.5)),
        Err(UnisonError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(unison::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    let dry = unison::position(id::DRY).unwrap() as u32;
    controller.set_all([(dry, Normalized::new(0.0))]);
    assert_eq!(controller.values().get(id::DRY), 0.0);
    controller.set_all([]);
    assert_eq!(controller.values().get(id::DRY), 1.0, "back to the plug-in's default");
}
