//! What the copies of one session send each other, as bytes: a frame is
//! all a carrier ever sees.
//!
//! | Frame | Carries | If one is lost |
//! |---|---|---|
//! | `Update` | changes to the project | found and sent again: see `Version` |
//! | `Version` | "here is what I have" | the next one, a heartbeat later, does the job |
//! | `Session` | someone joining, their presence, leaving | the next one replaces it |
//! | `Document` | which document the session is of, from who shares it | the next one, a heartbeat later, does the job |
//! | `Authors` | who a copy's first steps in it are by, from a copy that isn't the sharer's | said again with every version |
//! | `Call` | the cue line: the call standing on every screen | the next one, a heartbeat later, does the job |
//! | `Refused` | a copy's changes aren't taken: it holds another song ([`crate::door`]) | it's led to let go of it all the same |
//!
//! The first byte says which; an update and a version are the document's
//! own bytes after it, a session frame its author and actions as JSON. A
//! frame that doesn't read is dropped, never trusted.
//!
//! An update or a version is sent tagged with the document it's of
//! ([`encode_for`]): a session's document is replaced when another song is
//! opened, and a copy still holding the song before must never be sent the
//! new one's updates as "what it lacks", nor send the old one's (Loro
//! would merge the two songs into one, and the engine play both).
//!
//! A frame bigger than the carrier takes in one message (8 MiB at least:
//! a 25,000-item session's first update is 10.7 MB) goes as [`Part`]s:
//! numbered pieces with the whole frame's length and their count, put
//! back together by [`Parts`] before the frame is read. A part that's lost
//! loses its frame, as a lost frame is lost: the next version exchange
//! sends what's missing again, under a new number.

use serde::{Deserialize, Serialize};
use session::{Author, SessionAction};
use sync::{Update, Version};

const UPDATE: u8 = 0;
const VERSION: u8 = 1;
const SESSION: u8 = 2;
const PART: u8 = 3;
/// Before a frame: the document it's of (8 bytes, little-endian), then the frame.
const DOCUMENT: u8 = 4;
/// Which document the session is of: 8 bytes, little-endian. A program from
/// before it drops it, as any frame it can't read.
const SHOWN: u8 = 5;
/// A copy's changes weren't taken into this document: 8 bytes, little-endian.
/// Dropped by a program from before it.
const REFUSED: u8 = 6;
/// Whose first steps a copy has: 8 bytes each, little-endian. Dropped by a
/// program from before it.
const AUTHORS: u8 = 7;
/// The cue line, as JSON. Dropped by a program from before it.
const CALL: u8 = 8;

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
    /// The document the session is of now. Only whoever shares the session
    /// says it, so a copy left on the last song is never taken for a song
    /// they opened.
    Document(u64),
    /// Whoever this is sent to holds another song under this document's name:
    /// nothing it sends is taken until it has let go of it.
    Refused(u64),
    /// Who did something in the sender's copy itself: its own agents, and
    /// whoever sent it their first steps themselves. Others' beginnings it
    /// passes on are another song's.
    Authors(Vec<u64>),
    /// What's called on every screen: the latest wins (`call::Calls::merged`).
    Call(call::Calls),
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
            Frame::Document(document) => (SHOWN, document.to_le_bytes().to_vec()),
            Frame::Refused(document) => (REFUSED, document.to_le_bytes().to_vec()),
            Frame::Call(calls) => (CALL, serde_json::to_vec(calls).expect("a call is plain data")),
            Frame::Authors(authors) => (AUTHORS, authors.iter().flat_map(|author| author.to_le_bytes()).collect()),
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
            CALL => serde_json::from_slice(body).ok().map(Frame::Call),
            SHOWN => body.try_into().ok().map(|document| Frame::Document(u64::from_le_bytes(document))),
            REFUSED => body.try_into().ok().map(|document| Frame::Refused(u64::from_le_bytes(document))),
            AUTHORS => {
                let (authors, rest) = body.as_chunks::<8>();
                rest.is_empty()
                    .then(|| Frame::Authors(authors.iter().map(|author| u64::from_le_bytes(*author)).collect()))
            }
            _ => None,
        }
    }
}

/// `frame`'s bytes, an update, a version or who did something tagged with
/// `document` (the document it's of) when it's known; the others never are.
pub fn encode_for(frame: &Frame, document: Option<u64>) -> Vec<u8> {
    match (frame, document) {
        (Frame::Update(_) | Frame::Version(_) | Frame::Authors(_), Some(document)) => {
            [&[DOCUMENT][..], &document.to_le_bytes(), &frame.encode()].concat()
        }
        _ => frame.encode(),
    }
}

