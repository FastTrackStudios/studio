//! Following an outside clock, or leading one: what the transport keeps in
//! time with when it isn't its own master.
//!
//! - [`Mode`]: who is master. Studio on its own ([`Mode::Free`]), Studio
//!   following a [`Source`] (MIDI beat clock, MIDI Time Code, LTC, Art-Net
//!   timecode, an Ableton Link session, another Studio leading on the
//!   network), or Studio leading others through [`Output`]s.
//! - [`Link`]: the mode, the offset between the outside clock and the
//!   song, and the frame rate timecode is read and written at; with its
//!   actions ([`LinkAction`]) and rule ([`Link::apply`]).
//! - [`Lock`]: whether a source is being followed, derived from when it
//!   was last heard ([`Link::lock_at`]), never stored.
//! - [`Arrangement`]: the outside player's arrangement (its tempo map, where
//!   each song sits, the note held through each), and [`Place`]: what a
//!   position it says is (a song and where in it, between songs, or not
//!   known). [`Following`]: what following reads now, for a screen or an
//!   agent.
//!
//! Shaped by the two libraries beside it: `timecode` (the decoders and
//! encoders of MTC, LTC, Art-Net timecode and MIDI beat clock, whose frame
//! rates are [`FrameRate`] here, and whose "lost after 250 ms" is
//! [`LOST_AFTER_MS`]), and `transport-sync` (keeping several transports
//! playing as one: the shared clock and drift correction a follower runs).
//! The Link modes are old Studio's `daw-sync` link engine's: Off, Puppet
//! (follow), Master (lead). Leading is offered only where old Studio could
//! send: Link, another Studio's lead port (`lead/play`, port 4142), Art-Net
//! timecode (`artnet_timecode_packet`) and LTC (`encode_ltc_audio`); old
//! Studio never sent MIDI clock or MTC, this one does (`midi-sync`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod arrangement;

use alloc::{string::String, vec::Vec};

pub use arrangement::{Arrangement, ArrangementError, NotKnown, OutsideSong, POINTER_BEATS, Place, TempoPoint};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A source not heard from for this long is lost: the frames just stop
/// arriving when it stops (`timecode`'s `LOST_AFTER`).
pub const LOST_AFTER_MS: f64 = 250.0;

/// Frames per second, as the three timecode formats name them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameRate {
    /// 24 fps, film.
    Film24,
    /// 25 fps, EBU.
    Ebu25,
    /// 29.97 fps drop-frame, NTSC.
    DropFrame2997,
    /// 30 fps, SMPTE non-drop.
    #[default]
    Smpte30,
}

impl FrameRate {
    /// The nominal frame count per second: what the frame *number* counts
    /// up to, which for drop-frame is 30, not 29.97.
    #[must_use]
    pub const fn frames_per_second(self) -> u32 {
        match self {
            Self::Film24 => 24,
            Self::Ebu25 => 25,
            Self::DropFrame2997 | Self::Smpte30 => 30,
        }
    }

    /// Real frames per second of wall time.
    #[must_use]
    pub fn fps(self) -> f64 {
        match self {
            Self::DropFrame2997 => 30.0 / 1.001,
            Self::Film24 | Self::Ebu25 | Self::Smpte30 => f64::from(self.frames_per_second()),
        }
    }

    /// The two-bit rate code MTC and Art-Net share: 0 = 24, 1 = 25,
    /// 2 = 29.97 drop, 3 = 30.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code & 0b11 {
            0 => Self::Film24,
            1 => Self::Ebu25,
            2 => Self::DropFrame2997,
            _ => Self::Smpte30,
        }
    }

    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Film24 => 0,
            Self::Ebu25 => 1,
            Self::DropFrame2997 => 2,
            Self::Smpte30 => 3,
        }
    }
}

/// An outside clock to follow.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// MIDI beat clock and Song Position Pointer from a MIDI input (what
    /// Ableton Live sends when its sync output is on). Gives tempo and
    /// position in beats.
    MidiClock { port: String },
    /// MIDI Time Code quarter frames from a MIDI input.
    Mtc { port: String },
    /// Linear timecode on an audio input channel, from 0.
    Ltc { channel: u32 },
    /// Art-Net timecode on the network (UDP port 6454).
    ArtNet,
    /// An Ableton Link session: tempo and beat phase; with `start_stop`,
    /// play and stop too.
    Link { start_stop: bool },
    /// Another Studio leading on the network.
    Studio,
    /// An outside player's own transport as Open Sound Control on a UDP
    /// port of this machine: its song time in beats (never wrapped), play
    /// and stop, tempo and time signature, each message stamped by the
    /// sender's clock (`midi-sync`'s `osc`; Ableton Live's "Studio
    /// Follow" device sends it).
    Osc { port: u16 },
}

/// Somewhere Studio's own clock goes when it leads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    /// Drive the Link session's beat and tempo (old `Master`); with
    /// `start_stop`, its play and stop too.
    Link { start_stop: bool },
    /// Lead other Studios on the network.
    Studio,
    /// Art-Net timecode, broadcast.
    ArtNet,
    /// Linear timecode on an audio output channel, from 0.
    Ltc { channel: u32 },
    /// MIDI beat clock, start, stop and Song Position Pointer to a MIDI output.
    MidiClock { port: String },
    /// MIDI Time Code quarter frames (and a full frame on a locate) to a MIDI output.
    Mtc { port: String },
}

/// Who is master.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    /// Studio keeps its own time, and tells no one.
    #[default]
    Free,
    /// An outside clock is master; Studio follows it.
    Follow { source: Source },
    /// Studio is master; these follow it.
    Lead { outputs: Vec<Output> },
}

/// Whether the source being followed is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lock {
    /// Nothing heard yet.
    Seeking,
    /// Heard within [`LOST_AFTER_MS`].
    Locked,
    /// Was locked and has gone quiet for a moment (a few frames or ticks):
    /// carried on where it would be, until [`LOST_AFTER_MS`].
    Riding,
    /// Was heard, and went quiet: stopped, or the cable came out. The
    /// transport holds where it is.
    Lost,
}

/// How the transport keeps time with the outside.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    pub mode: Mode,
    /// The song's time minus the outside clock's, in seconds: with
    /// timecode starting at 01:00:00:00 for the song's start, −3600.
    #[serde(default)]
    pub offset: f64,
    /// The rate timecode is read and written at.
    #[serde(default)]
    pub frame_rate: FrameRate,
    /// When the source was last heard, in this machine's clock (ms). A
    /// Measurement: set by whoever reads the source ([`Link::heard`]).
    #[serde(default)]
    pub heard_ms: Option<f64>,
    /// The outside player's arrangement, when following one: what turns
    /// its positions into songs of the set.
    #[serde(default)]
    pub arrangement: Option<Arrangement>,
    /// Where the outside player takes commands, when Studio is its remote
    /// as well as its follower: Studio's play, stop and seek go there, and
    /// its own engine moves only as the player is heard to.
    #[serde(default)]
    pub remote: Option<Remote>,
    /// Studio controls the remote now (else it only follows, the remote
    /// kept for when it controls again).
    #[serde(default)]
    pub controlling: bool,
    /// Let go of the outside player for now: Studio's transport is its own
    /// again (nothing sent, nothing heard moves it), the source, table and
    /// remote kept, so attaching again is at once.
    #[serde(default)]
    pub detached: bool,
    /// How late the outside player's sound is after the place it sends,
    /// ms: its output latency, when its messages don't count it (Ableton
    /// Live's Studio Follow stamps the buffer its audio thread works on).
    /// Following lines up what's heard from both: Studio's playhead runs
    /// ahead of the place heard by its own output latency less this.
    #[serde(default)]
    pub follow_offset_ms: f64,
}

