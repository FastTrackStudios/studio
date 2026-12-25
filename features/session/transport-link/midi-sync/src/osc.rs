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
//! position on at its tempo. The beats come as 32-bit floats, a step of
//! 0.48 ms past beat 8,192 at 122 bpm: while the tempo holds, the place is
//! the line at that tempo through the messages of the last
//! [`LINE_WINDOW_US`] (their mean distance from it), so the steps average
//! out. Lock as the MIDI
//! followers: quiet for [`crate::RIDE_AFTER_US`] is riding, for
//! [`transport_link::LOST_AFTER_MS`] lost (whoever follows it goes on by
//! itself: the player would have said it stopped).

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

/// The place is the line through the messages of this long, µs (of the
/// sender's clock).
pub const LINE_WINDOW_US: f64 = 500_000.0;
/// A message this far off the line, seconds, is the player moved (a
/// seek, a jump): the line starts again from it.
const OFF_THE_LINE_SECONDS: f64 = 0.002;

/// The line at one tempo through the messages since it last changed:
/// where each message is against it, in beats.
#[derive(Debug, Clone, Default)]
struct Line {
    /// The tempo, and the sender's time (µs) its beats are counted from.
    bpm: f64,
    from_us: f64,
    /// (stamp µs, beats less the line's), of the window.
    off: VecDeque<(f64, f64)>,
    sum: f64,
}

impl Line {
    fn new(bpm: f64, from_us: f64) -> Line {
        Line {
            bpm,
            from_us,
            ..Line::default()
        }
    }

    /// The line's beats at `stamp_us`, before its offset.
    fn along(&self, stamp_us: f64) -> f64 {
        (stamp_us - self.from_us) / 1e6 * self.bpm / 60.0
    }

    /// Where it is at `stamp_us`: the line, by the mean of the window.
    fn at(&self, stamp_us: f64) -> Option<f64> {
        (!self.off.is_empty()).then(|| self.along(stamp_us) + self.sum / self.off.len() as f64)
    }

    fn push(&mut self, stamp_us: f64, beats: f64) {
        let off = beats - self.along(stamp_us);
        self.off.push_back((stamp_us, off));
        self.sum += off;
        while self.off.front().is_some_and(|(at, _)| stamp_us - at > LINE_WINDOW_US) {
            let (_, gone) = self.off.pop_front().expect("one there");
            self.sum -= gone;
        }
    }
}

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

/// The address a Studio says hello to: where the outside player is to send
/// its transport from now on (`/studio/hello <host> <port>`), kept by it.
pub const HELLO_ADDRESS: &str = "/studio/hello";
/// The address a Studio asks who's there to, by broadcast (no arguments).
pub const PING_ADDRESS: &str = "/studio/ping";
/// The answer to a ping: `/studio/pong <computer name> <player version>
/// <sends to host> <sends to port>` (`""` and 0 for nowhere yet).
pub const PONG_ADDRESS: &str = "/studio/pong";

/// A hello: send the transport to `host`, UDP `port`.
pub fn encode_hello(host: &str, port: u16) -> Vec<u8> {
    let mut out = Vec::new();
    padded(&mut out, HELLO_ADDRESS);
    padded(&mut out, ",si");
    padded(&mut out, host);
    out.extend_from_slice(&i32::from(port).to_be_bytes());
    out
}

/// A ping.
pub fn encode_ping() -> Vec<u8> {
    let mut out = Vec::new();
    padded(&mut out, PING_ADDRESS);
    padded(&mut out, ",");
    out
}

/// What a player says to a ping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pong {
    /// Its computer's name.
    pub name: String,
    /// The player and its version ("Live 12.1.5").
    pub version: String,
    /// Where it sends its transport now, if anywhere.
    pub sends_to: Option<(String, u16)>,
    /// The command port it holds (one of `transport_link::COMMAND_PORTS`);
    /// none from a Studio Link that doesn't say.
    pub commands: Option<u16>,
    /// Why it sends no transport though told where ("Studio Follow is on
    /// Main": the device on Live's Main track is the source instead).
    pub quiet: Option<String>,
}

