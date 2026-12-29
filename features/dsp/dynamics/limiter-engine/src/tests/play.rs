//! `process`, called by hand: the limiter on the engine plays exactly what
//! dynamics-dsp's limiter plays called directly, parameter changes
//! included; its latency is what an impulse measures; no sample passes the
//! ceiling; nothing is allocated on the audio thread while another thread
//! changes its parameters; and a slot's list of values is the whole truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Limiter, LimiterError, Values};
use audio::Audio;
use dynamics_dsp::limiter::Limiter as Engine;
use limiter::id;
use parameters::{Normalized, ParameterId};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

pub(super) const RATE: SampleRate = SampleRate::constant(48_000);
pub(super) const FRAMES: u32 = 256;
pub(super) const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Loud, with peaks, different per side.
pub(super) fn input(n: usize, channel: usize) -> f32 {
    let tone = ((n as f32) * 0.031 + channel as f32).sin() * 0.9;
    if n.is_multiple_of(997) { 1.6 } else { tone }
}

fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut limiter) = Limiter::new(RATE, FRAMES);
    let mut rig = Rig::new(&limiter, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a limiter parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut limiter, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through dynamics-dsp's limiter called directly.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut engine = Engine::new(f64::from(RATE.hz()), crate::settings(&values));
    let parameters = limiter::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = limiter::position(name).expect("a limiter parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if engine.settings() != crate::settings(&values) {
            engine.set_settings(crate::settings(&values));
        }
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let mut left: Vec<f64> = range.clone().map(|k| f64::from(input(k, 0))).collect();
        let mut right: Vec<f64> = range.map(|k| f64::from(input(k, 1))).collect();
        engine.process(&mut left, &mut right);
        out[0].extend(left.iter().map(|s| *s as f32));
        out[1].extend(right.iter().map(|s| *s as f32));
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    let places = crate::places();
    for (at, name) in &places {
        assert_eq!(limiter::position(name), Some(*at), "{name}");
    }
    assert_eq!(places.len(), limiter::PARAMETER_COUNT);
}

#[test]
fn it_plays_what_dynamics_dsp_plays_called_directly_through_parameter_changes() {
    let changes = [
        (10, id::INPUT, 0.8),
        (20, id::CEILING, 0.5),
        (30, id::RELEASE, 0.2),
        (40, id::CHARACTER, 1.0),
        (50, id::TRUE_PEAK, 0.0),
    ];
    let engine = through_the_engine(70, &changes);
    let direct = by_hand(70, &changes);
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
    // -10 dB from block 20 on, once the ceiling has come down: nothing over
    // it (in f32).
    let ceiling = 10.0_f32.powf(-10.0 / 20.0);
    let over = engine
        .iter()
        .flat_map(|c| c[30 * FRAMES as usize..].iter())
        .fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(over <= ceiling * (1.0 + 1e-6), "{over} over {ceiling}");
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    impulse(0.0, 0);
    impulse(1.0, 47);
}

/// Below the ceiling, a hard clip: the impulse comes out `latency` frames
/// after it went in.
fn impulse(true_peak: f64, latency: u32) {
    let mut values = Values::default();
    values.0[limiter::position(id::CHARACTER).unwrap()] = 0.0;
    values.0[limiter::position(id::TRUE_PEAK).unwrap()] = true_peak;
    let (controller, mut limiter) = Limiter::with_values(values, RATE, FRAMES);
    assert_eq!((controller.latency(), controller.most_latency()), (latency, 47));
    let mut rig = Rig::new(&limiter, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..4 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 0.5;
            }
        }
        rig.run(&mut limiter, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    let peak = heard
        .iter()
        .enumerate()
        .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
    assert_eq!(peak.0 as u32 - (FRAMES + 100), limiter.latency());
    assert_eq!(limiter.latency(), latency);
}

