//! An outside player's transport as Open Sound Control: what Ableton
//! Live's "Studio Follow" device sends from the master track, at 100 Hz
//! and on every change, to a UDP port (`transport_link::Source::Osc`).
//!
//! One message, [`ADDRESS`], its arguments (any of OSC's number types):
//!
//! 1. the sender's clock when it read the transport, ms modulo
//!    [`STAMP_WRAP_MS`] (a 32-bit float keeps it to a few µs),
//! 2. the song time in beats (Live's `current_song_time`: never wrapped),
//! 3. playing, 1 or 0,
//! 4. the tempo, bpm,
//! 5. and 6. the time signature, numerator and denominator.
//!
//! [`OscFollower`] maps the sender's clock onto ours by the smallest
//! arrival-minus-stamp of the last [`OFFSET_WINDOW_US`] (the packet that
//! waited least on the way), so network jitter drops out, and carries the
//! position on from the last message at its tempo. Lock as the MIDI
//! followers: quiet for [`crate::RIDE_AFTER_US`] is riding, for
//! [`transport_link::LOST_AFTER_MS`] lost (stopped where it was).

use std::collections::VecDeque;

use transport_link::Lock;

use crate::{Heard, RIDE_AFTER_US, lock};

/// The address the transport is sent to.
pub const ADDRESS: &str = "/studio/follow";
/// The sender's stamp wraps here, ms.
pub const STAMP_WRAP_MS: f64 = 65_536.0;
/// The clock offset is the smallest delay over this long, µs.
pub const OFFSET_WINDOW_US: u64 = 2_000_000;
/// A message whose delay is this far from the offset is a sender started
/// again (its clock reset): the offset is worked out afresh, µs.
const RESTARTED_US: f64 = 1_000_000.0;

/// What one message says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transport {
    pub stamp_ms: f64,
    pub beats: f64,
    pub playing: bool,
    pub bpm: f64,
    pub signature: (u32, u32),
}