/// The most a follow offset may be, ms: past a second it isn't a latency.
pub const FOLLOW_OFFSET_MAX_MS: f64 = 1_000.0;

/// Where an outside player takes commands: a host and a UDP port (Ableton
/// Live's Studio Follow device, `/studio/command`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Remote {
    pub host: String,
    pub port: u16,
}

/// Who moves the transport, as a person picks it (the mode selector):
/// Studio's own engine, Studio following an outside player, or following
/// and controlling it. Leading others is Studio's own engine too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Local,
    Follow,
    Remote,
}

/// The three ways of working with an outside player, as one switch (the
/// mode selector, `set_mode`): following it, following and controlling it
/// (Studio its remote), or detached (Studio's own transport, the player
/// left alone; the link kept, so going back is one move).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    Follow,
    Remote,
    Detached,
}

/// What following an outside clock reads now: whether it's heard, where it
/// says it is, the note held, and the place that is. A Measurement: read,
/// never stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Following {
    /// `None` when not following.
    pub lock: Option<Lock>,
    /// Whether the outside clock is playing.
    pub playing: bool,
    /// Where it says it is: beats (MIDI clock) or seconds (timecode) of its
    /// arrangement, as heard.
    pub position: Option<f64>,
    /// The song note held, if any.
    pub note: Option<u8>,
    /// What that position is; `None` with no arrangement.
    pub place: Option<Place>,
    /// Who moves the transport ([`Link::role`]).
    #[serde(default)]
    pub role: Role,
    /// Let go of for now ([`Link::detached`]): heard, not followed.
    #[serde(default)]
    pub detached: bool,
    /// A command sent to the outside player and not yet heard done.
    #[serde(default)]
    pub asked: bool,
    /// The last command sent was never heard done (the player isn't
    /// taking commands: its device not listening, or not reached).
    #[serde(default)]
    pub unheard: bool,
    /// A remote is known, so Studio can control it.
    #[serde(default)]
    pub remote_known: bool,
    /// Since the source was last heard, ms.
    #[serde(default)]
    pub quiet_ms: Option<f64>,
    /// How much later than the link's quickest the last message came, ms
    /// (OSC, whose messages are stamped).
    #[serde(default)]
    pub late_ms: Option<f64>,
    /// Studio's playhead minus where the source is, ms, while following
    /// a place in a song.
    #[serde(default)]
    pub error_ms: Option<f64>,
    /// How far Studio's play rate is pulled off 1 to keep with the
    /// source, ppm (+ faster), while following by rate (OSC).
    #[serde(default)]
    pub rate_ppm: Option<f64>,
    /// The seeks following has made since it started: one to start, then
    /// only when the source jumps or the gap grows past 50 ms.
    #[serde(default)]
    pub seeks: u32,
}

/// How following is going, at a glance (the mode indicator's dot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Nothing followed: Studio's own engine, or detached (grey).
    Off,
    /// Heard, in time, within [`ERROR_MS`] (green).
    Good,
    /// Heard, but late, riding a gap, off by more than [`ERROR_MS`], or a
    /// command not taken (amber).
    Late,
    /// Nothing heard yet, or lost (red).
    Lost,
}

/// A message older than this is late, ms (a few of Live's audio buffers).
pub const QUIET_MS: f64 = 50.0;
/// A link's own lateness past this is late, ms.
pub const LATE_MS: f64 = 20.0;
/// Following off by more than this is off, ms: the goal, a DMX frame.
pub const ERROR_MS: f64 = 23.0;

impl Following {
    /// Which of the three it is: anything not followed now (detached, or
    /// nothing followed) is detached.
    pub fn link_mode(&self) -> LinkMode {
        match (self.detached, self.role) {
            (true, _) | (_, Role::Local) => LinkMode::Detached,
            (false, Role::Follow) => LinkMode::Follow,
            (false, Role::Remote) => LinkMode::Remote,
        }
    }

    /// How it's going, from what it reads.
    pub fn health(&self) -> Health {
        let Some(lock) = self.lock.filter(|_| !self.detached && self.role != Role::Local) else {
            return Health::Off;
        };
        let over = |value: Option<f64>, limit: f64| value.is_some_and(|value| value.abs() > limit);
        match lock {
            Lock::Seeking | Lock::Lost => Health::Lost,
            Lock::Riding => Health::Late,
            // A command never heard done matters only to a remote (one
            // following sends none).
            Lock::Locked
                if over(self.quiet_ms, QUIET_MS)
                    || over(self.late_ms, LATE_MS)
                    || over(self.error_ms, ERROR_MS)
                    || (self.unheard && self.role == Role::Remote) =>
            {
                Health::Late
            }
            Lock::Locked => Health::Good,
        }
    }
}

impl Link {
    /// Whether the source is heard at `now_ms`; `None` when not following.
    pub fn lock_at(&self, now_ms: f64) -> Option<Lock> {
        match self.mode {
            Mode::Follow { .. } => Some(match self.heard_ms {
                None => Lock::Seeking,
                Some(heard) if now_ms - heard <= LOST_AFTER_MS => Lock::Locked,
                // Measured by the follower (frames or ticks late), not here.
                Some(_) => Lock::Lost,
            }),
            Mode::Free | Mode::Lead { .. } => None,
        }
    }

    /// The source was heard at `at_ms`. Nothing changes when not following.
    pub fn heard(&self, at_ms: f64) -> Link {
        let mut next = self.clone();
        if matches!(self.mode, Mode::Follow { .. }) {
            next.heard_ms = Some(at_ms);
        }
        next
    }

    /// Who moves the transport, detached or not.
    pub fn role(&self) -> Role {
        match (&self.mode, &self.remote) {
            (
                Mode::Follow {
                    source: Source::Osc { .. },
                },
                Some(_),
            ) if self.controlling => Role::Remote,
            (Mode::Follow { .. }, _) => Role::Follow,
            (Mode::Free | Mode::Lead { .. }, _) => Role::Local,
        }
    }

    /// Where Studio's play, stop and seek go now: the remote, unless
    /// detached.
    pub fn commands(&self) -> Option<&Remote> {
        (self.role() == Role::Remote && !self.detached)
            .then_some(self.remote.as_ref())
            .flatten()
    }

