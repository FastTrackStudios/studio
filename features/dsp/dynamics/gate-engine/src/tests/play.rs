//! `process`, called by hand: the gate on the engine plays exactly what
//! dynamics-dsp's drum gate plays called directly in its Drum style, and
//! its classic gate in its Classic style (the default), parameter and mode
//! changes included, keyed by its input or by its `key` input; its declared
//! latency is what an impulse measures, in every mode; nothing is allocated on the audio thread while another
//! thread changes its parameters; and a slot's list of values is the whole
//! truth.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{Gate, GateError, Values};
use audio::Audio;
use dynamics_dsp::gate::DrumGate;
use dynamics_dsp::gate::classic::Gate as ClassicGate;
use gate::{Mode, id};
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

/// Drum hits over bleed, different per side.
pub(super) fn input(n: usize, channel: usize) -> f32 {
    let bleed = (((n * 13 + channel * 7) % 97) as f32 / 97.0 - 0.5) * 0.01;
    let since = n % 6_000;
    if since < 600 {
        (since as f32 * 0.2).sin() * 0.8 * (1.0 - since as f32 / 600.0) + bleed
    } else {
        bleed
    }
}

/// The defaults in the Drum style.
pub(super) fn drum() -> Values {
    let mut values = Values::default();
    values.0[gate::position(id::STYLE).unwrap()] = 1.0;
    values
}

