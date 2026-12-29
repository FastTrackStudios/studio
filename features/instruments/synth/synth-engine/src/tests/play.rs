//! `process`, called by hand: the synth plays each MIDI message on its own
//! frame, and what it plays is exactly synth-dsp's generator, called directly.

use crate::Synth;
use audio::Audio;
use midi::{Midi, MidiEvent};
use plugin_instance::{PluginEvents, PluginMidiEvent, midi_event::MidiEvent as Message};
use processor::{Format, Processor, Rig};
use synth_dsp::{NativeOscillator, Soundsource};
use time::{Block, SampleRate};

const SR: u32 = 48_000;
const FRAMES: u32 = 256;
const BLOCKS: u32 = 40;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// Block `n`'s messages: two notes, the mod wheel and a pitch bend, on
/// frames inside blocks and on a block's last frame.
fn messages(n: u32) -> Vec<MidiEvent> {
    match n {
        0 => vec![MidiEvent::note_on(100, 0, 60, 100)],
        5 => vec![MidiEvent::note_on(255, 0, 64, 90)],
        10 => vec![
            MidiEvent {
                offset: 7,
                bytes: [0xB0, 1, 127],
                turn: None,
            },
            MidiEvent {
                offset: 7,
                bytes: [0xE0, 0, 96],
                turn: None,
            },
        ],
        20 => vec![MidiEvent::note_off(3, 0, 60)],
        30 => vec![MidiEvent::note_off(0, 0, 64)],
        _ => Vec::new(),
    }
}

fn through_the_processor() -> (Vec<f32>, Vec<f32>, u64) {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room for a generator");
    let mut rig = Rig::new(&processor, &FORMAT);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        rig.clear_inputs(FRAMES);
        let input = rig.input::<Midi>(0).expect("a midi input");
        for event in messages(n) {
            input.push(event);
        }
        rig.run(&mut processor, &block);
        let out = rig.output::<Audio>(0).expect("an audio output");
        left.extend_from_slice(out.channel(0));
        right.extend_from_slice(out.channel(1));
        block = block.next();
    }
    (left, right, controller.swaps())
}

/// The same generator, called directly: each block cut at its messages'
/// frames, each slice rendered with the messages on its first frame.
fn by_hand() -> (Vec<f32>, Vec<f32>) {
    let mut source = NativeOscillator::new(SR);
    source.prepare(SR as f32, FRAMES as usize);
    let (mut left, mut right) = (vec![0.0; (FRAMES * BLOCKS) as usize], vec![0.0; (FRAMES * BLOCKS) as usize]);
    for n in 0..BLOCKS {
        let base = (n * FRAMES) as usize;
        let events = messages(n);
        let mut cuts: Vec<usize> = events.iter().map(|e| e.offset as usize).collect();
        cuts.push(0);
        cuts.push(FRAMES as usize);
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
            source.render(
                &[],
                &[],
                &mut left[base + from..base + to],
                &mut right[base + from..base + to],
                &events,
            );
        }
    }
    (left, right)
}

#[test]
fn it_plays_the_generator_exactly_as_synth_dsp_does_from_each_message_frame() {
    let (left, right, swaps) = through_the_processor();
    let (expected_left, expected_right) = by_hand();
    assert_eq!(swaps, 1);
    assert!(left[..100].iter().all(|s| *s == 0.0), "silent before the first note's frame");
    assert!(left[100..356].iter().any(|s| *s != 0.0), "sounding from it");
    assert_eq!(left, expected_left, "left channel");
    assert_eq!(right, expected_right, "right channel");
}

#[test]
fn before_it_has_a_generator_it_is_silent_and_declares_no_latency() {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    let mut rig = Rig::new(&processor, &FORMAT);
    rig.input::<Midi>(0).expect("a midi input").push(MidiEvent::note_on(0, 0, 60, 100));
    rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR)));
    let out = rig.output::<Audio>(0).expect("an audio output");
    assert!(out.channel(0).iter().chain(out.channel(1)).all(|s| *s == 0.0));
    assert_eq!((controller.swaps(), processor.latency(), processor.ports().len()), (0, 0, 2));
}

#[test]
fn a_replaced_generator_comes_back_to_be_freed_and_the_queue_never_overfills() {
    let (controller, mut processor) = Synth::new(FRAMES, SR as f32);
    let mut rig = Rig::new(&processor, &FORMAT);
    for _ in 0..4 {
        controller.play(Box::new(NativeOscillator::new(SR))).expect("room");
    }
    assert!(controller.play(Box::new(NativeOscillator::new(SR))).is_err(), "a fifth waits");
    rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR)));
    assert_eq!((controller.swaps(), controller.collect()), (4, 4));
    controller.play(Box::new(NativeOscillator::new(SR))).expect("room again");
}
