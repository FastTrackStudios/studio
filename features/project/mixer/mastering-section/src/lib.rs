//! A song's mastering section: effects of its own, after the master's
//! fader, that are no part of the mix. It's a chain like any other
//! ([`Owner::Mastering`]), so it's edited, undone and saved as one.
//!
//! It's heard in two places only: an export that asks for it (at full
//! level), and playback while [`MasteringAction::HearMastering`] is on.
//! Playback turns it down to the mix's loudness, never up, so a limiter's
//! extra level never comes as a surprise and isn't taken for a better sound.
//! Whether it's being heard is the engine's own: never saved, and no step
//! in the song's history.

#![no_std]
#![forbid(unsafe_code)]

use effect_chains::{EffectChains, Owner};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// How the song is played now: what every [`MasteringAction`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Heard {
    /// Playback goes through the mastering section.
    pub on: bool,
    /// How much louder the section makes the song, dB (LUFS, the last three
    /// seconds or so): what playback takes off again. None until half a
    /// second has played through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub louder_db: Option<f64>,
}

/// An action on how playback hears the mastering section. Each answers with
/// how it's played now ([`Heard`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MasteringAction {
    /// Play the song through its mastering section (`true`), turned down to
    /// the mix's loudness, or the mix alone (`false`). Exports don't follow
    /// it: each asks for itself.
    HearMastering { mastering: bool },
    /// Hear the other one.
    SwapMastering,
}

/// Why it was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refused {
    #[error("the song's mastering section has no effects: add one to the chain `mastering` first")]
    NothingInIt,
}

/// Whether the song has anything in its mastering section.
#[must_use]
pub fn is_used(effects: &EffectChains) -> bool {
    effects
        .chain(Owner::Mastering)
        .is_some_and(|chain| chain.lanes.iter().any(|lane| lane.blocks.iter().any(|block| !block.unloaded)))
}

/// Whether the section is heard after `action`, heard `on` now.
///
/// # Errors
///
/// It's asked for and there's nothing in it.
pub fn after(on: bool, effects: &EffectChains, action: MasteringAction) -> Result<bool, Refused> {
    let next = match action {
        MasteringAction::HearMastering { mastering } => mastering,
        MasteringAction::SwapMastering => !on,
    };
    if next && !is_used(effects) {
        return Err(Refused::NothingInIt);
    }
    Ok(next)
}
