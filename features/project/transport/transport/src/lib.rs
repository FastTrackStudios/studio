//! The transport contract. Everything here is a value or a pure function, so
//! the engine, the screens, every front end and every test share one set of
//! rules.
//!
//! - [`TransportState`]: where playback is, as a **function of the engine's
//!   clock**. It changes only when something happens; between changes,
//!   [`position_at`](TransportState::position_at) says where the playhead
//!   is on any frame, so nobody streams or polls it.
//! - [`TransportAction`]: everything anyone can do to the transport, and
//!   [`TransportState::apply`]: what each does, and when it's refused.
//! - [`Transport`]: the service everything outside the engine holds.
//! - [`Timeline`]: what the transport hands other processors each block, on
//!   a port: where each run of frames sits on the timeline. A metronome or a
//!   player follows it with [`Follow`], and the graph delays it like any
//!   other media. Each run also carries the song's [`Meter`] and the loop
//!   being played round, for plug-ins and MIDI clock.
//! - [`TransportPreferences`]: this device's own choice of what Stop does
//!   with the cursor ([`StopBehaviour`]), with [`play_started`] and
//!   [`after_stop`] (old `SESSION_STOP_BEHAVIOUR`).
//!
//! Positions are [`Samples`] on the timeline at the engine's [`SampleRate`].
//! Beats come from one tempo for now; a tempo map is a later contract.
#![no_std]
#![forbid(unsafe_code)]

mod stop;
mod timeline;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use time::{Beats, SampleRate, Samples, Seconds};

pub use self::stop::{StopBehaviour, TransportPreferenceAction, TransportPreferences, after_stop, play_started, preference_action_schema};
pub use self::timeline::{Follow, Run, Timeline, TimelineEvent};

/// The transport, as everything outside the engine sees it: the HTTP
/// server, the CLI, an agent, a test. Code that holds a [`TransportRef`]
/// never rebuilds when the engine changes, and a test hands it a fake.
#[architect::service(fake)]
pub trait Transport {
    /// Run an action. **Every** front end comes through here. `Ok` means it
    /// will be applied at the start of the next block; `Err` is why it was
    /// refused.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: TransportAction) -> Result<(), TransportError>;

    /// The state as of the last block.
    #[traced(skip)]
    fn state(&self) -> TransportState;

    /// The state once everything already sent is applied: what to read to
    /// put a setting back as it was asked to be (a render that switches the
    /// metronome off and back), before any block has run.
    #[traced(skip)]
    fn sent(&self) -> TransportState;

    /// The engine's clock, in frames: where the next block starts.
    #[traced(skip)]
    fn now(&self) -> u64;

    /// The state now, then again each time it changes. Nobody polls.
    fn states(&self) -> architect::Subscription<TransportState>;
}

/// The slowest tempo, in beats per minute.
pub const MIN_BPM: f64 = 20.0;
/// The fastest tempo, in beats per minute.
pub const MAX_BPM: f64 = 400.0;
/// The shortest loop, in seconds: long enough that a block holds at most a
/// few jumps back.
pub const MIN_LOOP_SECONDS: f64 = 0.01;

/// How long a locate while playing takes, frames: the old place plays on
/// this long before the jump, and is faded out over it, then the new place
/// is faded in over as long (old Studio's `declick.rs` `DECLICK_FRAMES`,
/// Ardour's `FADE_LEN`). Play fades in over as long. 5.3 ms at 48 kHz
/// (old Studio's was 128: following an outside player asked for 5 to 10).
pub const DECLICK_FRAMES: u64 = 256;

/// A locate while playing, under way: on clock frame `at` the playhead
/// jumps to `to` (the target, as far past it as the old place played on,
/// so the new place is heard when it would have been).
///
/// `on_block`: it lands on the first frame of the first block starting at
/// or after `at`, never inside a block, with no fade (a setlist's song
/// coming in: the graph changes on that block too).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Locate {
    pub at: u64,
    pub to: Samples,
    #[serde(default)]
    pub on_block: bool,
    /// Playing stops there ([`TransportAction::StopAt`]).
    #[serde(default)]
    pub stops: bool,
    /// The play rate from there on ([`TransportAction::SetPlayRateAt`]):
    /// by itself nothing else changes, the playhead goes on from where it is.
    #[serde(default)]
    pub rate: Option<f64>,
}

impl Locate {
    /// The playhead jumps, faded out and in: neither a stop, nor a new play
    /// rate alone, nor a locate on a block.
    #[must_use]
    pub fn fades(self) -> bool {
        !self.on_block && !self.stops && self.rate.is_none()
    }

    /// The locate as it lands for the block from `start` to `end`: one on a
    /// block lands on this block's first frame when it's due by then, else
    /// waits for a block to start (never inside one). Any other, as it is.
    #[must_use]
    pub fn for_block(self, start: u64, end: u64) -> Locate {
        match self.on_block {
            true if self.at <= start => Locate { at: start, ..self },
            true if self.at < end => Locate { at: end, ..self },
            _ => self,
        }
    }
}

/// The song's time signature as the transport tells it: `numerator`
/// beats of `1 / denominator` notes to a bar. What plug-ins and MIDI clock
/// read; set from the song's opening meter, as the tempo is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Meter {
    pub numerator: u16,
    pub denominator: u16,
}

impl Meter {
    /// 4/4.
    pub const COMMON: Meter = Meter {
        numerator: 4,
        denominator: 4,
    };

    /// Whether a bar can have it: 1 to [`MAX_METER_NUMERATOR`] beats, of a
    /// whole note down to a 64th (a power of two).
    pub const fn is_playable(self) -> bool {
        self.numerator >= 1 && self.numerator <= MAX_METER_NUMERATOR && self.denominator.is_power_of_two() && self.denominator <= 64
    }
}

impl Default for Meter {
    fn default() -> Self {
        Meter::COMMON
    }
}

/// The most beats a bar of the transport's meter holds.
pub const MAX_METER_NUMERATOR: u16 = 64;

/// A stretch of the timeline to play round and round: from `start` up to,
/// not including, `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopRange {
    pub start: Samples,
    pub end: Samples,
}

impl LoopRange {
    pub const fn length(&self) -> i64 {
        self.end.0 - self.start.0
    }
}

