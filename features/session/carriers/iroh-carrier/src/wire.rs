//! The wire: each frame is its length (u32, little-endian), a kind byte, a
//! peer's number and the payload. A device's first frame is `HELLO`, the
//! hub's first answer `ACCEPT`.

use carrier::PeerId;
use iroh::endpoint::{RecvStream, SendStream};
use tokio::sync::mpsc;

/// The largest message, in bytes: the contract's smallest largest.
pub const MAX_MESSAGE: usize = carrier::SMALLEST_MAX_MESSAGE;

/// Everyone, where a peer's number goes.
pub const EVERYONE: PeerId = PeerId(u64::MAX);

/// A frame's fixed part after its length.
const HEADER: usize = 1 + 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Hello = 0,
    Accept = 1,
    /// Bytes: from the peer (from the hub), or for it (to the hub).
    Data = 2,
    Joined = 3,
    Left = 4,
}

pub struct Frame {
    pub kind: Kind,
    pub peer: PeerId,
    pub payload: Vec<u8>,
}

/// A frame as it's written.
pub fn frame(kind: Kind, peer: PeerId, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4 + HEADER + payload.len());
    bytes.extend(((HEADER + payload.len()) as u32).to_le_bytes());
    bytes.push(kind as u8);
    bytes.extend(peer.0.to_le_bytes());
    bytes.extend(payload);
    bytes
}

/// The next frame, of at most `most` payload bytes; none when the line has
/// ended or what came isn't one: either way it's over.
pub async fn next(stream: &mut RecvStream, most: usize) -> Option<Frame> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await.ok()?;
    let length = u32::from_le_bytes(length) as usize;
    if !(HEADER..=HEADER + most).contains(&length) {
        return None;
    }
    let mut head = [0; HEADER];
    stream.read_exact(&mut head).await.ok()?;
    // Read as it comes: a length alone makes nobody hold memory for it.
    let mut payload = Vec::new();
    let mut left = length - HEADER;
    while left > 0 {
        let chunk = stream.read_chunk(left).await.ok()??;
        left -= chunk.len();
        payload.extend_from_slice(&chunk);
    }
    let kind = match head[0] {
        0 => Kind::Hello,
        1 => Kind::Accept,
        2 => Kind::Data,
        3 => Kind::Joined,
        4 => Kind::Left,
        _ => return None,
    };
    let peer = PeerId(u64::from_le_bytes(head[1..].try_into().ok()?));
    Some(Frame { kind, peer, payload })
}

/// Write what's handed over, in order, until nobody can hand anything over
/// any more or the line ends.
pub async fn write_all(mut stream: SendStream, mut frames: mpsc::UnboundedReceiver<Vec<u8>>, waiting: Waiting) {
    while let Some(bytes) = frames.recv().await {
        waiting.took(bytes.len());
        if stream.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

/// Bytes handed over and not yet written.
#[derive(Clone, Default)]
pub struct Waiting(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Waiting {
    fn took(&self, bytes: usize) {
        self.0.fetch_sub(bytes, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The end a frame is handed over at.
#[derive(Clone)]
pub struct Out {
    frames: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Waiting,
}

impl Out {
    pub fn new() -> (Out, mpsc::UnboundedReceiver<Vec<u8>>, Waiting) {
        let (frames, taken) = mpsc::unbounded_channel();
        let waiting = Waiting::default();
        (
            Out {
                frames,
                waiting: waiting.clone(),
            },
            taken,
            waiting,
        )
    }

    /// Hand over `bytes`; false when the line has ended, or too much waits.
    pub fn send(&self, bytes: Vec<u8>) -> bool {
        let length = bytes.len();
        if self.waiting.0.fetch_add(length, std::sync::atomic::Ordering::Relaxed) > crate::MOST_WAITING {
            return false;
        }
        self.frames.send(bytes).is_ok()
    }
}
