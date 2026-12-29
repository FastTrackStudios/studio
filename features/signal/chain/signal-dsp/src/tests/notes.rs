//! A keyboard rig as a chain: engines fed by layers, each layer playing
//! only the notes that are its own ([`signal::Notes`]).

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use note_range::Span;
use plugin_processors::param::ParamSpec;
use plugin_processors::{BlockProcessor, Midi};
use signal::platform::Platforms;
use signal::{Block, BlockKind, Chain, Layer, Notes};

use crate::block::{BuildContext, Built, Unavailable};
use crate::graph::{self, BuildOptions};
use crate::host::NoHost;
use crate::midi::MidiMessage;
use crate::{Backend, BlockFactory, BuiltinFactory, MidiEvent, Processor};

const MAX: usize = 64;
const KEYS: usize = 128;

/// An instrument to read off: while key k is held at velocity v it puts out
/// `100 k + v` on the left (all held keys summed), and the sustain pedal on
/// the right.
struct Reading {
    held: [u8; KEYS],
    pedal: u8,
}

impl BlockProcessor for Reading {
    fn params(&self) -> &'static [ParamSpec] {
        &[]
    }
    fn set_param(&mut self, _: usize, _: f32) {}
    fn reset(&mut self) {
        self.held = [0; KEYS];
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let keys = self.held.iter().enumerate().filter(|(_, velocity)| **velocity > 0);
        let sum: f32 = keys.map(|(key, velocity)| 100.0 * key as f32 + f32::from(*velocity)).sum();
        left.fill(sum);
        right.fill(f32::from(self.pedal));
    }
    fn midi(&mut self, event: Midi) {
        match event {
            Midi::NoteOn { note, velocity, .. } => self.held[usize::from(note)] = velocity,
            Midi::NoteOff { note, .. } => self.held[usize::from(note)] = 0,
            Midi::Cc { cc: 64, value, .. } => self.pedal = value,
            _ => {}
        }
    }
}

struct Readings;

impl BlockFactory for Readings {
    fn runs_on(&self, kind: &BlockKind) -> Option<Platforms> {
        matches!(kind, BlockKind::Signal(name) if name == "reading").then_some(Platforms::ALL)
    }
    fn build(&self, _: &Block, _: &BuildContext<'_>) -> Result<Built, Unavailable> {
        Ok(Built {
            params: &[],
            sources: &[],
            backend: Backend::Linked(Box::new(Reading { held: [0; KEYS], pedal: 0 })),
        })
    }
}

/// A layer that plays an instrument into the engine `into`.
fn layer(name: &str, into: &str, notes: Notes) -> Layer {
    Layer {
        name: name.into(),
        to: Some(into.into()),
        blocks: vec![Block::signal("sound", "reading")],
        notes,
        ..Layer::default()
    }
}

/// An engine: what its layers feed, on outputs `output` and the next.
fn engine(name: &str, output: u16) -> Layer {
    Layer {
        name: name.into(),
        output,
        ..Layer::default()
    }
}

struct Rig {
    processor: Processor,
    out: [Vec<f32>; 4],
}

impl Rig {
    fn new(lanes: Vec<Layer>) -> Rig {
        let chain = Chain {
            outputs: 4,
            lanes,
            ..Chain::serial("Rig", vec![])
        };
        assert_eq!(chain.check(), Ok(()));
        let factories: [&dyn BlockFactory; 2] = [&Readings, &BuiltinFactory];
        let options = BuildOptions {
            sample_rate: 48_000.0,
            max_block: MAX,
            port: None,
            factories: &factories,
            host: &NoHost,
        };
        let (graph, report) = graph::build(&chain, &options);
        assert!(report.all_active() && report.warnings.is_empty(), "{report:?}");
        let mut processor = Processor::new();
        let _ = processor.install(graph);
        Rig {
            processor,
            out: core::array::from_fn(|_| vec![0.0; MAX]),
        }
    }

    /// One block with `events`: the four outputs at its last frame.
    fn play(&mut self, events: &[MidiEvent]) -> [f32; 4] {
        self.out.iter_mut().for_each(|channel| channel.fill(0.0));
        let mut io = self.out.each_mut().map(|channel| channel.as_mut_slice());
        self.processor.process(&mut io, 0, MAX, events, &[]);
        core::array::from_fn(|channel| self.out[channel][MAX - 1])
    }
}

