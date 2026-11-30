//! `process`, called by hand: the gate on the engine plays exactly what
//! dynamics-dsp's drum gate plays called directly, parameter and mode
//! changes included; its declared latency is what an impulse measures, in
//! every mode; nothing is allocated on the audio thread while another
//! thread changes its parameters; and a slot's list of values is the whole
//! truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio::Audio;
use dynamics_dsp::gate::DrumGate;
use gate::{Mode, id};
use gate_engine::{Gate, GateError, Values};
use parameters::{Normalized, ParameterId};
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

/// Drum hits over bleed, different per side.
fn input(n: usize, channel: usize) -> f32 {
    let bleed = (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.01;
    let since = n % 6_000;
    if since < 600 { (since as f32 * 0.2).sin() * 0.8 * (1.0 - since as f32 / 600.0) + bleed } else { bleed }
}

fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut gate) = Gate::new(RATE);
    let mut rig = Rig::new(&gate, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller.set(&ParameterId::name(*name), Normalized::new(*value)).expect("a gate parameter");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut gate, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The same, through dynamics-dsp's gate called directly.
fn by_hand(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let mut values = Values::default();
    let mut gate = DrumGate::new(f64::from(RATE.hz()), 2, gate_engine::settings(&values));
    let parameters = gate::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = gate::position(name).expect("a gate parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before && gate.settings() != gate_engine::settings(&values) {
            gate.set_settings(gate_engine::settings(&values));
        }
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let mut frame = [f64::from(input(k, 0)), f64::from(input(k, 1))];
            gate.process_frame(&mut frame, None);
            out[0].push(frame[0] as f32);
            out[1].push(frame[1] as f32);
        }
    }
    out
}

#[test]
fn the_places_it_reads_are_the_contracts() {
    let places = gate_engine::places();
    for (at, name) in &places {
        assert_eq!(gate::position(name), Some(*at), "{name}");
    }
    assert_eq!(places.len(), gate::PARAMETER_COUNT);
}

#[test]
fn it_plays_what_dynamics_dsp_plays_called_directly_through_parameter_and_mode_changes() {
    let changes = [
        (10, id::THRESHOLD, 0.4),
        (20, id::REDUCTION, 0.5),
        (30, id::LENGTH, 0.1),
        (40, id::MODE, 1.0 / 3.0),
        (50, id::DEBLEED, 0.9),
        (60, id::GHOST, 1.0),
        (70, id::OUTPUT, 0.7),
        (80, id::MODE, 1.0),
    ];
    let engine = through_the_engine(100, &changes);
    let direct = by_hand(100, &changes);
    assert!(engine[0].iter().any(|s| s.abs() > 0.1), "it opened");
    for channel in 0..2 {
        if let Some(k) = engine[channel].iter().zip(&direct[channel]).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("channel {channel}: first difference at frame {k}: {} against {}", engine[channel][k], direct[channel][k]);
        }
    }
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures_in_every_mode() {
    for mode in Mode::ALL {
        // Wide open: no reduction, so the impulse comes out where the
        // look-ahead puts it.
        let mut values = Values::default();
        values.0[gate::position(id::MODE).unwrap()] = Mode::ALL.iter().position(|m| *m == mode).unwrap() as f64;
        values.0[gate::position(id::REDUCTION).unwrap()] = 0.0;
        let (_, mut gate) = Gate::with_values(values, RATE);
        let mut rig = Rig::new(&gate, &FORMAT);
        let mut heard = Vec::new();
        let mut block = Block::new(0, FRAMES, RATE);
        for n in 0..4 {
            rig.clear_inputs(FRAMES);
            if n == 1 {
                for channel in 0..2 {
                    rig.input::<Audio>(0).unwrap().channel_mut(channel)[100] = 1.0;
                }
            }
            rig.run(&mut gate, &block);
            heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
            block = block.next();
        }
        let peak = heard.iter().enumerate().fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
        assert_eq!(peak.0 as u32 - (FRAMES + 100), gate.latency(), "{mode:?}: the impulse lands at {}", peak.0);
        assert_eq!(gate.latency() as usize, DrumGate::latency_for(mode, 48_000.0));
    }
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Gate::new(RATE);
    assert!(matches!(controller.set(&ParameterId::name("hysteresis"), Normalized::new(0.5)), Err(GateError::NoSuchParameter { .. })));
    assert!(controller.set_index(gate::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller.set_index(gate::position(id::LENGTH).unwrap() as u32, Normalized::new(1.0)).unwrap();
    assert_eq!(controller.values().get(id::LENGTH), 2000.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Gate::new(RATE);
    let (threshold, ghost) = (gate::position(id::THRESHOLD).unwrap() as u32, gate::position(id::GHOST).unwrap() as u32);
    controller.set_all([(threshold, Normalized::new(1.0)), (ghost, Normalized::new(1.0)), (9_999, Normalized::new(0.1))]);
    assert_eq!((controller.values().get(id::THRESHOLD), controller.values().get(id::GHOST)), (0.0, 1.0));
    controller.set_all([(ghost, Normalized::new(1.0))]);
    assert_eq!(controller.values().get(id::THRESHOLD), -30.0, "the contract's default threshold");
}

#[test]
fn processing_allocates_nothing_while_another_thread_changes_its_parameters() {
    let (controller, mut gate) = Gate::new(RATE);
    let done = Arc::new(AtomicBool::new(false));
    let turner = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let value = Normalized::new(f64::from(n % 100) / 100.0);
                let _ = controller.set_index(n % gate::PARAMETER_COUNT as u32, value);
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&gate, &FORMAT);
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
            rig.run(&mut gate, &block);
            peak = rig.output::<Audio>(0).map_or(peak, |out| out.channel(0).iter().fold(peak, |p, s| p.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let changes = turner.join().unwrap();
    assert!(changes > 0 && peak > 0.0, "it played while {changes} changes were made");
}

/// Every mode, every parameter, each set to three values: the audio thread
/// allocates nothing in the blocks after.
#[test]
fn no_parameter_of_any_mode_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for mode in 0..Mode::ALL.len() {
        for index in 0..gate::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[gate::position(id::MODE).unwrap()] = mode as f64;
                let (controller, mut gate) = Gate::with_values(values, RATE);
                let mut rig = Rig::new(&gate, &FORMAT);
                let mut block = Block::new(0, FRAMES, RATE);
                rig.clear_inputs(FRAMES);
                rig.run(&mut gate, &block);
                block = block.next();
                controller.set_index(index, Normalized::new(value)).expect("a gate parameter");
                let ((), calls) = architect::rt::allocator_calls(|| {
                    for _ in 0..3 {
                        rig.clear_inputs(FRAMES);
                        rig.run(&mut gate, &block);
                        block = block.next();
                    }
                });
                if calls > 0 {
                    allocated.push(format!("{:?} {:?} = {value}: {calls}", Mode::ALL[mode], gate::parameters()[index as usize].id));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
