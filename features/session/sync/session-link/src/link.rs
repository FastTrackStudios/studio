//! One copy of the project on a carrier: what every participant does with
//! frames, whether it's a window or the engine.
//!
//! Lost messages, a latecomer and a copy that was away are one case: each
//! copy says what it has now and then ([`Link::say_version`]), and whoever
//! has more answers with what's missing ([`Link::take_in`]).

use carrier::{Carrier, CarrierRef, Event, To};
use sync::{SharedDocument, SharedDocumentRef, Update, Version};

use crate::frame::{Frame, Part, Parts, Said, is_part, split};

/// A copy of the project, and the carrier it talks to the others over.
pub struct Link {
    pub shared: SharedDocumentRef,
    pub carrier: CarrierRef,
    /// Frames sent, ever: what the convergence test counts.
    pub sent: u64,
    /// The number of the next frame sent in parts.
    next_message: u64,
    /// Each sender's frames in parts, as they arrive.
    parts: std::collections::BTreeMap<carrier::PeerId, Parts>,
}

/// What one look at the carrier brought.
#[derive(Debug, Default)]
pub struct Arrived {
    /// Frames taken in.
    pub frames: usize,
    /// Whether the project changed.
    pub changed: bool,
    /// Session actions, by their authors, in the order they came.
    pub said: Vec<Said>,
    /// Peers who arrived since the last look.
    pub joined: Vec<carrier::PeerId>,
}

impl Link {
    pub fn new(shared: SharedDocumentRef, carrier: CarrierRef) -> Link {
        Link {
            shared,
            carrier,
            sent: 0,
            next_message: 0,
            parts: std::collections::BTreeMap::new(),
        }
    }

    /// Send `frame` to `to`, in parts when it's bigger than the carrier
    /// takes at once. A carrier that refuses is somebody else's problem:
    /// the next version exchange repairs what didn't go.
    pub fn send(&mut self, to: To, frame: &Frame) {
        self.sent += 1;
        let messages = split(frame.encode(), self.carrier.max_message(), self.next_message);
        if messages.len() > 1 {
            self.next_message += 1;
        }
        if messages.is_empty() {
            tracing::debug!("a frame too big even in parts, not sent");
        }
        for message in messages {
            if let Err(why) = self.carrier.send(to, message) {
                tracing::debug!(error = %why, "a frame didn't go; the next version exchange repairs it");
                return;
            }
        }
    }

    /// Send everyone what this copy gained since `before`: the update a
    /// step made.
    pub fn send_since(&mut self, before: Version) {
        if let Ok(Some(update)) = self.shared.updates_since(before) {
            self.send(To::Everyone, &Frame::Update(update));
        }
    }

    /// "Here is what I have", to everyone.
    pub fn say_version(&mut self) {
        let version = Frame::Version(self.shared.version());
        self.send(To::Everyone, &version);
    }

    /// A message from `from` as a whole frame's bytes: itself, or once its
    /// last part is here, the frame its parts make; `None` until then.
    /// Whoever reads the carrier itself (a host with a lock) puts every
    /// message through this before reading it as a frame.
    pub fn whole(&mut self, from: carrier::PeerId, bytes: Vec<u8>) -> Option<Vec<u8>> {
        if !is_part(&bytes) {
            return Some(bytes);
        }
        let part = Part::decode(&bytes)?;
        self.parts.entry(from).or_default().take(part)
    }

    /// `peer` left: its frames still in parts won't be finished.
    pub fn left(&mut self, peer: carrier::PeerId) {
        self.parts.remove(&peer);
    }