/// An answer to a ping as OSC bytes (what Studio Link sends; for tests).
pub fn encode_pong(pong: &Pong) -> Vec<u8> {
    let mut out = Vec::new();
    padded(&mut out, PONG_ADDRESS);
    let tags = match (pong.commands, &pong.quiet) {
        (_, Some(_)) => ",sssiis",
        (Some(_), None) => ",sssii",
        (None, None) => ",sssi",
    };
    padded(&mut out, tags);
    padded(&mut out, &pong.name);
    padded(&mut out, &pong.version);
    let (host, port) = pong.sends_to.as_ref().map_or(("", 0), |(host, port)| (host.as_str(), *port));
    padded(&mut out, host);
    out.extend_from_slice(&i32::from(port).to_be_bytes());
    if pong.commands.is_some() || pong.quiet.is_some() {
        out.extend_from_slice(&i32::from(pong.commands.unwrap_or(0)).to_be_bytes());
    }
    if let Some(quiet) = &pong.quiet {
        padded(&mut out, quiet);
    }
    out
}

/// One argument of a message read for its strings.
enum Arg<'a> {
    Text(&'a str),
    Number(f64),
}

/// The arguments of a message to `address`, strings and numbers.
fn arguments<'a>(packet: &'a [u8], address: &str) -> Option<Vec<Arg<'a>>> {
    let (said, mut at) = string(packet)?;
    if said != address {
        return None;
    }
    let (tags, skip) = string(packet.get(at..)?)?;
    at += skip;
    let mut args = Vec::new();
    for tag in tags.strip_prefix(',')?.bytes() {
        let rest = packet.get(at..)?;
        if tag == b's' {
            let (text, used) = string(rest)?;
            args.push(Arg::Text(text));
            at += used;
        } else {
            let (value, used) = number(tag, rest)?;
            args.push(Arg::Number(value));
            at += used;
        }
    }
    Some(args)
}

/// A port, if `value` is one.
fn port(value: f64) -> Option<u16> {
    (value.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(&value)).then_some(value as u16)
}

/// A hello read back (what Studio Link, or a test playing Live, hears):
/// the host and port. `None` for anything else.
pub fn parse_hello(packet: &[u8]) -> Option<(String, u16)> {
    match arguments(packet, HELLO_ADDRESS)?.as_slice() {
        [Arg::Text(host), Arg::Number(to)] if !host.trim().is_empty() => Some((host.trim().to_string(), port(*to).filter(|to| *to > 0)?)),
        _ => None,
    }
}

/// Whether a packet is a ping.
pub fn is_ping(packet: &[u8]) -> bool {
    arguments(packet, PING_ADDRESS).is_some()
}

/// An answer to a ping read. `None` for anything else.
pub fn parse_pong(packet: &[u8]) -> Option<Pong> {
    match arguments(packet, PONG_ADDRESS)?.as_slice() {
        [Arg::Text(name), Arg::Text(version), Arg::Text(host), Arg::Number(to), rest @ ..] if rest.len() <= 2 => Some(Pong {
            name: name.to_string(),
            version: version.to_string(),
            sends_to: (!host.is_empty()).then(|| port(*to).map(|to| (host.to_string(), to))).flatten(),
            commands: match rest.first() {
                Some(Arg::Number(on)) => port(*on),
                _ => None,
            },
            quiet: match rest {
                [Arg::Number(_), Arg::Text(why)] if !why.is_empty() => Some((*why).to_string()),
                _ => None,
            },
        }),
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
    /// Playing at one tempo: the line its place is read from.
    line: Option<Line>,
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
        // The line goes on while it plays at one tempo and on it; else
        // it starts again from this message (stopped, none).
        let on = self.line.as_ref().is_some_and(|line| {
            line.bpm == transport.bpm
                && line
                    .at(stamp_us)
                    .is_some_and(|at| (transport.beats - at).abs() * 60.0 / transport.bpm <= OFF_THE_LINE_SECONDS)
        });
        if !transport.playing {
            self.line = None;
        } else if !on {
            self.line = Some(Line::new(transport.bpm, stamp_us));
        }
        if let Some(line) = &mut self.line {
            line.push(stamp_us, transport.beats);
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
            (true, Some(offset)) => {
                let stamp_now = (now_us as f64 - offset).max(stamp_us);
                self.line
                    .as_ref()
                    .and_then(|line| line.at(stamp_now))
                    .unwrap_or(transport.beats + (stamp_now - stamp_us) / 1e6 * transport.bpm / 60.0)
            }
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
