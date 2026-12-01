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
        let (Some(notes), Some(output)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for (offset, velocity) in notes
            .iter()
            .filter_map(|event| event.started_note().map(|(_, velocity)| (event.offset, velocity)))
        {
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
