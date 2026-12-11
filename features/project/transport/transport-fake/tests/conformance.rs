//! The fake keeps the contract's promises: an action applies the moment it's
//! accepted, and its clock moves only when told.

use transport::TransportState;
use transport_fake::InstantTransport;

struct Instant(InstantTransport);

impl Instant {
    fn new(initial: TransportState) -> Self {
        Self(InstantTransport::new(initial))
    }
}

impl transport_conformance::Rig for Instant {
    type Transport = InstantTransport;

    fn transport(&self) -> &InstantTransport {
        &self.0
    }

    fn advance(&mut self, frames: u64) {
        self.0.advance(frames);
    }
}

transport_conformance::suite!(Instant::new);
