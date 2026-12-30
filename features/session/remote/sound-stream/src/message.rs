//! What the two ends say to each other, each message after its length.

use crate::{Depth, Packet, StreamError, packet::take};

/// This version of all of it. Another is refused, never guessed at.
pub const VERSION: u8 = 2;

/// Said by the machine the sound comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Home {
    /// First: frames a second.
    Opened { rate: u32 },
    /// Some of the mix.
    Sound(Packet),
    /// To [`Listener::Asked`]: its number, and home's device clock then.
    Clock { number: u32, clock: u64 },
}

/// Said by whoever listens. This is all a listener can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    /// First, and whenever the listener chooses otherwise: how exactly, and
    /// (the first time) from where.
    Send { depth: Depth, from: From },
    /// What time is it on home's device clock?
    Asked { number: u32 },
    /// The frame of home's clock that's leaving the listener's speakers.
    Heard { clock: u64 },
    /// Only after home has agreed to receive reports.
    Report(Report),
}

/// Cumulative since the player opened. All lengths are source frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Report {
    pub breaks: u64,
    pub late: u64,
    pub repeated: u64,
    pub skipped: u64,
    pub held: u64,
    pub buffer: u64,
    pub sounding: bool,
}

/// Where in the mix a listener begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct From {
    /// This many milliseconds of what has just been made, at once: a buffer
    /// that's full when it starts.
    pub back_ms: u32,
    /// But nothing before this frame of home's clock: they have it already.
    pub since: u64,
}

impl Home {
    /// Written with its length before it, onto the end of `out`.
    pub fn write(&self, depth: Depth, out: &mut Vec<u8>) {
        framed(out, |out| match self {
            Home::Opened { rate } => {
                out.extend([0, VERSION]);
                out.extend(rate.to_le_bytes());
            }
            Home::Sound(packet) => {
                out.push(1);
                packet.write(depth, out);
            }
            Home::Clock { number, clock } => {
                out.push(2);
                out.extend(number.to_le_bytes());
                out.extend(clock.to_le_bytes());
            }
        });
    }

    /// The message `bytes` is, its length taken off.
    ///
    /// # Errors
    ///
    /// When it isn't one, or home speaks another version.
    pub fn read(bytes: &[u8]) -> Result<Home, StreamError> {
        let mut rest = bytes;
        let home = match take(&mut rest)? {
            [0] => {
                version(&mut rest)?;
                Home::Opened {
                    rate: u32::from_le_bytes(take(&mut rest)?),
                }
            }
            [1] => return Packet::read(rest).map(Home::Sound),
            [2] => Home::Clock {
                number: u32::from_le_bytes(take(&mut rest)?),
                clock: u64::from_le_bytes(take(&mut rest)?),
            },
            _ => return Err(StreamError::Garbled),
        };
        if rest.is_empty() { Ok(home) } else { Err(StreamError::Garbled) }
    }
}

impl Listener {
    /// The most bytes one is: home refuses a longer one unread.
    pub const MOST_BYTES: usize = 2 + 6 * 8;

    /// Written with its length before it, onto the end of `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        framed(out, |out| match self {
            Listener::Send { depth, from } => {
                out.extend([0, VERSION, u8::from(*depth == Depth::Float)]);
                out.extend(from.back_ms.to_le_bytes());
                out.extend(from.since.to_le_bytes());
            }
            Listener::Asked { number } => {
                out.push(1);
                out.extend(number.to_le_bytes());
            }
            Listener::Report(r) => {
                out.extend([3, u8::from(r.sounding)]);
                for n in [r.breaks, r.late, r.repeated, r.skipped, r.held, r.buffer] {
                    out.extend(n.to_le_bytes());
                }
            }
            Listener::Heard { clock } => {
                out.push(2);
                out.extend(clock.to_le_bytes());
            }
        });
    }

    /// The message `bytes` is, its length taken off.
    ///
    /// # Errors
    ///
    /// When it isn't one, or the listener speaks another version.
    pub fn read(bytes: &[u8]) -> Result<Listener, StreamError> {
        let mut rest = bytes;
        let listener = match take(&mut rest)? {
            [0] => {
                version(&mut rest)?;
                let depth = match take(&mut rest)? {
                    [0] => Depth::Bits24,
                    [1] => Depth::Float,
                    _ => return Err(StreamError::Garbled),
                };
                let from = From {
                    back_ms: u32::from_le_bytes(take(&mut rest)?),
                    since: u64::from_le_bytes(take(&mut rest)?),
                };
                Listener::Send { depth, from }
            }
            [1] => Listener::Asked {
                number: u32::from_le_bytes(take(&mut rest)?),
            },
            [3] => Listener::Report(Report {
                sounding: match take(&mut rest)? {
                    [0] => false,
                    [1] => true,
                    _ => return Err(StreamError::Garbled),
                },
                breaks: u64::from_le_bytes(take(&mut rest)?),
                late: u64::from_le_bytes(take(&mut rest)?),
                repeated: u64::from_le_bytes(take(&mut rest)?),
                skipped: u64::from_le_bytes(take(&mut rest)?),
                held: u64::from_le_bytes(take(&mut rest)?),
                buffer: u64::from_le_bytes(take(&mut rest)?),
            }),
            [2] => Listener::Heard {
                clock: u64::from_le_bytes(take(&mut rest)?),
            },
            _ => return Err(StreamError::Garbled),
        };
        if rest.is_empty() { Ok(listener) } else { Err(StreamError::Garbled) }
    }
}

fn version(rest: &mut &[u8]) -> Result<(), StreamError> {
    match take(rest)? {
        [VERSION] => Ok(()),
        [theirs] => Err(StreamError::Version { theirs, ours: VERSION }),
    }
}

/// What `body` writes, after its length.
fn framed(out: &mut Vec<u8>, body: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend([0; 4]);
    body(out);
    let length = (out.len() - start - 4) as u32;
    out[start..start + 4].copy_from_slice(&length.to_le_bytes());
}
