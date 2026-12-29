//! Lighting safety: the rules no layer (the programmer, a cue, an effect,
//! auto-busk, a Frame board) can get past, because they are applied to
//! every frame last, before it is encoded (`light-safety-engine`'s clamp).
//! The plan is #882 (Ignition 06).
//!
//! - [`StrobeRules`]: how many flashes a second a fixture may make
//!   (`max_hz`), and a one-press "no strobes" for the room (`enabled:
//!   false` closes every shutter strobe, and no light flashes faster than
//!   once a second). **No ceiling by default** (the owner, 2026-12-02,
//!   answering the plan's open question 3): the default is the fastest DMX
//!   can carry, so nothing is limited, as on a console; a venue that needs
//!   one (a school, a broadcast) lowers its ceiling and no show can go above
//!   it. 3 Hz is the screen and broadcast guidance, not a live-lighting norm.
//! - [`Protected`]: fixtures held between levels (house lights, work
//!   lights), and whether they stay up through a panic.
//! - [`MovementLimit`]: where moving heads may turn (pan and tilt), how
//!   fast, and the parts of the room their beams stay out of while they're
//!   lit ([`KeepOut`]: the audience's eyes). None by default.
//! - [`OnStop`]: what the rig does when the engine stops.
//! - `panic`: a blackout that only [`SafetyAction::ClearPanic`] undoes.
//! - `venue_ceiling_hz`: the venue's cap on `max_hz`. A show can't set a
//!   ceiling above it ([`SafetyError::AboveVenueCeiling`]); a venue that
//!   lowers it brings the show's ceiling down with it, so
//!   `strobe.max_hz <= venue_ceiling_hz` always holds after [`SafetyRules::apply`].
//!
//! **Levels** are 0 to 1, as the evaluator's values are. A **flash** is a
//! fixture's light, by its dimmer, its colour or its shutter, going down and
//! up again by a tenth of full or more.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use patch::{Selection, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The fastest flashing DMX can carry: at its 44 frames a second
/// (`dmx-out`'s `MAX_HZ`), one frame on and one off. No ceiling is above it.
pub const DMX_MAX_FLASH_HZ: f32 = 22.0;

/// The default strobe ceiling, flashes a second: none (the most DMX can
/// carry). A venue sets a lower one (`set_venue_ceiling`).
pub const DEFAULT_MAX_HZ: f32 = DMX_MAX_FLASH_HZ;

/// The screen and broadcast photosensitivity guidance (WCAG 2.3.1, TV flash
/// rules): no more than 3 flashes a second. A venue ceiling to choose, not
/// the default.
pub const BROADCAST_MAX_HZ: f32 = 3.0;

/// How far a head turns each way from its centre, degrees: what the encoder
/// spreads over the pan and tilt channels (540 and 270 degrees of travel).
pub const PAN_REACH_DEG: f32 = 270.0;
pub const TILT_REACH_DEG: f32 = 135.0;

/// The widest margin round a [`KeepOut`], degrees.
pub const MAX_MARGIN_DEG: f32 = 45.0;

/// How fast fixtures may flash, and whether shutter strobes may open.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StrobeRules {
    /// Flashes a second, per fixture.
    pub max_hz: f32,
    /// `false` is "no strobes" for the room: every shutter strobe channel
    /// is held closed, and no light flashes faster than once a second.
    pub enabled: bool,
}

impl Default for StrobeRules {
    fn default() -> StrobeRules {
        StrobeRules {
            max_hz: DEFAULT_MAX_HZ,
            enabled: true,
        }
    }
}

/// Fixtures held between two levels whatever plays: house lights, work
/// lights, a lectern special.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Protected {
    /// Who: resolved against the rig on the control side.
    pub target: Selection,
    pub max_level: f32,
    pub min_level: f32,
    /// Stays at its level through a panic (and is still held to
    /// `min_level..=max_level` there).
    pub survives_blackout: bool,
}

