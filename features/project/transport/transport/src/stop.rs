//! What Stop does with the cursor: back where play started (REAPER's "stop
//! moves the edit cursor back to the last start position"), or where it
//! stopped. Start playing at bar 5, stop, and the cursor is at bar 5 again,
//! so a passage can be played over and over.
//!
//! Old Studio: `daw-view/src/play_return.rs` and `daw-timeline`'s
//! `cursor.rs` (`StopMode`, `Locate`), `SESSION_STOP_BEHAVIOUR` in
//! `studio-engine/src/actions/base.rs:866` at `6985ad98f`. The choice is
//! **this device's preference** (old Studio kept it in
//! `<data>/Session/stop-behaviour.txt`): not the document's, not synced.
//!
//! [`TransportState::apply`](crate::TransportState::apply)'s `Stop` stays
//! where the playhead is; a front end or the engine that returns follows
//! it with the `seek` [`after_stop`] gives, so the transport's own rule is
//! unchanged.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::TransportAction;

/// What Stop does with the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopBehaviour {
    /// Back where play started (old Studio's default).
    #[default]
    Return,
    /// Where it stopped.
    Stay,
}

/// This device's transport preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct TransportPreferences {
    #[serde(default)]
    pub stop: StopBehaviour,
    /// Continue past the song end, even without a loop.
    #[serde(default)]
    pub keep_playing: bool,
}

impl TransportPreferences {
    /// The preferences after `action`. Nothing is refused.
    pub fn apply(&self, action: &TransportPreferenceAction) -> TransportPreferences {
        match action {
            TransportPreferenceAction::SetStopBehaviour { behaviour } => TransportPreferences { stop: *behaviour, ..*self },
            TransportPreferenceAction::SetKeepPlaying { on } => TransportPreferences {
                keep_playing: *on,
                ..*self
            },
        }
    }
}

/// What anyone can change in this device's transport preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TransportPreferenceAction {
    /// Choose what Stop does with the cursor (old `SESSION_STOP_BEHAVIOUR`).
    SetStopBehaviour { behaviour: StopBehaviour },
    /// Choose whether playback continues past the song end.
    SetKeepPlaying { on: bool },
}

/// Where play started, after `action` was applied with the playhead at
/// `here` seconds and `playing` before it: play starts it; a seek while
/// playing (a click on the ruler, a jump to a section) is where play starts
/// from now, so it's what Stop returns to. Anything else keeps `started`.
pub fn play_started(started: Option<f64>, action: &TransportAction, here: f64, playing: bool) -> Option<f64> {
    match action {
        TransportAction::Play if !playing => Some(here),
        TransportAction::Seek { seconds } if playing => Some(*seconds),
        _ => started,
    }
}

/// The seek to make after a stop, if any: back where play started when
/// the behaviour is [`Return`](StopBehaviour::Return) and play started
/// somewhere.
pub fn after_stop(behaviour: StopBehaviour, started: Option<f64>) -> Option<TransportAction> {
    match (behaviour, started) {
        (StopBehaviour::Return, Some(seconds)) => Some(TransportAction::Seek { seconds }),
        _ => None,
    }
}

/// The JSON Schema of [`TransportPreferenceAction`].
pub fn preference_action_schema() -> schemars::Schema {
    schemars::schema_for!(TransportPreferenceAction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_preferences_stop_at_song_end_and_the_choices_are_independent() {
        let old: TransportPreferences = serde_json::from_str(r#"{"stop":"stay"}"#).unwrap();
        assert!(!old.keep_playing);
        let on = old.apply(&TransportPreferenceAction::SetKeepPlaying { on: true });
        assert_eq!(on.stop, StopBehaviour::Stay);
        assert!(
            on.apply(&TransportPreferenceAction::SetStopBehaviour {
                behaviour: StopBehaviour::Return
            })
            .keep_playing
        );
    }

    #[test]
    fn set_stop_behaviour() {
        let stay = TransportPreferences::default().apply(&TransportPreferenceAction::SetStopBehaviour {
            behaviour: StopBehaviour::Stay,
        });
        assert_eq!(
            (TransportPreferences::default().stop, stay.stop),
            (StopBehaviour::Return, StopBehaviour::Stay)
        );
        let json: TransportPreferenceAction = serde_json::from_str(r#"{"action": "set_stop_behaviour", "behaviour": "stay"}"#).unwrap();
        assert_eq!(
            json,
            TransportPreferenceAction::SetStopBehaviour {
                behaviour: StopBehaviour::Stay
            }
        );
        assert!(preference_action_schema().as_object().is_some());
    }

    #[test]
    fn play_and_a_seek_while_playing_say_where_play_started() {
        assert_eq!(play_started(None, &TransportAction::Play, 8.0, false), Some(8.0));
        assert_eq!(
            play_started(Some(8.0), &TransportAction::Seek { seconds: 20.0 }, 12.0, true),
            Some(20.0)
        );
        assert_eq!(
            play_started(Some(8.0), &TransportAction::Seek { seconds: 20.0 }, 12.0, false),
            Some(8.0),
            "a seek while stopped isn't a start"
        );
        assert_eq!(play_started(Some(8.0), &TransportAction::Stop, 12.0, true), Some(8.0));
    }

    #[test]
    fn stop_returns_or_stays() {
        assert_eq!(
            after_stop(StopBehaviour::Return, Some(8.0)),
            Some(TransportAction::Seek { seconds: 8.0 })
        );
        assert_eq!(after_stop(StopBehaviour::Stay, Some(8.0)), None);
        assert_eq!(after_stop(StopBehaviour::Return, None), None);
    }
}