fn through_the_engine(blocks: usize, changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    let (controller, mut gate) = Gate::with_values(drum(), RATE);
    let mut rig = Rig::new(&gate, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a gate parameter");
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
    let mut values = drum();
    let mut gate = DrumGate::new(f64::from(RATE.hz()), 2, crate::settings(&values));
    let parameters = gate::parameters();
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..blocks {
        let before = values;
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = gate::position(name).expect("a gate parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if values != before && gate.settings() != crate::settings(&values) {
            gate.set_settings(crate::settings(&values));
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
    let places = crate::places();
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
fn its_declared_latency_is_what_an_impulse_measures_in_every_mode() {
    for mode in Mode::ALL {
        // Wide open: no reduction, so the impulse comes out where the
        // look-ahead puts it.
        let mut values = drum();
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
        let peak = heard
            .iter()
            .enumerate()
            .fold((0, 0.0_f32), |best, (k, s)| if s.abs() > best.1 { (k, s.abs()) } else { best });
        assert_eq!(
            peak.0 as u32 - (FRAMES + 100),
            gate.latency(),
            "{mode:?}: the impulse lands at {}",
            peak.0
        );
        assert_eq!(gate.latency() as usize, DrumGate::latency_for(mode, 48_000.0));
    }
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Gate::new(RATE);
    assert!(matches!(
        controller.set(&ParameterId::name("lookahead"), Normalized::new(0.5)),
        Err(GateError::NoSuchParameter { .. })
    ));
    assert!(controller.set_index(gate::PARAMETER_COUNT as u32, Normalized::new(0.5)).is_err());
    controller
        .set_index(gate::position(id::LENGTH).unwrap() as u32, Normalized::new(1.0))
        .unwrap();
    assert_eq!(controller.values().get(id::LENGTH), 2000.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Gate::new(RATE);
    let (threshold, ghost) = (
        gate::position(id::THRESHOLD).unwrap() as u32,
        gate::position(id::GHOST).unwrap() as u32,
    );
    controller.set_all([
        (threshold, Normalized::new(1.0)),
        (ghost, Normalized::new(1.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::THRESHOLD), controller.values().get(id::GHOST)),
        (0.0, 1.0)
    );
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

/// Every mode, every parameter, each set to three values: the audio thread
/// allocates nothing in the blocks after.
#[test]
fn no_parameter_of_any_mode_allocates_on_the_audio_thread() {
    let mut allocated = Vec::new();
    for (style, mode) in [0.0, 1.0]
        .into_iter()
        .flat_map(|style| (0..Mode::ALL.len()).map(move |mode| (style, mode)))
    {
        for index in 0..gate::PARAMETER_COUNT as u32 {
            for value in [0.0, 0.37, 1.0] {
                let mut values = Values::default();
                values.0[gate::position(id::STYLE).unwrap()] = style;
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
                    allocated.push(format!(
                        "style {style}, {:?} {:?} = {value}: {calls}",
                        Mode::ALL[mode],
                        gate::parameters()[index as usize].id
                    ));
                }
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}

/// A key: a hit every 6,000 frames, nothing between.
fn key(n: usize) -> f32 {
    let since = n % 6_000;
    if since < 300 { 0.9 } else { 0.0 }
}

/// The Classic style through the engine: `values`, then `changes`, its key
/// input fed [`key`] when `keyed`.
fn classic_through_the_engine(values: Values, blocks: usize, changes: &[(usize, &str, f64)], keyed: bool) -> Vec<f32> {
    let (controller, mut gate) = Gate::with_values(values, RATE);
    let mut rig = Rig::new(&gate, &FORMAT);
    let mut out = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a gate parameter");
        }
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
            if keyed {
                for (k, sample) in rig.input::<Audio>(1).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    *sample = key(n * FRAMES as usize + k);
                }
            }
        }
        rig.run(&mut gate, &block);
        out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    out
}

/// The same through the classic gate called directly, as the plug-in drove
/// it: keyed by the frame's loudest channel (the key's, or the input's).
fn classic_by_hand(mut values: Values, blocks: usize, changes: &[(usize, &str, f64)], keyed: bool) -> Vec<f32> {
    let mut gate = ClassicGate::new(f64::from(RATE.hz()), crate::config(&values));
    let parameters = gate::parameters();
    let mut out = Vec::new();
    for n in 0..blocks {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            let at = gate::position(name).unwrap();
            values.0[at] = parameters[at].plain(Normalized::new(*value));
            gate.set_config(crate::config(&values));
        }
        for k in n * FRAMES as usize..(n + 1) * FRAMES as usize {
            let level = if crate::keyed(&values) {
                if keyed { key(k).abs() } else { 0.0 }
            } else {
                input(k, 0).abs().max(input(k, 1).abs())
            };
            let _ = gate.process_sample_keyed(0.0, f64::from(level));
            out.push(input(k, 0) * gate.gain() as f32);
        }
    }
    out
}

fn same(engine: &[f32], direct: &[f32]) {
    if let Some(k) = engine.iter().zip(direct).position(|(a, b)| a.to_bits() != b.to_bits()) {
        panic!("first difference at frame {k}: {} against {}", engine[k], direct[k]);
    }
}

#[test]
fn the_classic_style_is_the_default_and_plays_the_classic_gate_called_directly() {
    assert_eq!(crate::style(&Values::default()), gate::Style::Classic);
    let changes = [
        (10, id::THRESHOLD, 0.5),
        (20, id::ATTACK, 0.6),
        (30, id::HOLD, 0.2),
        (40, id::RELEASE, 0.3),
        (50, id::RANGE, 0.25),
        (60, id::HYSTERESIS, 0.9),
    ];
    let engine = classic_through_the_engine(Values::default(), 100, &changes, false);
    assert!(engine.iter().any(|s| s.abs() > 0.1), "it opened on the hits");
    same(&engine, &classic_by_hand(Values::default(), 100, &changes, false));
    // No latency.
    let (_, gate) = Gate::new(RATE);
    assert_eq!(gate.latency(), 0);
}

#[test]
fn keyed_by_the_sidechain_it_opens_on_the_key_and_stays_shut_without_one() {
    let mut values = Values::default();
    values.0[gate::position(id::KEY).unwrap()] = 1.0;
    let changes = [(40, id::RELEASE, 0.2)];
    let engine = classic_through_the_engine(values, 100, &changes, true);
    same(&engine, &classic_by_hand(values, 100, &changes, true));
    // The key's hits open it: loud while they last.
    assert!(engine[..300].iter().any(|s| s.abs() > 0.1));
    // Nothing on the key: shut, the input 90 dB down at most.
    let shut = classic_through_the_engine(values, 20, &[], false);
    assert!(
        shut.iter().all(|s| s.abs() < 1e-4),
        "{}",
        shut.iter().fold(0.0_f32, |p, s| p.max(s.abs()))
    );
}

#[test]
fn the_drum_style_keyed_by_the_sidechain_plays_the_drum_gate_keyed() {
    let mut values = drum();
    values.0[gate::position(id::SIDECHAIN).unwrap()] = 1.0;
    let (_, mut gate) = Gate::with_values(values, RATE);
    let mut direct = DrumGate::new(f64::from(RATE.hz()), 2, crate::settings(&values));
    let mut rig = Rig::new(&gate, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..60 {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
            for (k, sample) in rig.input::<Audio>(1).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = key(n * FRAMES as usize + k);
            }
        }
        rig.run(&mut gate, &block);
        let out = rig.output::<Audio>(0).unwrap();
        for k in 0..FRAMES as usize {
            let at = n * FRAMES as usize + k;
            let mut frame = [f64::from(input(at, 0)), f64::from(input(at, 1))];
            let sidechain = [f64::from(key(at)), f64::from(key(at))];
            direct.process_frame(&mut frame, Some(&sidechain));
            assert_eq!(out.channel(0)[k].to_bits(), (frame[0] as f32).to_bits(), "frame {at}");
        }
        block = block.next();
    }
}

/// Run with cargo test --release -p gate-engine drum_cpu -- --ignored --nocapture.
#[test]
#[ignore = "wall-clock benchmark"]
fn drum_cpu() {
    use std::{hint::black_box, time::Instant};

    let mut values = drum();
    values.0[gate::position(id::MODE).unwrap()] = 3.0;
    values.0[gate::position(id::SIDECHAIN).unwrap()] = 1.0;
    let (_controller, mut gate) = Gate::with_values(values, RATE);
    let mut rig = Rig::new(&gate, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    rig.clear_inputs(FRAMES);
    for port in 0..2 {
        for channel in 0..2 {
            for (n, sample) in rig.input::<Audio>(port).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n + port * 100, channel);
            }
        }
    }
    let start = Instant::now();
    for _ in 0..18_750 {
        rig.run(black_box(&mut gate), &block);
        block = block.next();
    }
    let elapsed = start.elapsed().as_secs_f64();
    eprintln!(
        "100 s stereo keyed toms, 48 kHz, 256 frames: {elapsed:.3} s, {:.1} ns/frame",
        elapsed * 1e9 / 4_800_000.0
    );
}

#[test]
fn bypass_rest_keeps_gate_latency_and_refuses_automation_and_allocates_nothing() {
    for values in [Values::default(), drum()] {
        let (_, mut gate) = Gate::with_values(values, RATE);
        let mut rig = Rig::new(&gate, &FORMAT);
        let block = Block::new(0, FRAMES, RATE);
        rig.run(&mut gate, &block);
        let before = gate.latency();
        assert!(architect::rt::assert_no_alloc(|| gate.skip_bypassed(true)));
        assert_eq!(gate.latency(), before);
        gate.automate(0, 0, 0.5);
        assert!(!gate.skip_bypassed(false));
        gate.release_automation();
        rig.run(&mut gate, &block);
        assert!(gate.skip_bypassed(true));
    }
}

#[test]
fn level_on_landing_matches_a_sustained_signal_even_at_a_zero_crossing_and_allocates_nothing() {
    let (_controller, mut effect) = Gate::new(RATE);
    let mut rig = Rig::new(&effect, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut previous = 0.;
    for i in 0..=401 {
        rig.clear_inputs(128);
        let zeros = usize::from(i == 401);
        for c in 0..2 {
            rig.input::<Audio>(0).unwrap().channel_mut(c)[zeros..128].fill(0.75);
        }
        architect::rt::assert_no_alloc(|| {
            if i >= 400 {
                effect.restart_dynamics(true);
            }
            rig.run(&mut effect, &block);
        });
        let y = &rig.output::<Audio>(0).unwrap().channel(0)[..128];
        if i >= 400 {
            assert!(previous > 0.);
            assert!(y[..zeros].iter().all(|&x| x == 0.));
            assert!(y[zeros..].iter().all(|&x| x == previous), "{previous} -> {}", y[zeros]);
        }
        previous = y[127];
        block = block.next();
    }
}
