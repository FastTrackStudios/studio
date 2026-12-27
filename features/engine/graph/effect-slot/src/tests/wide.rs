//! An effect over a wide chain's channels: its main input and its sidechain
//! read by its pins, its output written back by its pins, every other
//! channel passing through as late as the effect.

use audio::Audio;
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

use crate::{PinMap, WideSlot};

/// The graph's names for channels 3 and 4, and 5 and 6.
const LANES: &[&str] = &["lane2", "lane3"];

fn lane(k: usize) -> Option<&'static str> {
    LANES.get(k - 1).copied()
}

const FORMAT: Format = Format {
    max_frames: 64,
    channels: 2,
    events: 16,
};

/// Its sound plus ten times its key, `late` frames late (both sides).
struct Keyed {
    late: usize,
    line: Vec<[f32; 2]>,
    at: usize,
}

const KEYED: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::output::<Audio>("out"),
];

impl Processor for Keyed {
    fn name(&self) -> &'static str {
        "keyed"
    }
    fn ports(&self) -> &[Port] {
        KEYED
    }
    fn latency(&self) -> u32 {
        self.late as u32
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(sound), Some(key)) = (inputs.get::<Audio>(0), inputs.get::<Audio>(1)) else {
            return;
        };
        let mut made = [[0.0f32; 2]; 64];
        for (k, frame) in made.iter_mut().enumerate().take(block.frames as usize) {
            for (side, sample) in frame.iter_mut().enumerate() {
                *sample = sound.channel(side)[k] + 10.0 * key.channel(side)[k];
            }
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for (k, frame) in made.iter().enumerate().take(block.frames as usize) {
            let now = if self.late == 0 {
                *frame
            } else {
                let then = std::mem::replace(&mut self.line[self.at], *frame);
                self.at = (self.at + 1) % self.late;
                then
            };
            out.channel_mut(0)[k] = now[0];
            out.channel_mut(1)[k] = now[1];
        }
    }
}

fn keyed(late: usize) -> Box<dyn Processor> {
    Box::new(Keyed {
        late,
        line: vec![[0.0; 2]; late.max(1)],
        at: 0,
    })
}

/// A block of a 4-channel chain: channels 1..4 hold 0.1, 0.2, 0.3, 0.4
/// (lane 2 holds 3 and 4); what comes out, channel by channel, at `frame`.
fn played(slot: &mut WideSlot, blocks: u64, frame: usize) -> [f32; 4] {
    let at = |direction: processor::Direction, name: &str| {
        slot.ports()
            .iter()
            .filter(|p| p.direction == direction)
            .position(|p| p.name == name)
            .expect("the port")
    };
    let (main, aux) = (
        at(processor::Direction::Input, "in"),
        at(processor::Direction::Input, lane(1).unwrap()),
    );
    let (out, aux_out) = (
        at(processor::Direction::Output, "out"),
        at(processor::Direction::Output, lane(1).unwrap()),
    );
    let mut rig = Rig::new(&*slot, &FORMAT);
    let mut last = [0.0; 4];
    for n in 0..blocks {
        rig.clear_inputs(64);
        for (port, values) in [(main, [0.1, 0.2]), (aux, [0.3, 0.4])] {
            let buffer = rig.input::<Audio>(port).unwrap();
            buffer.channel_mut(0).fill(values[0]);
            buffer.channel_mut(1).fill(values[1]);
        }
        rig.run(slot, &Block::new(n * 64, 64, SampleRate::constant(48_000)));
        let (o, a) = (rig.output::<Audio>(out).unwrap(), rig.output::<Audio>(aux_out).unwrap());
        last = [o.channel(0)[frame], o.channel(1)[frame], a.channel(0)[frame], a.channel(1)[frame]];
    }
    last
}

