//! The click's instrument: the one the engine has built in until a track can
//! hold an instrument. It takes a track's MIDI on its `midi` input and plays
//! the metronome's click (a 1 kHz tone dying away over 20 ms, the same
//! numbers as `metronome`) for every click note (`midi_conventions::click`:
//! accent, beat, eighth, sixteenth, triplet), starting on the note's own
//! frame, as loud as its velocity (127 is the metronome's level). Any other
//! note, and every other message, is ignored. A new click cuts the one
//! sounding, as the metronome's does.
//!
//! The tone is worked out here rather than taken from `metronome`, which is
//! an implementation (an implementation may not depend on another). If the
//! two must stay one sound, the tone belongs in a small library both use.
//!
//! **Not here:** a sound per note (old Studio's click kits, a sample each
//! for accent, quarter, eighth and sixteenth, `ClickSound`): that's a
//! sampler's job, once `sampler-engine` takes MIDI on a track.

use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_conventions::click;
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// The loudest a click starts (velocity 127), from 0 to 1: the metronome's.
pub const LEVEL: f32 = 0.5;
/// Its pitch, in hertz.
pub const PITCH: f64 = 1_000.0;
/// How long it lasts, in seconds.
pub const SECONDS: f64 = 0.02;

/// Whether `note` is one the click plays.
pub fn is_click(note: u8) -> bool {
    [click::ACCENT, click::BEAT, click::EIGHTH, click::SIXTEENTH, click::TRIPLET].contains(&note)
}

/// Sample `n` of a click `length` frames long at `rate`, at full level.
fn click_sample(n: usize, length: usize, rate: SampleRate) -> f32 {
    let fade = 1.0 - n as f64 / length as f64;
    let tone = (core::f64::consts::TAU * PITCH * n as f64 / f64::from(rate.hz())).cos();
    (f64::from(LEVEL) * fade * tone) as f32
}

/// The click instrument's processor.
pub struct ClickInstrument {
    /// The click at full level, worked out once.
    click: Box<[f32]>,
    /// How far into the click it's sounding, and how loud, if it is.
    sounding: Option<(usize, f32)>,
}

impl ClickInstrument {
    /// A click instrument for an engine running at `rate`. Allocates the click.
    pub fn new(rate: SampleRate) -> ClickInstrument {
        let length = (SECONDS * f64::from(rate.hz())) as usize;
        ClickInstrument {
            click: (0..length).map(|n| click_sample(n, length, rate)).collect(),
            sounding: None,
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Processor for ClickInstrument {
    fn name(&self) -> &'static str {
        "click instrument"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(midi), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let mut clicks = midi
            .iter()
            .filter_map(|event: &MidiEvent| {
                event
                    .started_note()
                    .filter(|(note, _)| is_click(*note))
                    .map(|(_, velocity)| (event.offset, velocity))
            })
            .peekable();
        for frame in 0..block.frames {
            while let Some((_, velocity)) = clicks.next_if(|(offset, _)| *offset <= frame) {
                self.sounding = Some((0, f32::from(velocity) / 127.0));
            }
            let Some((n, level)) = self.sounding else { continue };
            let sample = self.click.get(n).copied().unwrap_or(0.0) * level;
            for channel in out.channels_mut() {
                if let Some(out) = channel.get_mut(frame as usize) {
                    *out += sample;
                }
            }
            self.sounding = (n + 1 < self.click.len()).then_some((n + 1, level));
        }
    }
}

#[cfg(test)]
mod tests;
