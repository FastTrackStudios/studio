//! Plug-in hosting, as a contract: finding plug-ins, what each is, an
//! instance's life, its parameters, state, latency and tail, its editor,
//! and which plug-ins have crashed or are kept out.
//!
//! - [`PluginId`]: which plug-in, as an effect chain names it: its
//!   [`Format`] and the format's own identifier, written `format:id`
//!   (`clap:com.fasttrackstudio.eq`, `vst3:<class id>`, `vst:ReaEQ`,
//!   `js:utility/volume`, `fts:eq`). That text **is** an
//!   `fx_chain::EffectId`: a slot's effect resolves through
//!   [`PluginHost::describe`] and [`PluginHost::instantiate`].
//! - **Built-in and hosted look the same.** The `fts:` format is Studio's
//!   own processors (the `-dsp` effects, the sampler, the synth); every
//!   other format is a plug-in loaded from disk. A caller never tells them
//!   apart: both have a [`Descriptor`], instances, [`parameters::Parameter`]s,
//!   state as bytes, latency and tail. Only the assembly does, to send
//!   each id to the host that serves its format ([`Format::is_built_in`]).
//! - [`Descriptor`]: a plug-in's identity (id, name, vendor, version), its
//!   ports and whether it's an instrument. [`ScanReport`]: what a scan
//!   found, what failed to load, and what was skipped because it's
//!   blocked. [`search_folders`]: where each format is looked for.
//! - [`Lifecycle`] and [`InstanceAction`]: an instance is made inactive,
//!   activated at a rate and block size, started and stopped processing,
//!   deactivated, and may crash; [`Lifecycle::apply`] says when each step
//!   is refused (CLAP's rules, `clap/plugin.h`, which VST3 and AU follow
//!   in substance).
//! - [`ParameterChange`]: what a plug-in changed itself (its editor, a
//!   gesture), read with [`PluginHost::changes`].
//! - [`State`]: what an instance saves, as opaque bytes, kept byte for
//!   byte. [`Latency`] and [`Tail`]: what it reports. [`EditorToken`]: an
//!   open editor window, opaque.
//! - [`Health`]: whether a plug-in has crashed and how often, and whether
//!   it's kept out. [`Health::after_crash`]: blocked after
//!   [`CRASHES_TO_BLOCK`] crashes.
//! - [`PluginHost`]: the service.
//! - [`SongPosition`]: where the song is on a block's first frame (tempo,
//!   beats, bar and time signature, loop, playing), as every format tells
//!   a plug-in.
//! - [`Placement`], [`Purpose`], [`place`] and [`Placing`]: whether a
//!   plug-in runs in the engine or in a sandbox of its own, chosen per
//!   plug-in; third-party formats default to the sandbox in a mix and to
//!   the engine on the live rig, and a plug-in that asks for an FTS host
//!   extension a sandbox doesn't forward always runs in the engine.
//! - [`TrackTimeline`] and [`TimelineFeed`]: a track's whole notes,
//!   controllers and tempo map, given to each instance, and whether its
//!   plug-in claimed their playback (CLAP's `host-timeline/1`).
//! - [`Trouble`]: a slot whose plug-in crashed, couldn't start or isn't
//!   installed, as it's shown; the slot is bypassed and the show goes on.
//! - **FTS host extensions** (`host-timeline/1`, `host-actions/1`,
//!   `host-events/1`, `clap-extensions`) are CLAP's alone: VST3 and Audio
//!   Units have no equivalent, and their hosts offer none.
//! - [`EffectListing`], [`ParameterListing`] and [`PluginQuery`]: a track's
//!   effects and an effect's parameters as listed (`FX_LIST`, `FX_PARAMS`),
//!   and [`Reloading`]: a rebuilt bundle swapped in under its instances
//!   (`FX_RELOAD`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use parameters::{Normalized, Parameter, ParameterId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A plug-in format. As old Studio's `FxType` (`daw-proto fx/types.rs` at
/// `6985ad98f`: VST2, VST3, AU, JS, CLAP), with LV2, and Studio's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Clap,
    Vst3,
    /// VST 2.
    Vst,
    /// Audio Units (macOS).
    Au,
    Lv2,
    /// REAPER's JSFX.
    Js,
    /// Studio's own processors, compiled in.
    BuiltIn,
}

impl Format {
    pub const ALL: [Format; 7] = [
        Format::Clap,
        Format::Vst3,
        Format::Vst,
        Format::Au,
        Format::Lv2,
        Format::Js,
        Format::BuiltIn,
    ];

