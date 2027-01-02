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

use alloc::collections::BTreeMap;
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
    pub mixer_master: bool,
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
            mixer_master: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RecordingDefaults {
    pub inputs: alloc::collections::BTreeMap<String, String>,
    pub pcm24: bool,
    /// 16-bit, dithered, whatever `pcm24` says.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    pub pcm16: bool,
    /// What a take's file is called before its number: words, and
    /// [`TAKE_TOKENS`].
    pub pattern: String,
    pub folder: String,
    pub warn_minutes: u32,
    pub monitor: u32,
    /// 0 Automatic, 1 Always, 2 Off.
    pub low_latency: u32,
    /// How much of the armed inputs is kept with nothing recording, seconds,
    /// for what was just played to be a take: none, up to 300.
    pub keep_before: u32,
    /// Target round trip including the interface and processing, milliseconds.
    pub monitor_ms: u32,
}

impl Default for RecordingDefaults {
    fn default() -> Self {
        Self {
            inputs: Default::default(),
            pcm24: false,
            pcm16: false,
            pattern: "$track".into(),
            folder: String::new(),
            warn_minutes: 1,
            monitor: 0,
            low_latency: 0,
            keep_before: 0,
            monitor_ms: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ExportDefaults {
    pub aiff: bool,
    pub sample: u32,
    pub rate: u32,
    pub mono: bool,
    pub dither: bool,
    pub level: u32,
    pub folder: String,
    pub pattern: String,
}

impl ExportDefaults {
    fn is_valid(&self) -> bool {
        !(self.aiff && self.sample == 3)
            && self.sample <= 3
            && matches!(self.rate, 44100 | 48000 | 88200 | 96000)
            && self.level <= 2
            && !self.pattern.trim().is_empty()
            && !self.folder.trim().is_empty()
    }
}

impl Default for ExportDefaults {
    fn default() -> Self {
        Self {
            aiff: false,
            sample: 1,
            rate: 48000,
            mono: false,
            dither: false,
            level: 0,
            folder: "Renders".into(),
            pattern: "$project".into(),
        }
    }
}

/// The Render window's form under a name: what's heard and over what, by
/// their places in its lists, and the files' format, level, name and folder.
/// Of no one song: it names no tracks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ExportPreset {
    pub name: String,
    /// 0 the master, 1 the mix and its buses, 2 stems, 3 tracks alone, 4 a
    /// mix per version.
    pub source: u32,
    /// 0 the whole song, 1 the time selection, 2 each region, 3 `start` to `end`.
    pub over: u32,
    pub start: String,
    pub end: String,
    pub no_tail: bool,
    /// A bounce's rate; 0: the project's.
    pub bounce_rate: u32,
    /// The mix through the song's mastering section, where it has one.
    pub mastering: bool,
    pub format: ExportDefaults,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EditingDefaults {
    pub snap: bool,
    pub ripple: u32,
    pub fade_ms: u32,
    pub crossfade_ms: u32,
    pub shape: u32,
    pub auto_crossfade: bool,
    pub item_open: u32,
}

impl Default for EditingDefaults {
    fn default() -> Self {
        Self {
            snap: true,
            ripple: 0,
            fade_ms: 0,
            crossfade_ms: 10,
            shape: 0,
            auto_crossfade: true,
            item_open: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RecoveryDefaults {
    pub minutes: u32,
    pub copies: u32,
    pub folder: String,
    pub undo: u32,
}

impl Default for RecoveryDefaults {
    fn default() -> Self {
        Self {
            minutes: 0,
            copies: 10,
            folder: String::new(),
            undo: 100,
        }
    }
}

/// How many macros in files are known as read: the latest.
pub const MOST_READ_MACROS: usize = 500;

/// This device's settings, a value per group. A group left out of a file
/// is its default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSettings {
    #[serde(default)]
    pub recovery: RecoveryDefaults,
    #[serde(default)]
    pub editing: EditingDefaults,
    #[serde(default)]
    pub export_defaults: ExportDefaults,
    #[serde(default)]
    pub export_presets: alloc::vec::Vec<ExportPreset>,
    #[serde(default)]
    pub recording: RecordingDefaults,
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
    /// The card a first run shows ("Start here") was answered or put away.
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub plugin_folders: alloc::vec::Vec<String>,
    /// The look each effect opens with, by the effect's id: an installed
    /// look's id. An effect left out opens with the factory's.
    #[serde(default)]
    pub effect_looks: BTreeMap<String, String>,
    /// Your macros, by name.
    #[serde(default)]
    pub macros: alloc::vec::Vec<macros::Macro>,
    /// Macros in files whose steps a person here has read, as they were
    /// then: these run, a file changed since doesn't.
    #[serde(default)]
    pub read_macros: alloc::vec::Vec<macros::Macro>,
    /// The MIDI editor's panels kept by name.
    #[serde(default)]
    pub midi_presets: alloc::vec::Vec<midi_editor::MidiPreset>,
    /// What recording a whole show takes.
    #[serde(default)]
    pub show_recording: show_recording::ShowRecordingSettings,
    /// How this computer stands by for another.
    #[serde(default)]
    pub standby: standby::StandbySettings,
}

/// What a take's name may say of the take, in [`RecordingDefaults::pattern`].
pub const TAKE_TOKENS: [&str; 4] = ["$track", "$song", "$date", "$time"];

/// What the tokens stand for as a recording starts, in the order of
/// [`TAKE_TOKENS`].
#[derive(Debug, Clone, Copy)]
pub struct TakeNamed<'a> {
    pub track: &'a str,
    pub song: &'a str,
    /// `2026-03-14`.
    pub date: &'a str,
    /// `19-05`.
    pub time: &'a str,
}

/// The tokens of `pattern`: `$` and the letters after it.
fn tokens(pattern: &str) -> impl Iterator<Item = &str> {
    pattern.match_indices('$').map(|(at, _)| {
        let word = &pattern[at + 1..];
        let end = word.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(word.len());
        &pattern[at..at + 1 + end]
    })
}

impl RecordingDefaults {
    /// What a take of `named` is called, its number still to come.
    pub fn take_name(&self, named: TakeNamed<'_>) -> String {
        let said = [named.track, named.song, named.date, named.time];
        let mut rest = self.pattern.as_str();
        let mut name = String::new();
        // Once through: a track called "$date" is called that.
        while let Some(at) = rest.find('$') {
            name.push_str(&rest[..at]);
            rest = &rest[at..];
            let token = tokens(rest).next().unwrap_or("$");
            match TAKE_TOKENS.iter().position(|known| *known == token) {
                Some(n) => name.push_str(said[n]),
                None => name.push_str(token),
            }
            rest = &rest[token.len()..];
        }
        name.push_str(rest);
        name
    }

    /// The first token of the pattern that stands for nothing: a slip, for
    /// whoever types it to be told.
    pub fn unknown_token(&self) -> Option<&str> {
        tokens(&self.pattern).find(|token| !TAKE_TOKENS.contains(token))
    }
}

impl DeviceSettings {
    pub fn validate_defaults(&self) -> Result<(), &'static str> {
        let record = &self.recording;
        let export = &self.export_defaults;
        let edit = &self.editing;
        for folder in [&record.folder, &self.recovery.folder] {
            if !folder.is_empty() && !folder.starts_with('/') && !folder.as_bytes().get(1..3).is_some_and(|s| s == b":\\" || s == b":/") {
                return Err("Choose a full recording or backup folder path");
            }
        }
        if !(1..=50).contains(&record.monitor_ms) {
            return Err("Choose a monitoring budget from 1 to 50 ms");
        }
        if record.keep_before > 300 {
            return Err("Keep up to 300 seconds of what's played");
        }
        if record.warn_minutes > 1440
            || record.monitor > 2
            || record.low_latency > 2
            || record.pattern.trim().is_empty()
            || record.pattern.contains(['/', '\\'])
        {
            return Err("Choose a take name without a path and a warning between 0 and 1440 minutes");
        }
        if !export.is_valid() {
            return Err("Invalid render defaults");
        }
        let presets = &self.export_presets;
        if presets.iter().any(|preset| {
            preset.name.trim().is_empty()
                || presets.iter().filter(|other| other.name == preset.name).count() > 1
                || preset.source > 4
                || preset.over > 3
                || !matches!(preset.bounce_rate, 0 | 44100 | 48000 | 88200 | 96000)
                || !preset.format.is_valid()
        }) {
            return Err("Invalid render preset");
        }
        if edit.ripple > 2
            || edit.fade_ms > 10000
            || edit.crossfade_ms > 10000
            || edit.shape > 2
            || edit.item_open > 1
            || edit.crossfade_ms == 0
        {
            return Err("Invalid edit defaults");
        }
        if self.recovery.minutes > 1440 || !(1..=1000).contains(&self.recovery.copies) || !(1..=10000).contains(&self.recovery.undo) {
            return Err("Invalid recovery settings");
        }
        Ok(())
    }
}

/// A change to one group, as the action table names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceAction {
    Recovery(RecoveryDefaults),
    Editing(EditingDefaults),
    Export(ExportDefaults),
    ExportPresets(alloc::vec::Vec<ExportPreset>),
    Recording(RecordingDefaults),
    KeyBindings(KeyAction),
    Transport(TransportPreferenceAction),
    RenderAhead(RenderAheadAction),
    Output(OutputAction),
    Following(Following),
    PluginFailure(PluginFailure),
    Display(Display),
    Midi(midi_device::MidiState),
    OpenHome(bool),
    Started(bool),
    PluginFolders(alloc::vec::Vec<String>),
    EffectLooks(BTreeMap<String, String>),
    /// Kept, in place of one with its name (checked by who asks: `macros::checked`).
    SaveMacro(macros::Macro),
    DeleteMacro(String),
    /// A person has read what one in a file does.
    ReadMacro(macros::Macro),
    MidiPresets(alloc::vec::Vec<midi_editor::MidiPreset>),
    ShowRecording(show_recording::ShowRecordingSettings),
    Standby(standby::StandbySettings),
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
            DeviceAction::Recording(value) => next.recording = value.clone(),
            DeviceAction::Export(value) => next.export_defaults = value.clone(),
            DeviceAction::ExportPresets(value) => next.export_presets = value.clone(),
            DeviceAction::Editing(value) => next.editing = value.clone(),
            DeviceAction::Recovery(value) => next.recovery = value.clone(),
            DeviceAction::KeyBindings(keys) => next.key_bindings = self.key_bindings.apply(keys, is_action)?,
            DeviceAction::Transport(preference) => next.transport = self.transport.apply(preference),
            DeviceAction::RenderAhead(ahead) => next.render_ahead = self.render_ahead.apply(ahead),
            DeviceAction::Import(settings) => next = settings.as_ref().clone(),
            DeviceAction::Following(value) => next.following = *value,
            DeviceAction::PluginFailure(value) => next.plugin_failure = *value,
            DeviceAction::OpenHome(on) => next.open_home = *on,
            DeviceAction::Started(on) => next.started = *on,
            DeviceAction::PluginFolders(folders) => next.plugin_folders = folders.clone(),
            DeviceAction::EffectLooks(looks) => next.effect_looks = looks.clone(),
            DeviceAction::SaveMacro(saved) => match next.macros.iter_mut().find(|other| other.name == saved.name) {
                Some(other) => *other = saved.clone(),
                None => next.macros.push(saved.clone()),
            },
            DeviceAction::ReadMacro(read) if next.read_macros.contains(read) => {}
            DeviceAction::ReadMacro(read) => {
                next.read_macros.push(read.clone());
                let over = next.read_macros.len().saturating_sub(MOST_READ_MACROS);
                next.read_macros.drain(..over);
            }
            DeviceAction::DeleteMacro(name) => next.macros.retain(|other| other.name != *name),
            DeviceAction::MidiPresets(presets) => next.midi_presets = presets.clone(),
            DeviceAction::ShowRecording(value) => next.show_recording = value.clone(),
            DeviceAction::Standby(value) => next.standby = value.clone(),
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

    #[test]
    fn a_take_is_named_after_what_its_pattern_says() {
        let named = |pattern: &str, track| {
            let defaults = RecordingDefaults {
                pattern: pattern.into(),
                ..RecordingDefaults::default()
            };
            let take = TakeNamed {
                track,
                song: "Slow Tide",
                date: "2026-03-14",
                time: "19-05",
            };
            (defaults.take_name(take), defaults.unknown_token().map(String::from))
        };
        assert_eq!(named("$track", "Bass"), ("Bass".into(), None));
        assert_eq!(named("$song - $track $date_$time", "Bass").0, "Slow Tide - Bass 2026-03-14_19-05");
        assert_eq!(named("$track", "$date").0, "$date", "a track's name is only its name");
        assert_eq!(named("Live $trak!", "Bass"), ("Live $trak!".into(), Some("$trak".into())));
        assert_eq!(named("5$ $track", "Bass"), ("5$ Bass".into(), Some("$".into())));
    }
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
