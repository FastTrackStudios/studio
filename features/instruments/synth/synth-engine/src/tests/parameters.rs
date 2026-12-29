//! The synth's parameters, by `process` called by hand: it plays exactly
//! what synth-dsp's oscillator plays, called directly, through parameter
//! changes; a parameter it doesn't have is refused; a slot's list of values
//! is the whole truth; a new generator is handed what was set before it.

use crate::{Synth, SynthError, Values};
use audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::{Normalized, ParameterId};
use plugin_instance::{PluginEvents, PluginMidiEvent, midi_event::MidiEvent as Message};
use processor::{Format, Rig};
use synth::id;
use synth_dsp::{NativeOscillator, Soundsource};
use time::{Block, SampleRate};

const SR: u32 = 48_000;
const FRAMES: u32 = 256;
const BLOCKS: usize = 60;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// Notes, the wheel and a bend, block by block.
fn messages(n: usize) -> Vec<MidiEvent> {
    match n {
        0 => vec![MidiEvent::note_on(100, 0, 60, 100)],
        8 => vec![
            MidiEvent::note_on(30, 0, 67, 90),
            MidiEvent {
                offset: 31,
                bytes: [0xB0, 1, 127],
                turn: None,
            },
        ],
        20 => vec![
            MidiEvent {
                offset: 7,
                bytes: [0xE0, 0, 96],
                turn: None,
            },
            MidiEvent::note_off(200, 0, 60),
        ],
        30 => vec![MidiEvent::note_on(0, 0, 72, 110)],
        45 => vec![MidiEvent::note_off(10, 0, 67), MidiEvent::note_off(11, 0, 72)],
        _ => Vec::new(),
    }
}

/// Parameter changes, set before their block: every kind of parameter, the wave among them.
const CHANGES: &[(usize, &str, f64)] = &[
    (4, id::CUTOFF, 0.4),
    (4, id::RESONANCE, 0.7),
    (6, id::ENVELOPE_AMOUNT, 0.9),
    (10, id::WAVE, 1.0 / 3.0),
    (12, id::AMP_RELEASE, 0.05),
    (15, id::VIBRATO_DEPTH, 1.0),
    (15, id::VIBRATO_RATE, 0.8),
    (25, id::BEND_RANGE, 0.5),
    (28, id::AMP_ATTACK, 0.02),
    (28, id::FILTER_DECAY, 0.1),
    (35, id::WAVE, 1.0),
    (40, id::CUTOFF, 1.0),
];

fn through_the_engine() -> [Vec<f32>; 2] {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room for a generator");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a synth parameter");
        }
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in messages(n) {
            input.push(event);
        }
        rig.run(&mut processor, &block);
        let played = rig.output::<Audio>(0).expect("an audio output");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

/// The oscillator called directly: the moved positions handed over at a
/// block's start, the block cut at its messages' frames.
fn by_hand() -> [Vec<f32>; 2] {
    let parameters = synth::parameters();
    let mut source = NativeOscillator::new(SR);
    source.prepare(SR as f32, FRAMES as usize);
    let mut values = Values::default();
    let mut handed = values.positions(&parameters);
    let mut out = [vec![0.0; FRAMES as usize * BLOCKS], vec![0.0; FRAMES as usize * BLOCKS]];
    for n in 0..BLOCKS {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            let at = synth::position(name).expect("a synth parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        let positions = values.positions(&parameters);
        for (number, (handed, position)) in handed.0.iter_mut().zip(positions.0).enumerate() {
            if *handed != position {
                source.set_param(number as u32, position);
                *handed = position;
            }
        }
        let base = n * FRAMES as usize;
        let events = messages(n);
        let mut cuts: Vec<usize> = events.iter().map(|e| e.offset as usize).collect();
        cuts.extend([0, FRAMES as usize]);
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let here: Vec<PluginMidiEvent> = events
                .iter()
                .filter(|e| e.offset as usize == from)
                .map(|e| PluginMidiEvent {
                    offset: 0,
                    message: Message::decode(&e.bytes).expect("a message").0,
                })
                .collect();
            let events = PluginEvents {
                midi: &here,
                ..PluginEvents::EMPTY
            };
            let [left, right] = &mut out;
            source.render(
                &[],
                &[],
                &mut left[base + from..base + to],
                &mut right[base + from..base + to],
                &events,
            );
        }
    }
    out
}