    /// How an effect id starts for this format.
    pub const fn prefix(self) -> &'static str {
        match self {
            Format::Clap => "clap",
            Format::Vst3 => "vst3",
            Format::Vst => "vst",
            Format::Au => "au",
            Format::Lv2 => "lv2",
            Format::Js => "js",
            Format::BuiltIn => "fts",
        }
    }

    /// Compiled in, not loaded from disk.
    pub const fn is_built_in(self) -> bool {
        matches!(self, Format::BuiltIn)
    }
}

/// Which plug-in: its format and that format's own identifier (a CLAP id,
/// a VST3 class id, a VST2 or JS name, an AU's type/subtype/manufacturer,
/// an LV2 URI, a built-in's name). Written, and parsed, as `format:id`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId {
    pub format: Format,
    pub id: String,
}

impl PluginId {
    pub fn new(format: Format, id: impl Into<String>) -> PluginId {
        PluginId { format, id: id.into() }
    }

    /// The id in an effect id's text (`fx_chain::EffectId`'s), or why not:
    /// a known format, a colon, and something after it.
    pub fn parse(text: &str) -> Result<PluginId, PluginError> {
        let refused = || PluginError::NotAPluginId { text: text.into() };
        let (prefix, id) = text.split_once(':').ok_or_else(refused)?;
        let format = Format::ALL
            .into_iter()
            .find(|format| format.prefix().eq_ignore_ascii_case(prefix.trim()))
            .ok_or_else(refused)?;
        let id = id.trim();
        if id.is_empty() {
            return Err(refused());
        }
        Ok(PluginId::new(format, id))
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.format.prefix(), self.id)
    }
}

impl TryFrom<String> for PluginId {
    type Error = PluginError;
    fn try_from(text: String) -> Result<PluginId, PluginError> {
        PluginId::parse(&text)
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> String {
        id.to_string()
    }
}

/// One group of audio channels in or out (CLAP's audio port, VST3's bus).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioPort {
    pub name: String,
    pub channels: u16,
    /// The main port: the one a chain passes through. Others are
    /// sidechains and extra outputs.
    #[serde(default)]
    pub main: bool,
}

/// What a plug-in takes in and gives out.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Ports {
    #[serde(default)]
    pub audio_in: Vec<AudioPort>,
    #[serde(default)]
    pub audio_out: Vec<AudioPort>,
    #[serde(default)]
    pub midi_in: bool,
    #[serde(default)]
    pub midi_out: bool,
}

impl Ports {
    /// Which audio input the graph's sound goes into: the one the plug-in
    /// calls main, or its only one.
    #[must_use]
    pub fn main_input(&self) -> Option<usize> {
        self.audio_in
            .iter()
            .position(|port| port.main)
            .or((self.audio_in.len() == 1).then_some(0))
    }

    /// Which audio input is its sidechain: the first besides its main one,
    /// if it has a main one.
    #[must_use]
    pub fn key_input(&self) -> Option<usize> {
        let main = self.main_input()?;
        (0..self.audio_in.len()).find(|index| *index != main)
    }
}

/// A plug-in, as a scan finds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Descriptor {
    pub id: PluginId,
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub version: String,
    /// Makes sound from MIDI (a synth, a sampler), rather than changing
    /// what comes in.
    #[serde(default)]
    pub instrument: bool,
    #[serde(default)]
    pub ports: Ports,
    /// The file or bundle it's loaded from; none for a built-in.
    #[serde(default)]
    pub path: Option<String>,
    /// The FTS host extensions (`com.fasttrackstudio.*`) it asked the host
    /// for when it was read: what keeps it in the engine when a sandbox
    /// can't forward one ([`place`]).
    #[serde(default)]
    pub host_extensions: Vec<String>,
}

/// A plug-in that couldn't be read during a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScanFailure {
    pub path: String,
    pub why: String,
}

/// What a scan found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct ScanReport {
    pub found: Vec<Descriptor>,
    /// Files that looked like plug-ins and didn't load.
    pub failed: Vec<ScanFailure>,
    /// Plug-ins not opened because they're blocked.
    pub blocked: Vec<PluginId>,
}

/// An operating system, for where plug-ins are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

/// The environment variable a format's extra folders are read from, as
/// the format's own spec names it.
pub const fn path_variable(format: Format) -> Option<&'static str> {
    match format {
        Format::Clap => Some("CLAP_PATH"),
        Format::Vst3 => Some("VST3_PATH"),
        Format::Vst => Some("VST_PATH"),
        Format::Lv2 => Some("LV2_PATH"),
        Format::Au | Format::Js | Format::BuiltIn => None,
    }
}

