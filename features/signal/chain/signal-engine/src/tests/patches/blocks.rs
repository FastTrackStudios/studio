//! Made-up blocks for the rig to run, as an assembly's registry would make
//! them: `gain` (its `gain` value, linear), `mute` (silence), `meter`
//! (takes no sound), `piano` and `keyboard` (every note sounding, summed;
//! `keyboard` takes no sound, only MIDI), `keyed` (sounds only while a note is held), `echo` (its
//! input, and once more [`ECHO`] frames later), `drone` (a steady sound
//! for ever), and `octave` and `fifth` (MIDI effects: every note higher by
//! that). Anything else isn't made.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

use crate::patches::{MadeBlock, MakeBlock, Making};
use audio::Audio;
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

struct Gain {
    gain: Arc<AtomicU32>,
}

const SOUND: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const NO_SOUND: &[Port] = &[];

impl Processor for Gain {
    fn name(&self) -> &'static str {
        "gain"
    }
    fn ports(&self) -> &[Port] {
        if self.gain.load(Relaxed) == u32::MAX { NO_SOUND } else { SOUND }
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let gain = f32::from_bits(self.gain.load(Relaxed));
        let frames = block.frames as usize;
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for n in 0..output.channels() {
            let from = input.channel(n.min(input.channels() - 1));
            for (to, from) in output.channel_mut(n)[..frames].iter_mut().zip(&from[..frames]) {
                *to = from * gain;
            }
        }
    }
}

/// Its input while a note is held, from the frame it starts on.
struct Keyed {
    held: bool,
}

const KEYED: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    Port::output::<Audio>("out"),
];

impl Processor for Keyed {
    fn name(&self) -> &'static str {
        "keyed"
    }
    fn ports(&self) -> &[Port] {
        KEYED
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(midi), Some(output)) = (inputs.get::<Audio>(0), inputs.get::<Midi>(1), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let mut events = midi.as_slice().iter().peekable();
        for n in 0..block.frames as usize {
            while let Some(event) = events.next_if(|event| event.offset as usize <= n) {
                self.held = event.started_note().is_some();
            }
            for channel in 0..output.channels() {
                output.channel_mut(channel)[n] = if self.held { input.channel(0)[n] } else { 0.0 };
            }
        }
    }
}

/// Its input while channel 2's pedal is down and its wheel is up.
#[derive(Default)]
struct Pedalled {
    pedal: bool,
    wheel: bool,
}

impl Processor for Pedalled {
    fn name(&self) -> &'static str {
        "pedalled"
    }
    fn ports(&self) -> &[Port] {
        KEYED
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(midi), Some(output)) = (inputs.get::<Audio>(0), inputs.get::<Midi>(1), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for event in midi.as_slice() {
            match event.bytes {
                [0xb1, 64, value] => self.pedal = value >= 64,
                [0xe1, _, value] => self.wheel = value > 64,
                _ => {}
            }
        }
        if self.pedal && self.wheel {
            for channel in 0..output.channels() {
                let frames = block.frames as usize;
                output.channel_mut(channel)[..frames].copy_from_slice(&input.channel(0)[..frames]);
            }
        }
    }
}

/// How much later `echo` plays its input again.
pub const ECHO: usize = 24_000;

/// Its input, and again [`ECHO`] frames later.
struct Echo {
    line: Vec<f32>,
    at: usize,
}

impl Processor for Echo {
    fn name(&self) -> &'static str {
        "echo"
    }
    fn ports(&self) -> &[Port] {
        SOUND
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for n in 0..block.frames as usize {
            let now = input.channel(0)[n];
            let before = std::mem::replace(&mut self.line[self.at], now);
            self.at = (self.at + 1) % ECHO;
            for channel in output.channels_mut() {
                channel[n] = now + before;
            }
        }
    }
}

const KEYBOARD: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

/// An instrument to read off: every note sounding puts out [`sounds`] of it,
/// summed. A note let go of with the pedal down sounds until it comes up.
struct Piano {
    /// It takes sound too, which it doesn't play.
    takes_sound: bool,
    held: [u8; 128],
    pedalled: [u8; 128],
    pedal: bool,
}

/// What `piano` puts out for a note of `key` struck at `velocity`; exact, so
/// sums of them compare.
pub fn sounds(key: u8, velocity: u8) -> f32 {
    (f32::from(key) * 128.0 + f32::from(velocity)) / 131_072.0
}

