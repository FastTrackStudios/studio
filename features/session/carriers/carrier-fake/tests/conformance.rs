//! The fake keeps the contract's promises.

use carrier::PeerId;
use carrier_fake::{FakeCarrier, FakeNetwork};

#[derive(Default)]
struct Fake(FakeNetwork);

impl carrier_conformance::Rig for Fake {
    type Carrier = FakeCarrier;

    fn join(&mut self, peer: PeerId) -> FakeCarrier {
        self.0.join(peer)
    }

    /// Delivery is at once.
    fn settle(&mut self) {}
}

carrier_conformance::suite!(Fake::default);
