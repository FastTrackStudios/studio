//! A chain on an effect slot: its parameters numbered as the Signal
//! plug-in exposes itself, set from a slot's list of values, heard exactly
//! as signal-dsp's processor hears the same changes called directly, a
//! value taken off going back to the preset's, and nothing allocated on the
//! audio thread while another thread sets them.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{HOST_PARAMETERS, SlotParameter, with_slot};
use audio::Audio;
use parameters::Normalized;
use processor::{Format, Processor as _, Rig};
use signal_dsp::block::ParamChange;
use signal_dsp::engine::{HostParam, HostParamEvent};
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::NoHost;
use signal_dsp::{BlockFactory, BuiltinFactory, Graph, rigs};
use time::{Block, SampleRate};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const SR: u32 = 48_000;
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

fn chain() -> Graph {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR as f32,
        max_block: FRAMES as usize,
        port: None,
        factories: &factories,
        host: &NoHost,
    };
    graph::build(&rigs::dsp_chain(), &options).0
}

fn input(n: usize, channel: usize) -> f32 {
    0.4 * (n as f32 * (440.0 + 110.0 * channel as f32) * std::f32::consts::TAU / SR as f32).sin()
}

#[test]
fn a_chains_parameters_are_numbered_host_first_then_every_block_in_order() {
    let (slot, _) = with_slot(FRAMES, chain());
    let numbered = slot.numbered();
    assert!(matches!(numbered[0], SlotParameter::Host { n: 0, .. }));
    assert!(matches!(numbered[HOST_PARAMETERS - 1], SlotParameter::Host { n, .. } if n == HOST_PARAMETERS - 1));
    assert!(matches!(
        numbered[HOST_PARAMETERS],
        SlotParameter::Block {
            lane: 0,
            block: 0,
            param: 0,
            ..
        }
    ));
    let graph = chain();
    let blocks: usize = (0..graph.block_count(0))
        .map(|b| graph.block(0, b).map_or(0, |b| b.params().specs().len()))
        .sum();
    assert_eq!(numbered.len(), HOST_PARAMETERS + blocks);
}

/// The first block parameter whose preset value isn't its spec's default
/// (the chain's own setting), its number and its preset.
fn preset_parameter(numbered: &[SlotParameter]) -> (usize, usize, usize, f32) {
    numbered
        .iter()
        .enumerate()
        .find_map(|(n, p)| match p {
            SlotParameter::Block {
                lane: 0,
                block,
                param,
                spec,
                preset,
            } if *preset != spec.default => Some((n, *block, *param, *preset)),
            _ => None,
        })
        .expect("dsp_chain sets some block value")
}