impl Processor for Piano {
    fn name(&self) -> &'static str {
        "piano"
    }
    fn ports(&self) -> &[Port] {
        if self.takes_sound { KEYED } else { KEYBOARD }
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(midi), Some(output)) = (inputs.get::<Midi>(usize::from(self.takes_sound)), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for event in midi.as_slice() {
            let [status, data, value] = event.bytes;
            let key = usize::from(data);
            match status & 0xf0 {
                0x90 if value > 0 => (self.held[key], self.pedalled[key]) = (value, 0),
                0x80 | 0x90 => {
                    let ended = std::mem::take(&mut self.held[key]);
                    if self.pedal && ended > 0 {
                        self.pedalled[key] = ended;
                    }
                }
                0xb0 if data == 64 => {
                    self.pedal = value >= 64;
                    if !self.pedal {
                        self.pedalled = [0; 128];
                    }
                }
                0xb0 if data >= 123 => self.held = [0; 128],
                _ => {}
            }
        }
        let notes = (0u8..).zip(self.held).chain((0u8..).zip(self.pedalled));
        let sum: f32 = notes
            .filter(|(_, velocity)| *velocity > 0)
            .map(|(key, velocity)| sounds(key, velocity))
            .sum();
        for channel in output.channels_mut() {
            channel[..block.frames as usize].fill(sum);
        }
    }
}

/// A quarter, always.
struct Drone;

/// Its input, until one frame over 0.95 breaks what it holds for good.
struct Fragile(f32);

impl Processor for Fragile {
    fn name(&self) -> &'static str {
        "fragile"
    }
    fn ports(&self) -> &[Port] {
        SOUND
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for n in 0..block.frames as usize {
            let now = input.channel(0)[n];
            if now > 0.95 {
                self.0 = f32::NAN;
            }
            for channel in output.channels_mut() {
                channel[n] = now + self.0;
            }
        }
    }
}

impl Processor for Drone {
    fn name(&self) -> &'static str {
        "drone"
    }
    fn ports(&self) -> &[Port] {
        SOUND
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if let Some(output) = outputs.get_mut::<Audio>(0) {
            for channel in output.channels_mut() {
                channel[..block.frames as usize].fill(0.25);
            }
        }
    }
}

/// Notes in, notes out, `by` semitones higher; off, it ends those it played
/// and passes the next ones through.
struct Raised {
    by: u8,
    off: bool,
    down: [bool; 128],
}

const NOTES: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Midi>("midi")];

impl Processor for Raised {
    fn name(&self) -> &'static str {
        "raised"
    }
    fn ports(&self) -> &[Port] {
        NOTES
    }
    fn automate(&mut self, _: u64, lane: u32, value: f64) {
        if lane == u32::MAX {
            self.off = value >= 0.5;
        }
    }
    fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Midi>(0)) else {
            return;
        };
        let end = |key: usize| midi::MidiEvent::note_off(0, 0, key as u8);
        if self.off {
            for (key, down) in self.down.iter_mut().enumerate().filter(|(_, down)| **down) {
                *down = false;
                out.push(end(key));
            }
        }
        for event in input.iter() {
            let [status, key, value] = event.bytes;
            if self.off || !matches!(status & 0xf0, 0x80 | 0x90) {
                out.push(*event);
                continue;
            }
            let key = key + self.by;
            self.down[usize::from(key)] = event.started_note().is_some();
            out.push(midi::MidiEvent {
                bytes: [status, key, value],
                ..*event
            });
        }
    }
}

/// `processor`, with no values.
fn plain(processor: Box<dyn Processor>) -> MadeBlock {
    MadeBlock {
        processor,
        parameters: Box::new(|_| None),
        most_latency: 0,
        collect: Box::new(|| {}),
    }
}

