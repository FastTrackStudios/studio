//! What the copies of one session send each other, as bytes: a frame is
//! all a carrier ever sees.
//!
//! | Frame | Carries | If one is lost |
//! |---|---|---|
//! | `Update` | changes to the project | found and sent again: see `Version` |
//! | `Version` | "here is what I have" | the next one, a heartbeat later, does the job |
//! | `Session` | someone joining, their presence, leaving | the next one replaces it |
//!
//! The first byte says which; an update and a version are the document's
//! own bytes after it, a session frame its author and actions as JSON. A
//! frame that doesn't read is dropped, never trusted.

use serde::{Deserialize, Serialize};
use session::{Author, SessionAction};
use sync::{Update, Version};

const UPDATE: u8 = 0;
const VERSION: u8 = 1;
const SESSION: u8 = 2;

/// One message between the copies of a session.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// Changes to the project. Every one must arrive, or be repaired.
    Update(Update),
    /// What the sender has: answered with what it lacks.
    Version(Version),
    /// Who is here and what they're doing: the session's own actions, by
    /// their author. Never saved.
    Session(Said),
}

/// Session actions, and who they're by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub by: Author,
    pub actions: Vec<SessionAction>,
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let (kind, body) = match self {
            Frame::Update(update) => (UPDATE, update.0.clone()),
            Frame::Version(version) => (VERSION, version.0.clone()),
            Frame::Session(said) => (SESSION, serde_json::to_vec(said).expect("session actions are plain data")),
        };
        [&[kind][..], &body].concat()
    }

    /// `None` for bytes that aren't a frame.
    pub fn decode(bytes: &[u8]) -> Option<Frame> {
        let (kind, body) = bytes.split_first()?;
        match *kind {
            UPDATE => Some(Frame::Update(Update(body.to_vec()))),
            VERSION => Some(Frame::Version(Version(body.to_vec()))),
            SESSION => serde_json::from_slice(body).ok().map(Frame::Session),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use session::{DeviceId, PersonId, Presence};

    use super::*;

    #[test]
    fn every_kind_of_frame_survives_the_trip() {
        let by = Author {
            person: PersonId(2),
            device: DeviceId(7),
        };
        for frame in [
            Frame::Update(Update(vec![0, 1, 255])),
            Frame::Update(Update(Vec::new())),
            Frame::Version(Version::NOTHING),
            Frame::Session(Said {
                by,
                actions: vec![SessionAction::SetPresence {
                    presence: Presence::default(),
                    at_ms: 12.0,
                }],
            }),
        ] {
            assert_eq!(Frame::decode(&frame.encode()), Some(frame));
        }
    }

    #[test]
    fn bytes_that_are_not_frames_are_dropped() {
        assert_eq!(Frame::decode(&[]), None);
        assert_eq!(Frame::decode(&[9, 1, 2]), None);
        assert_eq!(Frame::decode(&[SESSION, b'{']), None);
    }
}