/// The transport, as a model anyone can evaluate on any frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransportState {
    pub playing: bool,
    /// Where the playhead was on the timeline…
    pub anchor: Samples,
    /// …at this frame of the engine's clock. While playing it moves one
    /// sample per frame from there.
    pub anchor_clock: u64,
    /// The tempo, in beats per minute.
    pub bpm: f64,
    /// Whether playback goes round [`loop_range`](Self::loop_range).
    pub looping: bool,
    pub loop_range: Option<LoopRange>,
    /// Whether the metronome clicks while playing.
    pub metronome: bool,
    /// The song's time signature (4/4 until one is set).
    #[serde(default)]
    pub meter: Meter,
    /// The engine's sample rate: what turns seconds into samples.
    pub rate: SampleRate,
    /// A locate while playing under way ([`DECLICK_FRAMES`]), if one is:
    /// [`position_at`](Self::position_at) has the playhead jump there.
    #[serde(default)]
    pub locating: Option<Locate>,
    /// How many samples of the timeline the playhead moves a frame while
    /// playing (varispeed; [`MIN_PLAY_RATE`] to [`MAX_PLAY_RATE`]): 1 is the
    /// song as recorded.
    #[serde(default = "one")]
    pub play_rate: f64,
    /// How far past [`anchor`](Self::anchor) the playhead was, in part of
    /// a sample (0 to 1): a play rate other than 1 leaves it between two,
    /// and a rate changed while playing carries on from exactly there.
    /// Nothing else moves it off a sample.
    #[serde(default)]
    pub anchor_fraction: f64,
    /// Whether recordings keep their pitch at a play rate other than 1
    /// (slower to practise with, the key as it is), or go down and up
    /// with it as a tape does.
    #[serde(default)]
    pub preserve_pitch: bool,
}

const fn one() -> f64 {
    1.0
}

/// The slowest and fastest the transport plays (old Studio's varispeed).
pub const MIN_PLAY_RATE: f64 = 0.25;
pub const MAX_PLAY_RATE: f64 = 4.0;

impl TransportState {
    /// Stopped at the start, at `bpm`, with the metronome on.
    pub const fn new(rate: SampleRate, bpm: f64) -> Self {
        Self {
            playing: false,
            anchor: Samples(0),
            anchor_clock: 0,
            bpm,
            looping: false,
            loop_range: None,
            metronome: true,
            meter: Meter::COMMON,
            rate,
            locating: None,
            play_rate: 1.0,
            anchor_fraction: 0.0,
            preserve_pitch: false,
        }
    }

    /// The timeline samples `frames` frames of the clock move at the play
    /// rate (exact at 1).
    fn ran(&self, frames: u64) -> i64 {
        let frames = i64::try_from(frames).unwrap_or(i64::MAX);
        if self.play_rate == 1.0 {
            frames
        } else {
            floor(frames as f64 * self.play_rate)
        }
    }

    /// The frames of the clock it takes to move `samples` of the timeline
    /// at the play rate: the first frame at or past them (exact at 1).
    fn frames_for(&self, samples: u64) -> u64 {
        if self.play_rate == 1.0 {
            samples
        } else {
            u64::try_from(-floor(-(samples as f64 / self.play_rate))).unwrap_or(0)
        }
    }

    /// The loop playback goes round from `clock` on, if it does: playing,
    /// looping, and not already past the loop's end (playing on from past
    /// the end never comes back).
    pub fn active_loop(&self) -> Option<LoopRange> {
        let range = self.loop_range.filter(|_| self.playing && self.looping)?;
        (self.anchor < range.end && range.length() > 0).then_some(range)
    }

    /// The state for the block from `start` to `end`: a stop come by `start`
    /// has stopped; a locate on a block
    /// due by `start` lands now (the playhead at its target on `start`, the
    /// locate done); one due inside the block waits for the next to start;
    /// anything else as it is.
    #[must_use]
    pub fn on_block(self, start: u64, end: u64) -> Self {
        match self.locating {
            Some(locate) if !locate.on_block && !locate.fades() => self.landed(start).unwrap_or(self),
            Some(locate) if locate.on_block => {
                let locate = locate.for_block(start, end);
                if locate.at <= start {
                    Self {
                        anchor: locate.to,
                        anchor_fraction: 0.0,
                        anchor_clock: start,
                        locating: None,
                        play_rate: locate.rate.unwrap_or(self.play_rate),
                        ..self
                    }
                } else {
                    Self {
                        locating: Some(locate),
                        ..self
                    }
                }
            }
            _ => self,
        }
    }

    /// The state from a locate's jump on, if `clock` is past it.
    fn landed(&self, clock: u64) -> Option<Self> {
        let locate = self.locating.filter(|locate| clock >= locate.at)?;
        Some(Self {
            playing: self.playing && !locate.stops,
            anchor: locate.to,
            anchor_fraction: 0.0,
            anchor_clock: locate.at,
            locating: None,
            play_rate: locate.rate.unwrap_or(self.play_rate),
            ..*self
        })
    }

    /// Where the playhead is on frame `clock` of the engine's clock: the
    /// sample it's on or just past ([`exact_at`](Self::exact_at)'s floor).
    pub fn position_at(&self, clock: u64) -> Samples {
        if let Some(landed) = self.landed(clock) {
            return landed.position_at(clock);
        }
        if !self.playing {
            return self.anchor;
        }
        if !self.on_samples() {
            return Samples(floor(self.exact_at(clock)));
        }
        let ran = self.anchor.0.saturating_add(self.ran(clock.saturating_sub(self.anchor_clock)));
        match self.active_loop() {
            Some(range) if ran >= range.end.0 => Samples(range.start.0 + (ran - range.end.0) % range.length()),
            _ => Samples(ran),
        }
    }

    /// The state a stop, or a new play rate, put for a frame come by `clock`
    /// has left.
    #[must_use]
    pub fn left_by(&self, clock: u64) -> Option<Self> {
        self.locating.filter(|locate| !locate.on_block && !locate.fades())?;
        self.landed(clock)
    }

    /// Whether it plays on frame `clock`: not from a stop's frame on.
    pub fn plays_at(&self, clock: u64) -> bool {
        self.playing && !self.locating.is_some_and(|locate| locate.stops && clock >= locate.at)
    }

