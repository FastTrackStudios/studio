//! A voice that starts before its note: the shape of an orchestral legato
//! prefire, which has to begin a transition before the note it leads into.
//!
//! A processor only sees the block it's given, so it can't read a note that
//! hasn't happened yet. It doesn't need to. The voice declares its
//! **lookahead as latency**, so the graph holds every parallel path back by
//! as much. When the voice hears a note at frame `t`, it starts the prefire
//! at once (output frame `t`) and plays the attack `lookahead` frames later.
//! After compensation the attack lands exactly where every other path plays
//! that note, and the prefire starts `lookahead` early. This works the same
//! for a note from an item on the timeline, from another processor, or from
//! a keyboard (though a live note costs the player that latency).
//!
//! To make the timing testable, the sound is two single samples: the
//! prefire at [`PREFIRE`] and the attack at [`ATTACK`], both scaled by
//! velocity.

use audio::Audio;
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// The prefire's level, at full velocity.
pub const PREFIRE: f32 = 0.25;
/// The attack's level, at full velocity.
pub const ATTACK: f32 = 1.0;
/// Attacks that can wait at once; more notes within the lookahead are dropped.
const WAITING: usize = 16;

pub struct LegatoVoice {
    lookahead: u32,
    /// Attacks still to play: (clock frame, level).
    waiting: [Option<(u64, f32)>; WAITING],
    dropped: u64,
}

impl LegatoVoice {
    /// A voice that starts `lookahead` frames before each note.
    pub fn new(lookahead: u32) -> LegatoVoice {
        LegatoVoice { lookahead, waiting: [None; WAITING], dropped: 0 }
    }

    /// Notes dropped because more than 16 were waiting to sound.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

const PORTS: &[Port] = &[Port::input::<Midi>("notes"), Port::output::<Audio>("out")];

impl Processor for LegatoVoice {
    fn name(&self) -> &'static str {
        "legato voice"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// The lookahead: how early a prefire starts.
    fn latency(&self) -> u32 {
        self.lookahead
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(notes), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else { return };
        let mut add = |offset: u32, level: f32| {
            for channel in out.channels_mut() {
                if let Some(sample) = channel.get_mut(offset as usize) {
                    *sample += level;
                }
            }
        };
        // A note heard now: the prefire starts now, the attack comes later.
        for (offset, velocity) in notes.iter().filter_map(|event| event.started_note().map(|(_, velocity)| (event.offset, velocity))) {
            let scale = f32::from(velocity) / 127.0;
            if self.lookahead > 0 {
                add(offset, PREFIRE * scale);
            }
            match self.waiting.iter_mut().find(|slot| slot.is_none()) {
                Some(slot) => *slot = Some((block.start + u64::from(offset) + u64::from(self.lookahead), ATTACK * scale)),
                None => self.dropped += 1,
            }
        }
        // Attacks due in this block.
        for slot in &mut self.waiting {
            if let Some((due, level)) = *slot
                && let Some(offset) = block.offset_of(due)
            {
                add(offset, level);
                *slot = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use midi::MidiEvent;
    use processor::{Format, Rig, conformance};
    use time::SampleRate;

    use super::*;

    const FORMAT: Format = Format { max_frames: 64, channels: 2, events: 8 };

    #[test]
    fn it_passes_the_conformance_checks() {
        assert_eq!(conformance(&mut LegatoVoice::new(480), &FORMAT), Ok(()));
    }

    #[test]
    fn the_prefire_starts_when_the_note_is_heard_and_the_attack_lookahead_later() {
        let mut voice = LegatoVoice::new(100);
        let mut rig = Rig::new(&voice, &FORMAT);
        rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(10, 0, 60, 127));
        let mut sounded = Vec::new();
        let mut block = Block::new(0, 64, SampleRate(48_000));
        for _ in 0..4 {
            rig.run(&mut voice, &block);
            let out = rig.output::<Audio>(0).unwrap().channel(0);
            sounded.extend(out[..64].iter().enumerate().filter(|(_, sample)| **sample != 0.0).map(|(n, sample)| (block.start + n as u64, *sample)));
            rig.clear_inputs(64);
            block = block.next();
        }
        assert_eq!(sounded, [(10, PREFIRE), (110, ATTACK)], "the attack in a later block, at its frame");
    }

    #[test]
    fn with_no_lookahead_there_is_no_prefire() {
        let mut voice = LegatoVoice::new(0);
        let mut rig = Rig::new(&voice, &FORMAT);
        rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(3, 0, 60, 127));
        rig.run(&mut voice, &Block::new(0, 64, SampleRate(48_000)));
        assert_eq!(&rig.output::<Audio>(0).unwrap().channel(0)[2..5], [0.0, ATTACK, 0.0]);
    }
}