    /// Whether what's heard moves the transport now: following, attached.
    pub fn follows(&self) -> bool {
        self.role() != Role::Local && !self.detached
    }

    /// Where the song is when the outside clock says `outside` seconds.
    pub fn song_seconds(&self, outside: f64) -> f64 {
        outside + self.offset
    }

    /// The link after `action`, or why it's refused.
    pub fn apply(&self, action: &LinkAction) -> Result<Link, LinkError> {
        let mut next = self.clone();
        match action {
            LinkAction::FollowClock { source } => {
                if let Source::MidiClock { port } | Source::Mtc { port } = source
                    && port.trim().is_empty()
                {
                    return Err(LinkError::NoPort);
                }
                if let Source::Osc { port: 0 } = source {
                    return Err(LinkError::NoPort);
                }
                next.mode = Mode::Follow { source: source.clone() };
                // A new source is seeking until it's heard, and attached;
                // only an OSC source takes commands.
                next.heard_ms = None;
                next.detached = false;
                if !matches!(source, Source::Osc { .. }) {
                    next.remote = None;
                    next.controlling = false;
                }
            }
            LinkAction::LeadClock { outputs } => {
                if outputs.is_empty() {
                    return Err(LinkError::NothingToLead);
                }
                if outputs
                    .iter()
                    .any(|output| matches!(output, Output::MidiClock { port } | Output::Mtc { port } if port.trim().is_empty()))
                {
                    return Err(LinkError::NoPort);
                }
                for (n, output) in outputs.iter().enumerate() {
                    if outputs[..n].contains(output) {
                        return Err(LinkError::OutputTwice { output: output.clone() });
                    }
                }
                next.mode = Mode::Lead { outputs: outputs.clone() };
                next.heard_ms = None;
                next.remote = None;
                next.controlling = false;
                next.detached = false;
            }
            LinkAction::FreeClock => {
                next.mode = Mode::Free;
                next.heard_ms = None;
                next.remote = None;
                next.controlling = false;
                next.detached = false;
            }
            LinkAction::ControlRemote { remote, password } => {
                if let Some(remote) = remote {
                    unlocked(password.as_deref())?;
                    if !matches!(
                        self.mode,
                        Mode::Follow {
                            source: Source::Osc { .. }
                        }
                    ) {
                        return Err(LinkError::RemoteNeedsOsc);
                    }
                    if remote.host.trim().is_empty() || remote.port == 0 {
                        return Err(LinkError::NoRemote);
                    }
                }
                next.controlling = remote.is_some();
                next.remote = remote.clone();
            }
            LinkAction::SetRole { role, password } => match role {
                // Studio's own engine: what's followed is let go of, kept.
                Role::Local => next.detached = matches!(self.mode, Mode::Follow { .. }),
                Role::Follow => {
                    if !matches!(self.mode, Mode::Follow { .. }) {
                        return Err(LinkError::NothingFollowed);
                    }
                    next.detached = false;
                    next.controlling = false;
                }
                Role::Remote => {
                    unlocked(password.as_deref())?;
                    if !matches!(
                        self.mode,
                        Mode::Follow {
                            source: Source::Osc { .. }
                        }
                    ) {
                        return Err(LinkError::RemoteNeedsOsc);
                    }
                    if self.remote.is_none() {
                        return Err(LinkError::NoRemote);
                    }
                    next.detached = false;
                    next.controlling = true;
                }
            },
            LinkAction::SetMode {
                mode,
                port,
                host,
                remote_port,
                password,
            } => {
                return self.set_mode(*mode, *port, host.as_deref(), *remote_port, password.as_deref());
            }
            LinkAction::Detach => {
                if !matches!(self.mode, Mode::Follow { .. }) {
                    return Err(LinkError::NothingToDetach);
                }
                next.detached = true;
            }
            LinkAction::Attach => next.detached = false,
            LinkAction::ConnectAbleton {
                host,
                port,
                listen,
                seconds,
                password,
            } => {
                wait(*seconds)?;
                if password.is_some() {
                    unlocked(password.as_deref())?;
                }
                let remote = Remote {
                    host: String::from(host.trim()),
                    port: port.unwrap_or(COMMAND_PORT),
                };
                if remote.host.is_empty() || remote.port == 0 {
                    return Err(LinkError::NoRemote);
                }
                // Followed (listen only), Live's address kept; controlled
                // only with the password.
                let mut osc = self.apply(&LinkAction::FollowClock {
                    source: Source::Osc { port: *listen },
                })?;
                osc.remote = Some(remote);
                osc.controlling = false;
                return match password {
                    Some(_) => osc.apply(&LinkAction::SetRole {
                        role: Role::Remote,
                        password: password.clone(),
                    }),
                    None => Ok(osc),
                };
            }
            LinkAction::FindAbleton { seconds, .. } => wait(*seconds)?,
            LinkAction::SetClockOffset { seconds } => {
                if !seconds.is_finite() {
                    return Err(LinkError::NotATime { seconds: *seconds });
                }
                next.offset = *seconds;
            }
            LinkAction::SetFollowOffset { ms } => {
                if !ms.is_finite() || ms.abs() > FOLLOW_OFFSET_MAX_MS {
                    return Err(LinkError::NotALatency { ms: *ms });
                }
                next.follow_offset_ms = *ms;
                // Saved with the setlist's follow table, when there is one.
                if let Some(arrangement) = &mut next.arrangement {
                    arrangement.follow_offset_ms = *ms;
                }
            }
            LinkAction::SetFrameRate { rate } => next.frame_rate = *rate,
            LinkAction::SetArrangement { arrangement } => {
                if let Some(arrangement) = arrangement {
                    arrangement.check().map_err(|why| LinkError::Arrangement { why })?;
                }
                next.arrangement = arrangement.clone();
                // A table brings its follow offset with it.
                if let Some(arrangement) = arrangement {
                    next.follow_offset_ms = arrangement.follow_offset_ms;
                }
            }
        }
        Ok(next)
    }