    /// Take in everything that arrived: the project's updates as one batch,
    /// a version answered with what its sender lacks, session actions
    /// handed back.
    pub fn take_in(&mut self) -> Arrived {
        let mut arrived = Arrived::default();
        let mut updates: Vec<Update> = Vec::new();
        for event in self.carrier.receive() {
            let (from, bytes) = match event {
                Event::Received { from, bytes } => (from, bytes),
                Event::Joined { peer } => {
                    arrived.joined.push(peer);
                    continue;
                }
                Event::Left { peer } => {
                    self.left(peer);
                    continue;
                }
            };
            let Some(bytes) = self.whole(from, bytes) else { continue };
            let Some(frame) = Frame::decode(&bytes) else { continue };
            arrived.frames += 1;
            match frame {
                Frame::Update(update) => updates.push(update),
                Frame::Version(theirs) => match self.shared.updates_since(theirs) {
                    Ok(Some(missing)) => self.send(To::Peer(from), &Frame::Update(missing)),
                    Ok(None) => {}
                    Err(why) => tracing::debug!(error = %why, "a version that isn't one, dropped"),
                },
                Frame::Session(said) => arrived.said.push(said),
            }
        }
        if !updates.is_empty() {
            let before = self.shared.version();
            if let Err(why) = self.shared.receive(updates) {
                tracing::debug!(error = %why, "an update that isn't one, dropped");
            }
            arrived.changed = self.shared.version() != before;
        }
        arrived
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use carrier::{PeerId, SMALLEST_MAX_MESSAGE};
    use carrier_fake::FakeNetwork;
    use sync::{SharedDocument, SyncError};

    use super::*;

    /// A document whose one update is a blob: what it has is its length.
    #[derive(Default)]
    struct Blob(Mutex<Vec<u8>>);

    impl SharedDocument for Blob {
        fn version(&self) -> Version {
            Version((self.0.lock().unwrap().len() as u64).to_le_bytes().to_vec())
        }

        fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
            let mine = self.0.lock().unwrap().clone();
            Ok((theirs != self.version() && !mine.is_empty()).then_some(Update(mine)))
        }

        fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
            if let Some(update) = updates.into_iter().max_by_key(|update| update.0.len()) {
                *self.0.lock().unwrap() = update.0;
            }
            Ok(())
        }
    }

    fn copy(network: &FakeNetwork, peer: u64, blob: Vec<u8>) -> (Link, Arc<Blob>) {
        let document = Arc::new(Blob(Mutex::new(blob)));
        let link = Link::new(document.clone(), Arc::new(network.join(PeerId(peer))));
        (link, document)
    }

    /// The golden session's first update is 10.7 MB, over the 8 MiB a
    /// carrier must take: it went nowhere, and the window stayed empty.
    #[test]
    fn an_update_bigger_than_the_carrier_takes_arrives_whole() {
        let network = FakeNetwork::new();
        let big: Vec<u8> = (0..20_000_000u32).map(|n| (n % 251) as u8).collect();
        assert!(big.len() > 2 * SMALLEST_MAX_MESSAGE);
        let (mut host, _) = copy(&network, 1, big.clone());
        let (mut window, document) = copy(&network, 2, Vec::new());
        window.say_version();
        host.take_in();
        let arrived = window.take_in();
        assert!(arrived.changed, "the window took the update in");
        assert_eq!(*document.0.lock().unwrap(), big, "byte for byte");
        assert_eq!(arrived.frames, 1, "one frame, from three parts");
        assert_eq!(host.sent, 1);
    }

    /// A lost part loses its frame, and the next exchange repairs it.
    #[test]
    fn a_frame_whose_part_was_lost_is_sent_again_by_the_next_exchange() {
        let network = FakeNetwork::new();
        let big = vec![7u8; SMALLEST_MAX_MESSAGE + 10];
        let (mut host, _) = copy(&network, 1, big.clone());
        let (mut window, document) = copy(&network, 2, Vec::new());
        window.say_version();
        host.take_in();
        // The window sees only the first part of the first try.
        let mut first = window.carrier.receive();
        first.truncate(1);
        for event in first {
            if let Event::Received { from, bytes } = event {
                assert!(window.whole(from, bytes).is_none(), "one part of three");
            }
        }
        assert!(document.0.lock().unwrap().is_empty());
        window.say_version();
        host.take_in();
        window.take_in();
        assert_eq!(*document.0.lock().unwrap(), big);
    }
}