/// Where `format` is looked for on `os`, before the folders in
/// [`path_variable`]. `~` is the user's home. From each format's spec and
/// old Studio's scan (`~/.clap`, `/usr/lib/clap`…, `6985ad98f`).
pub const fn search_folders(format: Format, os: Os) -> &'static [&'static str] {
    match (format, os) {
        (Format::Clap, Os::Linux) => &["~/.clap", "/usr/lib/clap", "/usr/local/lib/clap"],
        (Format::Clap, Os::MacOs) => &["~/Library/Audio/Plug-Ins/CLAP", "/Library/Audio/Plug-Ins/CLAP"],
        (Format::Clap, Os::Windows) => &["%LOCALAPPDATA%\\Programs\\Common\\CLAP", "%COMMONPROGRAMFILES%\\CLAP"],
        (Format::Vst3, Os::Linux) => &["~/.vst3", "/usr/lib/vst3", "/usr/local/lib/vst3"],
        (Format::Vst3, Os::MacOs) => &["~/Library/Audio/Plug-Ins/VST3", "/Library/Audio/Plug-Ins/VST3"],
        (Format::Vst3, Os::Windows) => &["%LOCALAPPDATA%\\Programs\\Common\\VST3", "%COMMONPROGRAMFILES%\\VST3"],
        (Format::Vst, Os::Linux) => &["~/.vst", "/usr/lib/vst", "/usr/local/lib/vst"],
        (Format::Vst, Os::MacOs) => &["~/Library/Audio/Plug-Ins/VST", "/Library/Audio/Plug-Ins/VST"],
        (Format::Vst, Os::Windows) => &["%PROGRAMFILES%\\VSTPlugins", "%PROGRAMFILES%\\Steinberg\\VSTPlugins"],
        (Format::Au, Os::MacOs) => &["~/Library/Audio/Plug-Ins/Components", "/Library/Audio/Plug-Ins/Components"],
        (Format::Lv2, Os::Linux) => &["~/.lv2", "/usr/lib/lv2", "/usr/local/lib/lv2"],
        (Format::Lv2, Os::MacOs) => &["~/Library/Audio/Plug-Ins/LV2", "/Library/Audio/Plug-Ins/LV2"],
        (Format::Lv2, Os::Windows) => &["%APPDATA%\\LV2", "%COMMONPROGRAMFILES%\\LV2"],
        (Format::Js, Os::Linux | Os::MacOs | Os::Windows) => &["~/.config/fts/effects"],
        (Format::Au, Os::Linux | Os::Windows) | (Format::BuiltIn, _) => &[],
    }
}

/// One running copy of a plug-in. Chosen by the host; never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InstanceId(pub u64);

/// What an instance is doing: CLAP's lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Lifecycle {
    /// Made, not activated: parameters, state and the editor work; no audio.
    #[default]
    Inactive,
    /// Activated for this rate and longest block, not yet processing.
    Active { rate: u32, max_frames: u32 },
    /// Processing on the audio thread.
    Processing { rate: u32, max_frames: u32 },
    /// It crashed. It never runs again; a new instance may.
    Crashed { why: String },
}

/// What can be done to an instance's lifecycle. Each names the instance
/// it acts on, so a request from anywhere (the command line, MCP) says
/// which (`{"action": "activate", "instance": 3, "rate": 48000,
/// "max_frames": 512}`); [`Lifecycle::apply`] decides the step alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InstanceAction {
    /// Make it ready to process at `rate`, in blocks of at most `max_frames`.
    Activate { instance: InstanceId, rate: u32, max_frames: u32 },
    /// Let go of what processing needs: it isn't ready until it's activated again.
    Deactivate { instance: InstanceId },
    /// Start an active instance's sound.
    StartProcessing { instance: InstanceId },
    /// Stop an instance's sound; it stays active.
    StopProcessing { instance: InstanceId },
}

impl InstanceAction {
    /// The instance it acts on.
    pub const fn instance(&self) -> InstanceId {
        match self {
            InstanceAction::Activate { instance, .. }
            | InstanceAction::Deactivate { instance }
            | InstanceAction::StartProcessing { instance }
            | InstanceAction::StopProcessing { instance } => *instance,
        }
    }
}

