//! Drift correction: what to do about the difference between this
//! engine and the leader.
//!
//! Given this engine's latest [`AudioSnapshot`] and the leader's
//! [`Position`], both in one clock, [`DriftController::step`] answers:
//!
//! - **Locate** — far out (a start, a seek, a stall): be at the leader's
//!   place at a moment a little ahead, so the engine can land on it
//!   exactly instead of chasing it. Starting is a locate too.
//! - **Rate** — close: run a fraction of a percent fast or slow until the
//!   gap is gone. Proportional-integral: the proportional part closes a
//!   gap (a millisecond bleeds off in about a second at 0.1 % — well under
//!   anything audible, and no clicks, which a seek would make); the
//!   integral part learns the two devices' crystal mismatch (tens of ppm,
//!   constant), which a proportional loop alone would leave as a standing
//!   gap of mismatch × convergence. Clamped to ±`max_rate_deviation`.
//! - **Stop** — the leader stopped.
//! - **Hold** — nothing to do.
//!
//! Inside the deadband (a couple of samples) the rate goes back to the
//! leader's: the two sample clocks' own wander is the noise floor there,
//! and chasing it would only wobble.
//!
//! After a locate, the controller waits for a snapshot taken after it
//! landed before judging again — the engine's report of where it is lags
//! the command by a buffer or two.
//!
//! **Following an outside player** ([`DriftController::pull`],
//! [`DriftConfig::following`]): the gap is measured often and noisily (a
//! few ms of jitter on each reading), so it's smoothed first (an
//! interquartile mean, daw-sync's `RollingAverage`); the rate is held
//! within ±0.1 %, may go a little further only while a large gap is
//! pulled in, and glides (a slew limit) so no change is heard as pumping.

use crate::{AudioSnapshot, Position, RollingWindow};

/// The controller's tuning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriftConfig {
    /// A gap below this is left alone (seconds). 50 µs ≈ 2 samples at 48 kHz.
    pub deadband_seconds: f64,
    /// How long a gap takes to close by rate (seconds).
    pub convergence_seconds: f64,
    /// The furthest the rate moves from the leader's (0.01 = ±1 %).
    pub max_rate_deviation: f64,
    /// How long the integral takes to learn a standing mismatch (seconds;
    /// 0 turns it off).
    pub integral_seconds: f64,
    /// A gap above this is closed by a locate, not by rate (seconds).
    pub locate_threshold_seconds: f64,
    /// How far ahead a locate is scheduled (microseconds) — enough for the
    /// command to reach the audio thread before the moment it names.
    pub locate_lead_micros: f64,
    /// A leader position older than this is not followed (microseconds).
    pub max_position_age_micros: f64,
    /// The furthest the rate moves while pulling in a gap past
    /// [`pull_from_seconds`](Self::pull_from_seconds): more than it holds,
    /// for as long as the gap takes to close.
    pub pull_rate_deviation: f64,
    /// A gap past this is pulled in up to
    /// [`pull_rate_deviation`](Self::pull_rate_deviation) (seconds).
    pub pull_from_seconds: f64,
    /// The most the rate moves in a second (a rate fraction): a change of
    /// rate glides, never steps.
    pub rate_slew_per_second: f64,
    /// How long a gap past [`pull_from_seconds`](Self::pull_from_seconds)
    /// takes to close (seconds): pulled in quickly, then held gently.
    pub pull_convergence_seconds: f64,
    /// The most the rate moves in a second while pulling in a large gap
    /// (or coming back from one).
    pub pull_slew_per_second: f64,
    /// Gaps averaged before judging one (an interquartile mean of this
    /// many): the reading's jitter left out of the rate.
    pub smoothing: usize,
}

impl Default for DriftConfig {
    fn default() -> Self {
        Self {
            deadband_seconds: 50e-6,
            convergence_seconds: 1.0,
            max_rate_deviation: 0.01,
            integral_seconds: 4.0,
            locate_threshold_seconds: 0.020,
            locate_lead_micros: 60_000.0,
            max_position_age_micros: 2_000_000.0,
            pull_rate_deviation: 0.01,
            pull_from_seconds: f64::INFINITY,
            rate_slew_per_second: f64::INFINITY,
            pull_convergence_seconds: 1.0,
            pull_slew_per_second: f64::INFINITY,
            smoothing: 1,
        }
    }
}

