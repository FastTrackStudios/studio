//! A message as presence: JSON text, a long one in pieces so that a pointer
//! that moves meanwhile isn't kept waiting behind it.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use carrier::PeerId;
use serde::{Deserialize, Serialize};

/// The most bytes of a message in one piece.
const PIECE: usize = 256 * 1024;

/// A piece of a message, or (`count` 0) only that its sender is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// Whose it is: the name of this kind of presence, and its version.
    room: u8,
    pub from: PeerId,
    /// Who it's for; none: everyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<PeerId>,
    /// Which of its sender's messages.
    #[serde(default)]
    message: u64,
    #[serde(default)]
    index: usize,
    #[serde(default)]
    count: usize,
    #[serde(default)]
    bytes: String,
}

/// What this build speaks.
const VERSION: u8 = 1;

impl Piece {
    pub fn here(from: PeerId) -> Piece {
        Piece {
            room: VERSION,
            from,
            to: None,
            message: 0,
            index: 0,
            count: 0,
            bytes: String::new(),
        }
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("a piece is plain data")
    }

    pub fn decode(said: &str) -> Option<Piece> {
        serde_json::from_str::<Piece>(said).ok().filter(|piece| piece.room == VERSION)
    }
}

/// What someone let in by a share link says, as the node hands it on: with
/// what the link lets them do, which only the node writes. Not a [`Piece`],
/// so one is never taken for the other.
#[derive(Deserialize)]
pub struct Guest {
    pub link: Level,
    pub said: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    View,
    Comment,
    Edit,
}

impl Guest {
    pub fn decode(said: &str) -> Option<Guest> {
        serde_json::from_str(said).ok()
    }
}

/// `bytes` as the pieces that carry them: one at least.
pub fn pieces(from: PeerId, to: Option<PeerId>, message: u64, bytes: &[u8]) -> impl Iterator<Item = Piece> {
    let count = bytes.len().div_ceil(PIECE).max(1);
    (0..count).map(move |index| Piece {
        room: VERSION,
        from,
        to,
        message,
        index,
        count,
        bytes: STANDARD.encode(&bytes[index * PIECE..bytes.len().min((index + 1) * PIECE)]),
    })
}

/// A message coming in pieces, which come in order or not at all.
#[derive(Default)]
pub struct Assembling {
    message: u64,
    next: usize,
    bytes: Vec<u8>,
}

impl Assembling {
    /// The whole message, when `piece` is its last. One missing a piece
    /// (we came in the middle of it), or longer than `max`, is let go.
    pub fn take(&mut self, piece: Piece, max: usize) -> Option<Vec<u8>> {
        if piece.index == 0 {
            *self = Assembling {
                message: piece.message,
                ..Assembling::default()
            };
        }
        let follows = piece.index < piece.count && piece.index == self.next && piece.message == self.message;
        let bytes = STANDARD.decode(&piece.bytes).ok().filter(|_| follows)?;
        if self.bytes.len() + bytes.len() > max {
            *self = Assembling::default();
            return None;
        }
        self.bytes.extend(bytes);
        self.next += 1;
        (self.next == piece.count).then(|| std::mem::take(self).bytes)
    }
}