/// In a graph the switch is heard on the frame its latency is compensated
/// from, and an envelope on it does nothing.
#[test]
fn the_switch_waits_for_the_graph() {
    let (controller, mut limiter) = Limiter::new(RATE, FRAMES);
    let mut rig = Rig::new(&limiter, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut run = |limiter: &mut crate::LimiterProcessor| {
        rig.clear_inputs(FRAMES);
        rig.run(limiter, &block);
        block = block.next();
    };
    limiter.compensate(47);
    let switch = limiter::position(id::TRUE_PEAK).unwrap() as u32;
    limiter.automate(0, switch, 0.0);
    run(&mut limiter);
    assert_eq!(limiter.latency(), 47, "an envelope moved the latency");
    limiter.release_automation();
    controller.set_index(switch, Normalized::new(0.0)).unwrap();
    assert_eq!(controller.latency(), 0);
    run(&mut limiter);
    assert_eq!(limiter.latency(), 47, "it moved before the graph did");
    limiter.compensate(0);
    assert_eq!(limiter.latency(), 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Limiter::new(RATE, FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("lookahead"), Normalized::new(0.5)),
        Err(LimiterError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(limiter::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(limiter::position(id::CEILING).unwrap() as u32, Normalized::new(0.0))
        .unwrap();
    assert_eq!(controller.values().get(id::CEILING), -20.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Limiter::new(RATE, FRAMES);
    let (ceiling, input) = (
        limiter::position(id::CEILING).unwrap() as u32,
        limiter::position(id::INPUT).unwrap() as u32,
    );
    controller.set_all([
        (ceiling, Normalized::new(0.5)),
        (input, Normalized::new(1.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::CEILING), controller.values().get(id::INPUT)),
        (-10.0, 24.0)
    );
    controller.set_all([(input, Normalized::new(1.0))]);
    assert_eq!(controller.values().get(id::CEILING), -0.3, "the contract's default ceiling");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters() {
    let (controller, mut limiter) = Limiter::new(RATE, FRAMES);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                let _ = controller.set_index(n % limiter::PARAMETER_COUNT as u32, value);
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&limiter, &FORMAT);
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
            rig.run(&mut limiter, &block);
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

/// Every parameter, set to three values: the audio thread allocates nothing
/// in the blocks after.
#[test]
fn no_parameter_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for index in 0..limiter::PARAMETER_COUNT as u32 {
        for value in [0.0, 0.37, 1.0] {
            let (controller, mut limiter) = Limiter::new(RATE, FRAMES);
            let mut rig = Rig::new(&limiter, &FORMAT);
            let mut block = Block::new(0, FRAMES, RATE);
            rig.clear_inputs(FRAMES);
            rig.run(&mut limiter, &block);
            block = block.next();
            controller.set_index(index, Normalized::new(value)).expect("a limiter parameter");
            let ((), calls) = architect::rt::allocator_calls(|| {
                for _ in 0..3 {
                    rig.clear_inputs(FRAMES);
                    rig.run(&mut limiter, &block);
                    block = block.next();
                }
            });
            if calls > 0 {
                allocated.push(format!("{:?} = {value}: {calls}", limiter::parameters()[index as usize].id));
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

#[test]
fn master_lookahead_nulls_and_limits_without_allocating() {
    let (controller, mut processor) = crate::MasterLimiter::new(RATE, FRAMES);
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let delay = processor.latency() as usize;
    assert_eq!(delay, 288);
    for n in 0..18 {
        if n == 6 {
            controller.set_all([(0, Normalized::new(1.0)), (1, Normalized::new(0.7))]);
        }
        rig.clear_inputs(FRAMES);
        for (i, x) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
            *x = input(n * 256 + i, 0) * 0.2;
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
        for (i, &sample) in rig.output::<Audio>(0).unwrap().channel(0).iter().enumerate() {
            if n < 6 {
                assert_eq!(sample, (n * 256 + i).checked_sub(delay).map_or(0.0, |j| input(j, 0) * 0.2));
            } else if n > 10 {
                assert!(sample.abs() <= 0.502);
            }
        }
        block = block.next();
    }
}
