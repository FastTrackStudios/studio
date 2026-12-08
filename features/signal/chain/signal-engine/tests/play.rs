//! `process`, called by hand: the chain on the engine plays exactly what
//! signal-dsp's processor plays called directly, and declares its latency.

// A Signal block's patches (tests/patches): a module of this binary.
#[path = "patches/mod.rs"]
mod patches;

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Processor, Rig};
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::NoHost;
use signal_dsp::{BlockFactory, BuiltinFactory, Graph, rigs};
use time::{Block, SampleRate};

const SR: u32 = 48_000;
const FRAMES: u32 = 256;
const BLOCKS: usize = 32;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// The reference DSP chain (gain, eq, compressor, …), built.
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

fn input(frames: usize) -> (Vec<f32>, Vec<f32>) {
    let at = |i: usize, f: f32| 0.5 * (i as f32 * f * std::f32::consts::TAU / SR as f32).sin();
    (
        (0..frames).map(|i| at(i, 440.0)).collect(),
        (0..frames).map(|i| at(i, 330.0)).collect(),
    )
}

/// Block `n`'s MIDI: a controller change inside some blocks (the chain cuts
/// its block there).
fn messages(n: usize) -> Vec<MidiEvent> {
    if n % 5 == 2 {
        vec![MidiEvent {
            offset: 77,
            bytes: [0xB0, 1, 64],
        }]
    } else {
        Vec::new()
    }
}

#[test]
fn it_plays_what_signal_dsp_plays_called_directly() {
    let (left, right) = input(FRAMES as usize * BLOCKS);
    // On the engine.
    let (_controller, mut processor) = signal_engine::new(FRAMES);
    assert!(processor.install(chain()).is_none());
    let mut rig = Rig::new(&processor, &FORMAT);
    let (mut out_left, mut out_right) = (Vec::new(), Vec::new());
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    for n in 0..BLOCKS {
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        rig.clear_inputs(FRAMES);
        let audio = rig.input::<Audio>(0).expect("an audio input");
        audio.channel_mut(0).copy_from_slice(&left[range.clone()]);
        audio.channel_mut(1).copy_from_slice(&right[range]);
        for event in messages(n) {
            rig.input::<Midi>(1).expect("a midi input").push(event);
        }
        rig.run(&mut processor, &block);
        let out = rig.output::<Audio>(0).expect("an audio output");
        out_left.extend_from_slice(out.channel(0));
        out_right.extend_from_slice(out.channel(1));
        block = block.next();
    }
    // signal-dsp's processor, called directly the way the old plug-in did.
    let (mut controller, mut direct) = signal_dsp::processor_pair();
    assert!(controller.install(chain()).is_ok());
    let (mut expected_left, mut expected_right) = (left.clone(), right.clone());
    for n in 0..BLOCKS {
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let midi: Vec<signal_dsp::midi::MidiEvent> = messages(n)
            .iter()
            .map(|e| signal_dsp::midi::MidiEvent::cc(e.offset, e.bytes[1], e.bytes[2]))
            .collect();
        let mut io: [&mut [f32]; 2] = [&mut expected_left[range.clone()], &mut expected_right[range]];
        direct.process(&mut io, 2, FRAMES as usize, &midi, &[]);
    }
    assert!(out_left.iter().any(|s| *s != 0.0), "it played");
    assert_eq!(out_left, expected_left, "left channel");
    assert_eq!(out_right, expected_right, "right channel");
    assert_eq!(processor.latency(), direct.latency(), "it declares its chain's latency");
}

#[test]
fn its_declared_latency_is_where_an_impulse_comes_out() {
    let (_controller, mut processor) = signal_engine::new(FRAMES);
    processor.install(chain());
    let declared = processor.latency();
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
    let mut out = Vec::new();
    for n in 0..8 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            let audio = rig.input::<Audio>(0).expect("an audio input");
            audio.channel_mut(0)[0] = 0.5;
            audio.channel_mut(1)[0] = 0.5;
        }
        rig.run(&mut processor, &block);
        out.extend_from_slice(rig.output::<Audio>(0).expect("an audio output").channel(0));
        block = block.next();
    }
    let first = out.iter().position(|s| s.abs() > 1e-6).expect("the impulse came out");
    assert_eq!(first, declared as usize, "measured {first} frames, declared {declared}");
}

#[test]
fn with_no_chain_installed_its_input_passes_through() {
    let (_controller, mut processor) = signal_engine::new(FRAMES);
    assert_eq!((processor.latency(), processor.ports().len()), (0, 3));
    let mut rig = Rig::new(&processor, &FORMAT);
    let (left, right) = input(FRAMES as usize);
    let audio = rig.input::<Audio>(0).expect("an audio input");
    audio.channel_mut(0).copy_from_slice(&left);
    audio.channel_mut(1).copy_from_slice(&right);
    rig.run(&mut processor, &Block::new(0, FRAMES, SampleRate::constant(SR)));
    let out = rig.output::<Audio>(0).expect("an audio output");
    assert_eq!((out.channel(0), out.channel(1)), (&left[..], &right[..]));
}
