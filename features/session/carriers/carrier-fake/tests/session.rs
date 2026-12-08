//! A carrier and a shared document together, as a session uses them: edits
//! broadcast over a network that loses a fifth of them, then everyone says
//! what they have every round, and whoever has more answers. No code for
//! the lost, the late or the new: they're the same case.

use carrier::{Carrier, Event, PeerId, To};
use carrier_fake::{FakeCarrier, FakeNetwork};
use sync::{SharedDocument, Update, Version};
use sync_fake::FakeDocument;

/// What travels: a document's update, or "here is what I have". The first
/// byte says which.
fn frame(kind: u8, bytes: &[u8]) -> Vec<u8> {
    [&[kind], bytes].concat()
}

struct Device {
    carrier: FakeCarrier,
    document: FakeDocument,
}

impl Device {
    /// Take in what arrived; answer a version with what its sender lacks.
    fn pump(&self) {
        for event in self.carrier.receive() {
            let Event::Received { from, bytes } = event else { continue };
            match bytes.split_first() {
                Some((0, update)) => self.document.receive(vec![Update(update.to_vec())]).expect("an update"),
                Some((1, version)) => {
                    if let Some(missing) = self.document.updates_since(Version(version.to_vec())).expect("a version") {
                        // The sender may have gone meanwhile; the next round repairs.
                        let _ = self.carrier.send(To::Peer(from), frame(0, &missing.0));
                    }
                }
                _ => {}
            }
        }
    }
}

#[test]
fn ten_devices_converge_over_a_network_that_loses_a_fifth() {
    let network = FakeNetwork::losing(5, 0x5EED);
    let devices: Vec<Device> = (1..=10)
        .map(|n| Device {
            carrier: network.join(PeerId(n)),
            document: FakeDocument::new(n),
        })
        .collect();
    for n in 0..200_u64 {
        let device = &devices[(n * 7 % 10) as usize];
        let update = device.document.edit(n);
        device.carrier.send(To::Everyone, frame(0, &update.0)).expect("to everyone");
        devices.iter().for_each(Device::pump);
    }
    assert!(network.lost() > 300, "a fifth of ~1,800 messages: {}", network.lost());
    for round in 0.. {
        for device in &devices {
            device
                .carrier
                .send(To::Everyone, frame(1, &device.document.version().0))
                .expect("to everyone");
        }
        devices.iter().for_each(Device::pump);
        devices.iter().for_each(Device::pump);
        if devices.iter().all(|device| device.document.state() == devices[0].document.state()) {
            break;
        }
        assert!(round < 50, "repair finishes");
    }
    assert_eq!(devices[0].document.state().len(), 200, "every edit is everywhere");
}
