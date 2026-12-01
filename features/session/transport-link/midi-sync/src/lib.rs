//! Keeping time over MIDI, both ways, as pure state machines fed with
//! stamped messages (microseconds on one clock: the MIDI ports' stamp, the
//! audio device's block starts). Nothing here reads a clock or a port, so
//! every rule is tested with given times.
//!
//! - [`ClockFollower`]: MIDI beat clock (`F8`, 24 a beat) with start,
//!   continue, stop and Song Position Pointer; the first tick after a
//!   start or continue is the downbeat. Its tempo is the line
//!   through the last beat of ticks; a gap of about two ticks is one tick
//!   dropped, not a slower tempo; it's [`Lock::Locked`] once a beat of
//!   ticks has come, [`Lock::Lost`] when none has for
//!   [`transport_link::LOST_AFTER_MS`].
//! - [`MtcFollower`]: MIDI Time Code through `timecode`'s decoder: where
//!   the outside clock is, how fast it runs against ours (drift), locked
//!   once two frames have come in a row.
//! - [`correction`]: what the transport does to follow (play, stop, a
//!   locate past a tolerance, a tempo).
//! - [`ClockLeader`], [`MtcLeader`]: what goes out for one block of the
//!   transport, each message on its frame of the block.

use timecode::timecode::{MtcDecoder, Timecode};
use transport::TransportAction;
use transport_link::{FrameRate, LOST_AFTER_MS, Lock};

/// MIDI clock ticks a beat.
pub const PPQN: u32 = 24;
/// Ticks the tempo is worked out over: one beat.
const WINDOW: usize = PPQN as usize;
/// A gap this many times the tick's length or more is ticks dropped.
const DROPPED_AFTER: f64 = 1.5;
/// Following, the playhead is moved when it's off by more than this, in
/// beats (one tick).
pub const LOCATE_BEYOND_BEATS: f64 = 1.0 / PPQN as f64;
/// Following, the tempo is set when it differs by more than this, bpm.
pub const TEMPO_BEYOND_BPM: f64 = 0.05;

const LOST_AFTER_US: u64 = (LOST_AFTER_MS * 1_000.0) as u64;

fn lock(heard_us: Option<u64>, now_us: u64, enough: bool) -> Lock {
    match heard_us {
        None => Lock::Seeking,
        Some(heard) if now_us.saturating_sub(heard) > LOST_AFTER_US => Lock::Lost,
        Some(_) if enough => Lock::Locked,
        Some(_) => Lock::Seeking,
    }
}

/// What a clock being followed says at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub lock: Lock,
    pub playing: bool,
    /// Where it is, in beats (MIDI clock) or seconds (MTC); `None` before
    /// it has said.
    pub position: Option<f64>,
    /// Its tempo (MIDI clock), or its speed against ours, 1 the same (MTC).
    pub rate: Option<f64>,
}

/// MIDI beat clock followed.
#[derive(Debug, Clone, Default)]
pub struct ClockFollower {
    /// Beats at the last start, continue or pointer.
    base: f64,
    /// Ticks counted since, dropped ones included.
    ticks: u64,
    playing: bool,
    heard_us: Option<u64>,
    /// A beat of ticks has come since it was last lost: it stays locked
    /// through a stop, a start and a locate.
    locked: bool,
    /// The next tick is the first after a start or continue: the downbeat
    /// itself, counted as no step.
    downbeat: bool,
    /// The last beat of ticks: (tick count, when).
    window: std::collections::VecDeque<(u64, u64)>,
}

impl ClockFollower {
    pub fn new() -> ClockFollower {
        ClockFollower::default()
    }

    /// The tick's length now, µs: the slope of the line through the window.
    fn tick_us(&self) -> Option<f64> {
        let n = self.window.len();
        if n < 2 {
            return None;
        }
        let (count, time) = self.window.iter().fold((0.0, 0.0), |(c, t), (k, at)| (c + *k as f64, t + *at as f64));
        let (mean_k, mean_t) = (count / n as f64, time / n as f64);
        let (mut num, mut den) = (0.0, 0.0);
        for (k, at) in &self.window {
            let dk = *k as f64 - mean_k;
            num += dk * (*at as f64 - mean_t);
            den += dk * dk;
        }
        (den > 0.0).then(|| num / den).filter(|tick| *tick > 0.0)
    }

