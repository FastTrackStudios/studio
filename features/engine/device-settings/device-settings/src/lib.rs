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

/// Which devices may follow this machine's transport. Automatic unless disabled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Following {
    #[default]
    Automatic,
    Off,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginFailure {
    #[default]
    Warn,
    Stop,
    Report,
}

/// Arrangement and mixer preferences shared by the windows on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Display {
    pub time_anchor: u8,
    pub row_anchor: u8,
    pub drag_time: bool,
    pub drag_rows: bool,
    pub pointer_line: bool,
    pub meter_hz: u32,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            time_anchor: 0,
            row_anchor: 0,
            drag_time: false,
            drag_rows: false,
            pointer_line: false,
            meter_hz: 60,
        }
    }
}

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
    #[serde(default)]
    pub following: Following,
    #[serde(default)]
    pub plugin_failure: PluginFailure,
    #[serde(default)]
    pub display: Display,
    #[serde(default)]
    pub midi: midi_device::MidiState,
    #[serde(default)]
    pub open_home: bool,
    #[serde(default)]
    pub plugin_folders: alloc::vec::Vec<String>,
}

/// A change to one group, as the action table names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceAction {
    KeyBindings(KeyAction),
    Transport(TransportPreferenceAction),
    RenderAhead(RenderAheadAction),
    Output(OutputAction),
    Following(Following),
    PluginFailure(PluginFailure),
    Display(Display),
    Midi(midi_device::MidiState),
    OpenHome(bool),
    PluginFolders(alloc::vec::Vec<String>),
    Import(alloc::boxed::Box<DeviceSettings>),
}

impl DeviceAction {
    /// Whether taking this change up opens the audio device again.
    pub fn reopens(&self) -> bool {
        matches!(
            self,
            DeviceAction::RenderAhead(_)
                | DeviceAction::Output(OutputAction::ChooseOutput { .. } | OutputAction::ChooseInput { .. })
                | DeviceAction::Import(_)
        )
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
            DeviceAction::Import(settings) => next = settings.as_ref().clone(),
            DeviceAction::Following(value) => next.following = *value,
            DeviceAction::PluginFailure(value) => next.plugin_failure = *value,
            DeviceAction::OpenHome(on) => next.open_home = *on,
            DeviceAction::PluginFolders(folders) => next.plugin_folders = folders.clone(),
            DeviceAction::Midi(state) => {
                next.midi = state.clone();
                next.midi.ports.clear();
            }
            DeviceAction::Display(value) => {
                next.display = Display {
                    time_anchor: value.time_anchor.min(2),
                    row_anchor: value.row_anchor.min(2),
                    meter_hz: value.meter_hz.clamp(15, 120),
                    ..*value
                }
            }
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