    /// Whether the playhead moves whole samples (at rate 1, from a sample):
    /// [`position_at`](Self::position_at) is then exact in whole numbers.
    fn on_samples(&self) -> bool {
        self.play_rate == 1.0 && self.anchor_fraction == 0.0
    }

    /// Where the playhead is on frame `clock`, exactly: between two
    /// samples at a play rate other than 1 (varispeed), what a player
    /// that resamples reads. Whole at rate 1 from a sample.
    pub fn exact_at(&self, clock: u64) -> f64 {
        if let Some(landed) = self.landed(clock) {
            return landed.exact_at(clock);
        }
        let anchor = self.anchor.0 as f64 + self.anchor_fraction;
        if !self.playing {
            return anchor;
        }
        if self.on_samples() {
            return self.position_at(clock).0 as f64;
        }
        let ran = anchor + clock.saturating_sub(self.anchor_clock) as f64 * self.play_rate;
        match self.active_loop() {
            Some(range) if ran >= range.end.0 as f64 => {
                let past = ran - range.end.0 as f64;
                let length = range.length() as f64;
                range.start.0 as f64 + (past - floor(past / length) as f64 * length)
            }
            _ => ran,
        }
    }

    /// The first frame of the clock in `from..until` on which the playhead
    /// jumps back to the loop's start, if there is one.
    pub fn loop_jump_in(&self, from: u64, until: u64) -> Option<u64> {
        if let Some(landed) = self.landed(from) {
            return landed.loop_jump_in(from, until);
        }
        // Up to a locate's jump the old place plays; past it the new.
        if let Some(locate) = self.locating.filter(|locate| locate.at < until) {
            let before = Self { locating: None, ..*self }.loop_jump_in(from, locate.at);
            return before.or_else(|| self.landed(locate.at).and_then(|landed| landed.loop_jump_in(locate.at, until)));
        }
        let range = self.active_loop()?;
        let to_end = u64::try_from(range.end.0 - self.position_at(from).0).ok()?;
        let at = from.checked_add(self.frames_for(to_end))?;
        (at < until).then_some(at)
    }

    /// The frame of the clock in `from..until` on which a locate's jump
    /// lands, if one does.
    pub fn locate_in(&self, from: u64, until: u64) -> Option<u64> {
        self.locating.map(|locate| locate.at).filter(|at| (from..until).contains(at))
    }

    /// How long a beat lasts, in samples.
    pub fn samples_per_beat(&self) -> f64 {
        60.0 * f64::from(self.rate.hz()) / self.bpm
    }

    /// `position` in beats from the start, at this tempo.
    pub fn beats(&self, position: Samples) -> Beats {
        Beats(position.0 as f64 / self.samples_per_beat())
    }