impl DriftConfig {
    /// Following an outside player (Ableton Live over OSC, its place read
    /// every few ms, its clock mapped onto ours; two audio clocks tens of
    /// ppm apart), as close to the sample as it can: ±0.1 % held (under 2
    /// cents; in practice ±150 ppm, 95 % of the time), gliding at most
    /// 0.5 % a second, the proportional part closing a gap in 0.5 s. A gap
    /// past 0.15 ms (about 7 samples: the clock map refining after a
    /// dropout, a start a block out) is pulled in at up to ±3 % for the
    /// few ms it takes (its convergence 50 ms); a gap past 50 ms is a
    /// seek. Inside 20 µs (a sample) nothing is chased. The integral
    /// learns the clocks' mismatch, so none is left standing. On the
    /// recorded Ableton stream: |error| median 0.04 ms, p95 0.10, p99 0.14.
    /// Old Studio's daw-sync allowed ±15 % at a gain of 1.5: heard as
    /// pitch on the monitoring.
    #[must_use]
    pub const fn following() -> Self {
        Self {
            deadband_seconds: 0.000_02,
            convergence_seconds: 0.5,
            max_rate_deviation: 0.001,
            integral_seconds: 4.0,
            locate_threshold_seconds: 0.050,
            locate_lead_micros: 0.0,
            max_position_age_micros: 2_000_000.0,
            pull_rate_deviation: 0.03,
            pull_from_seconds: 0.000_15,
            rate_slew_per_second: 0.005,
            pull_convergence_seconds: 0.05,
            pull_slew_per_second: 0.5,
            smoothing: 8,
        }
    }
}

/// What following does about a gap ([`DriftController::pull`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// Nothing: the rate is as it was.
    Hold,
    /// Play at this rate.
    Rate(f64),
    /// Too far out: move to the leader's place.
    Seek,
}

/// What this engine should do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Correction {
    /// Nothing.
    Hold,
    /// Run at this rate.
    Rate(f64),
    /// Be at `position` at `at_micros` (the controller's clock), playing
    /// or not, at `rate`.
    Locate {
        at_micros: f64,
        position: f64,
        playing: bool,
        rate: f64,
    },
    /// Stop, resting at `position`.
    Stop { position: f64 },
}

/// One engine's drift controller.
#[derive(Clone, Debug)]
pub struct DriftController {
    config: DriftConfig,
    /// A locate is landing: judge nothing until a snapshot after this.
    settling_until: f64,
    /// The rate last asked for.
    rate: f64,
    /// The last gap measured (seconds; local − leader), for diagnostics.
    last_drift: Option<f64>,
    /// The learned standing correction (a rate fraction: the crystal
    /// mismatch).
    integral: f64,
    /// When the last gap was measured (the snapshot's time), µs.
    measured_at: Option<f64>,
    /// The latest gaps, for their interquartile mean.
    gaps: RollingWindow,
}

impl Default for DriftController {
    fn default() -> Self {
        Self::new(DriftConfig::default())
    }
}

impl DriftController {
    #[must_use]
    pub fn new(config: DriftConfig) -> Self {
        Self {
            config,
            settling_until: f64::NEG_INFINITY,
            rate: 1.0,
            last_drift: None,
            integral: 0.0,
            measured_at: None,
            gaps: RollingWindow::new(config.smoothing),
        }
    }

    #[must_use]
    pub const fn config(&self) -> &DriftConfig {
        &self.config
    }

    /// The last gap measured, seconds (this engine minus the leader) —
    /// `None` when not both playing.
    #[must_use]
    pub const fn last_drift(&self) -> Option<f64> {
        self.last_drift
    }

    /// The rate last asked for.
    #[must_use]
    pub const fn rate(&self) -> f64 {
        self.rate
    }

    /// Forget any locate in flight and any rate in force (a new leader, a
    /// new song).
    pub fn reset(&mut self) {
        self.settling_until = f64::NEG_INFINITY;
        self.rate = 1.0;
        self.last_drift = None;
        self.integral = 0.0;
        self.measured_at = None;
        self.gaps = RollingWindow::new(self.config.smoothing);
    }

    /// A seek landing or play starting: the gaps smoothed so far were of
    /// the old place. What was learned (the two clocks' mismatch) and the
    /// rate in force hold.
    pub fn landed(&mut self) {
        self.last_drift = None;
        self.measured_at = None;
        self.gaps = RollingWindow::new(self.config.smoothing);
    }

    /// Following: the gap `gap_seconds` (this engine minus the leader)
    /// measured at `at_micros`, both playing, the leader at
    /// `leader_playrate`. A smoothed gap past the locate threshold is a
    /// seek; any other is pulled in by rate.
    ///
    /// A single gap ten times past the threshold is the leader jumping
    /// (a seek of its own): followed at once, not once the smoothing
    /// believes it.
    pub fn pull(&mut self, gap_seconds: f64, at_micros: f64, leader_playrate: f64) -> Pull {
        if gap_seconds.abs() > self.config.locate_threshold_seconds * 10.0 {
            self.landed();
            return Pull::Seek;
        }
        self.gaps.push(gap_seconds);
        let drift = self.gaps.average();
        self.last_drift = Some(drift);
        if drift.abs() > self.config.locate_threshold_seconds {
            self.landed();
            return Pull::Seek;
        }
        match self.by_rate(drift, at_micros, leader_playrate) {
            Correction::Rate(rate) => Pull::Rate(rate),
            _ => Pull::Hold,
        }
    }