#[test]
fn it_plays_what_the_oscillator_plays_called_directly_through_parameter_changes() {
    let engine = through_the_engine();
    let direct = by_hand();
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

#[test]
fn the_changes_are_heard() {
    // Against the oscillator left at its defaults: the parameters reach it.
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut plain = Vec::new();
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in messages(n) {
            input.push(event);
        }
        rig.run(&mut processor, &block);
        plain.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(0));
        block = block.next();
    }
    let changed = through_the_engine();
    let from = 5 * FRAMES as usize;
    assert!(
        plain[from..].iter().zip(&changed[0][from..]).any(|(a, b)| a != b),
        "the cutoff, the wave and the rest were heard"
    );
}

/// The first frame a note at frame 0 sounds on, from the oscillator called
/// directly: its filter's integrator puts the first sample at zero.
fn own_onset() -> usize {
    let mut source = NativeOscillator::new(SR).with_wave(synth::Wave::Square);
    source.prepare(SR as f32, FRAMES as usize);
    source.set_param(synth::number::AMP_ATTACK, 0.0);
    let on = [PluginMidiEvent {
        offset: 0,
        message: Message::decode(&[0x90, 60, 127]).expect("a note").0,
    }];
    let (mut left, mut right) = (vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]);
    source.render(
        &[],
        &[],
        &mut left,
        &mut right,
        &PluginEvents {
            midi: &on,
            ..PluginEvents::EMPTY
        },
    );
    left.iter().position(|s| *s != 0.0).expect("the note sounded")
}

#[test]
fn its_declared_latency_is_what_a_note_measures() {
    // A note's sound starts on its message's frame, as the oscillator's own does.
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller
        .set(&ParameterId::name(id::AMP_ATTACK), Normalized::new(0.0))
        .expect("a synth parameter");
    controller
        .play(Box::new(NativeOscillator::new(SR).with_wave(synth::Wave::Square)))
        .expect("room");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..3 {
        rig.clear_inputs(FRAMES);
        if n == 1 {
            rig.input::<Midi>(0)
                .expect("a midi input")
                .push(MidiEvent::note_on(100, 0, 60, 127));
        }
        rig.run(&mut processor, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(0));
        block = block.next();
    }
    let onset = heard.iter().position(|s| *s != 0.0).expect("the note sounded");
    let late = onset - (FRAMES as usize + 100) - own_onset();
    assert_eq!(late as u32, processor::Processor::latency(&processor));
    assert_eq!(late, 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = Synth::new(FRAMES, SR as f32);
    assert!(matches!(
        controller.set(&ParameterId::name("detune"), Normalized::new(0.5)),
        Err(SynthError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(synth::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(SynthError::NoSuchParameter { .. })
    ));
    controller
        .set_index(synth::number::RESONANCE, Normalized::new(0.25))
        .expect("a synth parameter");
    assert_eq!(controller.values().get(id::RESONANCE), 0.25);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = Synth::new(FRAMES, SR as f32);
    let (cutoff, sustain) = (synth::number::CUTOFF, synth::number::AMP_SUSTAIN);
    controller.set_all([
        (cutoff, Normalized::new(0.0)),
        (sustain, Normalized::new(0.5)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::CUTOFF), controller.values().get(id::AMP_SUSTAIN)),
        (20.0, 0.5)
    );
    controller.set_all([(sustain, Normalized::new(0.5))]);
    assert_eq!(
        controller.values().get(id::CUTOFF),
        synth::default::CUTOFF_HZ,
        "the contract's default cutoff"
    );
}

#[test]
fn a_generator_swapped_in_is_handed_what_was_set_before_it() {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller
        .set(&ParameterId::name(id::AMP_SUSTAIN), Normalized::new(0.25))
        .expect("a synth parameter");
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    rig.run(&mut processor, &block);
    block = block.next();
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
    // The second, called directly, with the sustain handed over.
    let mut expected = NativeOscillator::new(SR);
    expected.prepare(SR as f32, FRAMES as usize);
    let sustain = synth::number::AMP_SUSTAIN as usize;
    let parameters = synth::parameters();
    expected.set_param(sustain as u32, parameters[sustain].normalize(0.25).get());
    let on = [PluginMidiEvent {
        offset: 0,
        message: Message::decode(&[0x90, 64, 100]).expect("a note").0,
    }];
    for n in 0..40 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            rig.input::<Midi>(0).expect("a midi input").push(MidiEvent::note_on(0, 0, 64, 100));
        }
        rig.run(&mut processor, &block);
        block = block.next();
        let (mut left, mut right) = (vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]);
        let events = PluginEvents {
            midi: if n == 0 { &on } else { &[] },
            ..PluginEvents::EMPTY
        };
        expected.render(&[], &[], &mut left, &mut right, &events);
        assert_eq!(rig.output::<Audio>(0).expect("out").channel(0), &left[..], "block {n}");
    }
}