/// A frame's bytes read: the document it says it's of (`None`: untagged)
/// and the frame; `None` for bytes that aren't a frame.
pub fn decode_tagged(bytes: &[u8]) -> Option<(Option<u64>, Frame)> {
    match bytes.split_first() {
        Some((&DOCUMENT, rest)) => {
            let (document, frame) = rest.split_first_chunk::<8>()?;
            Some((Some(u64::from_le_bytes(*document)), Frame::decode(frame)?))
        }
        _ => Frame::decode(bytes).map(|frame| (None, frame)),
    }
}

/// One piece of a frame too big for one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Which of its sender's split frames this belongs to.
    pub message: u64,
    /// Its place, from 0.
    pub index: u32,
    /// How many pieces the frame is in.
    pub count: u32,
    /// The whole frame's length, bytes.
    pub length: u64,
    pub bytes: Vec<u8>,
}

/// A part's header: the kind byte, the message, index, count and length.
pub const PART_HEADER: usize = 1 + 8 + 4 + 4 + 8;

/// The most parts one frame is split into: with an 8 MiB carrier, 8 GiB.
/// A count above it is not a frame this side would ever send.
pub const MOST_PARTS: u32 = 1024;

/// Split frames not yet whole, kept per sender: past this, the oldest
/// goes (its parts were lost; the version exchange sends it again).
pub const MOST_UNFINISHED: usize = 4;

impl Part {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PART_HEADER + self.bytes.len());
        out.push(PART);
        out.extend_from_slice(&self.message.to_le_bytes());
        out.extend_from_slice(&self.index.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.length.to_le_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }

    /// `None` for bytes that aren't a part, or a part that can't be one.
    pub fn decode(bytes: &[u8]) -> Option<Part> {
        let (&kind, rest) = bytes.split_first()?;
        if kind != PART || rest.len() < PART_HEADER - 1 {
            return None;
        }
        let message = u64::from_le_bytes(rest[0..8].try_into().ok()?);
        let index = u32::from_le_bytes(rest[8..12].try_into().ok()?);
        let count = u32::from_le_bytes(rest[12..16].try_into().ok()?);
        let length = u64::from_le_bytes(rest[16..24].try_into().ok()?);
        (count > 0 && count <= MOST_PARTS && index < count).then(|| Part {
            message,
            index,
            count,
            length,
            bytes: rest[24..].to_vec(),
        })
    }
}

/// `frame`'s bytes as messages of at most `max` bytes: itself when it fits,
/// else its parts, numbered `message`. Empty when it would need more than
/// [`MOST_PARTS`] (or `max` leaves no room for a part's bytes).
pub fn split(frame: Vec<u8>, max: usize, message: u64) -> Vec<Vec<u8>> {
    if frame.len() <= max {
        return vec![frame];
    }
    let Some(room) = max.checked_sub(PART_HEADER).filter(|room| *room > 0) else {
        return Vec::new();
    };
    let count = frame.len().div_ceil(room);
    let Ok(count) = u32::try_from(count) else { return Vec::new() };
    if count > MOST_PARTS {
        return Vec::new();
    }
    frame
        .chunks(room)
        .enumerate()
        .map(|(index, bytes)| {
            Part {
                message,
                index: index as u32,
                count,
                length: frame.len() as u64,
                bytes: bytes.to_vec(),
            }
            .encode()
        })
        .collect()
}

/// Whether `bytes` are a part rather than a whole frame.
pub fn is_part(bytes: &[u8]) -> bool {
    bytes.first() == Some(&PART)
}

/// One sender's split frames, put back together as their parts arrive.
#[derive(Debug, Default)]
pub struct Parts {
    unfinished: std::collections::BTreeMap<u64, Unfinished>,
}

#[derive(Debug)]
struct Unfinished {
    count: u32,
    length: u64,
    got: std::collections::BTreeMap<u32, Vec<u8>>,
}

impl Parts {
    /// Take in `part`: the whole frame's bytes once its last part is here.
    /// A part that disagrees with the others of its message (another count
    /// or length), or a whole that isn't its length, drops the message.
    pub fn take(&mut self, part: Part) -> Option<Vec<u8>> {
        let entry = self.unfinished.entry(part.message).or_insert_with(|| Unfinished {
            count: part.count,
            length: part.length,
            got: std::collections::BTreeMap::new(),
        });
        if entry.count != part.count || entry.length != part.length {
            self.unfinished.remove(&part.message);
            return None;
        }
        entry.got.insert(part.index, part.bytes);
        if entry.got.len() < entry.count as usize {
            while self.unfinished.len() > MOST_UNFINISHED {
                self.unfinished.pop_first();
            }
            return None;
        }
        let done = self.unfinished.remove(&part.message)?;
        let whole: Vec<u8> = done.got.into_values().flatten().collect();
        (whole.len() as u64 == done.length).then_some(whole)
    }

