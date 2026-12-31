//! Keeping time over MIDI, both ways, as pure state machines fed with
//! stamped messages (microseconds on one clock: the MIDI ports' stamp, the
//! audio device's block starts). Nothing here reads a clock or a port, so
//! every rule is tested with given times.
//!
//! - [`ClockFollower`]: MIDI beat clock (`F8`, 24 a beat) with start,
//!   continue, stop and Song Position Pointer; the first tick after a
//!   start or continue is the downbeat. Locked at once on a start or a
//!   continue (where it is is known exactly); its tempo is the line through
//!   the last beat of ticks; a tick late and the next bunched is jitter
//!   (each counts one), quiet long enough to ride is a dropout (the gap
//!   counted when the ticks come back). A position from a pointer is
//!   [`wrapped`](Heard::wrapped): a pointer reaches only
//!   [`transport_link::POINTER_BEATS`].
//! - [`MtcFollower`]: MIDI Time Code through `timecode`'s decoder: where
//!   the outside clock is, how fast it runs against ours (drift), locked
//!   once two frames have come in a row. A full-frame message is a locate
//!   while stopped: parked there until quarter frames come again.
//! - Both: quiet for [`RIDE_AFTER_US`] is [`Lock::Riding`] (carried on at
//!   its speed: a dropout is ridden); quiet for
//!   [`transport_link::LOST_AFTER_MS`] is [`Lock::Lost`], which is stopped
//!   where it was last heard. A stop and a lost cable look the same.
//! - [`SongNote`]: the song note held (one long note per song on a track
//!   of its own): the song's identity, whatever the position says.
//! - [`follow`]: what the transport does to follow (play, stop, a locate
//!   past a tolerance); it never sets the tempo, which is the song's.
//! - [`osc`]: an outside player's own transport as Open Sound Control
//!   (song time in beats, never wrapped; each message stamped).
//! - [`rehearsal`]: what an outside player sends, generated from the
//!   follow table (for a rehearsal without it, and tests).
//! - [`ClockLeader`], [`MtcLeader`]: what goes out for one block of the
//!   transport, each message on its frame of the block.

use timecode::timecode::{MtcDecoder, Timecode};
use transport::TransportAction;
use transport_link::{FrameRate, LOST_AFTER_MS, Lock};
use transport_sync::{DriftController, Pull};

/// MIDI clock ticks a beat.
pub const PPQN: u32 = 24;
/// Ticks the tempo is worked out over: one beat.
const WINDOW: usize = PPQN as usize;
/// Following, the playhead is moved when it's off by more than this, in
/// beats (one tick).
pub const LOCATE_BEYOND_BEATS: f64 = 1.0 / PPQN as f64;
/// Quiet this long while playing is riding a dropout, in µs: about two
/// frames of timecode, or a few ticks of clock.
pub const RIDE_AFTER_US: u64 = 50_000;

const LOST_AFTER_US: u64 = (LOST_AFTER_MS * 1_000.0) as u64;

fn lock(heard_us: Option<u64>, now_us: u64, enough: bool, ride_after_us: u64) -> Lock {
    match heard_us {
        None => Lock::Seeking,
        Some(heard) if now_us.saturating_sub(heard) > LOST_AFTER_US => Lock::Lost,
        Some(_) if !enough => Lock::Seeking,
        Some(heard) if now_us.saturating_sub(heard) > ride_after_us => Lock::Riding,
        Some(_) => Lock::Locked,
    }
}

/// What a clock being followed says at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub lock: Lock,
    /// Playing: locked or riding, and not stopped or lost.
    pub playing: bool,
    /// Where it is, in beats (MIDI clock) or seconds (MTC); `None` before
    /// it has said. Lost or stopped, where it was last heard.
    pub position: Option<f64>,
    /// Its tempo (MIDI clock), or its speed against ours, 1 the same (MTC).
    pub rate: Option<f64>,
    /// The position came from a Song Position Pointer, so is known only
    /// modulo [`transport_link::POINTER_BEATS`].
    pub wrapped: bool,
    /// The song note held.
    pub note: Option<u8>,
    /// How long since it was last heard, µs; `None` before it has been.
    pub quiet_us: Option<u64>,
    /// How much later than the quickest of late the last message came, µs:
    /// the link's lateness now (OSC, whose messages are stamped).
    pub late_us: Option<f64>,
}

