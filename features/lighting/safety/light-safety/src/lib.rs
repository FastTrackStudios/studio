//! Lighting safety: the rules no layer (the programmer, a cue, an effect,
//! auto-busk, a Frame board) can get past, because they are applied to
//! every frame last, before it is encoded (`light-safety-engine`'s clamp).
//! The plan is #882 (Ignition 06).
//!
//! - [`StrobeRules`]: how many flashes a second a fixture may make
//!   (`max_hz`), and a one-press "no strobes" for the room (`enabled:
//!   false` closes every shutter strobe). **No ceiling by default** (the
//!   owner, 2026-12-02, answering the plan's open question 3): the default
//!   is the fastest DMX can carry, so nothing is limited, as on a console;
//!   a venue that needs one (a school, a broadcast) lowers its ceiling and
//!   no show can go above it. 3 Hz is the screen and broadcast guidance,
//!   not a live-lighting norm.
//! - [`Protected`]: fixtures held between levels (house lights, work
//!   lights), and whether they stay up through a panic.
//! - [`OnStop`]: what the rig does when the engine stops.
//! - `panic`: a blackout that only [`SafetyAction::ClearPanic`] undoes.
//! - `venue_ceiling_hz`: the venue's cap on `max_hz`. A show can't set a
//!   ceiling above it ([`SafetyError::AboveVenueCeiling`]); a venue that
//!   lowers it brings the show's ceiling down with it, so
//!   `strobe.max_hz <= venue_ceiling_hz` always holds after [`SafetyRules::apply`].
//!
//! **Levels** are 0 to 1, as the evaluator's values are. **Flashes** are
//! counted as `light_frames::flashing` counts them: an intensity rising from
//! below a quarter to half or more.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use patch::Selection;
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

/// How fast fixtures may flash, and whether shutter strobes may open.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StrobeRules {
    /// Flashes a second, per fixture.
    pub max_hz: f32,
    /// `false` is "no strobes" for the room: every shutter strobe channel
    /// is held closed (intensity flashing stays under `max_hz` either way).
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

/// What the rig does when the engine stops.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub enum OnStop {
    /// The last frame stays on the wire.
    #[default]
    Hold,
    /// Every channel to zero at once.
    Black,
    /// Down to black over `seconds` of wall time.
    FadeToBlack { seconds: f32 },
}

/// A project's lighting safety rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SafetyRules {
    #[serde(default)]
    pub strobe: StrobeRules,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected: Vec<Protected>,
    #[serde(default)]
    pub on_stop: OnStop,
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
            on_stop: OnStop::default(),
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
    SetStrobe {
        max_hz: f32,
        enabled: bool,
    },
    /// The protected fixtures, all of them, in order.
    SetProtected {
        protected: Vec<Protected>,
    },
    SetOnStop {
        on_stop: OnStop,
    },
    /// Blackout, until `clear_panic`.
    Panic,
    ClearPanic,
    /// The venue's cap on the show's strobe ceiling. Lowering it below the
    /// show's ceiling lowers the show's to it.
    SetVenueCeiling {
        hz: f32,
    },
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
}

impl SafetyRules {
    /// What `action` makes of these rules, or why it's refused.
    ///
    /// # Errors
    /// [`SafetyError`]: a ceiling above the venue's (or a venue's above
    /// DMX's), a value that isn't finite or is below zero, a level outside
    /// 0 to 1, a minimum above its maximum.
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
            SafetyAction::SetOnStop { on_stop } => {
                if let OnStop::FadeToBlack { seconds } = on_stop {
                    rate(*seconds)?;
                }
                next.on_stop = *on_stop;
            }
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
        if to.on_stop != self.on_stop {
            out.push(SafetyAction::SetOnStop { on_stop: to.on_stop });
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

#[cfg(test)]
mod tests;