    /// The state after `action`, applied on frame `clock`, or why it's
    /// refused. The one rule: the engine applies an action with it, and a
    /// screen asks it whether a button is enabled.
    pub fn apply(&self, action: TransportAction, clock: u64) -> Result<Self, TransportError> {
        if let Some(left) = self.left_by(clock) {
            return left.apply(action, clock);
        }
        let here = self.position_at(clock);
        // Between two samples (varispeed), the playhead carries on from
        // exactly where it is; a stop or a seek puts it on one.
        let fraction = (self.exact_at(clock) - here.0 as f64).clamp(0.0, 1.0 - f64::EPSILON);
        // A locate still under way stays under way; one landed is done.
        let pending = self.locating.filter(|locate| clock < locate.at);
        let moved = Self {
            anchor: here,
            anchor_fraction: fraction,
            anchor_clock: clock,
            locating: pending,
            ..*self
        };
        match action {
            TransportAction::Play if self.playing => Err(TransportError::AlreadyPlaying),
            TransportAction::Play => Ok(Self { playing: true, ..moved }),
            TransportAction::Stop if !self.playing => Err(TransportError::NotPlaying),
            // Stopped mid-locate: where it was going (its target). One put
            // for later, its fade not begun, is called off.
            TransportAction::Stop => Ok(Self {
                playing: false,
                // A seek's target has its fade's length added; a locate on
                // a block's hasn't.
                anchor: pending
                    .filter(|locate| locate.on_block || locate.fades() && locate.at <= clock + DECLICK_FRAMES)
                    .map_or(here, |locate| {
                        let fade = if locate.on_block { 0 } else { self.ran(DECLICK_FRAMES) };
                        Samples((locate.to.0 - fade).max(0))
                    }),
                anchor_fraction: 0.0,
                locating: None,
                ..moved
            }),
            // Playing, the old place plays on [`DECLICK_FRAMES`] (the
            // master fades it out) and the playhead lands that far past
            // the target, so the new place is heard when it would have
            // been (old Studio's `declick.rs`). Stopped, it's there now.
            TransportAction::Seek { seconds } if self.playing => Ok(Self {
                locating: Some(Locate {
                    at: clock + DECLICK_FRAMES,
                    to: Samples(self.timeline(seconds)?.0 + self.ran(DECLICK_FRAMES)),
                    on_block: false,
                    stops: false,
                    rate: None,
                }),
                ..moved
            }),
            // Playing: the playhead is at the target on that very frame. The
            // jump is a fade's length before it, to as far before the target,
            // so what's there starts whole.
            TransportAction::LocateAt { seconds, at } if self.playing => {
                let target = self.timeline(seconds)?;
                let early = self.frames_for(u64::try_from(target.0).unwrap_or(0)).min(DECLICK_FRAMES);
                let lands = at.saturating_sub(early).max(clock + DECLICK_FRAMES);
                let to = if lands < at {
                    target.0 - self.ran(at - lands)
                } else {
                    target.0 + self.ran(lands - at)
                };
                Ok(Self {
                    locating: Some(Locate {
                        at: lands,
                        to: Samples(to),
                        on_block: false,
                        stops: false,
                        rate: None,
                    }),
                    ..moved
                })
            }
            TransportAction::StopAt { .. } if !self.playing => Err(TransportError::NotPlaying),
            TransportAction::StopAt { at } => {
                let at = at.max(clock);
                Ok(Self {
                    locating: Some(Locate {
                        at,
                        to: Self { locating: None, ..moved }.position_at(at),
                        on_block: false,
                        stops: true,
                        rate: None,
                    }),
                    ..moved
                })
            }
            // Playing: lands on the first block from `from`, no fade.
            TransportAction::LocateOnBlock { seconds, from } if self.playing => Ok(Self {
                locating: Some(Locate {
                    at: from.max(clock),
                    to: self.timeline(seconds)?,
                    on_block: true,
                    stops: false,
                    rate: None,
                }),
                ..moved
            }),
            TransportAction::CancelSeek => Ok(Self { locating: None, ..moved }),
            TransportAction::Seek { seconds }
            | TransportAction::SeekNow { seconds }
            | TransportAction::LocateOnBlock { seconds, .. }
            | TransportAction::LocateAt { seconds, .. } => Ok(Self {
                anchor: self.timeline(seconds)?,
                anchor_fraction: 0.0,
                locating: None,
                ..moved
            }),
            TransportAction::SetTempo { bpm } if !(MIN_BPM..=MAX_BPM).contains(&bpm) => Err(TransportError::TempoOutOfRange { bpm }),
            TransportAction::SetTempo { bpm } => Ok(Self { bpm, ..moved }),
            TransportAction::SetLoopRange { start, end } => {
                let range = LoopRange {
                    start: self.timeline(start)?,
                    end: self.timeline(end)?,
                };
                // Both ends are on the timeline (finite), so this is never NaN.
                if end - start < MIN_LOOP_SECONDS {
                    return Err(TransportError::LoopTooShort { start, end });
                }
                Ok(Self {
                    loop_range: Some(range),
                    ..moved
                })
            }
            TransportAction::SetLooping { on: true } if self.loop_range.is_none() => Err(TransportError::NoLoopRange),
            TransportAction::SetLooping { on } => Ok(Self { looping: on, ..moved }),
            TransportAction::SetMetronome { on } => Ok(Self { metronome: on, ..moved }),
            TransportAction::SetMeter { numerator, denominator } if !(Meter { numerator, denominator }).is_playable() => {
                Err(TransportError::MeterNotPlayable { numerator, denominator })
            }
            TransportAction::SetMeter { numerator, denominator } => Ok(Self {
                meter: Meter { numerator, denominator },
                ..moved
            }),
            // Not a number, or out of range (zero and backwards among them).
            TransportAction::SetPlayRate { rate } | TransportAction::SetPlayRateAt { rate, .. }
                if !(MIN_PLAY_RATE..=MAX_PLAY_RATE).contains(&rate) =>
            {
                Err(TransportError::PlayRateOutOfRange { rate })
            }
            // From here on, at the new rate.
            // Going to another place on a block: from there. Any other jump
            // or stop on its way is made: from now.
            TransportAction::SetPlayRateAt { rate, at } if self.playing => match pending {
                Some(locate) if locate.on_block => Ok(Self {
                    locating: Some(Locate {
                        rate: Some(rate),
                        ..locate
                    }),
                    ..moved
                }),
                Some(locate) if locate.fades() || locate.stops => Ok(Self { play_rate: rate, ..moved }),
                Some(_) | None => {
                    let at = at.max(clock);
                    Ok(Self {
                        locating: Some(Locate {
                            at,
                            to: Self { locating: None, ..moved }.position_at(at),
                            on_block: false,
                            stops: false,
                            rate: Some(rate),
                        }),
                        ..moved
                    })
                }
            },
            TransportAction::SetPlayRate { rate } | TransportAction::SetPlayRateAt { rate, .. } => Ok(Self { play_rate: rate, ..moved }),
            TransportAction::SetPlayPreservePitch { on } => Ok(Self {
                preserve_pitch: on,
                ..moved
            }),
        }
    }

    /// `seconds` as a position on the timeline, if it is one.
    fn timeline(&self, seconds: f64) -> Result<Samples, TransportError> {
        if seconds.is_finite() && seconds >= 0.0 {
            Ok(self.rate.samples(Seconds(seconds)))
        } else {
            Err(TransportError::NotOnTheTimeline { seconds })
        }
    }
}

/// Everything anyone can do to the transport: a screen, the CLI, an agent
/// over MCP, a control surface. As JSON an action is
/// `{"action": "seek", "seconds": 8}`; the doc comments below are the
/// descriptions those front ends show.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TransportAction {
    /// Start playback from where the playhead is.
    Play,
    /// Stop playback and stay where the playhead is.
    Stop,
    /// Move the playhead, in seconds from the start of the timeline.
    /// Playing, the old place is faded out and the new one in (a few
    /// milliseconds), so a jump never clicks.
    Seek { seconds: f64 },
    /// Move the playhead there at once, with no fade: a set handing over
    /// to its next song, which starts on its exact sample.
    SeekNow { seconds: f64 },
    /// Move the playhead to `seconds` on the first frame of the first block
    /// starting at or after frame `from` of the engine's clock, with no
    /// fade (stopped, at once): a setlist's song coming in, its graph
    /// changing on the same block.
    LocateOnBlock { seconds: f64, from: u64 },
    /// Be at `seconds` on frame `at` of the engine's clock (stopped, at
    /// once): a jump that lands on a bar line. The old place is faded out
    /// and the new one in just before it. An `at` too near lands as soon as
    /// it can, as far past `seconds` as it's late.
    LocateAt { seconds: f64, at: u64 },
    /// Stop on frame `at` of the engine's clock, on whatever is there.
    StopAt { at: u64 },
    /// Take back a seek that hasn't landed: playback goes on from where it
    /// is (sent before the seek is applied, it never happens; during its
    /// fade, the old place plays on). Nothing to take back: nothing done.
    CancelSeek,
    /// Set the tempo, in beats per minute (20 to 400).
    SetTempo { bpm: f64 },
    /// Set the stretch to loop, in seconds from the start (at least 10 ms long).
    SetLoopRange { start: f64, end: f64 },
    /// Turn looping on or off. On needs a loop range.
    SetLooping { on: bool },
    /// Turn the metronome's click on or off.
    SetMetronome { on: bool },
    /// Set the time signature: `numerator` beats (1 to 64) of
    /// `1 / denominator` notes (1, 2, 4… 64) to a bar.
    SetMeter { numerator: u16, denominator: u16 },
    /// Play faster or slower, 0.25 to 4 times: 1 is as recorded. Pitch
    /// goes with it (varispeed) unless it's preserved.
    SetPlayRate { rate: f64 },
    /// Play at `rate` from frame `at` of the engine's clock (stopped, at
    /// once): a tempo nudged on a bar line. While a set goes to another
    /// song, from that song's first frame.
    SetPlayRateAt { rate: f64, at: u64 },
    /// Whether recordings keep their pitch when played faster or slower.
    SetPlayPreservePitch { on: bool },
}