    /// `set_mode`'s rule: one move to following, remote or detached, each
    /// keeping what it was given before (the OSC port heard on, the
    /// remote's host and port), so only the first move needs them.
    /// Detached keeps the link whole (nothing followed is no change).
    fn set_mode(
        &self,
        mode: LinkMode,
        port: Option<u16>,
        host: Option<&str>,
        remote_port: Option<u16>,
        password: Option<&str>,
    ) -> Result<Link, LinkError> {
        if mode == LinkMode::Remote {
            unlocked(password)?;
        }
        if mode == LinkMode::Detached {
            if port.is_some() || host.is_some() || remote_port.is_some() {
                return Err(LinkError::NothingToSetDetached);
            }
            let mut next = self.clone();
            next.detached = matches!(self.mode, Mode::Follow { .. });
            return Ok(next);
        }
        // The source: an OSC port given, else what's followed now.
        let mut next = match port {
            Some(port)
                if self.mode
                    != (Mode::Follow {
                        source: Source::Osc { port },
                    }) =>
            {
                self.apply(&LinkAction::FollowClock {
                    source: Source::Osc { port },
                })?
            }
            _ if matches!(self.mode, Mode::Follow { .. }) => self.clone(),
            _ => return Err(LinkError::NothingFollowed),
        };
        // A remote given (whole or a part of the one kept) is kept, for
        // remote now or later.
        if host.is_some() || remote_port.is_some() {
            if !matches!(
                next.mode,
                Mode::Follow {
                    source: Source::Osc { .. }
                }
            ) {
                return Err(LinkError::RemoteNeedsOsc);
            }
            let kept = next.remote.clone();
            let remote = Remote {
                host: host
                    .map(String::from)
                    .or_else(|| kept.as_ref().map(|kept| kept.host.clone()))
                    .unwrap_or_default(),
                port: remote_port.or_else(|| kept.as_ref().map(|kept| kept.port)).unwrap_or(0),
            };
            if remote.host.trim().is_empty() || remote.port == 0 {
                return Err(LinkError::NoRemote);
            }
            next.remote = Some(remote);
        }
        next.apply(&LinkAction::SetRole {
            role: match mode {
                LinkMode::Follow | LinkMode::Detached => Role::Follow,
                LinkMode::Remote => Role::Remote,
            },
            password: password.map(String::from),
        })
    }
}

/// Everything anyone can do to how the transport keeps time with the
/// outside. As JSON `{"action": "follow_clock", "source": {"kind": "mtc", "port": "IAC"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LinkAction {
    /// Follow an outside clock.
    FollowClock { source: Source },
    /// Lead others through these.
    LeadClock { outputs: Vec<Output> },
    /// Keep Studio's own time, following and leading nothing.
    FreeClock,
    /// The song's time minus the outside clock's, in seconds.
    SetClockOffset { seconds: f64 },
    /// How late the outside player's sound is after the place it sends,
    /// ms (its output latency): what's heard from Studio is lined up with
    /// what's heard from it.
    SetFollowOffset { ms: f64 },
    /// The rate timecode is read and written at.
    SetFrameRate { rate: FrameRate },
    /// The outside player's arrangement (read from its file), or none.
    SetArrangement {
        #[serde(default)]
        arrangement: Option<Arrangement>,
    },
    /// Control the outside player followed over OSC as well (Studio its
    /// remote: play, stop and seek go there), or no longer (`None`).
    /// Controlling it needs [`REMOTE_PASSWORD`]; letting go doesn't.
    ControlRemote {
        #[serde(default)]
        remote: Option<Remote>,
        #[serde(default)]
        password: Option<String>,
    },
    /// Who moves the transport (the mode selector): Studio's own engine
    /// (what's followed let go of, kept), following, or following and
    /// controlling the remote kept.
    /// Role remote (Studio sends play, stop and seek to Live) needs
    /// `password` ([`REMOTE_PASSWORD`]); following and local don't.
    #[serde(rename = "set_link_role")]
    SetRole {
        role: Role,
        #[serde(default)]
        password: Option<String>,
    },
    /// One move between following, remote and detached (the mode
    /// selector). `port`: the UDP port the player's OSC is heard on;
    /// `host` and `remote_port`: where it takes commands. Each is kept, so
    /// it's given once and every later switch is just the mode.
    /// `set_link_mode` on the wire (`workspace.set_mode` has the name).
    #[serde(rename = "set_link_mode")]
    SetMode {
        mode: LinkMode,
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        remote_port: Option<u16>,
        /// Remote needs [`REMOTE_PASSWORD`].
        #[serde(default)]
        password: Option<String>,
    },
    /// Let go of the outside player for now: Studio's own transport again,
    /// the link kept.
    Detach,
    /// Follow (and control) it again: Studio goes where it is.
    Attach,
    /// Studio Ableton Live's remote, by Live's address: Live's Studio Link
    /// is told where Studio is (`/studio/hello`, to `port`), Studio follows
    /// it over OSC on `listen` and controls it, and the answer comes once
    /// Live's transport is heard (role remote, locked), within `seconds`
    /// ([`Connected`]). Refused, nothing changes.
    ConnectAbleton {
        /// Live's computer: an address or a name.
        host: String,
        /// Where Studio Link takes commands; none, each of
        /// [`COMMAND_PORTS`], and the one Live answers on.
        #[serde(default)]
        port: Option<u16>,
        /// Where Studio hears Live's transport.
        #[serde(default = "default_follow_port")]
        listen: u16,
        /// How long to wait for Live's transport.
        #[serde(default = "default_connect_seconds")]
        seconds: f64,
        /// Control Live as well (role remote): [`REMOTE_PASSWORD`]. None,
        /// Studio follows Live and never sends it a command.
        #[serde(default)]
        password: Option<String>,
    },
    /// The Lives on this network with Studio Link: asked by a broadcast to
    /// `port` (none, each of [`COMMAND_PORTS`]), those that answer within
    /// `seconds` ([`FoundLive`]). Changes nothing.
    FindAbleton {
        #[serde(default)]
        port: Option<u16>,
        #[serde(default = "default_find_seconds")]
        seconds: f64,
    },
}

/// Where Studio Link takes commands: the first of these free on Live's
/// computer (Studio Link's `config.py` `COMMANDS`, the same list). A
/// connect or a find with no port tries each.
pub const COMMAND_PORTS: [u16; 4] = [9001, 47201, 47202, 47203];
/// Where Studio Link (and the Studio Follow device) take commands first.
pub const COMMAND_PORT: u16 = COMMAND_PORTS[0];

/// The ports a connect or a find tries: `port`, or else every one of
/// [`COMMAND_PORTS`].
pub fn command_ports(port: Option<u16>) -> Vec<u16> {
    port.map_or_else(|| COMMAND_PORTS.to_vec(), |port| Vec::from([port]))
}
/// Where Studio hears an outside player's transport over OSC.
pub const FOLLOW_PORT: u16 = 9000;
/// The longest a connect or a find waits, seconds.
pub const WAIT_MAX_SECONDS: f64 = 30.0;

fn default_follow_port() -> u16 {
    FOLLOW_PORT
}

fn default_connect_seconds() -> f64 {
    3.0
}

fn default_find_seconds() -> f64 {
    1.0
}

/// A connect done ([`LinkAction::ConnectAbleton`]): Live, where it was told
/// to send (Studio's own address on the way there), and how soon it was
/// heard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Connected {
    pub live: Remote,
    pub studio: Remote,
    pub heard_after_ms: f64,
}

/// A Live that answered [`LinkAction::FindAbleton`]: its address, its
/// computer's name, its version, and where it sends now (none until a
/// Studio said hello).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FoundLive {
    pub live: Remote,
    pub name: String,
    pub version: String,
    pub sends_to: Option<Remote>,
    /// Why it sends no transport though told where: "Studio Follow is on
    /// Main" (the device on Live's Main track is the source instead, and
    /// sends wherever it was set up to).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<String>,
}

