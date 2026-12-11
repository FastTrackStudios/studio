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
        FramePass { latency, line: Video::delay_line(latency, format) }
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
        let (Some(input), Some(output)) = (inputs.get::<Video>(0), outputs.get_mut::<Video>(0)) else { return };
        Video::merge(output, input, block.frames);
        Video::delay(&mut self.line, output, block.frames);
    }
}

#[cfg(test)]
mod tests {
    use processor::{Rig, conformance};
    use time::SampleRate;
    use video::FrameHandle;

    use super::*;

    const FORMAT: Format = Format { max_frames: 64, channels: 0, events: 8 };

    #[test]
    fn it_passes_the_conformance_checks() {
        assert_eq!(conformance(&mut FramePass::new(10, &FORMAT), &FORMAT), Ok(()));
    }

    #[test]
    fn its_measured_latency_is_its_declared_latency() {
        for latency in [0, 30, 64, 200] {
            let mut pass = FramePass::new(latency, &FORMAT);
            let mut rig = Rig::new(&pass, &FORMAT);
            rig.input::<Video>(0).unwrap().push(FrameEvent { offset: 0, frame: FrameHandle(3) });
            let mut shown = Vec::new();
            let mut block = Block::new(0, 64, SampleRate(48_000));
            for _ in 0..6 {
                rig.run(&mut pass, &block);
                shown.extend(rig.output::<Video>(0).unwrap().iter().map(|event| (block.start + u64::from(event.offset), event.frame)));
                rig.clear_inputs(64);
                block = block.next();
            }
            assert_eq!(shown, [(u64::from(pass.latency()), FrameHandle(3))], "latency {latency}");
        }
    }
}
