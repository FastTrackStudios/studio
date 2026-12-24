//! This device's settings: what one machine keeps for every song, that is
//! neither the song's (the project document) nor a window's (View state).
//!
//! - [`DeviceSettings`]: one value per group, each the group's own contract
//!   value: the key bindings ([`key_bindings::KeyBindings`]), what stop does
//!   ([`transport::TransportPreferences`]), render-ahead
//!   ([`render_ahead::RenderAhead`]) and the output the engine opens
//!   ([`audio_device::OutputChoice`]).
//! - [`DeviceAction`]: the actions already in the table for those groups
//!   (`key_bindings.*`, `transport_preferences.set_stop_behaviour`,
//!   `render_ahead.set_render_ahead`, `audio_output.choose_output`), and
//!   [`DeviceSettings::apply`], each group's own rule: only key bindings
//!   refuse anything.
//! - [`DeviceSettingsStore`]: the service that keeps them (one file in the
//!   config folder, `device-settings-file`). `device-settings-conformance`
//!   holds its promises.
//!
//! Not synced, not undone: a setting is changed, not a step of a song.
//! Taking a new output or render-ahead up (opening the device again) is the
//! engine's, when [`DeviceAction::reopens`] says it should.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;

use audio_device::{OutputAction, OutputChoice};
use key_bindings::{KeyAction, KeyBindings, KeyError};
use render_ahead::{RenderAhead, RenderAheadAction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use transport::{TransportPreferenceAction, TransportPreferences};

/// This device's settings, a value per group. A group left out of a file
/// is its default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSettings {
    #[serde(default)]
    pub key_bindings: KeyBindings,
    #[serde(default)]
    pub transport: TransportPreferences,
    #[serde(default)]
    pub render_ahead: RenderAhead,
    #[serde(default)]
    pub output: OutputChoice,
}

/// A change to one group, as the action table names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceAction {
    KeyBindings(KeyAction),
    Transport(TransportPreferenceAction),
    RenderAhead(RenderAheadAction),
    Output(OutputAction),
}

impl DeviceAction {
    /// Whether taking this change up opens the audio device again.
    pub fn reopens(&self) -> bool {
        matches!(self, DeviceAction::RenderAhead(_) | DeviceAction::Output(_))
    }
}

impl DeviceSettings {
    /// The settings after `action`, by its group's rule, or why it's
    /// refused. `is_action` says whether a name is an action: a binding
    /// must run one (`actions::is_action`).
    pub fn apply(&self, action: &DeviceAction, is_action: &dyn Fn(&str) -> bool) -> Result<DeviceSettings, KeyError> {
        let mut next = self.clone();
        match action {
            DeviceAction::KeyBindings(keys) => next.key_bindings = self.key_bindings.apply(keys, is_action)?,
            DeviceAction::Transport(preference) => next.transport = self.transport.apply(preference),
            DeviceAction::RenderAhead(ahead) => next.render_ahead = self.render_ahead.apply(ahead),
            DeviceAction::Output(output) => next.output = self.output.apply(output),
        }
        Ok(next)
    }
}

/// Where this device's settings are kept.
#[architect::service(fake)]
pub trait DeviceSettingsStore {
    /// The settings now.
    fn settings(&self) -> DeviceSettings;

    /// Change one group, keep the result, and answer it; or why it's
    /// refused, with nothing changed.
    fn change(&self, action: DeviceAction) -> Result<DeviceSettings, KeyError>;

    /// Why the settings couldn't be read or kept, the last time they
    /// couldn't: a change still holds while the engine runs, and is kept
    /// at the next change that can be.
    fn trouble(&self) -> Option<String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_ahead::MOST_MS;
    use transport::StopBehaviour;

    #[test]
    fn each_action_changes_its_own_group_only() {
        let none = |_: &str| false;
        let start = DeviceSettings::default();
        let stay = start
            .apply(
                &DeviceAction::Transport(TransportPreferenceAction::SetStopBehaviour {
                    behaviour: StopBehaviour::Stay,
                }),
                &none,
            )
            .unwrap();
        assert_eq!(stay.transport.stop, StopBehaviour::Stay);
        assert_eq!(
            DeviceSettings {
                transport: start.transport,
                ..stay.clone()
            },
            start
        );
        let deep = stay
            .apply(
                &DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
                    on: None,
                    depth_ms: Some(u32::MAX),
                    block_frames: None,
                }),
                &none,
            )
            .unwrap();
        assert_eq!(deep.render_ahead.depth_ms, MOST_MS, "held to the group's own bound");
        assert!(
            DeviceAction::RenderAhead(RenderAheadAction::SetRenderAhead {
                on: None,
                depth_ms: None,
                block_frames: None
            })
            .reopens()
        );
    }

    #[test]
    fn a_binding_to_no_action_is_refused() {
        let action = |name: &str| name == "transport.play";
        let with = DeviceSettings::default()
            .apply(&DeviceAction::KeyBindings(KeyAction::AddProfile { name: "Mine".into() }), &action)
            .unwrap();
        let bind = |run: &str| {
            DeviceAction::KeyBindings(KeyAction::BindKeys {
                profile: "Mine".into(),
                binding: key_bindings::Binding {
                    keys: key_bindings::Keys::parse("<C-s>").unwrap(),
                    context: key_bindings::Context::Global,
                    run: action_call::Call::new(run),
                    description: None,
                    release: None,
                },
            })
        };
        assert!(with.apply(&bind("transport.play"), &action).is_ok());
        assert_eq!(
            with.apply(&bind("nothing"), &action),
            Err(KeyError::UnknownAction { name: "nothing".into() })
        );
    }
}