/// Why a link action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LinkError {
    #[error("a MIDI or OSC source, or a MIDI output, needs a port")]
    NoPort,
    #[error("leading needs somewhere to send the clock")]
    NothingToLead,
    #[error("{output:?} is named twice")]
    OutputTwice { output: Output },
    #[error("{seconds} isn't a time")]
    NotATime { seconds: f64 },
    #[error("{ms} ms isn't an output latency (within a second either way)")]
    NotALatency { ms: f64 },
    #[error("the arrangement can't be followed: {why}")]
    Arrangement { why: ArrangementError },
    #[error("only an outside player followed over OSC takes commands")]
    RemoteNeedsOsc,
    #[error("a remote needs a host and a port")]
    NoRemote,
    #[error("controlling Live (role remote) is locked: give the password (password=...). Ignition stays following, sending Live nothing")]
    RemoteLocked,
    #[error("there's nothing followed to let go of")]
    NothingToDetach,
    #[error("nothing is followed: follow an outside clock first")]
    NothingFollowed,
    #[error("detached takes no port or remote: give them with follow or remote")]
    NothingToSetDetached,
    #[error("the set has no song there")]
    NoSongThere,
    #[error("{seconds} s isn't a wait (more than 0, at most 30)")]
    NotAWait { seconds: f64 },
    #[error("{host} has no address from here: {why}")]
    NoAddress { host: String, why: String },
    #[error(
        "Live at {host}:{port} sent no transport within {seconds} s{hint}. Is Live open with Studio Link picked in a Control \
         Surface slot, and do both computers' firewalls let UDP {port} (to Live) and {listen} (to Studio) through?"
    )]
    NotHeard {
        host: String,
        port: u16,
        listen: u16,
        seconds: f64,
        hint: String,
    },
}

/// The password that unlocks controlling Live (role remote): never entered
/// by connecting, a restart, or a remembered setup, only by a person who
/// gives it.
pub const REMOTE_PASSWORD: &str = "Ableton";

/// Whether `password` unlocks role remote.
fn unlocked(password: Option<&str>) -> Result<(), LinkError> {
    if password == Some(REMOTE_PASSWORD) {
        Ok(())
    } else {
        Err(LinkError::RemoteLocked)
    }
}

/// A connect's or a find's wait, seconds, if it is one.
fn wait(seconds: f64) -> Result<(), LinkError> {
    if seconds > 0.0 && seconds <= WAIT_MAX_SECONDS {
        Ok(())
    } else {
        Err(LinkError::NotAWait { seconds })
    }
}

