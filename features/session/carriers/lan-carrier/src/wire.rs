//! The wire. Each frame is its length (u32, little-endian), a kind byte,
//! two u64s and the payload; once the door has let a peer in, a 16-byte
//! seal follows, keyed BLAKE3 over the frame and its number in that
//! direction, so a frame changed, made up, replayed or dropped on the way
//! ends the connection.
//!
//! **The door** (nothing of the pass crosses the wire):
//!
//! 1. peer → relay `HELLO`: its id, and 32 random bytes (`nc`).
//! 2. relay → peer `CHALLENGE`: 32 random bytes (`ns`) and the relay's
//!    proof, `H(key, "relay" nc ns)`. A peer that can't check it has the
//!    wrong pass, or the wrong relay, and goes.
//! 3. peer → relay `PROVE`: `H(key, "peer" nc ns id)`.
//! 4. relay → peer `ACCEPT` (sealed), or `REFUSE` with the reason, and closes.
//!
//! The session's key is `H(key, "session" nc ns)`: fresh for each
//! connection, so a frame of one never passes in another. Nothing is
//! encrypted: what a show sends is no secret, its integrity is.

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
pub(crate) const CHALLENGE: u8 = 6;
pub(crate) const PROVE: u8 = 7;
/// Nothing to say: the line is alive.
pub(crate) const PING: u8 = 8;
/// `to` meaning everyone.
pub(crate) const EVERYONE: u64 = u64::MAX;
/// A frame's fixed part after its length: kind, two u64s.
const HEADER: usize = 1 + 8 + 8;
/// A seal's bytes.
const SEAL: usize = 16;
/// The door's payloads: a nonce and a proof at most.
pub(crate) const DOOR: usize = 64;

/// Which way a frame goes, so one sent can't be played back the other way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    ToRelay,
    ToPeer,
}

/// One direction's sealing: the session's key and the next frame's number.
pub(crate) struct Seal {
    key: [u8; 32],
    way: Way,
    next: u64,
}

impl Seal {
    pub(crate) fn new(key: [u8; 32], way: Way) -> Seal {
        Seal { key, way, next: 0 }
    }

    fn tag(&self, body: &[u8]) -> [u8; SEAL] {
        let mut hasher = blake3::Hasher::new_keyed(&self.key);
        hasher.update(&[match self.way {
            Way::ToRelay => 0,
            Way::ToPeer => 1,
        }]);
        hasher.update(&self.next.to_le_bytes());
        hasher.update(body);
        let mut tag = [0; SEAL];
        tag.copy_from_slice(&hasher.finalize().as_bytes()[..SEAL]);
        tag
    }
}

/// The three keyed hashes of the door, and the session's key.
pub(crate) struct Door {
    key: [u8; 32],
    nc: [u8; 32],
    ns: [u8; 32],
}

impl Door {
    pub(crate) fn new(key: [u8; 32], nc: [u8; 32], ns: [u8; 32]) -> Door {
        Door { key, nc, ns }
    }

    fn hash(&self, label: &[u8], extra: &[u8]) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new_keyed(&self.key);
        hasher.update(label);
        hasher.update(&self.nc);
        hasher.update(&self.ns);
        hasher.update(extra);
        hasher.finalize()
    }

    pub(crate) fn relay_proof(&self) -> blake3::Hash {
        self.hash(b"relay", &[])
    }

    pub(crate) fn peer_proof(&self, peer: u64) -> blake3::Hash {
        self.hash(b"peer", &peer.to_le_bytes())
    }

    pub(crate) fn session(&self) -> [u8; 32] {
        *self.hash(b"session", &[]).as_bytes()
    }
}

/// `bytes` as a proof, compared in constant time (`blake3::Hash`'s `==`).
pub(crate) fn proves(bytes: &[u8], proof: &blake3::Hash) -> bool {
    <[u8; 32]>::try_from(bytes).is_ok_and(|bytes| blake3::Hash::from(bytes) == *proof)
}

/// 32 random bytes.
pub(crate) fn nonce() -> io::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|why| io::Error::other(why.to_string()))?;
    Ok(bytes)
}

fn body(kind: u8, a: u64, b: u64, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(HEADER + payload.len() + SEAL);
    body.push(kind);
    body.extend_from_slice(&a.to_le_bytes());
    body.extend_from_slice(&b.to_le_bytes());
    body.extend_from_slice(payload);
    body
}