/// What the reading instrument puts out for these held keys.
fn sum(held: &[(u8, u8)]) -> f32 {
    held.iter()
        .map(|(key, velocity)| 100.0 * f32::from(*key) + f32::from(*velocity))
        .sum()
}

fn on(key: u8, velocity: u8) -> MidiEvent {
    MidiEvent::note_on(0, key, velocity)
}

/// The keyboard rig the prototype plays: a bass up to F3 an octave down
/// that ignores the pedal, two layers of one engine that take over from
/// each other by strength, and an engine on a keyboard of its own.
fn band() -> Rig {
    let soft = Span {
        low: 0,
        full_low: 0,
        full_high: 40,
        high: 80,
    };
    let hard = Span {
        low: 40,
        full_low: 80,
        full_high: 127,
        high: 127,
    };
    let above = Notes {
        keys: Span::hard(54, 127),
        channel: Some(0),
        ..Notes::default()
    };
    Rig::new(vec![
        layer(
            "Bass 1",
            "Bass",
            Notes {
                keys: Span::hard(0, 53),
                transpose: -12,
                channel: Some(0),
                ignores: vec![64],
                ..Notes::default()
            },
        ),
        layer(
            "Felt",
            "Keys",
            Notes {
                strengths: soft,
                ..above.clone()
            },
        ),
        layer("Piano", "Keys", Notes { strengths: hard, ..above }),
        engine("Bass", 0),
        engine("Keys", 2),
    ])
}

#[test]
fn a_split_sends_each_note_to_its_own_engine() {
    let mut rig = band();
    assert_eq!(
        rig.play(&[on(41, 90)]),
        [sum(&[(29, 90)]), 0.0, 0.0, 0.0],
        "an octave down, and only the bass"
    );
    let [bass, _, keys, _] = rig.play(&[on(72, 100)]);
    assert_eq!((bass, keys), (sum(&[(29, 90)]), sum(&[(72, 100)])), "hard: the piano alone");
    let released = [MidiEvent::note_off(0, 41), MidiEvent::note_off(0, 72)];
    assert_eq!(rig.play(&released), [0.0; 4], "both let go of what they played");
}

#[test]
fn a_strength_between_two_layers_plays_both_softer() {
    let mut rig = band();
    // At 50 the felt has three quarters of it and the piano one.
    assert_eq!(rig.play(&[on(60, 50)])[2], sum(&[(60, 38), (60, 13)]));
    assert_eq!(rig.play(&[MidiEvent::note_off(0, 60)])[2], 0.0);
    assert_eq!(rig.play(&[on(60, 40)])[2], sum(&[(60, 40)]), "soft: the felt alone");
}

#[test]
fn a_layer_leaves_the_pedal_it_ignores_and_other_channels_alone() {
    let mut rig = band();
    assert_eq!(
        rig.play(&[MidiEvent::cc(0, 64, 100)]),
        [0.0, 0.0, 0.0, 200.0],
        "both keys layers, not the bass"
    );
    let other = MidiEvent { channel: 1, ..on(60, 100) };
    assert_eq!(rig.play(&[other])[2], 0.0);
    // Nor does another channel's release end a note held here.
    rig.play(&[on(60, 100)]);
    let off = MidiEvent {
        channel: 1,
        message: MidiMessage::NoteOff { note: 60 },
        offset: 0,
    };
    assert_eq!(rig.play(&[off])[2], sum(&[(60, 100)]));
}

#[test]
fn a_layer_with_no_say_in_it_plays_everything_as_before() {
    let mut rig = Rig::new(vec![layer("Any", "Out", Notes::default()), engine("Out", 0)]);
    for key in 0..128 {
        let other = MidiEvent {
            channel: key % 16,
            ..on(key, 1 + key % 127)
        };
        assert_eq!(rig.play(&[other])[0], sum(&[(key, 1 + key % 127)]));
        assert_eq!(rig.play(&[MidiEvent::note_off(0, key)])[0], 0.0);
    }
}