    /// One message, stamped `at_us`. Anything not clock or transport is
    /// ignored.
    pub fn message(&mut self, at_us: u64, bytes: &[u8]) {
        if self.heard_us.is_some_and(|heard| at_us.saturating_sub(heard) > LOST_AFTER_US) {
            // Heard again after going quiet: locked again once it's steady.
            self.locked = false;
            self.window.clear();
        }
        match bytes {
            [0xf2, lsb, msb, ..] => {
                let sixteenths = u16::from(*lsb & 0x7f) | (u16::from(*msb & 0x7f) << 7);
                self.base = f64::from(sixteenths) / 4.0;
                self.ticks = 0;
                self.heard_us = Some(at_us);
            }
            [0xfa, ..] => {
                self.base = 0.0;
                self.ticks = 0;
                self.playing = true;
                self.downbeat = true;
                self.heard_us = Some(at_us);
            }
            [0xfb, ..] => {
                self.playing = true;
                self.downbeat = true;
                self.heard_us = Some(at_us);
            }
            [0xfc, ..] => {
                self.base = self.counted();
                self.ticks = 0;
                self.playing = false;
                self.heard_us = Some(at_us);
            }
            [0xf8, ..] => {
                self.heard_us = Some(at_us);
                if !self.playing {
                    return;
                }
                // A gap of about two ticks or more is ticks that didn't
                // arrive: counted, so the position and tempo hold.
                let steps = match (self.window.back(), self.tick_us()) {
                    _ if self.downbeat => 0,
                    (Some((_, last)), Some(tick)) => {
                        let gap = at_us.saturating_sub(*last) as f64 / tick;
                        if gap >= DROPPED_AFTER { gap.round().max(1.0) as u64 } else { 1 }
                    }
                    _ => 1,
                };
                self.downbeat = false;
                self.ticks += steps;
                let index = self.window.back().map_or(0, |(k, _)| k + steps);
                self.window.push_back((index, at_us));
                while self.window.len() > WINDOW {
                    self.window.pop_front();
                }
                self.locked |= self.window.len() >= WINDOW;
            }
            _ => {}
        }
        if matches!(bytes.first(), Some(0xfa | 0xfb | 0xfc | 0xf2)) {
            // A start, continue, stop or locate starts the count again.
            self.window.clear();
        }
    }

    fn counted(&self) -> f64 {
        self.base + self.ticks as f64 / f64::from(PPQN)
    }

    /// What it says at `now_us`: locked once a beat of ticks has come; the
    /// position carried on from the last tick at the tempo, never more
    /// than a tick ahead.
    pub fn heard(&self, now_us: u64) -> Heard {
        let tick = self.tick_us();
        let mut position = self.heard_us.map(|_| self.counted());
        if let (Some(at), Some(tick), Some(beats), true) = (self.window.back().map(|(_, at)| *at), tick, position.as_mut(), self.playing) {
            *beats += (now_us.saturating_sub(at) as f64 / tick).min(1.0) / f64::from(PPQN);
        }
        Heard {
            lock: lock(self.heard_us, now_us, self.locked),
            playing: self.playing,
            position,
            rate: tick.map(|tick| 60_000_000.0 / (tick * f64::from(PPQN))),
        }
    }
}

/// MIDI Time Code followed.
#[derive(Debug, Clone, Default)]
pub struct MtcFollower {
    decoder: MtcDecoder,
    /// The last frame: where it said, and when.
    last: Option<(f64, u64)>,
    /// Frames in a row, each one frame on from the one before.
    run: u32,
    speed: Option<f64>,
    heard_us: Option<u64>,
}

impl MtcFollower {
    pub fn new() -> MtcFollower {
        MtcFollower::default()
    }

