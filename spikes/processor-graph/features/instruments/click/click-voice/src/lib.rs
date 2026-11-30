//! A click voice: MIDI in, audio out. Every note starts a click on the
//! note's own frame: one sample, as loud as the note's velocity (127 is
//! full scale), on every channel. One sample, so a test can say exactly
//! where it landed.

use audio::Audio;
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

#[derive(Debug, Default)]
pub struct ClickVoice;

const PORTS: &[Port] = &[Port::input::<Midi>("notes"), Port::output::<Audio>("out")];

impl Processor for ClickVoice {
    fn name(&self) -> &'static str {
        "click voice"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(notes), Some(output)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else { return };
        for (offset, velocity) in notes.iter().filter_map(|event| event.started_note().map(|(_, velocity)| (event.offset, velocity))) {
            if offset >= block.frames {
                continue;
            }
            for channel in output.channels_mut() {
                if let Some(sample) = channel.get_mut(offset as usize) {
                    *sample += f32::from(velocity) / 127.0;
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

    const FORMAT: Format = Format { max_frames: 64, channels: 2, events: 8 };

    #[test]
    fn it_passes_the_conformance_checks() {
        assert_eq!(conformance(&mut ClickVoice, &FORMAT), Ok(()));
    }

    #[test]
    fn a_note_clicks_on_its_own_frame_as_loud_as_its_velocity() {
        let mut voice = ClickVoice;
        let mut rig = Rig::new(&voice, &FORMAT);
        let notes = rig.input::<Midi>(0).unwrap();
        notes.push(MidiEvent::note_on(5, 0, 60, 127));
        notes.push(MidiEvent::note_off(9, 0, 60));
        notes.push(MidiEvent::note_on(40, 0, 62, 127));
        rig.run(&mut voice, &Block::new(0, 64, SampleRate(48_000)));
        let out = rig.output::<Audio>(0).unwrap();
        let clicks: Vec<usize> = out.channel(1)[..64].iter().enumerate().filter(|(_, sample)| **sample != 0.0).map(|(n, _)| n).collect();
        assert_eq!(clicks, [5, 40], "latency 0, as declared; a note-off makes no click");
        assert_eq!(out.channel(0)[5], 1.0);
    }
}