    /// The learned standing correction — this device against the
    /// leader's, as a rate fraction (−80e-6: this one runs 80 ppm fast).
    #[must_use]
    pub const fn learned_mismatch(&self) -> f64 {
        self.integral
    }

    /// What to do, given this engine's latest snapshot and the leader's
    /// position, both stamped in the same clock, at `now_micros` in it.
    pub fn step(&mut self, local: &AudioSnapshot, leader: &Position, now_micros: f64) -> Correction {
        let c = self.config;
        if now_micros - leader.host_micros > c.max_position_age_micros {
            self.last_drift = None;
            return self.back_to(1.0);
        }
        // A locate is landing: the snapshot must be from after it.
        if local.host_micros < self.settling_until {
            return Correction::Hold;
        }
        match (leader.is_playing, local.is_playing) {
            (false, true) => {
                self.last_drift = None;
                self.measured_at = None;
                self.rate = 1.0;
                Correction::Stop {
                    position: leader.playhead_seconds,
                }
            }
            (false, false) => {
                self.last_drift = None;
                if (local.playhead_seconds - leader.playhead_seconds).abs() > c.locate_threshold_seconds {
                    self.locate(leader, now_micros, false)
                } else {
                    self.back_to(1.0)
                }
            }
            (true, false) => {
                self.last_drift = None;
                self.locate(leader, now_micros, true)
            }
            (true, true) => {
                self.gaps.push(local.playhead_seconds - leader.at(local.host_micros));
                let drift = self.gaps.average();
                self.last_drift = Some(drift);
                if drift.abs() > c.locate_threshold_seconds {
                    return self.locate(leader, now_micros, true);
                }
                self.by_rate(drift, local.host_micros, leader.playrate)
            }
        }
    }

    /// The rate for a gap `drift` measured at `at_micros`: proportional
    /// and integral, clamped (further while pulling in a large gap), and
    /// moved from the rate in force no faster than the slew allows.
    fn by_rate(&mut self, drift: f64, at_micros: f64, leader_playrate: f64) -> Correction {
        let c = self.config;
        // The integral learns from every measurement (a new snapshot
        // only), deadband or not: the mismatch is there either way.
        let since = self.measured_at.map_or(0.0, |at| ((at_micros - at) * 1e-6).max(0.0));
        if since > 0.0 && c.integral_seconds > 0.0 && drift.abs() <= c.pull_from_seconds {
            let learn = -drift / (c.convergence_seconds * c.integral_seconds) * since;
            self.integral = (self.integral + learn).clamp(-c.max_rate_deviation, c.max_rate_deviation);
        }
        self.measured_at = Some(at_micros);
        let pulling = drift.abs() > c.pull_from_seconds;
        let convergence = if pulling {
            c.pull_convergence_seconds.min(c.convergence_seconds)
        } else {
            c.convergence_seconds
        };
        let proportional = if drift.abs() < c.deadband_seconds {
            0.0
        } else {
            -drift / convergence
        };
        let limit = if pulling {
            c.pull_rate_deviation.max(c.max_rate_deviation)
        } else {
            c.max_rate_deviation
        };
        let wanted = leader_playrate * (1.0 + (proportional + self.integral).clamp(-limit, limit));
        // Pulling, or back from beyond what's held: glides fast; held, slow.
        let fast = pulling || (self.rate - leader_playrate).abs() > c.max_rate_deviation * leader_playrate * 1.000_001;
        let slew = if fast {
            c.pull_slew_per_second.max(c.rate_slew_per_second)
        } else {
            c.rate_slew_per_second
        };
        let step = slew * since;
        let rate = if slew.is_finite() {
            self.rate + (wanted - self.rate).clamp(-step, step)
        } else {
            wanted
        };
        self.back_to(rate)
    }

    fn back_to(&mut self, rate: f64) -> Correction {
        if (rate - self.rate).abs() > 1e-7 {
            self.rate = rate;
            Correction::Rate(rate)
        } else {
            Correction::Hold
        }
    }

    fn locate(&mut self, leader: &Position, now_micros: f64, playing: bool) -> Correction {
        let at_micros = now_micros + self.config.locate_lead_micros;
        self.settling_until = at_micros;
        // What was learned still holds (the same two devices); the time
        // base for learning starts over.
        self.measured_at = None;
        self.rate = leader.playrate;
        Correction::Locate {
            at_micros,
            position: leader.at(at_micros),
            playing,
            rate: leader.playrate,
        }
    }
}