impl Lifecycle {
    /// The lifecycle after `action`, or why it's refused: activate only
    /// when inactive and with a rate and a block, start only when active,
    /// stop only when processing, deactivate only when active (stop
    /// first); nothing once crashed.
    pub fn apply(&self, action: &InstanceAction) -> Result<Lifecycle, PluginError> {
        use InstanceAction as A;
        use Lifecycle as L;
        match (self, action) {
            (L::Crashed { why }, _) => Err(PluginError::Crashed { why: why.clone() }),
            (L::Inactive, A::Activate { rate: 0, .. } | A::Activate { max_frames: 0, .. }) => Err(PluginError::BadActivation),
            (L::Inactive, A::Activate { rate, max_frames, .. }) => Ok(L::Active {
                rate: *rate,
                max_frames: *max_frames,
            }),
            (L::Active { .. } | L::Processing { .. }, A::Activate { .. }) => Err(PluginError::AlreadyActive),
            (L::Active { rate, max_frames }, A::StartProcessing { .. }) => Ok(L::Processing {
                rate: *rate,
                max_frames: *max_frames,
            }),
            (L::Processing { .. }, A::StartProcessing { .. }) => Err(PluginError::AlreadyProcessing),
            (L::Processing { rate, max_frames }, A::StopProcessing { .. }) => Ok(L::Active {
                rate: *rate,
                max_frames: *max_frames,
            }),
            (L::Active { .. }, A::Deactivate { .. }) => Ok(L::Inactive),
            (L::Processing { .. }, A::Deactivate { .. }) => Err(PluginError::StillProcessing),
            (L::Inactive, A::StartProcessing { .. } | A::StopProcessing { .. } | A::Deactivate { .. })
            | (L::Active { .. }, A::StopProcessing { .. }) => Err(PluginError::NotActive),
        }
    }

    /// Whether it may be handed audio.
    pub fn is_processing(&self) -> bool {
        matches!(self, Lifecycle::Processing { .. })
    }
}

/// What an instance saves: opaque, kept byte for byte (a CLAP stream, a
/// VST3 component and controller state, a REAPER chunk's bytes).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct State(pub Vec<u8>);

impl State {
    /// A VST3's state as a VST3 host keeps it: its component's state and
    /// its controller's, each after its length (4 bytes, little-endian).
    pub fn vst3(component: &[u8], controller: &[u8]) -> State {
        let mut bytes = Vec::with_capacity(8 + component.len() + controller.len());
        for part in [component, controller] {
            bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
            bytes.extend_from_slice(part);
        }
        State(bytes)
    }

    /// The component's and the controller's state in a [`State::vst3`];
    /// `None` when it isn't one.
    pub fn vst3_parts(&self) -> Option<(&[u8], &[u8])> {
        fn part(from: &[u8]) -> Option<(&[u8], &[u8])> {
            let length = u32::from_le_bytes(from.get(..4)?.try_into().ok()?) as usize;
            let rest = &from[4..];
            (rest.len() >= length).then(|| rest.split_at(length))
        }
        let (component, rest) = part(&self.0)?;
        let (controller, _) = part(rest)?;
        Some((component, controller))
    }

    /// A JSFX's state as REAPER keeps one in a preset (and `jsfx-host`
    /// loads): its slider line (the values, `-` for a slider it lacks),
    /// a zero byte, then what its `@serialize` wrote.
    pub fn jsfx(slider_line: &str, serialized: &[u8]) -> State {
        let mut bytes = Vec::with_capacity(slider_line.len() + 1 + serialized.len());
        bytes.extend_from_slice(slider_line.trim().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(serialized);
        State(bytes)
    }
}

/// How far behind its input an instance's output is, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Latency(pub u32);

/// How long an instance keeps sounding after its input goes silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tail {
    /// Silent in, silent out at once: it may be put to sleep.
    #[default]
    None,
    Frames(u32),
    /// Never stops (a generator, a drone): never put to sleep.
    Infinite,
}

/// An open editor window. Opaque: only the host that gave it knows what it
/// is (a window handle, a floating window it made).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EditorToken(pub u64);

/// Everything about one instance at a moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Instance {
    pub id: InstanceId,
    pub plugin: PluginId,
    pub lifecycle: Lifecycle,
    pub latency: Latency,
    pub tail: Tail,
    /// Its editor, while open.
    #[serde(default)]
    pub editor: Option<EditorToken>,
}

/// How many crashes keep a plug-in out.
pub const CRASHES_TO_BLOCK: u32 = 3;