/// Why an action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TransportError {
    #[error("already playing")]
    AlreadyPlaying,
    #[error("not playing")]
    NotPlaying,
    #[error("{seconds} s isn't on the timeline: positions are seconds from 0")]
    NotOnTheTimeline { seconds: f64 },
    #[error("{bpm} bpm is outside {MIN_BPM} to {MAX_BPM} bpm")]
    TempoOutOfRange { bpm: f64 },
    #[error("a loop from {start} s to {end} s is shorter than {MIN_LOOP_SECONDS} s")]
    LoopTooShort { start: f64, end: f64 },
    #[error("{numerator}/{denominator} isn't a meter a bar can have: 1 to {MAX_METER_NUMERATOR} beats of a 1, 2, 4… 64th note")]
    MeterNotPlayable { numerator: u16, denominator: u16 },
    #[error("there's no loop range to loop: set one first")]
    NoLoopRange,
    #[error("a play rate of {rate} is outside {MIN_PLAY_RATE} to {MAX_PLAY_RATE}")]
    PlayRateOutOfRange { rate: f64 },
    #[error("this engine plays at a rate of 1 only, not {rate}: its item players don't follow a play rate yet")]
    PlayRateNotPlayed { rate: f64 },
    #[error("the engine is busy, try again")]
    Busy,
    #[error(
        "Live's address isn't known yet (not connected; its name is being looked up): connect to it by its IP address, or try again in a moment"
    )]
    RemoteUnknown,
    #[error("couldn't send to Live: the network refused the command (its address may have changed; it's looked up again)")]
    RemoteUnsent,
    #[error("not controlling Live: following it, detached, or none connected (role remote controls it)")]
    NotControlling,
    #[error("the computer the song is on can't be reached just now: try again in a moment")]
    HomeAway,
}

/// The JSON Schema of [`TransportAction`]: every action, its fields and its
/// description. The CLI's and MCP's lists of actions are built from it, so
/// they can't fall out of step with the enum.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TransportAction)
}

