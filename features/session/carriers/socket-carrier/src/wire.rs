//! The wire: each frame is its length (u32, little-endian), a kind byte,
//! two u64s and the payload. The loopback carrier's frames, with a door in
//! front: a peer's first frame is `HELLO` with its pass as the payload, and
//! the relay's first answer is `ACCEPT` or `REFUSE` (the reason in `a`).

use std::io::{self, Read, Write};

use carrier::Refusal;

/// The largest message, in bytes: the contract's smallest largest.
pub const MAX_MESSAGE: usize = carrier::SMALLEST_MAX_MESSAGE;

pub(crate) const HELLO: u8 = 0;
pub(crate) const DATA: u8 = 1;
pub(crate) const JOINED: u8 = 2;
pub(crate) const LEFT: u8 = 3;
pub(crate) const ACCEPT: u8 = 4;
pub(crate) const REFUSE: u8 = 5;
/// `to` meaning everyone.
pub(crate) const EVERYONE: u64 = u64::MAX;
/// A frame's fixed part after its length: kind, two u64s.
const HEADER: usize = 1 + 8 + 8;
/// The longest pass a hello may carry: a hello is read before anything is
/// known of the peer, so it's small.
pub(crate) const MAX_PASS: usize = 256;

pub(crate) fn write_frame(stream: &mut impl Write, kind: u8, a: u64, b: u64, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(HEADER + payload.len()).map_err(|_| io::Error::other("too large"))?;
    let mut frame = Vec::with_capacity(4 + HEADER + payload.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(&a.to_le_bytes());
    frame.extend_from_slice(&b.to_le_bytes());
    frame.extend_from_slice(payload);
    stream.write_all(&frame)
}

pub(crate) struct Frame {
    pub(crate) kind: u8,
    pub(crate) a: u64,
    pub(crate) b: u64,
    pub(crate) payload: Vec<u8>,
}

/// One frame, of at most `max` payload bytes.
pub(crate) fn read_frame(reader: &mut impl Read, max: usize) -> io::Result<Frame> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if !(HEADER..=HEADER + max).contains(&length) {
        return Err(io::Error::other("not a frame"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let word = |at: usize| {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&body[at..at + 8]);
        u64::from_le_bytes(bytes)
    };
    Ok(Frame {
        kind: body[0],
        a: word(1),
        b: word(9),
        payload: body[HEADER..].to_vec(),
    })
}

/// A refusal as the wire carries it, and back.
pub(crate) fn refusal_code(reason: Refusal) -> u64 {
    match reason {
        Refusal::NoToken => 1,
        Refusal::WrongToken => 2,
        Refusal::WrongOwner => 3,
        Refusal::NotPrivate => 4,
    }
}

pub(crate) fn refusal_of(code: u64) -> Refusal {
    match code {
        1 => Refusal::NoToken,
        3 => Refusal::WrongOwner,
        4 => Refusal::NotPrivate,
        _ => Refusal::WrongToken,
    }
}
