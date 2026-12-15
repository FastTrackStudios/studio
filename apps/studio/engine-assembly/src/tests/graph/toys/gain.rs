//! A gain: audio in, audio out, scaled by a level.
//!
//! The level reaches the real-time thread as a `#[value]`: the controller
//! sets it from any thread, only the latest matters, and setting it can't
//! fail or wait. The processor glides from the old level to the new one in
//! a straight line across one block, so a change never clicks, and from the
//! next block on the level is exact.

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// A gain stage.
#[architect::processor(name = "gain")]
pub struct Gain {
    /// The level to reach, as a factor: 1.0 leaves the sound as it is.
    #[value]
    pub level: f32,
    /// The level reached at the end of the last block.
    #[init(level)]
    current: f32,
}

/// The pair, starting at `level`.
pub fn gain(level: f32) -> (GainController, GainProcessor) {
    Gain::pair(level)
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for GainProcessor {
    fn name(&self) -> &'static str {
        <Self as architect::Processor>::NAME
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (from, to) = (self.current, *self.level.read());
        self.current = to;
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = block.frames as usize;
        let step = (to - from) / frames.max(1) as f32;
        for (input, output) in input.iter_channels().zip(output.channels_mut()) {
            for (n, (input, output)) in input.iter().zip(output.iter_mut()).take(frames).enumerate() {
                *output = input * (from + step * (n + 1) as f32);
            }
        }
    }
}