/// Where some moving heads may point: applied to the aim they'd be sent,
/// whatever asked for it. A fixture several limits name is held to all of
/// them; one that doesn't move is left alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MovementLimit {
    /// Who: resolved against the rig on the control side.
    pub target: Selection,
    /// How far they may pan; `None` is all the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<Turn>,
    /// How far they may tilt; `None` is all the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<Turn>,
    /// The fastest they're told to turn, degrees a second; `None` is as fast
    /// as they go. At or below what the heads can do, so where they're told
    /// to be is where they are: a keep-out zone needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_deg_per_second: Option<f32>,
    /// The parts of the room their beams never light.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep_out: Vec<KeepOut>,
}

/// A stretch of pan or tilt, degrees from the head's centre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Turn {
    pub from_deg: f32,
    pub to_deg: f32,
}

/// A box in the room (metres, the venue's own coordinates) a head doesn't
/// light: asked to point into it, it stops at its edge; on its way past it,
/// it's dark. A head with no place in the patch can't be kept out of
/// anywhere, so it stays dark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KeepOut {
    /// What it is ("Audience").
    pub name: String,
    /// Two opposite corners, in any order.
    pub from: Vec3,
    pub to: Vec3,
    /// How many degrees outside the box the middle of the beam stays: at
    /// least half the fixture's beam angle, or the beam's edge is inside.
    #[serde(default)]
    pub margin_deg: f32,
}

/// What the rig does when the engine stops.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub enum OnStop {
    /// The last frame stays on the wire.
    #[default]
    Hold,
    /// Dark at once: every channel to zero, or the light's alone
    /// ([`SafetyRules::on_stop_keeps_heads`]).
    Black,
    /// Down to dark over `seconds` of wall time, the same channels as `Black`.
    FadeToBlack { seconds: f32 },
}

/// A project's lighting safety rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SafetyRules {
    #[serde(default)]
    pub strobe: StrobeRules,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<Protected>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub movement: Vec<MovementLimit>,
    #[serde(default)]
    pub on_stop: OnStop,
    /// An on-stop that goes dark dims only light: heads stay where they
    /// point, and a fixture with a dimmer keeps its wheels and shutter as
    /// they are. Off, every channel goes down together, but where heads point
    /// if any movement is limited.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub on_stop_keeps_heads: bool,
    /// Blackout: only `clear_panic` undoes it.
    #[serde(default)]
    pub panic: bool,
    /// The venue's cap on `strobe.max_hz`.
    #[serde(default = "default_ceiling")]
    pub venue_ceiling_hz: f32,
}

const fn default_ceiling() -> f32 {
    DEFAULT_MAX_HZ
}

impl Default for SafetyRules {
    fn default() -> SafetyRules {
        SafetyRules {
            strobe: StrobeRules::default(),
            protected: Vec::new(),
            movement: Vec::new(),
            on_stop: OnStop::default(),
            on_stop_keeps_heads: false,
            panic: false,
            venue_ceiling_hz: DEFAULT_MAX_HZ,
        }
    }
}

/// Everything anyone can do to the safety rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SafetyAction {
    /// The show's strobe ceiling and its "no strobes" switch.
    SetStrobe { max_hz: f32, enabled: bool },
    /// The protected fixtures, all of them, in order.
    SetProtected { protected: Vec<Protected> },
    /// Where moving heads may point, all of the limits, in order.
    SetMovement { movement: Vec<MovementLimit> },
    /// What the lights do when the transport stops.
    SetOnStop { on_stop: OnStop },
    /// Whether heads stay where they point as the lights go dark on a stop
    /// (`true`), or every channel goes down together.
    SetOnStopKeepsHeads { keep: bool },
    /// Blackout, until `clear_panic`.
    Panic,
    /// End the blackout `panic` began.
    ClearPanic,
    /// The venue's cap on the show's strobe ceiling. Lowering it below the
    /// show's ceiling lowers the show's to it.
    SetVenueCeiling { hz: f32 },
}

