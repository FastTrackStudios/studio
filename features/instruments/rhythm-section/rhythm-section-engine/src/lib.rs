//! A bass guitar and a small drum kit, both synthesised: nothing to load,
//! so they sound the moment they're asked for, on a desktop and in a
//! browser alike.
//!
//! A [`processor::Processor`] with no controller: everything it does comes in
//! on its MIDI port. Channel 10 (9 as the bytes count) is the drums, by their
//! General MIDI notes ([`kit`]); every other channel is the bass ([`bass`]),
//! one note at a time. The kit is worked out once, when it's made; a bass
//! note is worked out as it sounds.
//!
//! Ports: `midi` in ([`Midi`]), `out` ([`Audio`], stereo: the kit spread a
//! little, the bass in the middle). Latency: none.

mod bass;
mod kit;

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

use bass::Bass;
use kit::Kit;

/// The drums' channel, as a message's bytes count it.
const DRUMS: u8 = 9;

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

/// The two of them. See the crate's notes.
pub struct RhythmSection {
    kit: Kit,
    bass: Bass,
}

impl RhythmSection {
    /// Both, for an engine running at `rate`. Works out the kit's sounds.
    #[must_use]
    pub fn new(rate: SampleRate) -> RhythmSection {
        let rate = f64::from(rate.hz());
        RhythmSection {
            kit: Kit::new(rate),
            bass: Bass::new(rate),
        }
    }

    fn take(&mut self, event: &MidiEvent) {
        let [status, note, _] = event.bytes;
        match (event.started_note(), status & 0x0f == DRUMS) {
            (Some((note, velocity)), true) => self.kit.strike(note, velocity),
            (Some((note, velocity)), false) => self.bass.pluck(note, velocity),
            // A note-off, or the note-on with no velocity that is one. A drum rings on.
            (None, false) if matches!(status & 0xf0, 0x80 | 0x90) => self.bass.damp(note),
            _ => {}
        }
    }
}

impl Processor for RhythmSection {
    fn name(&self) -> &'static str {
        "rhythm section"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(midi), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let mut events = midi.iter().peekable();
        for frame in 0..block.frames {
            while let Some(event) = events.next_if(|event| event.offset <= frame) {
                self.take(event);
            }
            let (left, right) = self.kit.next();
            let bass = self.bass.next();
            for (channel, sample) in out.channels_mut().zip([left + bass, right + bass]) {
                if let Some(out) = channel.get_mut(frame as usize) {
                    *out += sample;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
