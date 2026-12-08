//! Which output the engine opens: the device, its rate and its block (old
//! `SESSION_AUDIO_DEVICE`, `engine-core`'s audio prefs at `6985ad98f`).
//!
//! **This device's setting**, not the song's: kept with the engine's
//! settings for every song, never in the project document or synced.
//! Taking a change up opens the audio device again, which is the engine's
//! to do when the choice changed. Empty and `0` mean the default.

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The output the engine opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputChoice {
    /// Part of the output device's name; empty: the system's default.
    #[serde(default)]
    pub output_device: String,
    /// Hz; 0: the device's own.
    #[serde(default)]
    pub sample_rate: u32,
    /// Frames; 0: the backend's default.
    #[serde(default)]
    pub buffer_size: u32,
}

impl OutputChoice {
    /// Whether `name` is the device this choice names: any device when it
    /// names none, else one whose name holds it, any case.
    pub fn names(&self, name: &str) -> bool {
        let want = self.output_device.trim();
        want.is_empty()
            || name
                .as_bytes()
                .windows(want.len())
                .any(|window| window.eq_ignore_ascii_case(want.as_bytes()))
    }

    /// The choice after `action`. Nothing is refused (the old action took
    /// any device, rate and size; a device that can't run them refuses at
    /// `AudioDevice::open`, with `DeviceError::Unsupported`).
    pub fn apply(&self, action: &OutputAction) -> OutputChoice {
        match action {
            OutputAction::ChooseOutput {
                output_device,
                sample_rate,
                buffer_size,
            } => OutputChoice {
                output_device: output_device.clone().unwrap_or_else(|| self.output_device.clone()),
                sample_rate: sample_rate.unwrap_or(self.sample_rate),
                buffer_size: buffer_size.unwrap_or(self.buffer_size),
            },
        }
    }
}

/// Changing the output. As JSON `{"action": "choose_output", "sample_rate": 48000}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OutputAction {
    /// The device, rate and block size; any left out stays.
    ChooseOutput {
        #[serde(default)]
        output_device: Option<String>,
        #[serde(default)]
        sample_rate: Option<u32>,
        #[serde(default)]
        buffer_size: Option<u32>,
    },
}

/// The JSON Schema of [`OutputAction`].
pub fn output_action_schema() -> schemars::Schema {
    schemars::schema_for!(OutputAction)
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;

    #[test]
    fn choose_output_changes_what_it_names_and_keeps_the_rest() {
        let chosen = OutputChoice::default().apply(&OutputAction::ChooseOutput {
            output_device: Some("Scarlett".to_string()),
            sample_rate: Some(48_000),
            buffer_size: None,
        });
        assert_eq!(
            chosen,
            OutputChoice {
                output_device: "Scarlett".to_string(),
                sample_rate: 48_000,
                buffer_size: 0
            }
        );
        let smaller = chosen.apply(&OutputAction::ChooseOutput {
            output_device: None,
            sample_rate: None,
            buffer_size: Some(128),
        });
        assert_eq!(
            (smaller.output_device.as_str(), smaller.sample_rate, smaller.buffer_size),
            ("Scarlett", 48_000, 128)
        );
    }

    #[test]
    fn a_choice_names_a_device_by_part_of_its_name() {
        let choice = OutputChoice {
            output_device: "scarlett".to_string(),
            ..OutputChoice::default()
        };
        assert!(choice.names("Focusrite Scarlett 2i2"));
        assert!(!choice.names("Built-in Output"));
        assert!(OutputChoice::default().names("anything"), "none named: the default, any");
    }

    #[test]
    fn the_action_reads_as_json() {
        let action: OutputAction = serde_json::from_str(r#"{"action": "choose_output", "sample_rate": 48000}"#).unwrap();
        assert_eq!(
            action,
            OutputAction::ChooseOutput {
                output_device: None,
                sample_rate: Some(48_000),
                buffer_size: None
            }
        );
        assert!(output_action_schema().as_object().is_some());
    }
}