    /// One message, stamped `at_us`.
    pub fn message(&mut self, at_us: u64, bytes: &[u8]) {
        if bytes.first() == Some(&0xf1) {
            self.heard_us = Some(at_us);
        }
        let Some(frame) = self.decoder.feed(bytes) else { return };
        self.heard_us = Some(at_us);
        let seconds = frame.to_seconds();
        match self.last {
            Some((before, then)) if at_us > then && seconds > before && seconds - before < 1.0 => {
                let speed = (seconds - before) / ((at_us - then) as f64 / 1e6);
                self.speed = Some(self.speed.map_or(speed, |was| was * 0.75 + speed * 0.25));
                self.run += 1;
            }
            _ => {
                self.run = 0;
                self.speed = None;
            }
        }
        self.last = Some((seconds, at_us));
    }

    /// What it says at `now_us`: where it is (carried on from the last
    /// frame while it runs), its speed against ours.
    pub fn heard(&self, now_us: u64) -> Heard {
        let lock = lock(self.heard_us, now_us, self.run >= 1);
        let playing = lock == Lock::Locked;
        Heard {
            lock,
            playing,
            position: self.last.map(|(seconds, at)| if playing { seconds + now_us.saturating_sub(at) as f64 / 1e6 * self.speed.unwrap_or(1.0) } else { seconds }),
            rate: self.speed,
        }
    }
}

/// Our transport as following compares it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ours {
    pub playing: bool,
    /// Where it is, in the same unit as the clock followed (beats or seconds).
    pub position: f64,
    pub bpm: f64,
}

/// What the transport does to follow `outside` (MIDI clock: positions in
/// beats, a rate a tempo). Lost or seeking, nothing: the transport holds.
/// A start or stop is followed; a playhead off by more than `tolerance`
/// is moved (`to_seconds` turns the outside position into the song's
/// seconds); a tempo off by more than [`TEMPO_BEYOND_BPM`] is set.
pub fn correction(outside: &Heard, ours: Ours, tolerance: f64, to_seconds: impl Fn(f64) -> f64, tempo: bool) -> Vec<TransportAction> {
    let mut actions = Vec::new();
    if outside.lock != Lock::Locked {
        return actions;
    }
    if let Some(position) = outside.position
        && (position - ours.position).abs() > tolerance
    {
        actions.push(TransportAction::Seek { seconds: to_seconds(position) });
    }
    if tempo && let Some(bpm) = outside.rate.filter(|bpm| (bpm - ours.bpm).abs() > TEMPO_BEYOND_BPM) {
        actions.push(TransportAction::SetTempo { bpm: bpm.clamp(transport::MIN_BPM, transport::MAX_BPM) });
    }
    match (outside.playing, ours.playing) {
        (true, false) => actions.push(TransportAction::Play),
        (false, true) => actions.push(TransportAction::Stop),
        _ => {}
    }
    actions
}

/// One block of our transport, as leading reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    pub playing: bool,
    /// Where the block starts, in beats and in seconds.
    pub beats: f64,
    pub seconds: f64,
    pub bpm: f64,
    pub frames: u32,
    pub rate: u32,
}

impl Run {
    /// Beats in the block.
    fn beats_long(&self) -> f64 {
        f64::from(self.frames) / f64::from(self.rate) * self.bpm / 60.0
    }

    fn offset_of_beats(&self, beats: f64) -> u32 {
        (((beats - self.beats) * 60.0 / self.bpm * f64::from(self.rate)).round() as u32).min(self.frames.saturating_sub(1))
    }
}

/// MIDI beat clock led: what goes out for each block.
#[derive(Debug, Clone, Default)]
pub struct ClockLeader {
    playing: bool,
    /// Where the last block ended, in beats: a block that starts elsewhere
    /// is a locate.
    until: Option<f64>,
}

/// A position as a Song Position Pointer, in sixteenths.
fn pointer(beats: f64) -> [u8; 3] {
    let sixteenths = (beats.max(0.0) * 4.0).floor().min(16_383.0) as u16;
    [0xf2, (sixteenths & 0x7f) as u8, (sixteenths >> 7) as u8]
}

impl ClockLeader {
    pub fn new() -> ClockLeader {
        ClockLeader::default()
    }