    /// How many split frames wait for parts.
    pub fn waiting(&self) -> usize {
        self.unfinished.len()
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
            Frame::Document(u64::MAX - 1),
            Frame::Refused(3),
            Frame::Call(call::Calls {
                turn: 4,
                at: 7,
                standing: None,
                spoken: true,
            }),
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

    #[test]
    fn no_bytes_make_a_reader_panic_or_keep_more_than_it_may() {
        let good = [
            Frame::Update(Update(vec![1; 40])).encode(),
            Frame::Document(7).encode(),
            Frame::Version(Version::NOTHING).encode(),
            split(vec![UPDATE; 400], PART_HEADER + 100, 3).remove(1),
        ];
        let mut parts = Parts::default();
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
            _ = Frame::decode(&bytes);
            _ = decode_tagged(&bytes);
            if let Some(part) = Part::decode(&bytes) {
                _ = parts.take(part);
            }
            assert!(parts.waiting() <= MOST_UNFINISHED);
        }
    }

    fn parts_of(frame: &[u8], max: usize, message: u64) -> Vec<Part> {
        split(frame.to_vec(), max, message)
            .iter()
            .map(|bytes| Part::decode(bytes).expect("a part"))
            .collect()
    }

    #[test]
    fn a_frame_that_fits_goes_whole_and_one_that_does_not_goes_in_parts() {
        let frame = Frame::Update(Update((0..=255).cycle().take(1000).collect())).encode();
        assert_eq!(split(frame.clone(), 2000, 1), vec![frame.clone()]);
        let messages = split(frame.clone(), PART_HEADER + 100, 7);
        assert_eq!(messages.len(), 11, "1001 bytes, 100 a part");
        assert!(
            messages
                .iter()
                .all(|message| message.len() <= PART_HEADER + 100 && is_part(message))
        );
        let mut parts = Parts::default();
        let mut whole = None;
        for message in messages.iter().rev() {
            whole = parts.take(Part::decode(message).unwrap()).or(whole);
        }
        assert_eq!(whole, Some(frame.clone()), "out of order, put back in order");
        assert_eq!(Frame::decode(&whole.unwrap()), Frame::decode(&frame));
        assert_eq!(parts.waiting(), 0);
    }

    #[test]
    fn a_frame_missing_a_part_never_comes_out_and_is_let_go() {
        let frame = vec![UPDATE; 1000];
        let mut parts = Parts::default();
        for message in 0..10u64 {
            for part in parts_of(&frame, PART_HEADER + 100, message).into_iter().skip(1) {
                assert_eq!(parts.take(part), None);
            }
        }
        assert_eq!(parts.waiting(), MOST_UNFINISHED, "the oldest unfinished go");
        let duplicate = parts_of(&frame, PART_HEADER + 100, 99);
        assert_eq!(parts.take(duplicate[0].clone()), None);
        assert_eq!(parts.take(duplicate[0].clone()), None, "a part twice is still one part");
    }

    #[test]
    fn parts_that_disagree_or_cannot_be_are_dropped() {
        let frame = vec![UPDATE; 300];
        let mut parts = Parts::default();
        let mut pieces = parts_of(&frame, PART_HEADER + 100, 1);
        pieces[1].length += 1;
        assert_eq!(parts.take(pieces[0].clone()), None);
        assert_eq!(parts.take(pieces[1].clone()), None, "another length drops the message");
        assert_eq!(parts.waiting(), 0);
        let bad = Part {
            message: 1,
            index: 3,
            count: 3,
            length: 9,
            bytes: vec![],
        }
        .encode();
        assert_eq!(Part::decode(&bad), None, "an index past the count");
        let huge = Part {
            message: 1,
            index: 0,
            count: MOST_PARTS + 1,
            length: 9,
            bytes: vec![],
        }
        .encode();
        assert_eq!(Part::decode(&huge), None, "more parts than any sender makes");
        assert_eq!(Part::decode(&[PART, 1, 2]), None);
        assert!(split(vec![0; 10_000], PART_HEADER, 1).is_empty(), "no room for a part's bytes");
        let short = Part {
            message: 2,
            index: 0,
            count: 1,
            length: 5,
            bytes: vec![1, 2],
        };
        assert_eq!(Parts::default().take(short), None, "a whole that isn't its length");
    }
}
