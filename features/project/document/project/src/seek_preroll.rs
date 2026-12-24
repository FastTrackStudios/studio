//! What a seek while playing does before the new place is heard: the
//! project's choice, undone like any other edit.
//!
//! An instrument that plays its timeline ahead (Signal, with
//! `timeline-notes`) rebuilds its voices where the playhead lands. From a
//! stop that costs nothing: it builds while the transport waits. A seek
//! while playing gives it no time, so its rebuild comes in ~150 ms later
//! and a transition arriving in those 150 ms isn't heard. A **pre-roll**
//! gives it the time: the old place stops, the transport waits at the new
//! one for [`SeekPreroll::ms`], then plays from its exact frame.
//!
//! On by default for playback. Off by default while live input is heard
//! (a track armed and monitoring): someone playing along isn't left in
//! silence by a jump. Both, and the length, are the project's settings.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The longest pre-roll, in milliseconds.
pub const MAX_SEEK_PREROLL_MS: u32 = 1_000;

/// A seek's pre-roll: when it's made, and how long it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SeekPreroll {
    /// Made when only playback is heard.
    #[serde(default = "on")]
    pub playback: bool,
    /// Made while live input is heard too.
    #[serde(default)]
    pub live_input: bool,
    /// How long the transport waits at the new place, in milliseconds:
    /// Signal's rebuild lead by default.
    #[serde(default = "default_ms")]
    pub ms: u32,
}

fn on() -> bool {
    true
}

fn default_ms() -> u32 {
    150
}

impl Default for SeekPreroll {
    fn default() -> Self {
        SeekPreroll {
            playback: true,
            live_input: false,
            ms: default_ms(),
        }
    }
}

/// What anyone can change about a seek's pre-roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SeekPrerollAction {
    /// Pre-roll a seek while only playback is heard, or not.
    SetForPlayback { on: bool },
    /// Pre-roll a seek while live input is heard too, or not.
    SetForLiveInput { on: bool },
    /// How long, in milliseconds (0 to [`MAX_SEEK_PREROLL_MS`]).
    SetLength { ms: u32 },
}

/// Why a pre-roll action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SeekPrerollError {
    #[error("a seek's pre-roll is 0 to {max} ms, not {ms}")]
    TooLong { ms: u32, max: u32 },
}

impl SeekPreroll {
    /// The settings after `action`, or why it's refused: a length past
    /// [`MAX_SEEK_PREROLL_MS`].
    pub fn apply(&self, action: &SeekPrerollAction) -> Result<SeekPreroll, SeekPrerollError> {
        Ok(match *action {
            SeekPrerollAction::SetForPlayback { on } => SeekPreroll { playback: on, ..*self },
            SeekPrerollAction::SetForLiveInput { on } => SeekPreroll { live_input: on, ..*self },
            SeekPrerollAction::SetLength { ms } if ms > MAX_SEEK_PREROLL_MS => {
                return Err(SeekPrerollError::TooLong {
                    ms,
                    max: MAX_SEEK_PREROLL_MS,
                });
            }
            SeekPrerollAction::SetLength { ms } => SeekPreroll { ms, ..*self },
        })
    }

    /// The actions that take these settings to `to`, one per field that
    /// differs: how a project is built and cleared as actions.
    pub fn actions_to(&self, to: &SeekPreroll) -> alloc::vec::Vec<SeekPrerollAction> {
        let mut actions = alloc::vec::Vec::new();
        if self.playback != to.playback {
            actions.push(SeekPrerollAction::SetForPlayback { on: to.playback });
        }
        if self.live_input != to.live_input {
            actions.push(SeekPrerollAction::SetForLiveInput { on: to.live_input });
        }
        if self.ms != to.ms {
            actions.push(SeekPrerollAction::SetLength { ms: to.ms });
        }
        actions
    }

    /// The pre-roll a seek gets, in milliseconds, or `None`: only a seek
    /// while playing (from a stop there's time already), never while
    /// recording (a take isn't broken for it), as the setting for what's
    /// heard says, and never of no length.
    pub fn for_seek(&self, playing: bool, recording: bool, live_input_heard: bool) -> Option<u32> {
        let wanted = if live_input_heard { self.live_input } else { self.playback };
        (playing && !recording && wanted && self.ms > 0).then_some(self.ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_default_a_seek_while_playing_pre_rolls_150_ms_unless_live_input_is_heard() {
        let preroll = SeekPreroll::default();
        assert_eq!(preroll.for_seek(true, false, false), Some(150));
        assert_eq!(preroll.for_seek(true, false, true), None, "live input heard: off by default");
        assert_eq!(preroll.for_seek(false, false, false), None, "from a stop: no pre-roll");
        assert_eq!(preroll.for_seek(true, true, false), None, "never while recording");
    }

    #[test]
    fn each_action_sets_its_field_and_a_length_past_the_most_is_refused() {
        let preroll = SeekPreroll::default();
        let off = preroll.apply(&SeekPrerollAction::SetForPlayback { on: false }).unwrap();
        assert_eq!(off.for_seek(true, false, false), None);
        let live = preroll.apply(&SeekPrerollAction::SetForLiveInput { on: true }).unwrap();
        assert_eq!(live.for_seek(true, false, true), Some(150));
        let short = preroll.apply(&SeekPrerollAction::SetLength { ms: 80 }).unwrap();
        assert_eq!(short.for_seek(true, false, false), Some(80));
        let none = preroll.apply(&SeekPrerollAction::SetLength { ms: 0 }).unwrap();
        assert_eq!(none.for_seek(true, false, false), None, "no length, no pre-roll");
        assert_eq!(
            preroll.apply(&SeekPrerollAction::SetLength { ms: 1_001 }),
            Err(SeekPrerollError::TooLong {
                ms: 1_001,
                max: MAX_SEEK_PREROLL_MS
            })
        );
    }

    #[test]
    fn the_actions_to_a_setting_rebuild_it_and_a_saved_project_without_it_gets_the_default() {
        let to = SeekPreroll {
            playback: false,
            live_input: true,
            ms: 300,
        };
        let built = SeekPreroll::default()
            .actions_to(&to)
            .iter()
            .fold(SeekPreroll::default(), |at, action| at.apply(action).unwrap());
        assert_eq!(built, to);
        assert!(to.actions_to(&to).is_empty());
        let old: SeekPreroll = serde_json::from_str("{}").unwrap();
        assert_eq!(old, SeekPreroll::default());
    }
}
