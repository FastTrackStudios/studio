//! Following another device's transport: the Synced and Follow modes
//! (`docs/devices-and-modes.md`), for a browser.
//!
//! A browser can't join the show's links (UDP, iroh), so the page carries
//! the leader's positions and the clock pings over a WebSocket, and the
//! engine does the rest with `transport-sync`, as the desktop follows
//! Ableton:
//! - **the show's clock**: each [`Exchange`] (a ping's four stamps) goes
//!   to a [`ClockEstimator`], which says how far the show's clock is from
//!   this engine's;
//! - **the leader**: its latest position ([`Leader`]), stamped in the
//!   show's clock;
//! - **the drift controller**: each block, this engine's place is compared
//!   with the leader's projected to now; it nudges the play rate (pitch
//!   kept, `KeepPitch`), locates when too far out, stops when the leader
//!   does.
//!
//! This engine's clock is its frames rendered, in microseconds
//! ([`WebEngine::clock_micros`](crate::WebEngine::clock_micros)), started at
//! the audio context's frame, so the page stamps its pings with
//! `context.currentTime`.

use serde::{Deserialize, Serialize};
use transport::{TransportAction, TransportState};
use transport_engine::TransportController;
use transport_sync::{AudioSnapshot, ClockEstimator, DriftConfig, DriftController, Follower, Position, TransportBackend};

/// One exchange with the show's clock, microseconds: `sent` and
/// `received` in this engine's clock, `there` and `answered` in the
/// show's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Exchange {
    pub sent: f64,
    pub there: f64,
    pub answered: f64,
    pub received: f64,
}

/// Where the leader's transport was, and when in the show's clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Leader {
    /// The playhead, seconds.
    pub seconds: f64,
    /// When, in the show's clock, microseconds.
    pub at_micros: f64,
    pub playing: bool,
    /// Playhead seconds per second.
    #[serde(default = "one")]
    pub rate: f64,
}

const fn one() -> f64 {
    1.0
}

/// How the following goes, for the page to show (the health chip).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Following {
    /// This engine behind the leader at the last step, seconds (negative: ahead).
    pub behind: Option<f64>,
    /// The round trip to the show's clock, ms.
    pub round_trip_ms: Option<f64>,
    /// The play rate the controller asked for.
    pub rate: f64,
}

pub(crate) struct Follow {
    clock: ClockEstimator,
    leader: Option<Position>,
    follower: Follower,
    behind: Option<f64>,
    rate: f64,
}

impl Default for Follow {
    fn default() -> Follow {
        Follow {
            clock: ClockEstimator::default(),
            leader: None,
            follower: Follower::new(DriftController::new(DriftConfig::following())),
            behind: None,
            rate: 1.0,
        }
    }
}

impl Follow {
    pub fn exchange(&mut self, exchange: Exchange) {
        self.clock
            .record(exchange.sent, exchange.there, exchange.answered, exchange.received);
    }

    /// Follow `leader` from now on, or nothing. Whether following ended.
    pub fn lead(&mut self, leader: Option<Leader>) -> bool {
        let ended = self.leader.is_some() && leader.is_none();
        if self.leader.is_none() {
            self.follower.reset();
        }
        self.leader = leader.map(|leader| Position {
            host_micros: leader.at_micros,
            playhead_seconds: leader.seconds,
            playrate: leader.rate,
            is_playing: leader.playing,
        });
        if ended {
            (self.behind, self.rate) = (None, 1.0);
        }
        ended
    }

    /// One step, before a block that starts at `now` (this engine's clock).
    pub fn step(&mut self, transport: &TransportController, now: f64) {
        let (Some(leader), Some(offset)) = (self.leader, self.clock.offset_micros()) else {
            return;
        };
        let side = Side {
            transport,
            state: transport.state(),
            now,
        };
        let ours = side.seconds();
        self.follower.tick(&side, &leader, offset, now);
        self.behind = Some(leader.at(now + offset) - ours);
        self.rate = transport.sent().play_rate;
    }

    pub fn report(&self) -> Option<Following> {
        self.leader?;
        Some(Following {
            behind: self.behind,
            round_trip_ms: self.clock.round_trip_micros().map(|micros| micros / 1000.0),
            rate: self.rate,
        })
    }
}

use transport::Transport as _;

/// This engine's transport as `transport-sync` drives one.
struct Side<'a> {
    transport: &'a TransportController,
    state: TransportState,
    /// This engine's clock at the next block's start, microseconds.
    now: f64,
}

impl Side<'_> {
    fn frame(&self) -> u64 {
        (self.now * f64::from(self.state.rate.hz()) / 1e6).round() as u64
    }

    fn seconds(&self) -> f64 {
        self.state.exact_at(self.frame()) / f64::from(self.state.rate.hz())
    }

    fn execute(&self, action: TransportAction) {
        // Refused only by its own rule (already playing, a rate out of
        // range): following asks again on the next step.
        let _ = self.transport.execute(action);
    }
}

impl TransportBackend for Side<'_> {
    fn snapshot(&self) -> Option<AudioSnapshot> {
        Some(AudioSnapshot {
            host_micros: self.now,
            playhead_seconds: self.seconds(),
            playrate: if self.state.playing { self.state.play_rate } else { 0.0 },
            sample_rate: f64::from(self.state.rate.hz()),
            is_playing: self.state.playing,
            ..AudioSnapshot::default()
        })
    }

    fn set_rate(&self, rate: f64) {
        self.execute(TransportAction::SetPlayRate {
            rate: rate.clamp(transport::MIN_PLAY_RATE, transport::MAX_PLAY_RATE),
        });
    }

    /// Lands on the next block (a worklet can't schedule further ahead):
    /// at `position` moved on by however late that is.
    fn locate_at(&self, at_micros: f64, position: f64, playing: bool, rate: f64) {
        let late = if playing { (self.now - at_micros) * 1e-6 * rate } else { 0.0 };
        self.execute(TransportAction::SeekNow {
            seconds: (position + late).max(0.0),
        });
        self.set_rate(rate);
        if playing && !self.state.playing {
            self.execute(TransportAction::Play);
        } else if !playing && self.state.playing {
            self.execute(TransportAction::Stop);
        }
    }

    fn stop(&self, position: f64) {
        if self.state.playing {
            self.execute(TransportAction::Stop);
        }
        self.execute(TransportAction::SeekNow {
            seconds: position.max(0.0),
        });
    }
}