/// Why a safety action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SafetyError {
    #[error("a strobe ceiling of {max_hz} Hz is above this venue's {ceiling} Hz")]
    AboveVenueCeiling { max_hz: f32, ceiling: f32 },
    #[error("a venue ceiling of {hz} Hz is above what DMX can flash ({DMX_MAX_FLASH_HZ} Hz)")]
    AboveDmx { hz: f32 },
    #[error("a rate, level or time isn't a finite number")]
    NotFinite,
    #[error("{value} is below zero")]
    Negative { value: f32 },
    #[error("a level of {level} is outside 0 to 1")]
    LevelOutOfRange { level: f32 },
    #[error("a minimum level of {min} is above the maximum {max}")]
    MinAboveMax { min: f32, max: f32 },
    #[error("a turn from {from} to {to} degrees runs backwards")]
    TurnBackwards { from: f32, to: f32 },
    #[error("{deg} degrees is past where a head turns ({reach} each way)")]
    PastReach { deg: f32, reach: f32 },
    #[error("a head that may turn no faster than 0 degrees a second never moves: limit where it turns instead")]
    NoSpeed,
    #[error("a keep-out zone needs max_deg_per_second: without it a head crosses the zone, lit, on its way past")]
    KeepOutNeedsSpeed,
    #[error("a margin of {margin} degrees is more than {MAX_MARGIN_DEG}")]
    MarginTooWide { margin: f32 },
}

impl SafetyRules {
    /// What `action` makes of these rules, or why it's refused.
    ///
    /// # Errors
    /// [`SafetyError`]: a ceiling above the venue's (or a venue's above
    /// DMX's), a value that isn't finite or is below zero, a level outside
    /// 0 to 1, a minimum above its maximum, a turn no head makes, a keep-out
    /// zone with no speed.
    pub fn apply(&self, action: &SafetyAction) -> Result<SafetyRules, SafetyError> {
        let mut next = self.clone();
        match action {
            SafetyAction::SetStrobe { max_hz, enabled } => {
                let max_hz = rate(*max_hz)?;
                if max_hz > self.venue_ceiling_hz {
                    return Err(SafetyError::AboveVenueCeiling {
                        max_hz,
                        ceiling: self.venue_ceiling_hz,
                    });
                }
                next.strobe = StrobeRules { max_hz, enabled: *enabled };
            }
            SafetyAction::SetProtected { protected } => {
                for p in protected {
                    check_protected(p)?;
                }
                next.protected.clone_from(protected);
            }
            SafetyAction::SetMovement { movement } => {
                for limit in movement {
                    check_movement(limit)?;
                }
                next.movement = movement.iter().map(one_zero).collect();
            }
            SafetyAction::SetOnStop { on_stop } => {
                if let OnStop::FadeToBlack { seconds } = on_stop {
                    rate(*seconds)?;
                }
                next.on_stop = *on_stop;
            }
            SafetyAction::SetOnStopKeepsHeads { keep } => next.on_stop_keeps_heads = *keep,
            SafetyAction::Panic => next.panic = true,
            SafetyAction::ClearPanic => next.panic = false,
            SafetyAction::SetVenueCeiling { hz } => {
                let hz = rate(*hz)?;
                if hz > DMX_MAX_FLASH_HZ {
                    return Err(SafetyError::AboveDmx { hz });
                }
                next.venue_ceiling_hz = hz;
                next.strobe.max_hz = next.strobe.max_hz.min(hz);
            }
        }
        Ok(next)
    }

    /// The actions that make these rules from the default ones.
    #[must_use]
    pub fn actions(&self) -> Vec<SafetyAction> {
        SafetyRules::default().actions_to(self)
    }

