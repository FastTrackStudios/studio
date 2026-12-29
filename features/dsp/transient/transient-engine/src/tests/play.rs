//! `process`, called by hand: the transient designer on the engine plays
//! exactly what transient-dsp's shaper plays called directly, through
//! parameter changes; its declared latency is what an impulse measures;
//! nothing is allocated on the audio thread while another thread changes
//! its parameters; and a slot's list of values is the whole truth.
//! (transient-dsp has no reference renders to replay.)

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Transient, TransientError, Values};
use audio::Audio;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};
use transient::id;
use transient_dsp::TransientDesigner;

architect::rt::count_allocations!();

pub(super) const RATE: SampleRate = SampleRate::constant(48_000);
pub(super) const FRAMES: u32 = 256;
pub(super) const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A drum hit every 6,000 frames: an instant rise and a 60 ms decay of a
/// 180 Hz tone, a little different per side.
pub(super) fn input(n: usize, channel: usize) -> f32 {
    let t = (n % 6_000) as f32;
    let level = if channel == 0 { 0.5 } else { 0.4 };
    level * (-t / 2_880.0).exp() * (t * 180.0 * core::f32::consts::TAU / 48_000.0).sin()
}

/// Run `blocks` blocks through the engine's transient designer, setting
/// `changes` (block, parameter, normalized value) before their block.
fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut transient) = Transient::new(RATE);
    let mut rig = Rig::new(&transient, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a transient parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut transient, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through transient-dsp's shaper called directly.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut shaper = TransientDesigner::new(f64::from(RATE.hz()));
    crate::sync(&mut shaper, &values);
    let parameters = transient::parameters();
    // The output gain glides to where it's set.
    let mut level = dsp_core::Glide::new(f64::from(RATE.hz()));
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = transient::position(name).expect("a transient parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        crate::sync(&mut shaper, &values);
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let (left, right) = crate::tick(&mut shaper, level.next(values.output()), input(k, 0), input(k, 1));
            out[0].push(left);
            out[1].push(right);
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    let places = crate::places();
    assert_eq!(places.len(), transient::PARAMETER_COUNT);
    for (at, name) in places {
        assert_eq!(transient::position(name), Some(at), "{name}");
    }
}

#[test]
fn at_its_defaults_it_is_a_null() {
    let heard = through_the_engine(100, &[]);
    for (channel, heard) in heard.iter().enumerate() {
        for (k, sample) in heard.iter().enumerate() {
            assert_eq!(sample.to_bits(), input(k, channel).to_bits(), "channel {channel}, frame {k}");
        }
    }
}

#[test]
fn it_plays_what_transient_dsp_plays_called_directly_through_parameter_changes() {
    // Each change in the middle of a hit's decay, a hit (every 6,000
    // frames, about 23 blocks) or two before the next.
    let changes = [
        (10, id::ATTACK, 0.8),
        (30, id::SUSTAIN, 0.2),
        (55, id::ATTACK_TIME, 0.6),
        (80, id::SUSTAIN_TIME, 0.3),
        (105, id::OUTPUT, 0.6),
        (130, id::KEY_WINDOW, 0.9),
        (150, id::ATTACK, 0.1),
    ];
    let engine = through_the_engine(180, &changes);
    let direct = by_hand(180, &changes);
    let plain = through_the_engine(180, &[]);
    assert!(engine[0].iter().zip(&plain[0]).any(|(a, b)| (a - b).abs() > 1e-3), "it shaped");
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
fn its_declared_latency_is_what_an_impulse_measures() {
    // Shaping hard: the impulse still comes out where it went in.
    let mut values = Values::default();
    values.0[transient::position(id::ATTACK).unwrap()] = 12.0;
    let (_controller, mut transient) = Transient::with_values(values, RATE);
    let mut rig = Rig::new(&transient, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..4 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
            }
        }
        rig.run(&mut transient, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert!(peak.1 > 0.5, "the impulse came through: {}", peak.1);
    assert_eq!(
        peak.0 as u32 - (FRAMES + 100),
        transient.latency(),
        "the impulse lands {} frames late",
        peak.0 as i64 - i64::from(FRAMES + 100)
    );
    assert_eq!(transient.latency(), 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Transient::new(RATE);
    assert!(matches!(
        controller.set(&ParameterId::name("release"), Normalized::new(0.5)),
        Err(TransientError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(transient::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(TransientError::NoSuchParameter { .. })
    ));
    controller
        .set_index(transient::position(id::OUTPUT).unwrap() as u32, Normalized::new(0.75))
        .unwrap();
    assert_eq!(controller.values().get(id::OUTPUT), 12.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Transient::new(RATE);
    let (attack, output) = (
        transient::position(id::ATTACK).unwrap() as u32,
        transient::position(id::OUTPUT).unwrap() as u32,
    );
    controller.set_all([
        (attack, Normalized::new(1.0)),
        (output, Normalized::new(0.25)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::ATTACK), controller.values().get(id::OUTPUT)),
        (24.0, -12.0)
    );
    controller.set_all([(output, Normalized::new(0.25))]);
    assert_eq!(controller.values().get(id::ATTACK), 0.0, "the contract's default attack");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters() {
    let (controller, mut transient) = Transient::new(RATE);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                controller
                    .set_index(n % transient::PARAMETER_COUNT as u32, value)
                    .expect("a transient parameter");
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&transient, &FORMAT);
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
            rig.run(&mut transient, &block);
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

/// Every parameter, each set to three values: the audio thread allocates
/// nothing in the blocks after.
#[test]
fn no_parameter_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for index in 0..transient::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut transient) = Transient::new(RATE);
            let mut rig = Rig::new(&transient, &FORMAT);
            let mut block = Block::new(0, FRAMES, RATE);
            rig.clear_inputs(FRAMES);
            rig.run(&mut transient, &block);
            block = block.next();
            controller.set_index(index, Normalized::new(value)).expect("a transient parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for _ in 0..3 {
                    rig.clear_inputs(FRAMES);
                    rig.run(&mut transient, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", transient::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
