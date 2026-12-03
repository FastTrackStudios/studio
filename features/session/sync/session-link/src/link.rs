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
    use std::sync::Arc;

    use carrier::{PeerId, SMALLEST_MAX_MESSAGE};
    use carrier_fake::FakeNetwork;
    use sync_fake::FakeDocument;

    use super::*;

    fn copy(network: &FakeNetwork, peer: u64) -> Link {
        Link::new(Arc::new(FakeDocument::new(peer)), Arc::new(network.join(PeerId(peer))))
    }

    /// A frame over what the carrier takes at once (the golden session's
    /// first update is 10.7 MB; a carrier must take 8 MiB) goes in parts
    /// and comes out of the other side's link whole, byte for byte.
    #[test]
    fn a_frame_bigger_than_the_carrier_takes_arrives_whole() {
        let network = FakeNetwork::new();
        let (mut host, mut window) = (copy(&network, 1), copy(&network, 2));
        let big: Vec<u8> = (0..20_000_000u32).map(|n| (n % 251) as u8).collect();
        let frame = Frame::Update(Update(big));
        host.send(To::Everyone, &frame);
        assert_eq!(host.sent, 1, "one frame sent");
        let events: Vec<Event> = window.carrier.receive().into_iter().filter(|event| matches!(event, Event::Received { .. })).collect();
        assert_eq!(events.len(), 3, "in three parts, none over {SMALLEST_MAX_MESSAGE} bytes");
        let mut whole = None;
        for event in events {
            if let Event::Received { from, bytes } = event {
                assert!(bytes.len() <= SMALLEST_MAX_MESSAGE);
                whole = window.whole(from, bytes).or(whole);
            }
        }
        assert_eq!(whole.as_deref().and_then(Frame::decode), Some(frame));
    }

    /// Taking in from the carrier puts the parts together: one frame.
    #[test]
    fn taking_in_counts_a_frame_in_parts_once() {
        let network = FakeNetwork::new();
        let (mut host, mut window) = (copy(&network, 1), copy(&network, 2));
        host.send(To::Everyone, &Frame::Version(Version(vec![1; SMALLEST_MAX_MESSAGE + 10])));
        assert_eq!(window.take_in().frames, 1);
        assert!(window.parts.values().all(|parts| parts.waiting() == 0));
    }
}
