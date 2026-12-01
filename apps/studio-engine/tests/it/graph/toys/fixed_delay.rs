//! A fixed delay over audio: what comes in goes out `frames` later. It
//! declares those frames as its latency, standing in for any processor that
//! looks ahead (a limiter, a linear-phase EQ), so a graph delays everything
//! parallel to it by as much.

use audio::{Audio, AudioDelay};
use processor::{Format, Inputs, Media, Outputs, Port, Processor};
use time::Block;

pub struct FixedDelay {
    frames: u32,
    line: AudioDelay,
}

impl FixedDelay {
    /// A delay of `frames`, for buffers of `format`. Allocates; call it on
    /// the control side.
    pub fn new(frames: u32, format: &Format) -> FixedDelay {
        FixedDelay {
            frames,
            line: Audio::delay_line(frames, format),
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for FixedDelay {
    fn name(&self) -> &'static str {
        "fixed delay"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.frames
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        Audio::merge(output, input, block.frames);
        Audio::delay(&mut self.line, output, block.frames);
    }
}