    /// The actions that make `to` from these rules, in an order the rules
    /// allow: a venue ceiling going up before the show's strobe ceiling, one
    /// going down after it. Nothing when they're the same.
    #[must_use]
    pub fn actions_to(&self, to: &SafetyRules) -> Vec<SafetyAction> {
        let mut out = Vec::new();
        let venue = (to.venue_ceiling_hz.to_bits() != self.venue_ceiling_hz.to_bits())
            .then_some(SafetyAction::SetVenueCeiling { hz: to.venue_ceiling_hz });
        let raising = to.venue_ceiling_hz > self.venue_ceiling_hz;
        if raising {
            out.extend(venue.clone());
        }
        if to.strobe != self.strobe {
            out.push(SafetyAction::SetStrobe {
                max_hz: to.strobe.max_hz,
                enabled: to.strobe.enabled,
            });
        }
        if !raising {
            out.extend(venue);
        }
        if to.protected != self.protected {
            out.push(SafetyAction::SetProtected {
                protected: to.protected.clone(),
            });
        }
        if to.movement != self.movement {
            out.push(SafetyAction::SetMovement {
                movement: to.movement.clone(),
            });
        }
        if to.on_stop != self.on_stop {
            out.push(SafetyAction::SetOnStop { on_stop: to.on_stop });
        }
        if to.on_stop_keeps_heads != self.on_stop_keeps_heads {
            out.push(SafetyAction::SetOnStopKeepsHeads {
                keep: to.on_stop_keeps_heads,
            });
        }
        if to.panic != self.panic {
            out.push(if to.panic { SafetyAction::Panic } else { SafetyAction::ClearPanic });
        }
        out
    }
}

/// A rate or time: finite and not below zero.
fn rate(value: f32) -> Result<f32, SafetyError> {
    if !value.is_finite() {
        return Err(SafetyError::NotFinite);
    }
    if value < 0.0 {
        return Err(SafetyError::Negative { value });
    }
    Ok(value)
}

fn check_protected(p: &Protected) -> Result<(), SafetyError> {
    for level in [p.min_level, p.max_level] {
        if !level.is_finite() {
            return Err(SafetyError::NotFinite);
        }
        if !(0.0..=1.0).contains(&level) {
            return Err(SafetyError::LevelOutOfRange { level });
        }
    }
    if p.min_level > p.max_level {
        return Err(SafetyError::MinAboveMax {
            min: p.min_level,
            max: p.max_level,
        });
    }
    Ok(())
}

/// `limit` with every -0 a 0: they're the same place, and a session's text
/// has only one of them.
fn one_zero(limit: &MovementLimit) -> MovementLimit {
    let turn = |turn: Turn| Turn {
        from_deg: turn.from_deg + 0.0,
        to_deg: turn.to_deg + 0.0,
    };
    let place = |v: Vec3| Vec3 {
        x: v.x + 0.0,
        y: v.y + 0.0,
        z: v.z + 0.0,
    };
    MovementLimit {
        target: limit.target.clone(),
        pan: limit.pan.map(turn),
        tilt: limit.tilt.map(turn),
        max_deg_per_second: limit.max_deg_per_second,
        keep_out: limit
            .keep_out
            .iter()
            .map(|zone| KeepOut {
                name: zone.name.clone(),
                from: place(zone.from),
                to: place(zone.to),
                margin_deg: zone.margin_deg + 0.0,
            })
            .collect(),
    }
}

fn check_movement(limit: &MovementLimit) -> Result<(), SafetyError> {
    for (turn, reach) in [(limit.pan, PAN_REACH_DEG), (limit.tilt, TILT_REACH_DEG)] {
        let Some(Turn {
            from_deg: from,
            to_deg: to,
        }) = turn
        else {
            continue;
        };
        for deg in [from, to] {
            if !deg.is_finite() {
                return Err(SafetyError::NotFinite);
            }
            if !(-reach..=reach).contains(&deg) {
                return Err(SafetyError::PastReach { deg, reach });
            }
        }
        if from > to {
            return Err(SafetyError::TurnBackwards { from, to });
        }
    }
    match limit.max_deg_per_second.map(rate).transpose()? {
        Some(speed) if speed <= 0.0 => return Err(SafetyError::NoSpeed),
        None if !limit.keep_out.is_empty() => return Err(SafetyError::KeepOutNeedsSpeed),
        _ => {}
    }
    for zone in &limit.keep_out {
        if [zone.from, zone.to]
            .iter()
            .any(|v| !(v.x.is_finite() && v.y.is_finite() && v.z.is_finite()))
        {
            return Err(SafetyError::NotFinite);
        }
        let margin = rate(zone.margin_deg)?;
        if margin > MAX_MARGIN_DEG {
            return Err(SafetyError::MarginTooWide { margin });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