/// REAPER's default pins: the main pair on channels 1 and 2, the sidechain
/// on 3 and 4 (the track's channels 3 and 4 key it); it writes 1 and 2, and
/// 3 and 4 pass through.
#[test]
fn by_default_its_sidechain_hears_channels_3_and_4_and_they_pass_through() {
    let mut slot = WideSlot::new(keyed(0), 4, LANES, &PinMap::default(), &FORMAT, 0);
    let heard = played(&mut slot, 1, 10);
    for (got, want) in heard.iter().zip([0.1 + 3.0, 0.2 + 4.0, 0.3, 0.4]) {
        assert!((got - want).abs() < 1e-6, "{heard:?}");
    }
}

/// A pin map that takes its sidechain off (REAPER's pins 2 and 3 on
/// nothing) and writes its output to channels 3 and 4 instead: channels 1
/// and 2 pass through, 3 and 4 are its sound.
#[test]
fn its_pins_say_what_it_reads_and_writes() {
    let pins = PinMap {
        inputs: vec![(2, 0), (3, 0)],
        outputs: vec![(0, 4), (1, 8)],
        key: None,
    };
    let mut slot = WideSlot::new(keyed(0), 4, LANES, &pins, &FORMAT, 0);
    let heard = played(&mut slot, 1, 10);
    for (got, want) in heard.iter().zip([0.1, 0.2, 0.1, 0.2]) {
        assert!((got - want).abs() < 1e-6, "{heard:?}");
    }
}

/// What it doesn't write passes through as late as it is (REAPER delays
/// the whole track by an effect's latency): 3 and 4 arrive 16 frames late,
/// in time with its sound.
#[test]
fn what_it_doesnt_write_is_as_late_as_it() {
    let mut slot = WideSlot::new(keyed(16), 4, LANES, &PinMap::default(), &FORMAT, 16);
    let early = played(&mut slot, 1, 10);
    assert_eq!(early, [0.0; 4], "nothing yet: all of it 16 frames late");
    let mut slot = WideSlot::new(keyed(16), 4, LANES, &PinMap::default(), &FORMAT, 16);
    let later = played(&mut slot, 1, 20);
    for (got, want) in later.iter().zip([3.1, 4.2, 0.3, 0.4]) {
        assert!((got - want).abs() < 1e-6, "{later:?}");
    }
}

mod conformance {
    processor_conformance::suite!(|| crate::WideSlot::new(
        Box::new(crate::Unavailable::default()),
        4,
        &["lane2"],
        &crate::PinMap::default(),
        &processor_conformance::FORMAT,
        0
    ));
}

/// A main of four (its pairs `in` and `main2`): twice its first pair,
/// three times its second.
struct Quad;

const QUAD: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("main2"),
    Port::output::<Audio>("out"),
    Port::output::<Audio>("main2"),
];

impl Processor for Quad {
    fn name(&self) -> &'static str {
        "quad"
    }
    fn ports(&self) -> &[Port] {
        QUAD
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        for (pair, gain) in [(0, 2.0f32), (1, 3.0)] {
            let Some(from) = inputs
                .get::<Audio>(pair)
                .map(|buffer| [buffer.channel(0)[..frames].to_vec(), buffer.channel(1)[..frames].to_vec()])
            else {
                continue;
            };
            let Some(out) = outputs.get_mut::<Audio>(pair) else { continue };
            for (side, samples) in from.iter().enumerate() {
                for (k, sample) in samples.iter().enumerate() {
                    out.channel_mut(side)[k] = gain * sample;
                }
            }
        }
    }
}

/// An effect run with a main of four (REAPER's Pro-Q 4 as quad on a
/// 4-channel track): its pins 0 to 3 read channels 1 to 4 and its output
/// pins 0 to 3 write them back, so all four are its sound.
#[test]
fn a_main_of_four_reads_and_writes_all_four_channels() {
    let mut slot = WideSlot::new(Box::new(Quad), 4, LANES, &PinMap::default(), &FORMAT, 0);
    let heard = played(&mut slot, 1, 10);
    for (got, want) in heard.iter().zip([0.2, 0.4, 0.9, 1.2]) {
        assert!((got - want).abs() < 1e-6, "{heard:?}");
    }
}