/// Whether a plug-in can be used.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "health", rename_all = "snake_case")]
pub enum Health {
    #[default]
    Fine,
    /// It has crashed (while scanned, made or run) this many times since it
    /// was last fine.
    Crashing { crashes: u32, why: String },
    /// Kept out: not scanned, not made. Unblocking makes it fine again.
    Blocked { why: String },
}

impl Health {
    /// After one more crash: blocked at [`CRASHES_TO_BLOCK`]. A blocked
    /// plug-in stays blocked.
    pub fn after_crash(&self, why: &str) -> Health {
        match self {
            Health::Blocked { .. } => self.clone(),
            Health::Fine => Health::Crashing {
                crashes: 1,
                why: why.into(),
            }
            .checked(),
            Health::Crashing { crashes, .. } => Health::Crashing {
                crashes: crashes + 1,
                why: why.into(),
            }
            .checked(),
        }
    }

    fn checked(self) -> Health {
        match self {
            Health::Crashing { crashes, why } if crashes >= CRASHES_TO_BLOCK => Health::Blocked {
                why: format!("crashed {crashes} times, last: {why}"),
            },
            other => other,
        }
    }

    pub fn is_blocked(&self) -> bool {
        matches!(self, Health::Blocked { .. })
    }
}

/// A change a plug-in made to one of its own parameters: a person at its
/// editor, or its own automation. A gesture brackets a drag, so an
/// automation write knows where one starts and ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum ParameterChange {
    Begin {
        parameter: ParameterId,
    },
    Value {
        parameter: ParameterId,
        value: Normalized,
    },
    End {
        parameter: ParameterId,
    },
    /// Something in it changed that is none of its parameters' values (a
    /// preset or a sample chosen in its own window), or its window was
    /// closed: its state is worth keeping again.
    State,
}

/// Why a plug-in or an instance couldn't do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PluginError {
    #[error("\"{text}\" isn't a plug-in id: a format (clap, vst3, vst, au, lv2, js, fts), a colon, an id")]
    NotAPluginId { text: String },
    #[error("there's no plug-in {id}")]
    NoSuchPlugin { id: String },
    /// Not found yet, while the plug-ins are being scanned: it may still be.
    #[error("{id} isn't found yet: the plug-ins are still being scanned")]
    Scanning { id: String },
    #[error("{id} is blocked: {why}")]
    Blocked { id: String, why: String },
    #[error("{id} didn't load: {why}")]
    LoadFailed { id: String, why: String },
    #[error("there's no instance {}", id.0)]
    NoSuchInstance { id: InstanceId },
    #[error("it crashed: {why}")]
    Crashed { why: String },
    #[error("activating needs a sample rate and a block size")]
    BadActivation,
    #[error("it's already active")]
    AlreadyActive,
    #[error("it isn't active")]
    NotActive,
    #[error("it's already processing")]
    AlreadyProcessing,
    #[error("stop it processing first")]
    StillProcessing,
    #[error("it has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("\"{text}\" isn't a value of that parameter")]
    UnreadableValue { text: String },
    #[error("it refused that state: {why}")]
    BadState { why: String },
    #[error("it has no editor")]
    NoEditor,
    #[error("its editor isn't open")]
    EditorClosed,
}

/// A host's plug-ins being found while the engine runs (a scan in the
/// background). The engine makes every slot it can at once; a slot whose
/// plug-in isn't found yet ([`PluginError::Scanning`]) passes its sound
/// through, asks for its plug-in first ([`want`](PluginCatalog::want)),
/// and is made again as the scan finds more. A render waits for the scan.
pub trait PluginCatalog: Send + Sync {
    /// Bundles whose latest scan timed out and can be tried again.
    fn timeouts(&self) -> Vec<String> {
        Vec::new()
    }

    /// How much has been found so far: it grows as the scan goes, and once
    /// more when it ends.
    fn generation(&self) -> u64;
    /// Whether a scan is going.
    fn scanning(&self) -> bool;
    /// Wait, at most `timeout`, until more than `generation` is found or
    /// no scan is going: the generation then.
    fn wait(&self, generation: u64, timeout: core::time::Duration) -> u64;
    /// A plug-in wanted now, by its name as a slot names it: found first.
    fn want(&self, name: &str);
}

