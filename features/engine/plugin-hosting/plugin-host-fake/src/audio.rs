//! The fake plug-ins' sound: what a real host gives the assembly for an
//! instance (`plugin-host`'s docs: the audio is the implementation's, not
//! the service's). The gain multiplies its sound by its Gain (dB) and flips
//! it on Invert; the tone plays a sine at its Pitch while a note is held, 64
//! frames late (its declared latency), as loud as the note's velocity
//! scaled to 0.25. Both read their values from [`Live`], which the host
//! updates as values are set, so a set value is heard from the next block.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use audio::Audio;
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// An instance's values as its sound reads them.
#[derive(Default)]
pub struct Live {
    /// The gain's factor (sign included), as `f32` bits.
    pub factor: AtomicU32,
    /// The tone's pitch in hertz, as `f32` bits.
    pub pitch: AtomicU32,
}

impl Live {
    pub fn set(&self, factor: f32, pitch: f32) {
        self.factor.store(factor.to_bits(), Ordering::Relaxed);
        self.pitch.store(pitch.to_bits(), Ordering::Relaxed);
    }

    fn factor(&self) -> f32 {
        f32::from_bits(self.factor.load(Ordering::Relaxed))
    }

    fn pitch(&self) -> f32 {
        f32::from_bits(self.pitch.load(Ordering::Relaxed))
    }
}

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const INSTRUMENT: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

/// The gain's sound.
pub struct GainSound(pub Arc<Live>);

impl Processor for GainSound {
    fn name(&self) -> &'static str {
        "gain"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let factor = self.0.factor();
        let frames = (block.frames as usize).min(out.frames());
        for channel in 0..out.channels().min(input.channels()) {
            for (out, input) in out.channel_mut(channel)[..frames].iter_mut().zip(&input.channel(channel)[..frames]) {
                *out = input * factor;
            }
        }
    }
}

/// The tone's latency, in frames: what the fake host says it reports.
pub const TONE_LATENCY: u32 = 64;

/// The tone's sound.
pub struct ToneSound {
    live: Arc<Live>,
    rate: f32,
    phase: f32,
    /// The level of the note held, 0 when none is.
    level: f32,
    line: [f32; TONE_LATENCY as usize],
    at: usize,
}

impl ToneSound {
    pub fn new(live: Arc<Live>, rate: f32) -> ToneSound {
        ToneSound {
            live,
            rate,
            phase: 0.0,
            level: 0.0,
            line: [0.0; TONE_LATENCY as usize],
            at: 0,
        }
    }
}

impl Processor for ToneSound {
    fn name(&self) -> &'static str {
        "test tone"
    }

    fn ports(&self) -> &[Port] {
        INSTRUMENT
    }

    fn latency(&self) -> u32 {
        TONE_LATENCY
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(midi), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let step = self.live.pitch() / self.rate;
        let mut events = midi.iter().peekable();
        for k in 0..(block.frames as usize).min(out.frames()) {
            while let Some(event) = events.next_if(|event| event.offset as usize <= k) {
                match event.started_note() {
                    Some((_, velocity)) => self.level = 0.25 * f32::from(velocity) / 127.0,
                    None if event.bytes[0] & 0xf0 == 0x80 || event.bytes[0] & 0xf0 == 0x90 => self.level = 0.0,
                    None => {}
                }
            }
            let now = if self.level > 0.0 {
                self.level * (self.phase * std::f32::consts::TAU).sin()
            } else {
                0.0
            };
            self.phase = (self.phase + step).fract();
            let late = std::mem::replace(&mut self.line[self.at], now);
            self.at = (self.at + 1) % self.line.len();
            for channel in out.channels_mut() {
                channel[k] = late;
            }
        }
    }
}