/// The whole number at or below `x` (saturating): `f64::floor` is std's,
/// and a contract is `no_std`; on its own this crate didn't build.
fn floor(x: f64) -> i64 {
    let whole = x as i64;
    if (whole as f64) > x { whole - 1 } else { whole }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::string::{String, ToString};

    use super::{TransportAction::*, *};

    const RATE: SampleRate = SampleRate::constant(48_000);
    const SECOND: u64 = 48_000;
    const START: TransportState = TransportState::new(RATE, 120.0);

    fn playing() -> TransportState {
        START.apply(Play, 0).unwrap()
    }

    #[test]
    fn a_stop_before_a_song_lands_is_on_the_song_s_start() {
        let coming = playing().apply(LocateOnBlock { seconds: 0.0, from: 1_024 }, 500).unwrap();
        assert_eq!(coming.apply(Stop, 600).unwrap().position_at(600), Samples(0));
        let sought = playing().apply(Seek { seconds: 2.0 }, 500).unwrap();
        assert_eq!(sought.apply(Stop, 600).unwrap().position_at(600), Samples(96_000));
    }

    #[test]
    fn preserving_pitch_moves_nothing_else() {
        let slow = playing().apply(SetPlayRate { rate: 0.8 }, 500).unwrap();
        assert!(!slow.preserve_pitch);
        let kept = slow.apply(SetPlayPreservePitch { on: true }, 1_000).unwrap();
        assert!(kept.preserve_pitch && kept.play_rate == 0.8);
        assert_eq!(kept.exact_at(5_000), slow.exact_at(5_000));
        assert!(!kept.apply(SetPlayPreservePitch { on: false }, 2_000).unwrap().preserve_pitch);
    }

    #[test]
    fn play_starts_from_where_the_playhead_is_and_moves_a_sample_a_frame() {
        let moved = START.apply(Seek { seconds: 1.0 }, 500).unwrap();
        let playing = moved.apply(Play, 1_000).unwrap();
        assert_eq!(playing.position_at(1_000), Samples(48_000));
        assert_eq!(playing.position_at(1_001), Samples(48_001));
        assert_eq!(playing.position_at(1_000 + SECOND), Samples(96_000));
        assert_eq!(playing.position_at(0), Samples(48_000), "before it started, it hadn't moved");
    }

    #[test]
    fn play_is_refused_while_playing() {
        assert_eq!(playing().apply(Play, 10), Err(TransportError::AlreadyPlaying));
    }

    #[test]
    fn a_jump_put_for_a_frame_has_the_playhead_at_its_place_on_that_frame() {
        let going = playing().apply(LocateAt { seconds: 3.0, at: SECOND }, 100).unwrap();
        let jumps = SECOND - DECLICK_FRAMES;
        assert_eq!(going.locate_in(0, SECOND), Some(jumps));
        assert_eq!(going.position_at(jumps - 1), Samples(jumps as i64 - 1), "the old place up to there");
        assert_eq!(going.position_at(SECOND), Samples(3 * 48_000));
        assert_eq!(going.position_at(SECOND + 10), Samples(3 * 48_000 + 10));
        // To the very start, there's nothing before it to come in on.
        let home = playing().apply(LocateAt { seconds: 0.0, at: SECOND }, 100).unwrap();
        assert_eq!(
            (home.locate_in(0, 2 * SECOND), home.position_at(SECOND)),
            (Some(SECOND), Samples(0))
        );
        // Asked too late, it lands when it can, in time.
        let late = playing().apply(LocateAt { seconds: 3.0, at: SECOND }, SECOND - 10).unwrap();
        assert_eq!(late.position_at(SECOND + 500), Samples(3 * 48_000 + 500));
    }

    #[test]
    fn a_stop_put_for_a_frame_stops_there_and_a_stop_before_it_is_where_it_is() {
        let ending = playing().apply(StopAt { at: SECOND }, 100).unwrap();
        assert_eq!(ending.position_at(SECOND - 1), Samples(SECOND as i64 - 1));
        assert_eq!(ending.position_at(3 * SECOND), Samples(SECOND as i64), "it stays there");
        assert!(ending.plays_at(SECOND - 1) && !ending.plays_at(SECOND));
        assert!(ending.on_block(SECOND - 256, SECOND).playing);
        let stopped = ending.on_block(SECOND, SECOND + 256);
        assert_eq!(
            (stopped.playing, stopped.anchor, stopped.locating),
            (false, Samples(SECOND as i64), None)
        );
        for put in [StopAt { at: SECOND }, LocateAt { seconds: 3.0, at: SECOND }] {
            let stopped = playing().apply(put, 100).unwrap().apply(Stop, 5_000).unwrap();
            assert_eq!((stopped.position_at(SECOND), stopped.locating), (Samples(5_000), None), "{put:?}");
        }
        assert_eq!(START.apply(StopAt { at: 5 }, 0), Err(TransportError::NotPlaying));
        // It has stopped for the next action too.
        assert_eq!(ending.apply(Stop, 2 * SECOND), Err(TransportError::NotPlaying));
        let again = ending.apply(Play, 2 * SECOND).unwrap();
        assert_eq!(
            again.position_at(3 * SECOND),
            Samples(2 * SECOND as i64),
            "on from where it stopped"
        );
    }

    #[test]
    fn a_jump_out_of_a_loop_on_its_end_lands_there_and_not_at_its_start() {
        let round = START
            .apply(SetLoopRange { start: 0.5, end: 1.0 }, 0)
            .and_then(|state| state.apply(SetLooping { on: true }, 0))
            .and_then(|state| state.apply(Play, 0))
            .unwrap();
        // Its third time round ends on frame 96,000.
        let out = round
            .apply(
                LocateAt {
                    seconds: 4.0,
                    at: 2 * SECOND,
                },
                60_000,
            )
            .unwrap();
        assert_eq!(out.loop_jump_in(60_000, 73_000), Some(72_000), "round once more before");
        assert_eq!(out.position_at(2 * SECOND), Samples(4 * 48_000));
        assert_eq!(out.loop_jump_in(2 * SECOND - DECLICK_FRAMES, 4 * SECOND), None);
    }

    #[test]
    fn stop_stays_where_the_playhead_got_to() {
        let stopped = playing().apply(Stop, SECOND).unwrap();
        assert!(!stopped.playing);
        assert_eq!(stopped.position_at(10 * SECOND), Samples(48_000), "a stopped transport stays put");
    }

    #[test]
    fn stop_is_refused_when_stopped() {
        assert_eq!(START.apply(Stop, 0), Err(TransportError::NotPlaying));
    }

    #[test]
    fn seek_moves_the_playhead_to_the_nearest_sample_playing_or_not() {
        assert_eq!(
            START.apply(Seek { seconds: 0.5 }, 0).unwrap().position_at(99),
            Samples(24_000),
            "stopped: there now"
        );
        let sought = playing().apply(Seek { seconds: 2.0 }, SECOND).unwrap();
        assert!(sought.playing);
        // Playing: the old place plays on while it's faded out, then the
        // new place, as far past its target as the old played on.
        let fade = DECLICK_FRAMES as i64;
        assert_eq!(sought.position_at(SECOND + 10), Samples(48_010), "the old place, fading");
        assert_eq!(sought.position_at(SECOND + DECLICK_FRAMES - 1), Samples(48_000 + fade - 1));
        assert_eq!(sought.position_at(SECOND + DECLICK_FRAMES), Samples(96_000 + fade), "landed");
        assert_eq!(sought.position_at(SECOND + DECLICK_FRAMES + 10), Samples(96_000 + fade + 10));
        assert_eq!(sought.locate_in(SECOND, SECOND + 512), Some(SECOND + DECLICK_FRAMES));
    }

    #[test]
    fn the_meter_is_set_to_any_a_bar_can_have_and_refused_otherwise() {
        let six_eight = START
            .apply(
                SetMeter {
                    numerator: 6,
                    denominator: 8,
                },
                0,
            )
            .unwrap();
        assert_eq!(
            six_eight.meter,
            Meter {
                numerator: 6,
                denominator: 8
            }
        );
        assert_eq!(START.meter, Meter::COMMON, "4/4 until one is set");
        for (numerator, denominator) in [(0, 4), (65, 4), (3, 0), (3, 6), (3, 128)] {
            assert_eq!(
                START.apply(SetMeter { numerator, denominator }, 0),
                Err(TransportError::MeterNotPlayable { numerator, denominator }),
                "{numerator}/{denominator}"
            );
        }
        assert!(
            START
                .apply(
                    SetMeter {
                        numerator: 64,
                        denominator: 1
                    },
                    0
                )
                .is_ok()
                && START
                    .apply(
                        SetMeter {
                            numerator: 1,
                            denominator: 64
                        },
                        0
                    )
                    .is_ok()
        );
    }

    #[test]
    fn the_loop_is_active_only_while_playing_round_it() {
        let ranged = START.apply(SetLoopRange { start: 1.0, end: 2.0 }, 0).unwrap();
        let looping = ranged.apply(SetLooping { on: true }, 0).unwrap();
        assert_eq!(looping.active_loop(), None, "stopped");
        let range = LoopRange {
            start: Samples(48_000),
            end: Samples(96_000),
        };
        assert_eq!(looping.apply(Play, 0).unwrap().active_loop(), Some(range));
        assert_eq!(ranged.apply(Play, 0).unwrap().active_loop(), None, "playing, not looping");
    }

    #[test]
    fn a_seek_taken_back_never_lands() {
        let sought = playing().apply(Seek { seconds: 2.0 }, SECOND).unwrap();
        let kept = sought.apply(CancelSeek, SECOND + 5).unwrap();
        assert_eq!(kept.locating, None);
        assert_eq!(
            kept.position_at(SECOND + DECLICK_FRAMES + 10),
            Samples(48_000 + DECLICK_FRAMES as i64 + 10),
            "the old place plays on"
        );
        assert_eq!(START.apply(CancelSeek, 0), Ok(START), "nothing to take back: nothing done");
    }

    #[test]
    fn seek_now_moves_at_once_while_playing() {
        let cut = playing().apply(SeekNow { seconds: 2.0 }, SECOND).unwrap();
        assert_eq!(
            (cut.locating, cut.position_at(SECOND), cut.position_at(SECOND + 10)),
            (None, Samples(96_000), Samples(96_010))
        );
    }

    #[test]
    fn stopping_mid_locate_stops_at_its_target_and_a_second_seek_takes_over() {
        let sought = playing().apply(Seek { seconds: 2.0 }, SECOND).unwrap();
        let stopped = sought.apply(Stop, SECOND + 5).unwrap();
        assert_eq!(
            (stopped.playing, stopped.position_at(SECOND + 999), stopped.locating),
            (false, Samples(96_000), None)
        );
        let again = sought.apply(Seek { seconds: 3.0 }, SECOND + 5).unwrap();
        assert_eq!(again.position_at(SECOND + 5), Samples(48_005), "still the old place");
        assert_eq!(
            again.position_at(SECOND + 5 + DECLICK_FRAMES),
            Samples(144_000 + DECLICK_FRAMES as i64),
            "the newer target"
        );
        let landed = sought.apply(SetMetronome { on: false }, SECOND + 500).unwrap();
        assert_eq!(
            (landed.locating, landed.position_at(SECOND + 500)),
            (None, Samples(96_500)),
            "landed (at 96,128 on its 128th frame), re-anchored"
        );
    }

    #[test]
    fn seek_is_refused_off_the_timeline() {
        for seconds in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(
                matches!(START.apply(Seek { seconds }, 0), Err(TransportError::NotOnTheTimeline { .. })),
                "{seconds}"
            );
        }
    }

    #[test]
    fn a_tempo_change_keeps_the_position_and_changes_the_beat() {
        let faster = playing().apply(SetTempo { bpm: 240.0 }, SECOND).unwrap();
        assert_eq!(faster.position_at(SECOND), Samples(48_000));
        assert_eq!(faster.samples_per_beat(), 12_000.0);
        assert_eq!(faster.beats(Samples(48_000)), Beats(4.0));
        assert_eq!(START.samples_per_beat(), 24_000.0, "120 bpm at 48 kHz");
    }

    #[test]
    fn a_tempo_outside_the_range_is_refused() {
        for bpm in [5.0, 401.0, f64::NAN] {
            assert!(
                matches!(START.apply(SetTempo { bpm }, 0), Err(TransportError::TempoOutOfRange { .. })),
                "{bpm}"
            );
        }
        assert!(START.apply(SetTempo { bpm: MIN_BPM }, 0).is_ok() && START.apply(SetTempo { bpm: MAX_BPM }, 0).is_ok());
    }

    #[test]
    fn a_loop_range_is_set_in_samples() {
        let set = START.apply(SetLoopRange { start: 1.0, end: 2.0 }, 0).unwrap();
        assert_eq!(
            set.loop_range,
            Some(LoopRange {
                start: Samples(48_000),
                end: Samples(96_000)
            })
        );
        assert!(!set.looping, "setting a range doesn't turn looping on");
    }

    #[test]
    fn a_loop_range_too_short_or_off_the_timeline_is_refused() {
        assert_eq!(
            START.apply(SetLoopRange { start: 2.0, end: 1.0 }, 0),
            Err(TransportError::LoopTooShort { start: 2.0, end: 1.0 })
        );
        assert_eq!(
            START.apply(SetLoopRange { start: 1.0, end: 1.001 }, 0),
            Err(TransportError::LoopTooShort { start: 1.0, end: 1.001 })
        );
        assert!(matches!(
            START.apply(SetLoopRange { start: -1.0, end: 1.0 }, 0),
            Err(TransportError::NotOnTheTimeline { .. })
        ));
        assert!(matches!(
            START.apply(SetLoopRange { start: 0.0, end: f64::NAN }, 0),
            Err(TransportError::NotOnTheTimeline { .. })
        ));
    }

    #[test]
    fn looping_goes_round_the_range() {
        let looping = START
            .apply(SetLoopRange { start: 1.0, end: 2.0 }, 0)
            .unwrap()
            .apply(SetLooping { on: true }, 0)
            .unwrap()
            .apply(Play, 0)
            .unwrap();
        assert_eq!(looping.position_at(2 * SECOND - 1), Samples(96_000 - 1));
        assert_eq!(
            looping.position_at(2 * SECOND),
            Samples(48_000),
            "the end jumps back to the start, on the frame"
        );
        assert_eq!(looping.position_at(3 * SECOND + 5), Samples(48_005), "and again");
        assert_eq!(looping.loop_jump_in(0, 2 * SECOND), None, "the end belongs to the next span");
        assert_eq!(looping.loop_jump_in(0, 2 * SECOND + 1), Some(2 * SECOND));
        assert_eq!(looping.loop_jump_in(2 * SECOND, 4 * SECOND), Some(3 * SECOND));
    }

    #[test]
    fn playing_from_past_the_loop_never_comes_back() {
        let past = START
            .apply(SetLoopRange { start: 1.0, end: 2.0 }, 0)
            .unwrap()
            .apply(SetLooping { on: true }, 0)
            .unwrap()
            .apply(Seek { seconds: 3.0 }, 0)
            .unwrap()
            .apply(Play, 0)
            .unwrap();
        assert_eq!(past.position_at(SECOND), Samples(4 * 48_000));
        assert_eq!(past.loop_jump_in(0, 10 * SECOND), None);
    }

    #[test]
    fn looping_off_plays_straight_through() {
        let on = START
            .apply(SetLoopRange { start: 0.0, end: 1.0 }, 0)
            .unwrap()
            .apply(SetLooping { on: true }, 0)
            .unwrap();
        let off = on.apply(SetLooping { on: false }, 0).unwrap().apply(Play, 0).unwrap();
        assert_eq!(off.position_at(2 * SECOND), Samples(96_000));
    }

    #[test]
    fn looping_on_is_refused_without_a_range() {
        assert_eq!(START.apply(SetLooping { on: true }, 0), Err(TransportError::NoLoopRange));
        assert!(START.apply(SetLooping { on: false }, 0).is_ok());
    }

    #[test]
    fn the_metronome_turns_on_and_off() {
        const { assert!(START.metronome, "on to start with") };
        assert!(!START.apply(SetMetronome { on: false }, 0).unwrap().metronome);
    }

    #[test]
    fn every_error_says_what_went_wrong() {
        assert_eq!(TransportError::NotPlaying.to_string(), "not playing");
        assert_eq!(
            TransportError::TempoOutOfRange { bpm: 5.0 }.to_string(),
            "5 bpm is outside 20 to 400 bpm"
        );
    }

    #[test]
    fn actions_are_plain_json() {
        let seek: TransportAction = serde_json::from_str(r#"{"action":"seek","seconds":8}"#).unwrap();
        assert_eq!(seek, Seek { seconds: 8.0 });
        assert_eq!(serde_json::to_string(&Play).unwrap(), r#"{"action":"play"}"#);
        assert_eq!(
            serde_json::to_string(&SetLooping { on: true }).unwrap(),
            r#"{"action":"set_looping","on":true}"#
        );
        assert!(serde_json::from_str::<TransportAction>(r#"{"action":"explode"}"#).is_err());
        let refused = serde_json::to_string(&TransportError::NotPlaying).unwrap();
        assert_eq!(refused, r#"{"error":"not_playing"}"#);
    }

    #[test]
    fn the_state_is_plain_json_and_a_zero_rate_is_refused_reading_it() {
        let json = serde_json::to_string(&START).unwrap();
        assert_eq!(serde_json::from_str::<TransportState>(&json).unwrap(), START);
        let zero = json.replace("\"rate\":48000", "\"rate\":0");
        assert!(serde_json::from_str::<TransportState>(&zero).is_err());
    }

    #[test]
    fn the_schema_lists_every_action_with_its_description() {
        let schema: String = serde_json::to_string(&action_schema()).unwrap();
        for (name, about) in [
            ("play", "Start playback"),
            ("stop", "Stop playback"),
            ("seek", "Move the playhead"),
            ("set_tempo", "Set the tempo"),
            ("set_loop_range", "Set the stretch to loop"),
            ("set_looping", "Turn looping on or off"),
            ("set_metronome", "Turn the metronome"),
        ] {
            assert!(schema.contains(name) && schema.contains(about), "{name} is missing from {schema}");
        }
    }

    /// A locate on a block: playing, it's under way to land on the first
    /// block from its frame (never before the frame it's sent on), no fade;
    /// stopped, it's there now. For a block, one due by its start lands on
    /// its start, one due inside it waits for the next, others are as they
    /// are.
    #[test]
    fn a_locate_on_a_block_waits_for_a_block_to_start() {
        let playing = START.apply(Play, 0).unwrap();
        let going = playing.apply(LocateOnBlock { seconds: 1.0, from: 700 }, 500).unwrap();
        let locate = going.locating.unwrap();
        assert_eq!((locate.at, locate.to, locate.on_block), (700, Samples(48_000), true));
        assert_eq!(
            playing
                .apply(LocateOnBlock { seconds: 1.0, from: 100 }, 500)
                .unwrap()
                .locating
                .unwrap()
                .at,
            500,
            "never before now"
        );
        assert_eq!(
            locate.for_block(512, 768),
            Locate { at: 768, ..locate },
            "due inside: the next block's start"
        );
        assert_eq!(
            locate.for_block(768, 1024),
            Locate { at: 768, ..locate },
            "due by the start: this block's"
        );
        assert_eq!(locate.for_block(256, 512), locate, "not yet due");
        let plain = Locate {
            at: 600,
            to: Samples(0),
            on_block: false,
            stops: false,
            rate: None,
        };
        assert_eq!(plain.for_block(512, 768), plain, "a fading locate lands where it is due");
        let stopped = START.apply(LocateOnBlock { seconds: 2.0, from: 9_000 }, 0).unwrap();
        assert_eq!((stopped.anchor, stopped.locating), (Samples(96_000), None));
        // On a block: waiting, then landed once (anchored on the block's start).
        assert_eq!(going.on_block(512, 768).locating.unwrap().at, 768);
        let landed = going.on_block(768, 1024);
        assert_eq!((landed.locating, landed.anchor, landed.anchor_clock), (None, Samples(48_000), 768));
        assert_eq!(landed.position_at(1_000), Samples(48_232));
        assert_eq!(landed.on_block(1024, 1280), landed, "done: nothing more");
    }

    /// A new play rate on a frame: the playhead goes on from where it is,
    /// that much faster from there, never faded; attached to a locate on a
    /// block it comes with it; taken back, or not playing, nothing waits.
    #[test]
    fn a_play_rate_put_for_a_frame_changes_nothing_but_the_speed_from_there() {
        let playing = START.apply(Play, 0).unwrap();
        let nudged = playing.apply(SetPlayRateAt { rate: 1.5, at: 1_000 }, 100).unwrap();
        assert!(!nudged.locating.unwrap().fades());
        assert_eq!([999, 1_000, 1_100].map(|clock| nudged.position_at(clock).0), [999, 1_000, 1_150]);
        assert_eq!(nudged.left_by(999), None);
        let after = nudged.left_by(1_000).unwrap();
        assert_eq!((after.play_rate, after.locating, after.playing), (1.5, None, true));
        assert_eq!(nudged.on_block(1_024, 1_280), after);
        assert_eq!(nudged.apply(CancelSeek, 200).unwrap().position_at(1_100), Samples(1_100));
        // The set goes to its next song: from its first frame.
        let going = playing.apply(LocateOnBlock { seconds: 1.0, from: 700 }, 500).unwrap();
        let slower = going.apply(SetPlayRateAt { rate: 0.5, at: 0 }, 500).unwrap();
        let landed = slower.on_block(768, 1_024);
        assert_eq!((landed.play_rate, landed.position_at(868)), (0.5, Samples(48_050)));
        assert_eq!(slower.play_rate, 1.0, "not before");
        assert_eq!(
            START.apply(SetPlayRateAt { rate: 0.5, at: 9 }, 0).unwrap().play_rate,
            0.5,
            "stopped: at once"
        );
        assert_eq!(
            playing.apply(SetPlayRateAt { rate: 9.0, at: 9 }, 0),
            Err(TransportError::PlayRateOutOfRange { rate: 9.0 })
        );
    }
}
