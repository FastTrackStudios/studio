//! The frames between a page and its gateway, each one WebSocket message.
//!
//! The page speaks first, in text: [`Hello`], who it is and the relay's
//! pass. Everything after is binary, a kind byte, then a peer (u64,
//! little-endian) where the kind has one, then the bytes:
//!
//! ```text
//!  gateway → page   WELCOME me max · JOINED peer · LEFT peer · RECEIVED peer bytes
//!                   · REFUSED words · PONG token
//!  page → gateway   TO_PEER peer bytes · TO_EVERYONE bytes · PING token
//! ```

use carrier::PeerId;
use serde::{Deserialize, Serialize};

pub const WELCOME: u8 = 0x00;
pub const JOINED: u8 = 0x01;
pub const LEFT: u8 = 0x02;
pub const RECEIVED: u8 = 0x03;
pub const REFUSED: u8 = 0x04;
pub const PONG: u8 = 0x05;
pub const TO_PEER: u8 = 0x10;
pub const TO_EVERYONE: u8 = 0x11;
pub const PING: u8 = 0x12;

/// The page's first message: who it is on the relay, and the relay's pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub peer: u64,
    pub pass: String,
}

/// A frame from the gateway, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Down {
    /// Let in as `me`; a message may hold up to `max` bytes.
    Welcome {
        me: PeerId,
        max: usize,
    },
    Joined(PeerId),
    Left(PeerId),
    Received {
        from: PeerId,
        bytes: Vec<u8>,
    },
    /// Turned away (the pass, or no relay there), in words.
    Refused(String),
    Pong(u64),
}

/// A frame from the page, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Up {
    ToPeer { peer: PeerId, bytes: Vec<u8> },
    ToEveryone(Vec<u8>),
    Ping(u64),
}

fn with_peer(kind: u8, peer: u64, bytes: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(9 + bytes.len());
    frame.push(kind);
    frame.extend_from_slice(&peer.to_le_bytes());
    frame.extend_from_slice(bytes);
    frame
}

fn peer_at(frame: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(frame.get(1..9)?.try_into().ok()?))
}

impl Down {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Down::Welcome { me, max } => {
                let mut frame = with_peer(WELCOME, me.0, &[]);
                frame.extend_from_slice(&(*max as u64).to_le_bytes());
                frame
            }
            Down::Joined(peer) => with_peer(JOINED, peer.0, &[]),
            Down::Left(peer) => with_peer(LEFT, peer.0, &[]),
            Down::Received { from, bytes } => with_peer(RECEIVED, from.0, bytes),
            Down::Refused(words) => {
                let mut frame = vec![REFUSED];
                frame.extend_from_slice(words.as_bytes());
                frame
            }
            Down::Pong(token) => with_peer(PONG, *token, &[]),
        }
    }

    /// `None`: not a frame this side knows (a newer gateway's).
    #[must_use]
    pub fn decode(frame: &[u8]) -> Option<Down> {
        let peer = || peer_at(frame).map(PeerId);
        Some(match *frame.first()? {
            WELCOME => Down::Welcome {
                me: peer()?,
                max: usize::try_from(u64::from_le_bytes(frame.get(9..17)?.try_into().ok()?)).ok()?,
            },
            JOINED => Down::Joined(peer()?),
            LEFT => Down::Left(peer()?),
            RECEIVED => Down::Received {
                from: peer()?,
                bytes: frame.get(9..)?.to_vec(),
            },
            REFUSED => Down::Refused(String::from_utf8_lossy(&frame[1..]).into_owned()),
            PONG => Down::Pong(peer_at(frame)?),
            _ => return None,
        })
    }
}

impl Up {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Up::ToPeer { peer, bytes } => with_peer(TO_PEER, peer.0, bytes),
            Up::ToEveryone(bytes) => {
                let mut frame = Vec::with_capacity(1 + bytes.len());
                frame.push(TO_EVERYONE);
                frame.extend_from_slice(bytes);
                frame
            }
            Up::Ping(token) => with_peer(PING, *token, &[]),
        }
    }

    #[must_use]
    pub fn decode(frame: &[u8]) -> Option<Up> {
        Some(match *frame.first()? {
            TO_PEER => Up::ToPeer {
                peer: PeerId(peer_at(frame)?),
                bytes: frame.get(9..)?.to_vec(),
            },
            TO_EVERYONE => Up::ToEveryone(frame[1..].to_vec()),
            PING => Up::Ping(peer_at(frame)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_bytes_make_either_reader_panic() {
        let good = [
            Down::Welcome { me: PeerId(7), max: 9 }.encode(),
            Down::Refused("no".into()).encode(),
            Up::ToEveryone(vec![1; 20]).encode(),
            Up::Ping(3).encode(),
        ];
        // The same bytes each run.
        let mut word = 0x9e37_79b9_7f4a_7c15_u64;
        let mut any = || {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            word
        };
        for round in 0..20_000 {
            let mut bytes = good[round % good.len()].clone();
            for _ in 0..=any() % 4 {
                let at = usize::try_from(any()).unwrap_or(usize::MAX) % bytes.len();
                bytes[at] = any().to_le_bytes()[0];
            }
            bytes.truncate(usize::try_from(any()).unwrap_or(usize::MAX) % (bytes.len() + 1));
            _ = Down::decode(&bytes);
            _ = Up::decode(&bytes);
        }
    }

    #[test]
    fn every_frame_reads_back_as_written() {
        for down in [
            Down::Welcome {
                me: PeerId(7),
                max: 8 << 20,
            },
            Down::Joined(PeerId(1)),
            Down::Left(PeerId(u64::MAX)),
            Down::Received {
                from: PeerId(1),
                bytes: vec![],
            },
            Down::Received {
                from: PeerId(1),
                bytes: b"{\"play\":\"a/a\"}".to_vec(),
            },
            Down::Refused("its pass isn't this session's".into()),
            Down::Pong(42),
        ] {
            assert_eq!(Down::decode(&down.encode()), Some(down));
        }
        for up in [
            Up::ToPeer {
                peer: PeerId(1),
                bytes: vec![1, 2],
            },
            Up::ToEveryone(vec![]),
            Up::Ping(9),
        ] {
            assert_eq!(Up::decode(&up.encode()), Some(up));
        }
    }

    #[test]
    fn a_short_or_unknown_frame_is_none() {
        assert_eq!(Down::decode(&[]), None);
        assert_eq!(Down::decode(&[JOINED, 1, 2]), None, "a peer cut short");
        assert_eq!(Down::decode(&[0x7f]), None);
        assert_eq!(Up::decode(&[TO_PEER, 1]), None);
        assert_eq!(Up::decode(&[0x7f, 0, 0]), None);
    }
}
