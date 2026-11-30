//! The transport contract's promises, kept by the real-time pair.
//!
//! The pair applies an action at the next block, and a thread of its own
//! tells subscribers. The rig hides both: it runs blocks by hand until
//! enough frames have passed, then waits (`wait_for_state`, generated) until
//! subscribers have the state the processor set. Nothing sleeps; the wait
//! ends the moment the state is published.

use std::time::Duration;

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
        // The state pump's part: wait until subscribers have what the processor set.
        let published = self.controller.wait_for_state(self.processor.state(), Duration::from_secs(2));
        assert!(published, "the state pump publishes within two seconds");
    }
}

transport_conformance::suite!(Engine::new);

/// The processor contract's promises, kept by the transport's processor.
mod processor_promises {
    processor_conformance::suite!(|| transport_engine::transport(transport_conformance::START).1);
}
