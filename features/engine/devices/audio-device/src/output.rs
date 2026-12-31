//! Which output the engine opens: the device, its rate and its block (old
//! `SESSION_AUDIO_DEVICE`, `engine-core`'s audio prefs at `6985ad98f`).
//!
//! **This device's setting**, not the song's: kept with the engine's
//! settings for every song, never in the project document or synced.
//! Taking a change up opens the audio device again, which is the engine's
//! to do when the choice changed. Empty and `0` mean the default.

use crate::{ListenMode, Monitor, MonitorSwitch};
use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The output the engine opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputChoice {
    #[serde(default)]
    pub monitor: Monitor,
    /// Part of the output device's name; empty: the system's default.
    #[serde(default)]
    pub output_device: String,
    /// Hz; 0: the device's own.
    #[serde(default)]
    pub sample_rate: u32,
    /// Frames; 0: the backend's default.
    #[serde(default)]
    pub buffer_size: u32,
    /// The reference heard while songs are heard by their reference (a
    /// follower checking it's in time): on or off, and where.
    #[serde(default)]
    pub reference_monitor: ReferenceMonitor,
    /// Part of the input device's name, what tracks record from; empty:
    /// the output's device when it has inputs, else the system's default
    /// input ([`SYSTEM_DEFAULT`] says that outright).
    #[serde(default)]
    pub input_device: String,
}

/// The reference heard, or not, while songs are heard by their reference:
/// a follower (Ignition after Live or Studio) hears it to know it's in
/// time. On unless turned off; on the master's outputs unless a pair is
/// named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReferenceMonitor {
    #[serde(default = "on")]
    pub on: bool,
    /// The output pair, the first of the two counted from 1 (3: outputs 3
    /// and 4); none: the master's own.
    #[serde(default)]
    pub outputs: Option<u32>,
}

impl Default for ReferenceMonitor {
    fn default() -> ReferenceMonitor {
        ReferenceMonitor { on: true, outputs: None }
    }
}

fn on() -> bool {
    true
}

/// The device named when the system's default output is chosen: whatever
/// the computer plays on (a Mac's Sound settings), followed as it changes
/// from one start to the next. Any case, and `default` says the same.
pub const SYSTEM_DEFAULT: &str = "System default";

/// Whether `name` stands for the system's default device, said outright:
/// [`SYSTEM_DEFAULT`], `default`, or what PipeWire's stand-ins for it are
/// called, which the lists of devices once had and settings may keep.
#[must_use]
pub fn is_the_systems(name: &str) -> bool {
    let name = name.trim();
    [SYSTEM_DEFAULT, "default", "default_output", "default_sink", "default_input"]
        .iter()
        .any(|stands| name.eq_ignore_ascii_case(stands))
}

/// Whether the system lets this app hear an input (the microphone's
/// permission). Only a system that asks says anything but [`Granted`](InputAccess::Granted).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputAccess {
    #[default]
    Granted,
    /// Not asked yet: opening an input would bring the system's question up.
    NotAsked,
    /// Refused: only the system's own settings change it.
    Denied,
}

impl OutputChoice {
    /// Whether this choice is the system's default output, said outright
    /// ([`is_the_systems`]). (An empty choice is none made: what's open
    /// stays, a rig's interface included.)
    pub fn is_system_default(&self) -> bool {
        is_the_systems(&self.output_device)
    }

    /// Whether this choice's input is the system's default input, said
    /// outright ([`is_the_systems`]).
    pub fn input_is_system_default(&self) -> bool {
        is_the_systems(&self.input_device)
    }

