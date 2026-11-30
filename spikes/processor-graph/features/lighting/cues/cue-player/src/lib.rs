//! A cue player: plays lighting cues as DMX, on the exact frame. A cue is
//! fired either at a position on the clock, or by a MIDI note, on the note's
//! frame. Either way the DMX event carries that frame's offset in the block,
//! so a cue written on a downbeat lands on the downbeat.
//!
//! The cues reach the real-time thread as a `#[value]`: the controller
//! follows the show and publishes the whole list, and the processor plays
//! the latest.

use dmx::{Dmx, DmxEvent};
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// What fires a cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// A position on the clock, in frames.
    At(u64),
    /// A MIDI note starting.
    Note(u8),
}

/// One channel to set when the trigger fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub trigger: Trigger,
    pub universe: u16,
    pub channel: u16,
    pub level: u8,
}

impl Cue {
    fn at(&self, offset: u32) -> DmxEvent {
        DmxEvent { offset, universe: self.universe, channel: self.channel, level: self.level }
    }
}

/// The cue player.
#[architect::processor(name = "cue player")]
pub struct CuePlayer {
    /// The show's cues.
    #[value]
    #[init(Vec::new())]
    cues: Vec<Cue>,
}

/// The pair, with no cues yet.
pub fn cue_player() -> (CuePlayerController, CuePlayerProcessor) {
    CuePlayer::pair()
}

impl CuePlayerController {
    /// Play `cues` from the next block. Reuses the list's memory; never
    /// waits for the real-time thread.
    pub fn follow(&self, cues: &[Cue]) {
        self.set_cues_with(|list| {
            list.clear();
            list.extend_from_slice(cues);
        });
    }
}

const PORTS: &[Port] = &[Port::input::<Midi>("notes"), Port::output::<Dmx>("dmx")];

impl Processor for CuePlayerProcessor {
    fn name(&self) -> &'static str {
        <Self as architect::Processor>::NAME
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let cues = self.cues.read();
        let (Some(notes), Some(dmx)) = (inputs.get::<Midi>(0), outputs.get_mut::<Dmx>(0)) else { return };
        for cue in cues {
            match cue.trigger {
                Trigger::At(at) => {
                    if let Some(offset) = block.offset_of(at) {
                        dmx.push(cue.at(offset));
                    }
                }
                Trigger::Note(note) => {
                    for event in notes.iter().filter(|event| event.started_note().is_some_and(|(started, _)| started == note)) {
                        dmx.push(cue.at(event.offset));
                    }
                }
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

    const FORMAT: Format = Format { max_frames: 64, channels: 0, events: 8 };

    fn cue(trigger: Trigger, channel: u16) -> Cue {
        Cue { trigger, universe: 1, channel, level: 255 }
    }

    #[test]
    fn it_passes_the_conformance_checks() {
        assert_eq!(conformance(&mut cue_player().1, &FORMAT), Ok(()));
    }

    #[test]
    fn a_cue_at_a_position_lands_on_that_frame_whichever_block_it_falls_in() {
        let (controller, mut player) = cue_player();
        controller.follow(&[cue(Trigger::At(1_000), 7)]);
        let mut rig = Rig::new(&player, &FORMAT);
        let mut fired = Vec::new();
        let mut block = Block::new(0, 64, SampleRate(48_000));
        for _ in 0..20 {
            rig.run(&mut player, &block);
            fired.extend(rig.output::<Dmx>(0).unwrap().iter().map(|event| (block.start + u64::from(event.offset), event.channel)));
            block = block.next();
        }
        assert_eq!(fired, [(1_000, 7)], "block 15, offset 40");
    }

    #[test]
    fn a_note_fires_its_cue_on_the_note_s_frame() {
        let (controller, mut player) = cue_player();
        controller.follow(&[cue(Trigger::Note(60), 1), cue(Trigger::Note(61), 2)]);
        let mut rig = Rig::new(&player, &FORMAT);
        rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(33, 0, 60, 90));
        rig.run(&mut player, &Block::new(0, 64, SampleRate(48_000)));
        assert_eq!(rig.output::<Dmx>(0).unwrap().as_slice(), [DmxEvent { offset: 33, universe: 1, channel: 1, level: 255 }], "latency 0, as declared");
    }
}