/// The JSON Schema of [`LinkAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(LinkAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{string::ToString, vec};

    use super::*;

    fn mtc() -> Source {
        Source::Mtc {
            port: "IAC Bus 1".to_string(),
        }
    }

    fn after(link: &Link, action: LinkAction) -> Link {
        link.apply(&action).expect("allowed")
    }

    #[test]
    fn following_a_source_seeks_then_locks_then_loses_it() {
        let link = after(&Link::default(), LinkAction::FollowClock { source: mtc() });
        assert_eq!(link.mode, Mode::Follow { source: mtc() });
        assert_eq!(link.lock_at(0.0), Some(Lock::Seeking));
        let heard = link.heard(1_000.0);
        assert_eq!(heard.lock_at(1_200.0), Some(Lock::Locked));
        assert_eq!(heard.lock_at(1_300.0), Some(Lock::Lost));
        let other = after(&heard, LinkAction::FollowClock { source: Source::ArtNet });
        assert_eq!(other.lock_at(1_100.0), Some(Lock::Seeking), "a new source starts over");
    }

    #[test]
    fn following_midi_or_osc_needs_a_port() {
        for source in [
            Source::Mtc { port: " ".to_string() },
            Source::MidiClock { port: String::new() },
            Source::Osc { port: 0 },
        ] {
            assert_eq!(Link::default().apply(&LinkAction::FollowClock { source }), Err(LinkError::NoPort));
        }
        let action: LinkAction = serde_json::from_str(r#"{"action": "follow_clock", "source": {"kind": "osc", "port": 9000}}"#).unwrap();
        let link = after(&Link::default(), action);
        assert_eq!(
            link.mode,
            Mode::Follow {
                source: Source::Osc { port: 9000 }
            }
        );
        assert_eq!(link.lock_at(0.0), Some(Lock::Seeking));
    }

    #[test]
    fn leading_sends_to_each_output_once() {
        let outputs = vec![Output::Link { start_stop: true }, Output::Ltc { channel: 7 }];
        let link = after(&Link::default(), LinkAction::LeadClock { outputs: outputs.clone() });
        assert_eq!(link.mode, Mode::Lead { outputs });
        assert_eq!(link.lock_at(0.0), None, "a leader locks to nothing");
        assert_eq!(link.heard(5.0), link, "hearing changes nothing when leading");
    }

    #[test]
    fn leading_nowhere_or_somewhere_twice_is_refused() {
        assert_eq!(
            Link::default().apply(&LinkAction::LeadClock { outputs: vec![] }),
            Err(LinkError::NothingToLead)
        );
        assert_eq!(
            Link::default().apply(&LinkAction::LeadClock {
                outputs: vec![Output::ArtNet, Output::Studio, Output::ArtNet]
            }),
            Err(LinkError::OutputTwice { output: Output::ArtNet })
        );
    }

    #[test]
    fn free_follows_and_leads_nothing() {
        let link = after(&Link::default(), LinkAction::FollowClock { source: Source::Studio }).heard(3.0);
        let free = after(&link, LinkAction::FreeClock);
        assert_eq!((free.lock_at(3.0), free.heard_ms, free.mode), (None, None, Mode::Free));
    }

    #[test]
    fn the_offset_moves_the_song_against_the_clock() {
        let link = after(&Link::default(), LinkAction::SetClockOffset { seconds: -3_600.0 });
        assert_eq!(link.song_seconds(3_612.5), 12.5);
        assert!(matches!(
            Link::default().apply(&LinkAction::SetClockOffset { seconds: f64::NAN }),
            Err(LinkError::NotATime { .. })
        ));
        assert!(matches!(
            Link::default().apply(&LinkAction::SetClockOffset { seconds: f64::INFINITY }),
            Err(LinkError::NotATime { .. })
        ));
    }

    #[test]
    fn the_follow_offset_is_kept_and_saved_with_the_table() {
        let link = after(&Link::default(), LinkAction::SetFollowOffset { ms: 12.5 });
        assert_eq!((link.follow_offset_ms, link.arrangement), (12.5, None));
        for ms in [f64::NAN, f64::INFINITY, 1_000.5, -1_000.5] {
            assert!(
                matches!(
                    Link::default().apply(&LinkAction::SetFollowOffset { ms }),
                    Err(LinkError::NotALatency { .. })
                ),
                "{ms}"
            );
        }
        // With a table: written into it (the setlist's follow settings),
        // and a table given brings its own.
        let table = Arrangement {
            tempo: vec![TempoPoint {
                beats: 0.0,
                seconds: 0.0,
                bpm: 120.0,
            }],
            ..Arrangement::default()
        };
        let tabled = after(
            &Link::default(),
            LinkAction::SetArrangement {
                arrangement: Some(table.clone()),
            },
        );
        let set = after(&tabled, LinkAction::SetFollowOffset { ms: -4.0 });
        assert_eq!(set.arrangement.as_ref().map(|table| table.follow_offset_ms), Some(-4.0));
        let saved = Arrangement {
            follow_offset_ms: 9.0,
            ..table
        };
        assert_eq!(
            after(&set, LinkAction::SetArrangement { arrangement: Some(saved) }).follow_offset_ms,
            9.0
        );
        let action: LinkAction = serde_json::from_str(r#"{"action": "set_follow_offset", "ms": 11.6}"#).unwrap();
        assert_eq!(action, LinkAction::SetFollowOffset { ms: 11.6 });
    }

    #[test]
    fn the_frame_rate() {
        let link = after(&Link::default(), LinkAction::SetFrameRate { rate: FrameRate::Ebu25 });
        assert_eq!(link.frame_rate, FrameRate::Ebu25);
        for rate in [FrameRate::Film24, FrameRate::Ebu25, FrameRate::DropFrame2997, FrameRate::Smpte30] {
            assert_eq!(FrameRate::from_code(rate.code()), rate);
        }
        assert!((FrameRate::DropFrame2997.fps() - 29.97).abs() < 0.001);
        assert_eq!(FrameRate::DropFrame2997.frames_per_second(), 30);
    }

    fn pw() -> Option<String> {
        Some(REMOTE_PASSWORD.to_string())
    }

    fn ableton() -> Remote {
        Remote {
            host: "192.168.1.9".to_string(),
            port: 9001,
        }
    }

    #[test]
    fn a_remote_is_an_osc_source_controlled_too() {
        let osc = after(
            &Link::default(),
            LinkAction::FollowClock {
                source: Source::Osc { port: 9000 },
            },
        );
        assert_eq!((osc.role(), osc.commands()), (Role::Follow, None));
        let remote = after(
            &osc,
            LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw(),
            },
        );
        assert_eq!(
            (remote.role(), remote.commands(), remote.follows()),
            (Role::Remote, Some(&ableton()), true)
        );
        assert_eq!(
            after(
                &remote,
                LinkAction::ControlRemote {
                    remote: None,
                    password: None
                }
            )
            .role(),
            Role::Follow
        );
        let following = after(
            &remote,
            LinkAction::SetRole {
                role: Role::Follow,
                password: None,
            },
        );
        assert_eq!(
            (following.role(), &following.remote),
            (Role::Follow, &Some(ableton())),
            "following only keeps the remote"
        );
        assert_eq!(
            after(
                &following,
                LinkAction::SetRole {
                    role: Role::Remote,
                    password: pw()
                }
            ),
            remote
        );
        assert_eq!(
            osc.apply(&LinkAction::SetRole {
                role: Role::Remote,
                password: pw()
            }),
            Err(LinkError::NoRemote)
        );
        assert_eq!(
            Link::default().apply(&LinkAction::SetRole {
                role: Role::Follow,
                password: None
            }),
            Err(LinkError::NothingFollowed)
        );
        let local = after(
            &remote,
            LinkAction::SetRole {
                role: Role::Local,
                password: None,
            },
        );
        assert!(
            local.detached && local.commands().is_none() && !local.follows(),
            "local is detached, the link kept"
        );
        assert_eq!(
            after(
                &local,
                LinkAction::SetRole {
                    role: Role::Remote,
                    password: pw()
                }
            ),
            remote
        );
        assert_eq!(
            after(
                &Link::default(),
                LinkAction::SetRole {
                    role: Role::Local,
                    password: None
                }
            ),
            Link::default()
        );
        let midi = after(&Link::default(), LinkAction::FollowClock { source: mtc() });
        assert_eq!(
            midi.apply(&LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw()
            }),
            Err(LinkError::RemoteNeedsOsc)
        );
        assert_eq!(
            Link::default().apply(&LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw()
            }),
            Err(LinkError::RemoteNeedsOsc)
        );
        for bad in [
            Remote {
                host: " ".to_string(),
                port: 9001,
            },
            Remote {
                host: "voyager".to_string(),
                port: 0,
            },
        ] {
            assert_eq!(
                osc.apply(&LinkAction::ControlRemote {
                    remote: Some(bad),
                    password: pw()
                }),
                Err(LinkError::NoRemote)
            );
        }
        assert_eq!(Link::default().role(), Role::Local);
    }

    #[test]
    fn another_source_or_none_drops_the_remote() {
        let remote = after(
            &after(
                &Link::default(),
                LinkAction::FollowClock {
                    source: Source::Osc { port: 9000 },
                },
            ),
            LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw(),
            },
        );
        assert_eq!(after(&remote, LinkAction::FollowClock { source: mtc() }).remote, None);
        assert_eq!(
            after(
                &remote,
                LinkAction::FollowClock {
                    source: Source::Osc { port: 9002 }
                }
            )
            .remote,
            Some(ableton()),
            "another OSC port keeps it"
        );
        assert_eq!(after(&remote, LinkAction::FreeClock).remote, None);
        assert_eq!(
            after(
                &remote,
                LinkAction::LeadClock {
                    outputs: vec![Output::ArtNet]
                }
            )
            .remote,
            None
        );
    }

    #[test]
    fn detached_keeps_the_link_and_lets_go_of_the_transport() {
        let remote = after(
            &after(
                &Link::default(),
                LinkAction::FollowClock {
                    source: Source::Osc { port: 9000 },
                },
            ),
            LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw(),
            },
        );
        let detached = after(&remote, LinkAction::Detach);
        assert!(detached.detached);
        assert_eq!(
            (detached.role(), detached.commands(), detached.follows()),
            (Role::Remote, None, false),
            "the role kept, nothing sent or followed"
        );
        assert_eq!((&detached.mode, &detached.remote), (&remote.mode, &remote.remote));
        assert_eq!(after(&detached, LinkAction::Detach), detached, "twice is once");
        assert_eq!(after(&detached, LinkAction::Attach), remote);
        assert!(
            !after(
                &detached,
                LinkAction::FollowClock {
                    source: Source::Osc { port: 9000 }
                }
            )
            .detached,
            "following again is attached"
        );
        assert!(!after(&detached, LinkAction::FreeClock).detached);
        assert_eq!(Link::default().apply(&LinkAction::Detach), Err(LinkError::NothingToDetach));
        let midi = after(&Link::default(), LinkAction::FollowClock { source: mtc() });
        assert!(!after(&midi, LinkAction::Detach).follows(), "a MIDI clock is let go of too");
        let json: LinkAction =
            serde_json::from_str(r#"{"action": "control_remote", "remote": {"host": "192.168.1.9", "port": 9001}, "password": "Ableton"}"#)
                .unwrap();
        assert_eq!(
            json,
            LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw()
            }
        );
        assert_eq!(
            serde_json::from_str::<LinkAction>(r#"{"action": "detach"}"#).unwrap(),
            LinkAction::Detach
        );
    }

    fn set_mode(mode: LinkMode) -> LinkAction {
        LinkAction::SetMode {
            mode,
            port: None,
            host: None,
            remote_port: None,
            password: pw(),
        }
    }

    #[test]
    fn one_move_between_follow_remote_and_detached() {
        // From nothing: the first move names the port (and the remote).
        assert_eq!(Link::default().apply(&set_mode(LinkMode::Follow)), Err(LinkError::NothingFollowed));
        let json: LinkAction = serde_json::from_str(r#"{"action": "set_link_mode", "mode": "remote", "port": 9000, "host": "192.168.1.9", "remote_port": 9001, "password": "Ableton"}"#).unwrap();
        let remote = after(&Link::default(), json);
        assert_eq!(
            (&remote.mode, remote.role(), remote.commands(), remote.detached),
            (
                &Mode::Follow {
                    source: Source::Osc { port: 9000 }
                },
                Role::Remote,
                Some(&ableton()),
                false
            )
        );
        // Then every switch is the mode alone, each keeping the others' settings.
        let detached = after(&remote, set_mode(LinkMode::Detached));
        assert_eq!(
            (detached.detached, detached.follows(), detached.commands(), &detached.remote),
            (true, false, None, &Some(ableton())),
            "Ableton left alone, the link kept"
        );
        let following = after(&detached, set_mode(LinkMode::Follow));
        assert_eq!(
            (following.role(), following.detached, &following.remote, &following.mode),
            (Role::Follow, false, &Some(ableton()), &remote.mode)
        );
        assert_eq!(after(&following, set_mode(LinkMode::Remote)), remote, "back to remote: as it was");
        assert_eq!(
            after(&after(&remote, set_mode(LinkMode::Detached)), set_mode(LinkMode::Remote)),
            remote,
            "detached and back: as it was"
        );
        // A part of the remote changes that part; a new port follows it there.
        let moved = after(
            &remote,
            LinkAction::SetMode {
                mode: LinkMode::Remote,
                port: None,
                host: None,
                remote_port: Some(9005),
                password: pw(),
            },
        );
        assert_eq!(moved.remote, Some(Remote { port: 9005, ..ableton() }));
        let elsewhere = after(
            &remote,
            LinkAction::SetMode {
                mode: LinkMode::Follow,
                port: Some(9010),
                host: None,
                remote_port: None,
                password: pw(),
            },
        );
        assert_eq!(
            (&elsewhere.mode, elsewhere.role(), &elsewhere.remote),
            (
                &Mode::Follow {
                    source: Source::Osc { port: 9010 }
                },
                Role::Follow,
                &Some(ableton())
            )
        );
        // Refused: remote with none known, a remote off OSC, settings on detached.
        let osc = after(
            &Link::default(),
            LinkAction::SetMode {
                mode: LinkMode::Follow,
                port: Some(9000),
                host: None,
                remote_port: None,
                password: pw(),
            },
        );
        assert_eq!(osc.role(), Role::Follow);
        assert_eq!(osc.apply(&set_mode(LinkMode::Remote)), Err(LinkError::NoRemote));
        assert_eq!(
            osc.apply(&LinkAction::SetMode {
                mode: LinkMode::Remote,
                port: None,
                host: Some("voyager".to_string()),
                remote_port: None,
                password: pw()
            }),
            Err(LinkError::NoRemote),
            "a host needs a port"
        );
        let midi = after(&Link::default(), LinkAction::FollowClock { source: mtc() });
        assert_eq!(
            after(&midi, set_mode(LinkMode::Follow)).role(),
            Role::Follow,
            "any source can be followed"
        );
        assert_eq!(midi.apply(&set_mode(LinkMode::Remote)), Err(LinkError::RemoteNeedsOsc));
        assert_eq!(
            remote.apply(&LinkAction::SetMode {
                mode: LinkMode::Detached,
                port: Some(1),
                host: None,
                remote_port: None,
                password: pw()
            }),
            Err(LinkError::NothingToSetDetached)
        );
        assert_eq!(
            after(&Link::default(), set_mode(LinkMode::Detached)),
            Link::default(),
            "nothing followed: already Studio's own"
        );
        // What a screen reads it as.
        let reads = |link: &Link| {
            Following {
                role: link.role(),
                detached: link.detached,
                ..Following::default()
            }
            .link_mode()
        };
        assert_eq!(
            [reads(&remote), reads(&following), reads(&detached), reads(&Link::default())],
            [LinkMode::Remote, LinkMode::Follow, LinkMode::Detached, LinkMode::Detached]
        );
    }

    #[test]
    fn health_at_a_glance() {
        let good = Following {
            lock: Some(Lock::Locked),
            role: Role::Remote,
            quiet_ms: Some(4.0),
            late_ms: Some(1.0),
            error_ms: Some(0.3),
            ..Following::default()
        };
        assert_eq!(good.health(), Health::Good);
        assert_eq!(Following::default().health(), Health::Off, "Studio's own engine");
        assert_eq!(Following { detached: true, ..good }.health(), Health::Off, "detached");
        for late in [
            Following {
                quiet_ms: Some(80.0),
                ..good
            },
            Following {
                late_ms: Some(30.0),
                ..good
            },
            Following {
                error_ms: Some(-40.0),
                ..good
            },
            Following { unheard: true, ..good },
            Following {
                lock: Some(Lock::Riding),
                ..good
            },
        ] {
            assert_eq!(late.health(), Health::Late, "{late:?}");
        }
        for lost in [Lock::Seeking, Lock::Lost] {
            assert_eq!(Following { lock: Some(lost), ..good }.health(), Health::Lost);
        }
        assert_eq!(
            Following {
                role: Role::Follow,
                ..good
            }
            .health(),
            Health::Good,
            "following only"
        );
        assert_eq!(
            Following {
                role: Role::Follow,
                unheard: true,
                ..good
            }
            .health(),
            Health::Good,
            "following sends nothing: an old unheard command isn't late"
        );
    }

    #[test]
    fn as_json() {
        let action: LinkAction =
            serde_json::from_str(r#"{"action": "follow_clock", "source": {"kind": "mtc", "port": "IAC Bus 1"}}"#).unwrap();
        assert_eq!(action, LinkAction::FollowClock { source: mtc() });
        assert_eq!(
            serde_json::to_value(LinkError::NoPort).unwrap(),
            serde_json::json!({"error": "no_port"})
        );
        assert_eq!(
            Link::default().apply(&LinkAction::LeadClock {
                outputs: vec![Output::MidiClock { port: " ".into() }]
            }),
            Err(LinkError::NoPort),
            "a MIDI output needs its port"
        );
        let midi = vec![Output::MidiClock { port: "out:IAC".into() }, Output::Mtc { port: "out:IAC".into() }];
        assert!(Link::default().apply(&LinkAction::LeadClock { outputs: midi }).is_ok());
    }

    #[test]
    fn connecting_to_ableton_follows_it_and_controls_it_only_with_the_password() {
        let action: LinkAction = serde_json::from_str(r#"{"action": "connect_ableton", "host": " 192.168.1.9 "}"#).unwrap();
        assert_eq!(
            action,
            LinkAction::ConnectAbleton {
                host: " 192.168.1.9 ".into(),
                port: None,
                listen: 9000,
                seconds: 3.0,
                password: None
            }
        );
        let connected = after(&after(&Link::default(), LinkAction::FollowClock { source: mtc() }), action);
        assert_eq!(
            connected.mode,
            Mode::Follow {
                source: Source::Osc { port: 9000 }
            }
        );
        assert_eq!(
            (connected.role(), connected.commands(), &connected.remote),
            (Role::Follow, None, &Some(ableton())),
            "followed, listen only; the host trimmed"
        );
        // Already controlling, a connect (a reconnect) follows again.
        let controlling = after(
            &connected,
            LinkAction::SetRole {
                role: Role::Remote,
                password: pw(),
            },
        );
        let again = LinkAction::ConnectAbleton {
            host: "voyager".into(),
            port: Some(9101),
            listen: 9100,
            seconds: 0.5,
            password: None,
        };
        let again = after(&controlling, again);
        assert_eq!(
            (again.role(), again.commands(), &again.remote),
            (
                Role::Follow,
                None,
                &Some(Remote {
                    host: "voyager".into(),
                    port: 9101
                })
            )
        );
        let with = LinkAction::ConnectAbleton {
            host: "voyager".into(),
            port: Some(9101),
            listen: 9100,
            seconds: 0.5,
            password: pw(),
        };
        assert_eq!(
            after(&connected, with).commands(),
            Some(&Remote {
                host: "voyager".into(),
                port: 9101
            }),
            "the password: controlled"
        );
        let wrong = LinkAction::ConnectAbleton {
            host: "voyager".into(),
            port: None,
            listen: 9100,
            seconds: 0.5,
            password: Some("ableton".into()),
        };
        assert_eq!(connected.apply(&wrong), Err(LinkError::RemoteLocked));
    }

    #[test]
    fn role_remote_is_locked_behind_the_password() {
        let following = after(
            &Link::default(),
            LinkAction::ConnectAbleton {
                host: "192.168.1.9".into(),
                port: None,
                listen: 9000,
                seconds: 3.0,
                password: None,
            },
        );
        for password in [None, Some(String::new()), Some("ableton".to_string()), Some("Ableton ".to_string())] {
            let locked = [
                LinkAction::SetRole {
                    role: Role::Remote,
                    password: password.clone(),
                },
                LinkAction::SetMode {
                    mode: LinkMode::Remote,
                    port: None,
                    host: None,
                    remote_port: None,
                    password: password.clone(),
                },
                LinkAction::ControlRemote {
                    remote: Some(ableton()),
                    password: password.clone(),
                },
            ];
            for action in locked {
                assert_eq!(following.apply(&action), Err(LinkError::RemoteLocked), "{action:?}");
            }
        }
        let json: LinkAction = serde_json::from_str(r#"{"action": "set_link_role", "role": "remote"}"#).unwrap();
        assert_eq!(following.apply(&json), Err(LinkError::RemoteLocked), "no password on the wire");
        let json: LinkAction = serde_json::from_str(r#"{"action": "set_link_role", "role": "remote", "password": "Ableton"}"#).unwrap();
        assert_eq!(after(&following, json).commands(), Some(&ableton()));
        // Follow, detached, attach and local never need it and never control.
        for action in [
            LinkAction::SetRole {
                role: Role::Follow,
                password: None,
            },
            LinkAction::SetMode {
                mode: LinkMode::Follow,
                port: None,
                host: None,
                remote_port: None,
                password: None,
            },
            LinkAction::SetMode {
                mode: LinkMode::Detached,
                port: None,
                host: None,
                remote_port: None,
                password: None,
            },
            LinkAction::Detach,
            LinkAction::Attach,
            LinkAction::SetRole {
                role: Role::Local,
                password: None,
            },
        ] {
            assert_eq!(after(&following, action).commands(), None);
        }
    }

    #[test]
    fn a_connect_with_no_port_tries_the_list_in_order_and_an_explicit_port_only_itself() {
        assert_eq!(command_ports(None), vec![9001, 47201, 47202, 47203]);
        assert_eq!(command_ports(Some(9101)), vec![9101]);
    }

    #[test]
    fn a_connect_needs_a_host_ports_and_a_wait() {
        let connect = |host: &str, port, listen, seconds| {
            Link::default().apply(&LinkAction::ConnectAbleton {
                host: host.into(),
                port,
                listen,
                seconds,
                password: None,
            })
        };
        assert_eq!(connect(" ", None, 9000, 3.0), Err(LinkError::NoRemote));
        assert_eq!(connect("voyager", Some(0), 9000, 3.0), Err(LinkError::NoRemote));
        assert_eq!(connect("voyager", Some(9001), 0, 3.0), Err(LinkError::NoPort));
        for seconds in [0.0, -1.0, 31.0, f64::NAN] {
            assert!(
                matches!(connect("voyager", None, 9000, seconds), Err(LinkError::NotAWait { .. })),
                "{seconds}"
            );
        }
    }

    #[test]
    fn finding_lives_changes_nothing() {
        let remote = after(
            &after(
                &Link::default(),
                LinkAction::FollowClock {
                    source: Source::Osc { port: 9000 },
                },
            ),
            LinkAction::ControlRemote {
                remote: Some(ableton()),
                password: pw(),
            },
        );
        let find: LinkAction = serde_json::from_str(r#"{"action": "find_ableton"}"#).unwrap();
        assert_eq!(find, LinkAction::FindAbleton { port: None, seconds: 1.0 });
        assert_eq!(after(&remote, find), remote);
        assert!(matches!(
            remote.apply(&LinkAction::FindAbleton {
                port: Some(9001),
                seconds: 0.0
            }),
            Err(LinkError::NotAWait { .. })
        ));
    }

    #[test]
    fn not_heard_says_what_to_check() {
        let why = LinkError::NotHeard {
            host: "192.168.1.9".into(),
            port: 9001,
            listen: 9000,
            seconds: 3.0,
            hint: " (nothing listens there)".into(),
        };
        let said = why.to_string();
        assert!(
            said.starts_with("Live at 192.168.1.9:9001 sent no transport within 3 s (nothing listens there). Is Live open"),
            "{said}"
        );
        assert!(said.contains("UDP 9001 (to Live) and 9000 (to Studio)"), "{said}");
    }
}
