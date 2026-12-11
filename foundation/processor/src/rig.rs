//! Calling `process` by hand, with no graph: how every processor is tested.
//! What every processor promises is `processor-conformance`.

use alloc::vec::Vec;

use time::Block;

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