/// The song note held: one long note per song, on any channel. A note-on
/// is that song; its note-off (or a note-on of velocity 0, or all notes
/// off) ends it; another note-on is the next song. Stopped, a note-off is
/// the stop silencing it, not the song's end: the song stays (a start's
/// chased note says it again).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SongNote {
    held: Option<u8>,
}

impl SongNote {
    pub fn message(&mut self, bytes: &[u8], playing: bool) {
        match bytes {
            [status, note, velocity, ..] if status & 0xf0 == 0x90 && *velocity > 0 => self.held = Some(*note),
            _ if !playing => {}
            [status, note, ..] if status & 0xf0 == 0x80 || status & 0xf0 == 0x90 => {
                if self.held == Some(*note) {
                    self.held = None;
                }
            }
            // All notes off, all sound off.
            [status, 120 | 123, ..] if status & 0xf0 == 0xb0 => self.held = None,
            _ => {}
        }
    }

    pub fn held(&self) -> Option<u8> {
        self.held
    }
}

/// How long clock is quiet before it's ridden: [`RIDE_AFTER_US`], or
/// three ticks at a slow tempo.
fn ride_after(tick_us: Option<f64>) -> u64 {
    tick_us.map_or(RIDE_AFTER_US, |tick| RIDE_AFTER_US.max((3.0 * tick) as u64))
}