/// Finding plug-ins and running them, built-in or hosted alike. The
/// engine's control side holds it; an effect chain's slot resolves its
/// effect id through [`describe`](PluginHost::describe) and
/// [`instantiate`](PluginHost::instantiate). The audio itself is the
/// assembly's: it asks the implementation (not this service) for the
/// instance's processor and puts it in the graph.
#[architect::service(fake)]
pub trait PluginHost {
    /// Look for plug-ins of these formats, skipping blocked ones. A plug-in
    /// that crashes the scan is blocked at once, with why (it would crash
    /// every scan), and the scan carries on.
    fn scan(&self, formats: Vec<Format>) -> ScanReport;

    /// Every plug-in found so far.
    fn plugins(&self) -> Vec<Descriptor>;

    /// What `id` is, or why it isn't one here.
    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError>;

    /// What `id` is, if it's here: [`describe`](PluginHost::describe) for
    /// whoever has an answer for a plug-in that isn't (the graph's plan, asked
    /// at every edit). Not having one is no error, so it's told as none.
    fn find(&self, id: PluginId) -> Option<Descriptor>;

    /// Make an instance of `id`, inactive. Refused if it's blocked.
    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError>;

    /// Unload an instance (deactivating it first).
    fn release(&self, instance: InstanceId) -> Result<(), PluginError>;

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError>;

    /// Move the lifecycle of the instance `action` names, by
    /// [`Lifecycle::apply`]'s rule.
    fn execute(&self, action: InstanceAction) -> Result<(), PluginError>;

    /// Its parameters, in its own order.
    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError>;

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError>;

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError>;

    /// `value` as the instance prints it (`-12.0 dB`).
    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError>;

    /// The value the instance reads `text` as.
    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError>;

    /// What the plug-in changed itself since this was last asked (its
    /// editor, its own gestures), in order. Asking takes them.
    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError>;

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError>;

    /// Run `instance` with a main input and output of `channels` channels
    /// when the plug-in has such a layout, as REAPER runs a plug-in on a
    /// track that wide (Pro-Q 4 as quad on four channels); a plug-in with
    /// none keeps its own. The ports it runs with from then on. Refused
    /// while it's active.
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<Ports, PluginError>;

    /// Tell `instance` whether it's rendered offline (VST3's `kOffline`,
    /// CLAP's offline render mode), as REAPER tells a plug-in: some choose
    /// other algorithms then. A new instance is told what its host was made
    /// for; a render's copy of the song shares the host of an engine that
    /// may play live, and says otherwise here. A format or a plug-in with
    /// no such mode takes it and plays the same. Refused while it's active.
    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError>;

    /// Load what [`save_state`](PluginHost::save_state) gave, from this
    /// plug-in. Every value it held comes back.
    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError>;

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError>;

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError>;

    fn health(&self, id: PluginId) -> Health;

    /// Keep `id` out, or (`blocked: false`) let it back in, fine.
    fn set_blocked(&self, id: PluginId, blocked: bool);
}

mod editor_window;
mod listing;
mod placement;
mod song;
mod stand_in;
mod timeline;
mod trouble;
pub use self::{editor_window::*, listing::*, placement::*, song::*, stand_in::*, timeline::*, trouble::*};

#[cfg(test)]
mod tests;

/// The setting for how many plug-in processes may be starting at once
/// (the scan's helpers reading bundles, and sandboxes starting up, each
/// until its plug-in has loaded): read by the hosts that start them.
/// Each start is a new process that macOS's Gatekeeper checks: on a Mac
/// also building and testing, eight at once with thousands of starts left
/// the system unresponsive long enough for its watchdog to panic it
/// (Voyager, 2026-12-19); 2 there.
pub const HELPERS_SETTING: &str = "FTS_PLUGIN_HELPERS";

/// How many by default ([`HELPERS_SETTING`] unset).
pub const HELPERS_AT_ONCE: usize = 8;

/// How many for [`HELPERS_SETTING`]'s text: a whole number, at least 1;
/// anything else (or nothing) [`HELPERS_AT_ONCE`].
pub fn helpers_from(setting: Option<&str>) -> usize {
    setting
        .and_then(|text| text.trim().parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(HELPERS_AT_ONCE)
}

#[cfg(test)]
mod helpers_tests {
    use super::{HELPERS_AT_ONCE, helpers_from};

    #[test]
    fn the_setting_is_a_whole_number_at_least_one_else_the_default() {
        assert_eq!(helpers_from(Some("2")), 2);
        assert_eq!(helpers_from(Some(" 3 ")), 3);
        for nothing in [None, Some(""), Some("0"), Some("-1"), Some("two")] {
            assert_eq!(helpers_from(nothing), HELPERS_AT_ONCE, "{nothing:?}");
        }
    }
}
