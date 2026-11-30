//! A frame pass: video in, video out, each frame handle held back by the
//! latency it declares. A stand-in for any video processor that needs
//! frames ahead of the one it shows (a deinterlacer, a tracker), and proof
//! that video latency is declared and compensated like audio's.

use processor::{EventDelay, Format, Inputs, Media, Outputs, Port, Processor};
use time::Block;
use video::{FrameEvent, Video};

pub struct FramePass {
    latency: u32,
    line: EventDelay<FrameEvent>,
}

impl FramePass {
    /// Frames come out `latency` engine frames after they go in. Allocates;
    /// call it on the control side.
    pub fn new(latency: u32, format: &Format) -> FramePass {
        FramePass {
            latency,
            line: Video::delay_line(latency, format),
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Video>("in"), Port::output::<Video>("out")];

impl Processor for FramePass {
    fn name(&self) -> &'static str {
        "frame pass"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(output)) = (inputs.get::<Video>(0), outputs.get_mut::<Video>(0)) else {
            return;
        };
        Video::merge(output, input, block.frames);
        Video::delay(&mut self.line, output, block.frames);
    }
}