    /// Whether `name` is the device this choice names: any device when it
    /// names none or the system's default, else one whose name holds it,
    /// any case.
    pub fn names(&self, name: &str) -> bool {
        let want = self.output_device.trim();
        want.is_empty()
            || self.is_system_default()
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
            // Done, not chosen: the engine plays or asks, nothing is kept.
            OutputAction::PlayTestSound | OutputAction::AllowInput => self.clone(),
            OutputAction::ToggleMonitor { control } => OutputChoice {
                monitor: self.monitor.toggled(*control),
                ..self.clone()
            },
            OutputAction::SetMonitor {
                mode,
                dim,
                cut,
                dim_db,
                level_db,
                reference_db,
            } => {
                let m = self.monitor;
                OutputChoice {
                    monitor: Monitor {
                        mode: mode.unwrap_or(m.mode),
                        dim: dim.unwrap_or(m.dim),
                        cut: cut.unwrap_or(m.cut),
                        dim_db: dim_db.unwrap_or(m.dim_db).clamp(-60, -1),
                        level_db: level_db.unwrap_or(m.level_db).clamp(-90, 0),
                        reference_db: reference_db.unwrap_or(m.reference_db).clamp(-90, 0),
                    },
                    ..self.clone()
                }
            }
            OutputAction::ChooseOutput {
                output_device,
                sample_rate,
                buffer_size,
            } => OutputChoice {
                output_device: output_device.clone().unwrap_or_else(|| self.output_device.clone()),
                sample_rate: sample_rate.unwrap_or(self.sample_rate),
                buffer_size: buffer_size.unwrap_or(self.buffer_size),
                ..self.clone()
            },
            OutputAction::ChooseInput { input_device } => OutputChoice {
                input_device: input_device.clone(),
                ..self.clone()
            },
            OutputAction::SetReferenceMonitor { on, outputs, master } => OutputChoice {
                reference_monitor: ReferenceMonitor {
                    on: on.unwrap_or(self.reference_monitor.on),
                    outputs: match (outputs, master) {
                        (_, true) => None,
                        (Some(first), false) => Some((*first).max(1)),
                        (None, false) => self.reference_monitor.outputs,
                    },
                },
                ..self.clone()
            },
        }
    }
}