/// MIDI beat clock followed.
#[derive(Debug, Clone, Default)]
pub struct ClockFollower {
    /// Beats at the last start, continue or pointer.
    base: f64,
    /// That came from a pointer.
    wrapped: bool,
    /// Ticks counted since, dropped ones included.
    ticks: u64,
    playing: bool,
    heard_us: Option<u64>,
    /// When it was last heard to start, continue, stop, locate or tick.
    locked: bool,
    /// The next tick is the first after a start or continue: the downbeat
    /// itself, counted as no step.
    downbeat: bool,
    /// The last beat of ticks: (tick count, when).
    window: std::collections::VecDeque<(u64, u64)>,
    notes: SongNote,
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
        let (count, time) = self
            .window
            .iter()
            .fold((0.0, 0.0), |(c, t), (k, at)| (c + *k as f64, t + *at as f64));
        let (mean_k, mean_t) = (count / n as f64, time / n as f64);
        let (mut num, mut den) = (0.0, 0.0);
        for (k, at) in &self.window {
            let dk = *k as f64 - mean_k;
            num += dk * (*at as f64 - mean_t);
            den += dk * dk;
        }
        (den > 0.0).then(|| num / den).filter(|tick| *tick > 0.0)
    }

    /// One message, stamped `at_us`. Anything not clock, transport or a
    /// note is ignored.
    pub fn message(&mut self, at_us: u64, bytes: &[u8]) {
        self.notes.message(bytes, self.playing);
        let clock = matches!(bytes.first(), Some(0xf2 | 0xf8 | 0xfa..=0xfc));
        if clock && self.heard_us.is_some_and(|heard| at_us.saturating_sub(heard) > LOST_AFTER_US) {
            // Heard again after going quiet: locked again by a start,
            // continue or pointer, or once it's steady. The one sending went
            // on counting meanwhile: the gap is counted at the tempo it had.
            if let (true, [0xf8, ..], Some((_, last)), Some(tick)) = (self.playing, bytes, self.window.back(), self.tick_us()) {
                let missed = (at_us.saturating_sub(*last) as f64 / tick).round() as u64;
                self.ticks += missed.saturating_sub(1);
            }
            self.locked = false;
            self.window.clear();
        }
        match bytes {
            [0xf2, lsb, msb, ..] => {
                let sixteenths = u16::from(*lsb & 0x7f) | (u16::from(*msb & 0x7f) << 7);
                self.base = f64::from(sixteenths) / 4.0;
                self.wrapped = true;
                self.ticks = 0;
                self.heard_us = Some(at_us);
            }
            [0xfa, ..] => {
                self.base = 0.0;
                self.wrapped = false;
                self.ticks = 0;
                self.playing = true;
                self.downbeat = true;
                self.locked = true;
                self.heard_us = Some(at_us);
            }
            [0xfb, ..] => {
                self.playing = true;
                self.downbeat = true;
                self.locked = true;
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
                // A tick late and the next bunched up is jitter: each counts
                // one (a late tick's gap taken for ticks dropped counted it
                // twice). Quiet long enough to be ridden is a dropout: the
                // ticks back on time count the gap, so the place holds. (A
                // tick lost alone costs a 24th of a beat.)
                let steps = match (self.window.back(), self.tick_us()) {
                    _ if self.downbeat => 0,
                    (Some((_, last)), Some(tick)) if at_us.saturating_sub(*last) > ride_after(Some(tick)) => {
                        (at_us.saturating_sub(*last) as f64 / tick).round().max(1.0) as u64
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

    /// What it says at `now_us`: the position carried on from the last
    /// tick at the tempo while playing (through a dropout too); lost, where
    /// it was last counted, stopped.
    pub fn heard(&self, now_us: u64) -> Heard {
        let tick = self.tick_us();
        let ride_after = ride_after(tick);
        let lock = lock(self.heard_us, now_us, self.locked, ride_after);
        let playing = self.playing && matches!(lock, Lock::Locked | Lock::Riding);
        let mut position = self.heard_us.map(|_| self.counted());
        if let (Some(at), Some(tick), Some(beats), true) = (self.window.back().map(|(_, at)| *at), tick, position.as_mut(), playing) {
            *beats += now_us.saturating_sub(at) as f64 / tick / f64::from(PPQN);
        }
        Heard {
            lock,
            playing,
            position,
            rate: tick.map(|tick| 60_000_000.0 / (tick * f64::from(PPQN))),
            wrapped: self.wrapped,
            note: self.notes.held(),
            quiet_us: self.heard_us.map(|heard| now_us.saturating_sub(heard)),
            late_us: None,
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
    /// A full frame came after the last quarter frame: parked there.
    parked: bool,
    /// Running again from where it was parked: known to be going on with its
    /// first frame, not its second.
    unparked: bool,
    notes: SongNote,
}

impl MtcFollower {
    pub fn new() -> MtcFollower {
        MtcFollower::default()
    }

    /// One message, stamped `at_us`.
    pub fn message(&mut self, at_us: u64, bytes: &[u8]) {
        // Parked by a full frame, the timecode is stopped.
        self.notes.message(bytes, !self.parked);
        if bytes.first() == Some(&0xf1) {
            let quiet = self.heard_us.is_some_and(|heard| at_us.saturating_sub(heard) > LOST_AFTER_US);
            if self.parked || quiet {
                // Starting again: the pause was no part of it running.
                self.last = None;
                self.run = 0;
                self.speed = None;
                self.unparked = self.parked;
            }
            self.heard_us = Some(at_us);
            self.parked = false;
        }
        let Some(frame) = self.decoder.feed(bytes) else { return };
        self.heard_us = Some(at_us);
        let seconds = frame.to_seconds();
        if bytes.first() == Some(&0xf0) {
            // A full frame: the sender located while stopped (the MTC
            // spec's rule), so it's stopped there.
            self.parked = true;
            self.run = 1;
            self.speed = None;
            self.last = Some((seconds, at_us));
            return;
        }
        match self.last {
            Some((before, then)) if at_us > then && seconds > before && seconds - before < 1.0 => {
                let speed = (seconds - before) / ((at_us - then) as f64 / 1e6);
                self.speed = Some(self.speed.map_or(speed, |was| was * 0.75 + speed * 0.25));
                self.run += 1;
            }
            _ => {
                self.run = u32::from(self.unparked);
                self.speed = None;
            }
        }
        self.unparked = false;
        self.last = Some((seconds, at_us));
    }

    /// What it says at `now_us`: where it is (carried on from the last
    /// frame while it runs, a dropout included), its speed against ours;
    /// parked or lost, the last frame, stopped.
    pub fn heard(&self, now_us: u64) -> Heard {
        let lock = lock(self.heard_us, now_us, self.run >= 1, RIDE_AFTER_US);
        let playing = !self.parked && matches!(lock, Lock::Locked | Lock::Riding);
        Heard {
            lock,
            playing,
            position: self.last.map(|(seconds, at)| {
                if playing {
                    seconds + now_us.saturating_sub(at) as f64 / 1e6 * self.speed.unwrap_or(1.0)
                } else {
                    seconds
                }
            }),
            rate: self.speed,
            wrapped: false,
            note: self.notes.held(),
            quiet_us: self.heard_us.map(|heard| now_us.saturating_sub(heard)),
            late_us: None,
        }
    }
}

/// Our transport as following compares it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ours {
    pub playing: bool,
    /// Where it is, in the session's seconds.
    pub seconds: f64,
}

/// What the transport does to follow `outside`, whose place in our session
/// is `target` seconds (`None`: between songs, or not known). Seeking,
/// nothing. Playing (riding a dropout too): a playhead off by more than
/// `tolerance` seconds is moved and play starts; with no place, it stops
/// and holds. Stopped or lost: it stops, at the place it stopped. Playing
/// before our session's start: it waits there.
pub fn follow(outside: &Heard, target: Option<f64>, ours: Ours, tolerance: f64) -> Vec<TransportAction> {
    let mut actions = Vec::new();
    if outside.lock == Lock::Seeking {
        return actions;
    }
    let off = |to: f64| (to - ours.seconds).abs() > tolerance;
    match (outside.playing, target) {
        (true, Some(to)) if to < 0.0 && (!ours.playing || off(to)) => {
            if ours.playing {
                actions.push(TransportAction::Stop);
            }
            if off(0.0) {
                actions.push(TransportAction::Seek { seconds: 0.0 });
            }
        }
        (true, Some(to)) => {
            if off(to) {
                actions.push(TransportAction::Seek { seconds: to });
            }
            if !ours.playing {
                actions.push(TransportAction::Play);
            }
        }
        (true, None) | (false, None) => {
            if ours.playing {
                actions.push(TransportAction::Stop);
            }
        }
        (false, Some(to)) => {
            if ours.playing {
                actions.push(TransportAction::Stop);
            }
            if off(to) {
                actions.push(TransportAction::Seek { seconds: to });
            }
        }
    }
    actions
}

/// Played no further from where a stopped source is than this, seconds,
/// following by rate: a stopped playhead moves without a sound, so it
/// waits on the source's exact place.
pub const STOPPED_TOLERANCE_SECONDS: f64 = 0.000_5;

/// [`follow`], keeping with a source whose place is known exactly (OSC)
/// by rate, as old Studio's daw-sync did (`drift.rs`, `apply.rs`): both
/// playing, the gap (`ours` minus `target`, at `now_us`) is smoothed and
/// pulled in by a play rate within ±0.1 % ([`DriftConfig::following`],
/// a seek only past 50 ms or when the source jumps); starting, it's met
/// at its place; stopped, lost or between songs, as [`follow`].
///
/// [`DriftConfig::following`]: transport_sync::DriftConfig::following
pub fn follow_by_rate(outside: &Heard, target: Option<f64>, ours: Ours, drift: &mut DriftController, now_us: f64) -> Vec<TransportAction> {
    match (outside.lock, outside.playing, target) {
        (Lock::Seeking, ..) => Vec::new(),
        (_, true, Some(to)) if ours.playing => match drift.pull(ours.seconds - to, now_us, 1.0) {
            Pull::Seek if to < 0.0 => follow(outside, target, ours, STOPPED_TOLERANCE_SECONDS),
            Pull::Seek => vec![TransportAction::Seek { seconds: to }],
            Pull::Rate(rate) => vec![TransportAction::SetPlayRate { rate }],
            Pull::Hold => Vec::new(),
        },
        _ => {
            drift.landed();
            follow(outside, target, ours, STOPPED_TOLERANCE_SECONDS)
        }
    }
}

/// Following by rate from tick to tick ([`follow_by_rate`]): the drift
/// controller, tuned for an outside player ([`DriftConfig::following`]),
/// and the seeks it has made.
///
/// [`DriftConfig::following`]: transport_sync::DriftConfig::following
#[derive(Debug, Clone)]
pub struct ByRate {
    drift: DriftController,
    seeks: u32,
    /// The rate last sent, and when (µs).
    sent: (f64, f64),
}

/// A new rate goes to the transport at most this often, µs: the
/// controller runs every tick, the transport hears a glide in steps of a
/// few ppm (each an action, and a span).
pub const RATE_EVERY_US: f64 = 50_000.0;

impl Default for ByRate {
    fn default() -> ByRate {
        ByRate {
            drift: DriftController::new(transport_sync::DriftConfig::following()),
            seeks: 0,
            sent: (1.0, f64::NEG_INFINITY),
        }
    }
}

impl ByRate {
    /// [`follow_by_rate`], its seeks counted and its rate sent no more
    /// often than [`RATE_EVERY_US`].
    pub fn follow(&mut self, outside: &Heard, target: Option<f64>, ours: Ours, now_us: f64) -> Vec<TransportAction> {
        let mut actions = follow_by_rate(outside, target, ours, &mut self.drift, now_us);
        self.seeks += actions
            .iter()
            .filter(|action| matches!(action, TransportAction::Seek { .. }))
            .count() as u32;
        let (sent, at) = self.sent;
        // Due every RATE_EVERY_US, or at once for a step past what's
        // held (a large gap being pulled in).
        let rate = self.drift.rate();
        let due = now_us - at >= RATE_EVERY_US || (rate - sent).abs() > 0.001;
        actions.retain(|action| match action {
            TransportAction::SetPlayRate { .. } => due,
            _ => true,
        });
        // What the controller holds now, when due, even if it asked for it
        // a few ticks ago.
        if due && rate != sent && !actions.iter().any(|action| matches!(action, TransportAction::SetPlayRate { .. })) {
            actions.push(TransportAction::SetPlayRate { rate });
        }
        if let Some(TransportAction::SetPlayRate { rate }) =
            actions.iter().find(|action| matches!(action, TransportAction::SetPlayRate { .. }))
        {
            self.sent = (*rate, now_us);
        }
        actions
    }

    /// The rate it last asked for (1 until it has).
    pub fn rate(&self) -> f64 {
        self.drift.rate()
    }

    /// The gap it last judged by (smoothed), seconds, while both play.
    pub fn gap(&self) -> Option<f64> {
        self.drift.last_drift()
    }

    /// The seeks made since following started.
    pub fn seeks(&self) -> u32 {
        self.seeks
    }

    /// What it has learned of the two clocks: our rate against the
    /// source's (+ ours slow, so played faster), a fraction.
    pub fn learned(&self) -> f64 {
        self.drift.learned_mismatch()
    }
}

/// How far our playhead has moved since the engine's clock last moved:
/// the clock moves a block at a time, the control loop reads it at any
/// moment, so a reading is up to a block behind, and following would
/// chase that sawtooth (half a block on average). The least lag of the
/// last [`BLOCK_CLOCK_WINDOW_US`] (a reading just after a block ended) is
/// taken as on time, as the OSC follower takes the least delay.
#[derive(Debug, Clone, Default)]
pub struct BlockClock {
    /// (when, our clock minus the engine's in seconds).
    lags: std::collections::VecDeque<(u64, f64)>,
}

/// The least lag is the least of this long, µs.
pub const BLOCK_CLOCK_WINDOW_US: u64 = 2_000_000;
/// A lag this far past the least is the engine's clock started again (a
/// device restarted, offline renders paused): worked out afresh, seconds.
const BLOCK_CLOCK_RESTARTED: f64 = 0.25;

impl BlockClock {
    /// Seconds of the engine's clock gone since its last block, read at
    /// `now_us` with the clock at `frames` of `hz`.
    pub fn since_block(&mut self, now_us: u64, frames: u64, hz: f64) -> f64 {
        let lag = now_us as f64 / 1e6 - frames as f64 / hz;
        let least = self.lags.iter().map(|(_, lag)| *lag).reduce(f64::min);
        if least.is_some_and(|least| (lag - least).abs() > BLOCK_CLOCK_RESTARTED) {
            self.lags.clear();
        }
        self.lags.push_back((now_us, lag));
        while self
            .lags
            .front()
            .is_some_and(|(at, _)| now_us.saturating_sub(*at) > BLOCK_CLOCK_WINDOW_US)
        {
            self.lags.pop_front();
        }
        let least = self.lags.iter().map(|(_, lag)| *lag).fold(lag, f64::min);
        lag - least
    }
}

/// One block of our transport, as leading reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    pub playing: bool,
    /// Where the block starts, in beats and in seconds.
    pub beats: f64,
    pub seconds: f64,
    pub bpm: f64,
    /// Seconds of the song a second: 1, or the speed it's played at.
    pub pace: f64,
    pub frames: u32,
    pub rate: u32,
}

impl Run {
    /// Beats in the block.
    fn beats_long(&self) -> f64 {
        f64::from(self.frames) / f64::from(self.rate) * self.pace * self.bpm / 60.0
    }

    fn offset_of_beats(&self, beats: f64) -> u32 {
        (((beats - self.beats) * 60.0 / (self.bpm * self.pace) * f64::from(self.rate)).round() as u32).min(self.frames.saturating_sub(1))
    }
}

/// MIDI beat clock led: what goes out for each block.
#[derive(Debug, Clone, Default)]
pub struct ClockLeader {
    playing: bool,
    /// Where the last block ended, in beats: a block that starts elsewhere
    /// is a locate.
    until: Option<f64>,
    /// The next tick, in 24ths of a beat from the top.
    next: f64,
    /// Told where it goes on (at [`next`](Self::next)), and not yet to go.
    waiting: bool,
}

/// A Song Position Pointer to a sixteenth.
fn pointer(sixteenth: f64) -> [u8; 3] {
    let sixteenths = sixteenth.clamp(0.0, 16_383.0) as u16;
    [0xf2, (sixteenths & 0x7f) as u8, (sixteenths >> 7) as u8]
}

impl ClockLeader {
    pub fn new() -> ClockLeader {
        ClockLeader::default()
    }

    /// Whether the last block played.
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// The messages for one block, each with its frame of the block: a
    /// start (from the top) or a pointer and continue as play starts, a
    /// stop, a stop, pointer and continue on a locate while playing, and a
    /// tick on every 24th of a beat while playing. A pointer names a
    /// sixteenth, and the first tick after a continue is it: from between
    /// two, what follows waits for the next.
    pub fn block(&mut self, run: &Run, mut out: impl FnMut(u32, [u8; 3])) {
        let sample = run.bpm * run.pace / 60.0 / f64::from(run.rate);
        // Two samples off is a position rounded, not a locate.
        let jumped = self.until.is_some_and(|until| (until - run.beats).abs() > 2.0 * sample);
        let playing = std::mem::replace(&mut self.playing, run.playing);
        if playing && (jumped || !run.playing) {
            out(0, [0xfc, 0, 0]);
        }
        if !run.playing {
            self.until = None;
            return;
        }
        if jumped || !playing {
            let sixteenth = ((run.beats - sample) * 4.0).ceil().max(0.0);
            self.next = sixteenth * f64::from(PPQN) / 4.0;
            self.waiting = true;
            if sixteenth > 0.0 {
                out(0, pointer(sixteenth));
            }
        }
        let end = run.beats + run.beats_long();
        let tick = 1.0 / f64::from(PPQN);
        // One nearer the next block's first frame than this one's last is
        // the next's: a song that ends there would have it, and the song it
        // hands over to its own.
        while self.next * tick < end - sample / 2.0 - 1e-9 {
            let offset = run.offset_of_beats(self.next * tick);
            if std::mem::take(&mut self.waiting) {
                out(offset, [if self.next > 0.0 { 0xfb } else { 0xfa }, 0, 0]);
            }
            out(offset, [0xf8, 0, 0]);
            self.next += 1.0;
        }
        self.until = Some(end);
    }
}

/// The timecode of `seconds` at `rate`: the frame it's in, drop-frame
/// skipping its numbers as the clock does.
pub fn timecode_at(seconds: f64, rate: FrameRate) -> Timecode {
    Timecode::from_frame_count((seconds.max(0.0) * rate.fps() + 1e-9).floor() as u64, rate)
}

/// Where hours, minutes, seconds and frames at `rate` are, in seconds.
pub fn seconds_at([hours, minutes, seconds, frames]: [u8; 4], rate: FrameRate) -> f64 {
    Timecode::new(hours, minutes, seconds, frames, rate).to_seconds()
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
        let end = start + f64::from(run.frames) / f64::from(run.rate) * run.pace;
        let mut q = (start / quarter - 1e-9).ceil();
        while q * quarter < end - 1e-9 {
            let index = q as u64;
            let piece = (index % 8) as u8;
            // The frame the eight pieces spell is the one piece 0 started.
            let frame = timecode_at((index - u64::from(piece)) as f64 * quarter, rate);
            let at = (q * quarter - start) / run.pace;
            out(
                (at * f64::from(run.rate)).round().min(f64::from(run.frames - 1)) as u32,
                quarter_frame(frame, piece),
            );
            q += 1.0;
        }
    }
}

pub mod osc;
pub mod rehearsal;

#[cfg(test)]
mod tests;