#[test]
fn the_slots_values_are_heard_as_the_same_changes_called_directly() {
    let (slot, mut processor) = with_slot(FRAMES, chain());
    let (n, block, param, _) = preset_parameter(slot.numbered());
    let SlotParameter::Block { spec, .. } = slot.numbered()[n] else {
        unreachable!()
    };
    let (gain, macro_1) = (1_u32, 3_u32);
    let mut rig = Rig::new(&processor, &FORMAT);
    let (mut controller, mut direct) = signal_dsp::processor_pair();
    assert!(controller.install(chain()).is_ok());
    let mut clock = Block::new(0, FRAMES, SampleRate::constant(SR));
    for k in 0..24 {
        let mut events = Vec::new();
        if k == 6 {
            slot.set_all([
                (gain, Normalized::new(0.5)),
                (macro_1, Normalized::new(0.75)),
                (n as u32, Normalized::new(0.2)),
            ]);
            events.push(HostParamEvent {
                offset: 0,
                param: HostParam::OutputGain,
                value: host_plain(1, 0.5),
            });
            events.push(HostParamEvent {
                offset: 0,
                param: HostParam::Macro(0),
                value: 0.75,
            });
            controller
                .send(signal_dsp::engine::Command::Param {
                    lane: 0,
                    block,
                    param,
                    change: ParamChange::Set(spec.denormalize(0.2)),
                })
                .ok()
                .expect("room");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("in");
        for channel in 0..2 {
            for (i, s) in sound.channel_mut(channel).iter_mut().enumerate() {
                *s = input(k * FRAMES as usize + i, channel);
            }
        }
        rig.run(&mut processor, &clock);
        clock = clock.next();
        let mut left: Vec<f32> = (0..FRAMES as usize).map(|i| input(k * FRAMES as usize + i, 0)).collect();
        let mut right: Vec<f32> = (0..FRAMES as usize).map(|i| input(k * FRAMES as usize + i, 1)).collect();
        let mut io: [&mut [f32]; 2] = [&mut left, &mut right];
        direct.process(&mut io, 2, FRAMES as usize, &[], &events);
        let out = rig.output::<Audio>(0).expect("out");
        assert_eq!(out.channel(0), &left[..], "block {k}");
        assert_eq!(out.channel(1), &right[..], "block {k}");
    }
}

fn host_plain(n: usize, position: f32) -> f32 {
    match n {
        0 => signal_dsp::param::host::INPUT_GAIN.denormalize(position),
        1 => signal_dsp::param::host::OUTPUT_GAIN.denormalize(position),
        _ => position,
    }
}

#[test]
fn a_value_taken_off_the_slot_goes_back_to_the_presets() {
    let (slot, _) = with_slot(FRAMES, chain());
    let (n, _, _, preset) = preset_parameter(slot.numbered());
    assert_eq!(slot.numbered()[n].resting(), preset, "what it rests at is the chain's own setting");
    assert_eq!(slot.numbered()[1].resting(), 0.0, "the output gain rests at 0 dB");
}

#[test]
fn nothing_is_allocated_on_the_audio_thread_while_another_thread_sets_the_slot() {
    let (slot, mut processor) = with_slot(FRAMES, chain());
    let count = slot.numbered().len() as u32;
    let slot = Arc::new(slot);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let (slot, done) = (slot.clone(), done.clone());
        thread::spawn(move || {
            let (mut k, mut turns) = (0_u32, 0_u64);
            while !done.load(Ordering::Relaxed) {
                // Wrapping: how many turns this makes depends on how long the
                // audio side takes (a loaded machine reached u32::MAX / 7).
                slot.set_all([
                    (k % count, Normalized::new(f64::from(k % 10) / 10.0)),
                    (k.wrapping_mul(7) % count, Normalized::new(0.3)),
                ]);
                slot.collect();
                k = k.wrapping_add(1);
                turns += 1;
                thread::yield_now();
            }
            turns
        })
    };
    let mut rig = Rig::new(&processor, &FORMAT);
    architect::rt::assert_no_alloc(|| {
        let mut clock = Block::new(0, FRAMES, SampleRate::constant(SR));
        for k in 0..1_000 {
            rig.clear_inputs(FRAMES);
            if let Some(sound) = rig.input::<Audio>(0) {
                for (i, s) in sound.channel_mut(0).iter_mut().enumerate() {
                    *s = input(k * FRAMES as usize + i, 0);
                }
            }
            rig.run(&mut processor, &clock);
            clock = clock.next();
        }
    });
    done.store(true, Ordering::Relaxed);
    assert!(turner.join().expect("the turner") > 0);
}

/// An envelope plays any of a chain's parameters by its number, over what
/// the slot sets, and letting go of it goes back to that.
#[test]
fn an_envelope_plays_a_blocks_parameter_and_lets_it_go_again_and_allocates_nothing() {
    let play = |automated: bool, set: f64, let_go: bool| {
        let (slot, mut processor) = with_slot(FRAMES, chain());
        let (n, ..) = preset_parameter(slot.numbered());
        let mut rig = Rig::new(&processor, &FORMAT);
        let mut clock = Block::new(0, FRAMES, SampleRate::constant(SR));
        let mut heard = Vec::new();
        for k in 0..24 {
            if k == 4 {
                slot.set_all([(n as u32, Normalized::new(set))]);
            }
            if automated && (4..12).contains(&k) {
                processor.automate(clock.start, n as u32, 0.9);
            }
            if let_go && k == 12 {
                processor.release_automation();
            }
            rig.clear_inputs(FRAMES);
            for channel in 0..2 {
                let into = rig.input::<Audio>(0).unwrap().channel_mut(channel);
                into.iter_mut()
                    .enumerate()
                    .for_each(|(i, sample)| *sample = input(k * FRAMES as usize + i, channel));
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut processor, &clock));
            heard.push(rig.output::<Audio>(0).unwrap().channel(0).to_vec());
            clock = clock.next();
        }
        heard
    };
    let held = play(true, 0.2, false);
    assert_eq!(held, play(false, 0.9, false), "as it's heard set there by hand");
    let by_hand = play(false, 0.2, false);
    assert_ne!(held[4..], by_hand[4..]);
    let let_go = play(true, 0.2, true);
    assert_eq!(let_go[..12], held[..12]);
    assert_ne!(let_go[12..], held[12..], "what the slot set comes back");
}
