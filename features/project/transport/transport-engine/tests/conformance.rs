//! The transport contract's promises, kept by the real-time pair.
//!
//! The pair applies an action at the next block, and a thread of its own
//! wakes subscribers. The rig runs blocks by hand until enough frames have
//! passed; the controller then reads what the last block set, with no wait
//! (the suite itself waits, without sleeping, for subscribers to be woken).

use processor::{Format, Rig};
use time::Block;
use transport::TransportState;
use transport_engine::{TransportController, TransportProcessor, transport};

const FRAMES: u32 = 480; // 10 ms
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 0,
    events: 8,
};

struct Engine {
    controller: TransportController,
    processor: TransportProcessor,
    ports: Rig,
}

impl Engine {
    fn new(initial: TransportState) -> Self {
        let (controller, processor) = transport(initial);
        let ports = Rig::new(&processor, &FORMAT);
        Self {
            controller,
            processor,
            ports,
        }
    }
}

impl transport_conformance::Rig for Engine {
    type Transport = TransportController;

    fn transport(&self) -> &TransportController {
        &self.controller
    }

    fn advance(&mut self, frames: u64) {
        // The real-time part: at least one block, so what's queued is applied.
        let until = self.controller.now() + frames;
        loop {
            let block = Block::new(self.controller.now(), FRAMES, transport_conformance::START.rate);
            self.ports.run(&mut self.processor, &block);
            if self.controller.now() >= until {
                break;
            }
        }
        // Nothing to wait for: once a block returns, the controller reads
        // what it set (subscribers are woken a moment later).
        assert_eq!(
            self.controller.state(),
            self.processor.state(),
            "the controller reads what the block set"
        );
    }
}

transport_conformance::suite!(Engine::new);

/// The processor contract's promises, kept by the transport's processor.
mod processor_promises {
    processor_conformance::suite!(|| transport_engine::transport(transport_conformance::START).1);
}