/// The made-up registry.
pub fn make() -> MakeBlock {
    Arc::new(|block: &signal::Block, _making: Making| {
        let start = match block.kind.processor().to_string().trim_start_matches("fts:") {
            "keyed" => return Ok(plain(Box::new(Keyed { held: false }))),
            "pedalled" => return Ok(plain(Box::new(Pedalled::default()))),
            "ahead" => {
                return Ok(plain(Box::new(Ahead {
                    line: vec![0.0; AHEAD],
                    at: 0,
                })));
            }
            kind @ ("piano" | "keyboard") => {
                return Ok(plain(Box::new(Piano {
                    takes_sound: kind == "piano",
                    held: [0; 128],
                    pedalled: [0; 128],
                    pedal: false,
                })));
            }
            kind @ ("octave" | "fifth") => {
                return Ok(plain(Box::new(Raised {
                    by: if kind == "octave" { 12 } else { 7 },
                    off: false,
                    down: [false; 128],
                })));
            }
            "turned" => return Ok(turned()),
            "tempo" => return Ok(plain(Box::new(Tempo))),
            "drone" => return Ok(plain(Box::new(Drone))),
            "fragile" => return Ok(plain(Box::new(Fragile(0.0)))),
            "echo" => {
                return Ok(plain(Box::new(Echo {
                    line: vec![0.0; ECHO],
                    at: 0,
                })));
            }
            "gain" => 1.0f32.to_bits(),
            "mute" => 0.0f32.to_bits(),
            "meter" => u32::MAX,
            other => return Err(format!("no block {other}")),
        };
        let gain = Arc::new(AtomicU32::new(start));
        let set = gain.clone();
        Ok(MadeBlock {
            processor: Box::new(Gain { gain }),
            parameters: Box::new(move |values| {
                if let Some(value) = values.get("gain") {
                    set.store((*value as f32).to_bits(), Relaxed);
                }
                None
            }),
            most_latency: 0,
            collect: Box::new(|| {}),
        })
    })
}

pub fn making() -> Making {
    Making {
        rate: SampleRate::constant(48_000),
        max_frames: 128,
    }
}

/// A patch of these blocks, in order: `(id, kind)`.
pub fn chain(blocks: &[(&str, &str)]) -> signal::Chain {
    signal::Chain::serial("patch", blocks.iter().map(|(id, kind)| signal::Block::signal(*id, *kind)).collect())
}

/// What [`Ahead`] holds its sound back by, frames.
pub const AHEAD: usize = 100;

/// The sound [`AHEAD`] frames late, as a lookahead's is, and says so.
struct Ahead {
    line: Vec<f32>,
    at: usize,
}

impl Processor for Ahead {
    fn name(&self) -> &'static str {
        "ahead"
    }
    fn ports(&self) -> &[Port] {
        SOUND
    }
    fn latency(&self) -> u32 {
        AHEAD as u32
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for n in 0..block.frames as usize {
            let late = std::mem::replace(&mut self.line[self.at], input.channel(0)[n]);
            self.at = (self.at + 1) % AHEAD;
            output.channels_mut().for_each(|channel| channel[n] = late);
        }
    }
}

/// The most a [`Turned`] can hold its sound back, frames.
pub const TURNED: usize = 255;

/// The sound as many frames late as its `ahead` value says, once it's told
/// to play that late.
struct Turned {
    line: Vec<f32>,
    at: usize,
    late: usize,
}

impl Processor for Turned {
    fn name(&self) -> &'static str {
        "turned"
    }
    fn ports(&self) -> &[Port] {
        SOUND
    }
    fn latency(&self) -> u32 {
        self.late as u32
    }
    fn compensate(&mut self, frames: u32) {
        self.late = frames as usize;
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let len = self.line.len();
        for n in 0..block.frames as usize {
            self.line[self.at] = input.channel(0)[n];
            let late = self.line[(self.at + len - self.late) % len];
            self.at = (self.at + 1) % len;
            output.channels_mut().for_each(|channel| channel[n] = late);
        }
    }
}

fn turned() -> MadeBlock {
    MadeBlock {
        processor: Box::new(Turned {
            line: vec![0.0; TURNED + 1],
            at: 0,
            late: 0,
        }),
        parameters: Box::new(|values| Some(values.get("ahead").copied().unwrap_or(0.0) as u32)),
        most_latency: TURNED as u32,
        collect: Box::new(|| {}),
    }
}

/// Says the tempo it's told, a thousandth of it; nothing when it's told none.
struct Tempo;

impl Processor for Tempo {
    fn name(&self) -> &'static str {
        "tempo"
    }
    fn ports(&self) -> &[Port] {
        const {
            &[
                Port::input::<Audio>("in"),
                Port::input::<transport::Timeline>("timeline"),
                Port::output::<Audio>("out"),
            ]
        }
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let told = inputs.get::<transport::Timeline>(1).and_then(|events| events.iter().next());
        let bpm = told.filter(|event| event.playing).map_or(0.0, |event| event.bpm);
        if let Some(output) = outputs.get_mut::<Audio>(0) {
            for channel in output.channels_mut() {
                channel[..block.frames as usize].fill((bpm / 1_000.0) as f32);
            }
        }
    }
}