/// An OSC number argument.
fn number(tag: u8, bytes: &[u8]) -> Option<(f64, usize)> {
    let four = |b: &[u8]| b.get(..4).map(|b| [b[0], b[1], b[2], b[3]]);
    let eight = |b: &[u8]| b.get(..8).map(|b| [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    match tag {
        b'i' => four(bytes).map(|b| (f64::from(i32::from_be_bytes(b)), 4)),
        b'f' => four(bytes).map(|b| (f64::from(f32::from_be_bytes(b)), 4)),
        b'd' => eight(bytes).map(|b| (f64::from_be_bytes(b), 8)),
        b'h' => eight(bytes).map(|b| (i64::from_be_bytes(b) as f64, 8)),
        b'T' => Some((1.0, 0)),
        b'F' => Some((0.0, 0)),
        _ => None,
    }
}

/// An OSC string at the start of `bytes`, and how far past its padding.
fn string(bytes: &[u8]) -> Option<(&str, usize)> {
    let end = bytes.iter().position(|b| *b == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    Some((text, (end + 4) & !3))
}

/// One OSC message: its address and its number arguments.
fn message(bytes: &[u8]) -> Option<(&str, Vec<f64>)> {
    let (address, mut at) = string(bytes)?;
    let (tags, skip) = string(bytes.get(at..)?)?;
    at += skip;
    let mut args = Vec::new();
    for tag in tags.strip_prefix(',')?.bytes() {
        let (value, used) = number(tag, bytes.get(at..)?)?;
        args.push(value);
        at += used;
    }
    Some((address, args))
}

/// Every message of a packet, bundles opened.
fn messages<'a>(bytes: &'a [u8], out: &mut Vec<(&'a str, Vec<f64>)>) {
    if let Some(mut rest) = bytes.strip_prefix(b"#bundle\0").and_then(|b| b.get(8..)) {
        while let Some(size) = rest.get(..4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize) {
            let Some(element) = rest.get(4..4 + size) else { return };
            messages(element, out);
            rest = &rest[4 + size..];
        }
    } else if let Some(message) = message(bytes) {
        out.push(message);
    }
}

/// The transport messages of one UDP packet, in order.
pub fn parse(packet: &[u8]) -> Vec<Transport> {
    let mut found = Vec::new();
    messages(packet, &mut found);
    found
        .into_iter()
        .filter(|(address, _)| *address == ADDRESS)
        .filter_map(|(_, args)| match args[..] {
            [stamp_ms, beats, playing, bpm, ref signature @ ..] if stamp_ms.is_finite() && beats.is_finite() && bpm > 0.0 => {
                Some(Transport {
                    stamp_ms,
                    beats,
                    playing: playing != 0.0,
                    bpm,
                    signature: match signature {
                        [num, den, ..] if *num >= 1.0 && *den >= 1.0 => (*num as u32, *den as u32),
                        _ => (4, 4),
                    },
                })
            }
            _ => None,
        })
        .collect()
}

/// One transport message as OSC bytes (all floats but the flags): what the
/// device sends, for rehearsals and tests.
pub fn encode(transport: &Transport) -> Vec<u8> {
    let mut out = Vec::new();
    let pad = |out: &mut Vec<u8>, text: &str| {
        out.extend_from_slice(text.as_bytes());
        out.extend(std::iter::repeat_n(0, 4 - text.len() % 4));
    };
    pad(&mut out, ADDRESS);
    pad(&mut out, ",ffifii");
    out.extend_from_slice(&(transport.stamp_ms as f32).to_be_bytes());
    out.extend_from_slice(&(transport.beats as f32).to_be_bytes());
    out.extend_from_slice(&i32::from(transport.playing).to_be_bytes());
    out.extend_from_slice(&(transport.bpm as f32).to_be_bytes());
    out.extend_from_slice(&(transport.signature.0 as i32).to_be_bytes());
    out.extend_from_slice(&(transport.signature.1 as i32).to_be_bytes());
    out
}

/// The address commands are sent to, the other way: Studio as the
/// outside player's remote.
pub const COMMAND_ADDRESS: &str = "/studio/command";

/// What Studio asks the outside player to do (`/studio/command <verb>
/// [beats]`): play from where it is, stop, go to a place, or go there and
/// play from it (one step, so it starts exactly there).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Play,
    Stop,
    Seek { beats: f64 },
    PlayAt { beats: f64 },
}

impl Command {
    /// Its verb, as sent.
    pub fn verb(self) -> &'static str {
        match self {
            Command::Play => "play",
            Command::Stop => "stop",
            Command::Seek { .. } => "seek",
            Command::PlayAt { .. } => "play_at",
        }
    }
}

fn padded(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.extend(std::iter::repeat_n(0, 4 - text.len() % 4));
}

/// A command as OSC bytes: the verb a string, the beats a 32-bit float
/// (exact for any beat a person picks: a bar, a beat, a sixteenth).
pub fn encode_command(command: Command) -> Vec<u8> {
    let mut out = Vec::new();
    padded(&mut out, COMMAND_ADDRESS);
    let beats = match command {
        Command::Seek { beats } | Command::PlayAt { beats } => Some(beats),
        Command::Play | Command::Stop => None,
    };
    padded(&mut out, if beats.is_some() { ",sf" } else { ",s" });
    padded(&mut out, command.verb());
    if let Some(beats) = beats {
        out.extend_from_slice(&(beats as f32).to_be_bytes());
    }
    out
}

/// A command packet read back (what the device, or a test playing it,
/// hears). `None` for anything else.
pub fn parse_command(packet: &[u8]) -> Option<Command> {
    let (address, mut at) = string(packet)?;
    if address != COMMAND_ADDRESS {
        return None;
    }
    let (tags, skip) = string(packet.get(at..)?)?;
    at += skip;
    let (verb, skip) = string(packet.get(at..)?)?;
    at += skip;
    let beats = match tags {
        ",s" => None,
        ",sf" | ",sd" | ",si" => Some(number(tags.as_bytes()[2], packet.get(at..)?)?.0),
        _ => return None,
    };
    match (verb, beats) {
        ("play", None) => Some(Command::Play),
        ("stop", None) => Some(Command::Stop),
        ("seek", Some(beats)) => Some(Command::Seek { beats }),
        ("play_at", Some(beats)) => Some(Command::PlayAt { beats }),
        _ => None,
    }
}

/// An OSC transport followed.
#[derive(Debug, Clone, Default)]
pub struct OscFollower {
    /// The last message, its stamp unwrapped to µs.
    last: Option<(Transport, f64)>,
    /// The wraps of the stamp counted so far.
    wraps: f64,
    /// Recent (arrival, arrival minus stamp), µs.
    delays: VecDeque<(u64, f64)>,
    heard_us: Option<u64>,
}

impl OscFollower {
    pub fn new() -> OscFollower {
        OscFollower::default()
    }

    /// One UDP packet, arrived at `at_us` (our clock).
    pub fn packet(&mut self, at_us: u64, bytes: &[u8]) {
        for transport in parse(bytes) {
            self.message(at_us, transport);
        }
    }

    /// One transport message, arrived at `at_us`.
    pub fn message(&mut self, at_us: u64, transport: Transport) {
        if let Some((before, _)) = self.last
            && transport.stamp_ms < before.stamp_ms - STAMP_WRAP_MS / 2.0
        {
            self.wraps += 1.0;
        }
        let mut stamp_us = (transport.stamp_ms + self.wraps * STAMP_WRAP_MS) * 1_000.0;
        let mut delay = at_us as f64 - stamp_us;
        if self.offset_us().is_some_and(|offset| (delay - offset).abs() > RESTARTED_US) {
            // The sender's clock started again: its stamps from here.
            self.delays.clear();
            self.wraps = 0.0;
            stamp_us = transport.stamp_ms * 1_000.0;
            delay = at_us as f64 - stamp_us;
        }
        self.delays.push_back((at_us, delay));
        while self
            .delays
            .front()
            .is_some_and(|(at, _)| at_us.saturating_sub(*at) > OFFSET_WINDOW_US)
        {
            self.delays.pop_front();
        }
        self.last = Some((transport, stamp_us));
        self.heard_us = Some(at_us);
    }

    /// Our clock minus the sender's, µs: the least delay of the window.
    pub fn offset_us(&self) -> Option<f64> {
        self.delays.iter().map(|(_, delay)| *delay).reduce(f64::min)
    }

    /// The last message heard.
    pub fn transport(&self) -> Option<Transport> {
        self.last.map(|(transport, _)| transport)
    }

    /// What it says at `now_us`: where it is, carried on from the last
    /// message at its tempo while it plays (through a dropout too); lost
    /// or stopped, where it was last.
    pub fn heard(&self, now_us: u64) -> Heard {
        let lock = lock(self.heard_us, now_us, self.last.is_some(), RIDE_AFTER_US);
        let playing = self.last.is_some_and(|(transport, _)| transport.playing) && matches!(lock, Lock::Locked | Lock::Riding);
        let position = self.last.map(|(transport, stamp_us)| match (playing, self.offset_us()) {
            (true, Some(offset)) => transport.beats + ((now_us as f64 - offset - stamp_us) / 1e6).max(0.0) * transport.bpm / 60.0,
            _ => transport.beats,
        });
        Heard {
            lock,
            playing,
            position,
            rate: self.last.map(|(transport, _)| transport.bpm),
            wrapped: false,
            note: None,
            quiet_us: self.heard_us.map(|heard| now_us.saturating_sub(heard)),
            late_us: self.delays.back().zip(self.offset_us()).map(|((_, delay), offset)| delay - offset),
        }
    }
}

#[cfg(test)]
mod tests;
