//! A cue player: plays lighting cues as DMX, on the exact frame. A cue is
//! fired at a position on the clock, by a MIDI note on the note's frame, or
//! by sound: on the frame its audio input first gets louder than a
//! threshold (today's `Trig::Sound`). Whichever it is, the DMX event carries
//! that frame's offset in the block, so a cue written on a downbeat lands on
//! the downbeat.
//!
//! Its ports are of three kinds at once: MIDI in, audio in, DMX out. The
//! graph compensates the audio input like any other, so a sound trigger
//! fired by a delayed signal still lines up with the rest of the show.
//!
//! The cues reach the real-time thread as a `#[value]`: the controller
//! follows the show and publishes the whole list, and the processor plays
//! the latest.

use audio::Audio;
use dmx::{Dmx, DmxEvent};
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// What fires a cue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trigger {
    /// A position on the clock, in frames.
    At(u64),
    /// A MIDI note starting.
    Note(u8),
    /// The sound getting louder than this level (on any channel), on the
    /// first frame it does.
    Sound(f32),
}

/// One channel to set when the trigger fires.
#[derive(Debug, Clone, Copy, PartialEq)]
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
    /// The sound's level on the last frame of the previous block, so an
    /// onset on a block's first frame is seen.
    #[init(0.0)]
    last_level: f32,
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

const PORTS: &[Port] = &[Port::input::<Midi>("notes"), Port::input::<Audio>("sound"), Port::output::<Dmx>("dmx")];

impl Processor for CuePlayerProcessor {
    fn name(&self) -> &'static str {
        <Self as architect::Processor>::NAME
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let cues = self.cues.read();
        let (Some(notes), Some(sound), Some(dmx)) = (inputs.get::<Midi>(0), inputs.get::<Audio>(1), outputs.get_mut::<Dmx>(0)) else { return };
        let level = |n: usize| sound.iter_channels().map(|channel| channel.get(n).map_or(0.0, |sample| sample.abs())).fold(0.0, f32::max);
        let last_level = self.last_level;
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
                Trigger::Sound(threshold) => {
                    let mut before = last_level;
                    for n in 0..block.frames as usize {
                        let now = level(n);
                        if now > threshold && before <= threshold {
                            dmx.push(cue.at(n as u32));
                        }
                        before = now;
                    }
                }
            }
        }
        if let Some(last) = (block.frames as usize).checked_sub(1) {
            self.last_level = level(last);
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
    const FORMAT_WITH_AUDIO: Format = Format { max_frames: 64, channels: 2, events: 8 };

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
    fn sound_fires_its_cue_on_the_frame_it_gets_loud_and_only_then() {
        let (controller, mut player) = cue_player();
        controller.follow(&[cue(Trigger::Sound(0.5), 3)]);
        let mut rig = Rig::new(&player, &FORMAT_WITH_AUDIO);
        let mut fired = Vec::new();
        let mut block = Block::new(0, 64, SampleRate(48_000));
        // Loud from frame 70 to frame 140 (across a block boundary), then again at 200.
        for _ in 0..4 {
            let sound = rig.input::<Audio>(1).unwrap();
            for n in 0..64 {
                let at = block.start + n as u64;
                sound.channel_mut(1)[n] = if (70..140).contains(&at) || at == 200 { 0.9 } else { 0.1 };
            }
            rig.run(&mut player, &block);
            fired.extend(rig.output::<Dmx>(0).unwrap().iter().map(|event| block.start + u64::from(event.offset)));
            block = block.next();
        }
        assert_eq!(fired, [70, 200], "once per onset, on its frame, on any channel");
    }

    #[test]
    fn its_ports_are_of_three_kinds() {
        let (_, player) = cue_player();
        let kinds: Vec<&str> = player.ports().iter().map(|port| port.kind.name()).collect();
        assert_eq!(kinds, ["midi", "audio", "dmx"]);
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
