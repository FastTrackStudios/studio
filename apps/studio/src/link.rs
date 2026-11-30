//! One copy of the project on a carrier: what every participant does with
//! frames, whether it's a window or the engine.
//!
//! Lost messages, a latecomer and a copy that was away are one case: each
//! copy says what it has now and then ([`Link::say_version`]), and whoever
//! has more answers with what's missing ([`Link::take_in`]).

use carrier::{Carrier, CarrierRef, Event, To};
use sync::{SharedDocument, SharedDocumentRef, Update, Version};

use crate::frame::{Frame, Said};

/// A copy of the project, and the carrier it talks to the others over.
pub struct Link {
    pub shared: SharedDocumentRef,
    pub carrier: CarrierRef,
    /// Frames sent, ever: what the convergence test counts.
    pub sent: u64,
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
        Link { shared, carrier, sent: 0 }
    }

    /// Send `frame` to `to`. A carrier that refuses is somebody else's
    /// problem: the next version exchange repairs what didn't go.
    pub fn send(&mut self, to: To, frame: &Frame) {
        self.sent += 1;
        if let Err(why) = self.carrier.send(to, frame.encode()) {
            tracing::debug!(error = %why, "a frame didn't go; the next version exchange repairs it");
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
                Event::Left { .. } => continue,
            };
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