/// Given a key, its sidechain hears those channels, whatever the pins'
/// default; pins already within the key stay as its DAW had them.
#[test]
fn its_sidechain_hears_the_channels_its_key_names() {
    let heard = |inputs: Vec<(u32, u64)>, key| {
        let pins = PinMap {
            inputs,
            outputs: Vec::new(),
            key,
        };
        played(&mut WideSlot::new(keyed(0), 4, LANES, &pins, &FORMAT, 0), 1, 10)
    };
    let near = |got: [f32; 4], want: [f32; 4]| assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?}");
    near(heard(vec![(2, 0), (3, 0)], None), [0.1, 0.2, 0.3, 0.4]);
    near(heard(vec![(2, 0), (3, 0)], Some((2, 2))), [3.1, 4.2, 0.3, 0.4]);
    near(heard(Vec::new(), Some((3, 1))), [4.1, 4.2, 0.3, 0.4]);
    near(heard(vec![(2, 8), (3, 4)], Some((2, 2))), [4.1, 3.2, 0.3, 0.4]);
    near(heard(vec![(2, 4), (3, 0)], Some((2, 1))), [3.1, 0.2, 0.3, 0.4]);
}

/// Bypassed, every channel of the chain passes through, whichever its pins
/// write, and whichever of its outputs; at half wet each is half and half.
#[test]
fn bypassed_every_channel_passes_through() {
    let slot = |effect: Box<dyn Processor>, on: bool, wet: f64, pins: &PinMap| {
        let (_controller, slot) = crate::EffectSlot::new(effect, SampleRate::constant(48_000), 2, on, wet);
        played(
            &mut WideSlot::new(Box::new(slot.over_a_wide_chain()), 4, LANES, pins, &FORMAT, 0),
            2,
            10,
        )
    };
    let near = |got: [f32; 4], want: [f32; 4]| assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?}");
    let aside = PinMap {
        inputs: vec![(2, 0), (3, 0)],
        outputs: vec![(0, 4), (1, 8)],
        key: None,
    };
    near(slot(keyed(0), true, 1.0, &aside), [0.1, 0.2, 0.1, 0.2]);
    near(slot(keyed(0), false, 1.0, &aside), [0.1, 0.2, 0.3, 0.4]);
    near(slot(keyed(0), true, 0.5, &aside), [0.1, 0.2, 0.2, 0.3]);
    near(slot(Box::new(Quad), false, 1.0, &PinMap::default()), [0.1, 0.2, 0.3, 0.4]);
}

#[test]
fn wide_pin_sums_and_wrapped_dry_survive_a_bypass_fade() {
    let pins = PinMap {
        inputs: vec![(0, 3), (1, 12), (2, 0), (3, 0)],
        outputs: vec![(0, 1), (1, 1)],
        key: None,
    };
    let (control, slot) = crate::EffectSlot::new(keyed(91), SampleRate::constant(48_000), 2, true, 1.0);
    let mut wide = WideSlot::new(Box::new(slot.over_a_wide_chain()), 4, LANES, &pins, &FORMAT, 107);
    assert_eq!(played(&mut wide, 1, 63), [0.; 4]);
    let wet = (0.1_f32 + 0.2) + (0.3 + 0.4);
    assert_eq!(played(&mut wide, 2, 63), [wet, 0.2, 0.3, 0.4]);
    control.follow(false, 1.);
    let part = played(&mut wide, 1, 31);
    assert!(part[0] > 0.1 && part[0] < wet);
    assert_eq!(played(&mut wide, 9, 0), [0.1, 0.2, 0.3, 0.4]);
    control.follow(true, 1.);
    assert_eq!(played(&mut wide, 9, 63), [wet, 0.2, 0.3, 0.4]);
}