/// A frame, sealed when `seal` is given (the door's are not).
pub(crate) fn write_frame(stream: &mut impl Write, seal: Option<&mut Seal>, kind: u8, a: u64, b: u64, payload: &[u8]) -> io::Result<()> {
    let mut body = body(kind, a, b, payload);
    if let Some(seal) = seal {
        let tag = seal.tag(&body);
        seal.next += 1;
        body.extend_from_slice(&tag);
    }
    let length = u32::try_from(body.len()).map_err(|_| io::Error::other("too large"))?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&body);
    stream.write_all(&frame)
}

pub(crate) struct Frame {
    pub(crate) kind: u8,
    pub(crate) a: u64,
    pub(crate) b: u64,
    pub(crate) payload: Vec<u8>,
}

/// One frame of at most `max` payload bytes, its seal checked when `seal`
/// is given. A seal that doesn't hold is an error: the connection ends.
pub(crate) fn read_frame(reader: &mut impl Read, seal: Option<&mut Seal>, max: usize) -> io::Result<Frame> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    let sealed = if seal.is_some() { SEAL } else { 0 };
    if !(HEADER + sealed..=HEADER + max + sealed).contains(&length) {
        return Err(io::Error::other("not a frame"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    if let Some(seal) = seal {
        let (frame, tag) = body.split_at(length - SEAL);
        let expected = seal.tag(frame);
        // Constant time: every byte compared.
        if expected.iter().zip(tag).fold(0_u8, |diff, (x, y)| diff | (x ^ y)) != 0 {
            return Err(io::Error::other("a frame's seal doesn't hold"));
        }
        seal.next += 1;
        body.truncate(length - SEAL);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed_pair() -> (Seal, Seal) {
        (Seal::new([7; 32], Way::ToPeer), Seal::new([7; 32], Way::ToPeer))
    }

    #[test]
    fn a_sealed_frame_reads_back() {
        let (mut out, mut back) = sealed_pair();
        let mut wire = Vec::new();
        write_frame(&mut wire, Some(&mut out), DATA, 1, 2, b"hello").expect("written");
        let frame = read_frame(&mut wire.as_slice(), Some(&mut back), 64).expect("read");
        assert_eq!(
            (frame.kind, frame.a, frame.b, frame.payload.as_slice()),
            (DATA, 1, 2, &b"hello"[..])
        );
    }

    #[test]
    fn a_changed_frame_or_one_played_again_breaks_the_seal() {
        let (mut out, mut back) = sealed_pair();
        let mut wire = Vec::new();
        write_frame(&mut wire, Some(&mut out), DATA, 1, 2, b"hello").expect("written");
        let mut changed = wire.clone();
        let last = changed.len() - 20;
        changed[last] ^= 1;
        assert!(
            read_frame(&mut changed.as_slice(), Some(&mut Seal::new([7; 32], Way::ToPeer)), 64).is_err(),
            "changed"
        );
        read_frame(&mut wire.as_slice(), Some(&mut back), 64).expect("the first time");
        assert!(read_frame(&mut wire.as_slice(), Some(&mut back), 64).is_err(), "played again");
        assert!(
            read_frame(&mut wire.as_slice(), Some(&mut Seal::new([7; 32], Way::ToRelay)), 64).is_err(),
            "the other way"
        );
    }

    #[test]
    fn no_bytes_make_the_reader_panic_or_take_more_than_it_may() {
        let mut plain = Vec::new();
        write_frame(&mut plain, None, HELLO, 1, 2, &[3; DOOR]).expect("written");
        let mut sealed = Vec::new();
        write_frame(&mut sealed, Some(&mut sealed_pair().0), DATA, 1, 2, &[3; DOOR]).expect("written");
        let good = [plain, sealed];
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
            if let Ok(frame) = read_frame(&mut bytes.as_slice(), None, DOOR) {
                assert!(frame.payload.len() <= DOOR);
            }
            _ = read_frame(&mut bytes.as_slice(), Some(&mut sealed_pair().1), DOOR);
        }
        // One that says it's huge is turned away before room is made for it.
        assert!(read_frame(&mut [0xff_u8; 64].as_slice(), None, MAX_MESSAGE).is_err());
    }

    #[test]
    fn the_door_proofs_need_the_key() {
        let (nc, ns) = ([1; 32], [2; 32]);
        let right = Door::new([9; 32], nc, ns);
        let wrong = Door::new([8; 32], nc, ns);
        assert!(proves(right.relay_proof().as_bytes(), &right.relay_proof()));
        assert!(!proves(wrong.relay_proof().as_bytes(), &right.relay_proof()));
        assert!(
            !proves(right.peer_proof(1).as_bytes(), &right.peer_proof(2)),
            "another peer's proof"
        );
        assert_ne!(right.session(), wrong.session());
    }
}
