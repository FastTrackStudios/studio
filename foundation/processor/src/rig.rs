//! Calling `process` by hand, with no graph: how every processor is tested,
//! and the checks every processor passes.

use alloc::vec::Vec;

use time::{Block, SampleRate};

use crate::{Direction, Format, Inputs, Media, Outputs, PortBuffer, Processor};

/// A processor's ports with buffers, to call `process` by hand in a test or
/// a benchmark: fill the inputs, run a block, read the outputs.
pub struct Rig {
    inputs: Vec<PortBuffer>,
    outputs: Vec<PortBuffer>,
}

impl Rig {
    /// Buffers for every port `processor` declares.
    pub fn new(processor: &dyn Processor, format: &Format) -> Rig {
        let buffers = |direction| {
            processor
                .ports()
                .iter()
                .filter(|port| port.direction == direction)
                .map(|port| PortBuffer::new(port.kind, format))
                .collect()
        };
        Rig {
            inputs: buffers(Direction::Input),
            outputs: buffers(Direction::Output),
        }
    }

    /// Input `index` as kind `M`, to fill before [`run`](Rig::run).
    pub fn input<M: Media>(&mut self, index: usize) -> Option<&mut M::Buffer> {
        self.inputs.get_mut(index)?.get_mut::<M>()
    }

    /// Output `index` as kind `M`, as the last block left it.
    pub fn output<M: Media>(&self, index: usize) -> Option<&M::Buffer> {
        self.outputs.get(index)?.get::<M>()
    }

    /// Run one block: empty the outputs, then call `process`, as a graph does.
    pub fn run(&mut self, processor: &mut dyn Processor, block: &Block) {
        for output in &mut self.outputs {
            output.clear(block.frames);
        }
        processor.process(block, &Inputs::new(&self.inputs), &mut Outputs::new(&mut self.outputs));
    }

    /// Empty every input.
    pub fn clear_inputs(&mut self, frames: u32) {
        for input in &mut self.inputs {
            input.clear(frames);
        }
    }
}

/// What every processor promises, checked the same way for each: its port
/// names are unique in each direction, it runs blocks of silence of every
/// length up to the longest, and running doesn't change its declared
/// latency (a graph compensated for the one it read). Each processor's
/// tests call this; the allocation half of the promise is each processor's
/// own `no_alloc` test.
pub fn conformance(processor: &mut dyn Processor, format: &Format) -> Result<(), &'static str> {
    let ports = processor.ports();
    for (n, port) in ports.iter().enumerate() {
        if ports[..n]
            .iter()
            .any(|earlier| earlier.name == port.name && earlier.direction == port.direction)
        {
            return Err("two ports facing the same way share a name");
        }
    }
    let latency = processor.latency();
    let mut rig = Rig::new(processor, format);
    let mut block = Block::new(0, 1, SampleRate::constant(48_000));
    for frames in [1, format.max_frames / 2, format.max_frames] {
        block = Block::new(block.end(), frames.max(1), block.rate);
        rig.run(processor, &block);
    }
    if processor.latency() != latency {
        return Err("its declared latency changed while it ran");
    }
    Ok(())
}