    /// The messages for one block, each with its frame of the block: a
    /// start (from the top) or a pointer and continue as play starts, a
    /// stop, a stop, pointer and continue on a locate while playing, and a
    /// tick on every 24th of a beat while playing.
    pub fn block(&mut self, run: &Run, mut out: impl FnMut(u32, [u8; 3])) {
        let jumped = self.until.is_some_and(|until| (until - run.beats).abs() > 1e-6);
        match (self.playing, run.playing) {
            (false, true) if run.beats.abs() < 1e-9 => out(0, [0xfa, 0, 0]),
            (false, true) => {
                out(0, pointer(run.beats));
                out(0, [0xfb, 0, 0]);
            }
            (true, false) => out(0, [0xfc, 0, 0]),
            (true, true) if jumped => {
                out(0, [0xfc, 0, 0]);
                out(0, pointer(run.beats));
                out(0, [0xfb, 0, 0]);
            }
            _ => {}
        }
        self.playing = run.playing;
        if !run.playing {
            self.until = None;
            return;
        }
        let end = run.beats + run.beats_long();
        let tick = 1.0 / f64::from(PPQN);
        let mut k = (run.beats / tick - 1e-9).ceil();
        while k * tick < end - 1e-9 {
            out(run.offset_of_beats(k * tick), [0xf8, 0, 0]);
            k += 1.0;
        }
        self.until = Some(end);
    }
}

/// The timecode of `seconds` at `rate` (non-drop arithmetic at its nominal
/// frame count; a drop-frame clock is spelled as 30 fps would be).
pub fn timecode_at(seconds: f64, rate: FrameRate) -> Timecode {
    let fps = rate.frames_per_second();
    let frames = (seconds.max(0.0) * rate.fps()).floor() as u64;
    let per_hour = u64::from(fps) * 3600;
    let within = frames % (per_hour * 24);
    Timecode::new(
        (within / per_hour) as u8,
        (within / (u64::from(fps) * 60) % 60) as u8,
        (within / u64::from(fps) % 60) as u8,
        (within % u64::from(fps)) as u8,
        rate,
    )
}

/// Quarter frame `piece` (0 to 7) of `frame`.
fn quarter_frame(frame: Timecode, piece: u8) -> [u8; 3] {
    let rate = frame.rate.code();
    let nibble = match piece {
        0 => frame.frames & 0x0f,
        1 => frame.frames >> 4,
        2 => frame.seconds & 0x0f,
        3 => frame.seconds >> 4,
        4 => frame.minutes & 0x0f,
        5 => frame.minutes >> 4,
        6 => frame.hours & 0x0f,
        _ => (frame.hours >> 4) | (rate << 1),
    };
    [0xf1, (piece << 4) | (nibble & 0x0f), 0]
}

/// MIDI Time Code led: a quarter frame every quarter of a frame while
/// playing, eight spelling a frame over two; a locate sends nothing but
/// starts the pieces again from the new frame (a full-frame message is
/// sysex, which the ports don't carry from the audio thread).
#[derive(Debug, Clone, Default)]
pub struct MtcLeader {
    playing: bool,
}

impl MtcLeader {
    pub fn new() -> MtcLeader {
        MtcLeader::default()
    }

    /// The quarter frames for one block (positions in seconds, `offset`
    /// the outside clock's seconds less the song's), each on its frame.
    pub fn block(&mut self, run: &Run, rate: FrameRate, offset: f64, mut out: impl FnMut(u32, [u8; 3])) {
        self.playing = run.playing;
        if !run.playing {
            return;
        }
        let quarter = 1.0 / (rate.fps() * 4.0);
        let start = run.seconds - offset;
        let end = start + f64::from(run.frames) / f64::from(run.rate);
        let mut q = (start / quarter - 1e-9).ceil();
        while q * quarter < end - 1e-9 {
            let index = q as u64;
            let piece = (index % 8) as u8;
            // The frame the eight pieces spell is the one piece 0 started.
            let frame = timecode_at((index - u64::from(piece)) as f64 * quarter, rate);
            let at = q * quarter - start;
            out((at * f64::from(run.rate)).round().min(f64::from(run.frames - 1)) as u32, quarter_frame(frame, piece));
            q += 1.0;
        }
    }
}

#[cfg(test)]
mod tests;