/// Changing the output. As JSON `{"action": "choose_output", "sample_rate": 48000}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OutputAction {
    /// Toggle one listening control on the monitor output.
    ToggleMonitor { control: MonitorSwitch },
    /// Set the monitor mode and levels, leaving omitted controls unchanged.
    SetMonitor {
        mode: Option<ListenMode>,
        dim: Option<bool>,
        cut: Option<bool>,
        dim_db: Option<i16>,
        level_db: Option<i16>,
        reference_db: Option<i16>,
    },
    /// The device (part of its name, or `system default`: the computer's
    /// own output), rate and block size; any left out stays.
    ChooseOutput {
        #[serde(default)]
        output_device: Option<String>,
        #[serde(default)]
        sample_rate: Option<u32>,
        #[serde(default)]
        buffer_size: Option<u32>,
    },
    /// The input device tracks record from (part of its name, or `system
    /// default`: the computer's own input).
    ChooseInput { input_device: String },
    /// The reference monitor: on or off, the output pair by its first
    /// output (from 1; 3: outputs 3-4), or back on the master's own
    /// (`master`); any left out stays.
    SetReferenceMonitor {
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        outputs: Option<u32>,
        #[serde(default)]
        master: bool,
    },
    /// Play a short tone on the left of the output, then on the right.
    PlayTestSound,
    /// Have the system ask whether this app may hear an input, where it hasn't yet, and open the input once it may.
    AllowInput,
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
                buffer_size: 0,
                ..OutputChoice::default()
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
    fn the_reference_monitor_is_on_by_default_and_turned_off_moved_and_put_back() {
        let choice = OutputChoice::default();
        assert_eq!(choice.reference_monitor, ReferenceMonitor { on: true, outputs: None });
        let off = choice.apply(&OutputAction::SetReferenceMonitor {
            on: Some(false),
            outputs: None,
            master: false,
        });
        assert!(!off.reference_monitor.on);
        let moved = off.apply(&OutputAction::SetReferenceMonitor {
            on: Some(true),
            outputs: Some(3),
            master: false,
        });
        assert_eq!(
            moved.reference_monitor,
            ReferenceMonitor {
                on: true,
                outputs: Some(3)
            }
        );
        let kept = moved.apply(&OutputAction::ChooseOutput {
            output_device: Some("MiniFuse".to_string()),
            sample_rate: None,
            buffer_size: None,
        });
        assert_eq!(kept.reference_monitor, moved.reference_monitor, "another device keeps the monitor");
        let back = kept.apply(&OutputAction::SetReferenceMonitor {
            on: None,
            outputs: None,
            master: true,
        });
        assert_eq!(back.reference_monitor, ReferenceMonitor { on: true, outputs: None });
        // Settings kept before the monitor read with it on.
        let old: OutputChoice = serde_json::from_str(r#"{"output_device": "MiniFuse", "sample_rate": 48000}"#).unwrap();
        assert!(old.reference_monitor.on);
        let action: OutputAction = serde_json::from_str(r#"{"action": "set_reference_monitor", "on": false}"#).unwrap();
        assert_eq!(
            action,
            OutputAction::SetReferenceMonitor {
                on: Some(false),
                outputs: None,
                master: false
            }
        );
    }

    #[test]
    fn a_test_sound_and_asking_for_the_input_choose_nothing() {
        let choice = OutputChoice {
            output_device: "Scarlett".to_string(),
            ..OutputChoice::default()
        };
        for (name, action) in [
            ("play_test_sound", OutputAction::PlayTestSound),
            ("allow_input", OutputAction::AllowInput),
        ] {
            assert_eq!(choice.apply(&action), choice);
            let read: OutputAction = serde_json::from_value(serde_json::json!({ "action": name })).unwrap();
            assert_eq!(read, action);
        }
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
    fn the_system_default_is_chosen_outright_and_none_chosen_is_not_it() {
        let named = OutputChoice {
            output_device: "MiniFuse".to_string(),
            ..OutputChoice::default()
        };
        let system = named.apply(&OutputAction::ChooseOutput {
            output_device: Some(SYSTEM_DEFAULT.to_string()),
            sample_rate: None,
            buffer_size: None,
        });
        assert!(system.is_system_default() && system.names("MacBook Pro Speakers"));
        assert!(
            OutputChoice {
                output_device: " Default ".to_string(),
                ..OutputChoice::default()
            }
            .is_system_default()
        );
        assert!(!OutputChoice::default().is_system_default(), "none chosen keeps what's open");
        assert!(!named.is_system_default());
        assert!(is_the_systems("default_output"), "kept from a list that had it");
        assert!(!is_the_systems("Default Audio 4") && !is_the_systems(""));
    }

    #[test]
    fn choose_input_names_the_input_and_keeps_the_output() {
        let output = OutputChoice {
            output_device: "Galaxy 32".to_string(),
            buffer_size: 128,
            ..OutputChoice::default()
        };
        let chosen = output.apply(&OutputAction::ChooseInput {
            input_device: "Studio Inputs".to_string(),
        });
        assert_eq!(
            chosen,
            OutputChoice {
                input_device: "Studio Inputs".to_string(),
                ..output.clone()
            }
        );
        let kept = chosen.apply(&OutputAction::ChooseOutput {
            output_device: Some("Apollo".to_string()),
            sample_rate: None,
            buffer_size: None,
        });
        assert_eq!(kept.input_device, "Studio Inputs", "another output keeps the input");
        assert!(!chosen.input_is_system_default() && !OutputChoice::default().input_is_system_default());
        assert!(
            chosen
                .apply(&OutputAction::ChooseInput {
                    input_device: SYSTEM_DEFAULT.to_string()
                })
                .input_is_system_default()
        );
        let action: OutputAction = serde_json::from_str(r#"{"action": "choose_input", "input_device": "Galaxy32"}"#).unwrap();
        assert_eq!(
            action,
            OutputAction::ChooseInput {
                input_device: "Galaxy32".to_string()
            }
        );
        let old: OutputChoice = serde_json::from_str(r#"{"output_device": "MiniFuse"}"#).unwrap();
        assert_eq!(old.input_device, "", "settings kept before it read with none chosen");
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
