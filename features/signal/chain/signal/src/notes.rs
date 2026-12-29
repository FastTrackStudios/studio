//! Which notes a layer's blocks are played.
//!
//! A keyboard split, two sounds that take over from each other as you play
//! harder, a bass an octave down: each layer says which of the notes that
//! reach the chain are its own. It works on the notes, not on the sound, so
//! it's the same for every block that plays them, a hosted plug-in too.
//!
//! Moved from legacy's `Zone` (`signal-sampler`'s `node_render`,
//! `filter_events_by_zone`): in a fade a note is played softer, by its
//! share; what isn't the start of a note passes, so a held one always ends.

use alloc::string::String;
use alloc::vec::Vec;

use note_range::{Span, Strength, TOP};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SignalError;

/// The furthest a layer moves its notes, in semitones: four octaves.
pub const MAX_TRANSPOSE: i8 = 48;

/// The MIDI channels there are, counted from 0.
const CHANNELS: u8 = 16;

/// The notes a layer plays, of those that reach the chain. The default is
/// all of them, as they were struck.
///
/// Its fades play a note at a lower velocity, the one thing every block
/// understands: a sampled instrument also goes to its softer recordings
/// there. A fade between the layers inside one instrument
/// (`sound-layers`) is a gain and keeps the recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Notes {
    /// The keys it answers, as they are pressed (before `transpose`). In a
    /// fade it plays softer.
    pub keys: Span,
    /// The strengths it answers, bent by `strength`. In a fade it plays
    /// softer.
    pub strengths: Span,
    /// How hard it plays for how hard it is struck.
    pub strength: Strength,
    /// Semitones up, or down below 0 (12 is an octave).
    pub transpose: i8,
    /// The one MIDI channel it listens to, from 0; `None`: all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// Controllers it doesn't follow, by number: 64, the sustain pedal,
    /// under a bass that shouldn't ring on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ignores: Vec<u8>,
}

impl Notes {
    /// Whether it plays everything, as it was struck.
    #[must_use]
    pub fn is_all(&self) -> bool {
        *self == Notes::default()
    }

    /// Whether it listens to MIDI channel `channel` (from 0).
    #[must_use]
    pub fn hears(&self, channel: u8) -> bool {
        self.channel.is_none_or(|only| only == channel)
    }

    /// Whether controller `controller` moves it.
    #[must_use]
    pub fn follows(&self, controller: u8) -> bool {
        !self.ignores.contains(&controller)
    }

    /// The key it plays for `key`, if there is one that high or low.
    #[must_use]
    pub fn moved(&self, key: u8) -> Option<u8> {
        key.checked_add_signed(self.transpose).filter(|key| *key <= TOP)
    }

    /// The key and velocity it plays when `key` is struck with `velocity`
    /// (1 to 127); `None`: this note isn't its own.
    #[must_use]
    pub fn struck(&self, key: u8, velocity: u8) -> Option<(u8, u8)> {
        let strength = self.strength.played(velocity);
        let share = self.keys.share(f32::from(key)) * self.strengths.share(strength);
        let played = self.moved(key).filter(|_| share > 0.0)?;
        // To the nearest: a share is at most 1 and a strength at most 127.
        let velocity = ((strength * share + 0.5) as u8).clamp(1, TOP);
        Some((played, velocity))
    }

    /// Whether it says something a layer called `layer` can play.
    pub(crate) fn check(&self, layer: &str) -> Result<(), SignalError> {
        let bad = |why: String| {
            Err(SignalError::BadNotes {
                layer: layer.into(),
                why,
            })
        };
        let Strength { bend, softest, hardest } = self.strength;
        if let Some(span) = [self.keys, self.strengths].into_iter().find(|span| !span.in_order()) {
            return bad(alloc::format!(
                "{}, {}, {}, {} are not in order from 0 to {TOP}",
                span.low,
                span.full_low,
                span.full_high,
                span.high
            ));
        }
        if !(-Strength::MAX_BEND..=Strength::MAX_BEND).contains(&bend) || softest == 0 || softest > hardest || hardest > TOP {
            return bad(alloc::format!("strength {softest} to {hardest}, bent by {bend}"));
        }
        if !(-MAX_TRANSPOSE..=MAX_TRANSPOSE).contains(&self.transpose) {
            return bad(alloc::format!("{} semitones is more than {MAX_TRANSPOSE}", self.transpose));
        }
        match self.channel {
            Some(channel) if channel >= CHANNELS => bad(alloc::format!("there is no channel {channel}, they go from 0 to 15")),
            _ => Ok(()),
        }
    }
}
