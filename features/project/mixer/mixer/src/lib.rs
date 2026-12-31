//! The mixer: each track's channel strip and the master's, what a strip
//! comes to in the mix, and what a meter reads. Values and pure functions,
//! so the engine, the mixer view, the track panel and every test agree.
//!
//! - [`Strip`]: volume, pan, mute, solo, polarity, and for a track its
//!   record arm, input and monitoring (the old `daw-proto` `Track`'s strip
//!   fields, `track/track.rs` at `6985ad98f`). Volume, pan, mute and solo
//!   were on step 2's `track`; they're here now, with the same JSON.
//! - [`Mixer`]: the master's strip and every track's. A track with none
//!   stored has the default: unity, centred, nothing pressed.
//! - [`MixerAction`]: everything anyone can do to strips, and
//!   [`Mixer::apply`]: what each does, and when it's refused.
//! - [`Mixer::mix`] and [`Mixer::pass`]: what a track's fader does to its
//!   sound, and where the sound goes while something is soloed: the old
//!   engine's rules, ported (below).
//! - [`Levels`]: a meter reading, a Measurement, never in the document.
//!
//! **The pan law** is the old engine's only one, REAPER's default: stereo
//! balance with a 0 dB law (`PANMODE 3`, `PANLAW 1`). Centred both sides
//! pass at unity; panned, the far side is turned down and the near side is
//! left alone ([`balance`]; `render/mod.rs:2536`, `balance`).
//!
//! **Folders sum**: a track whose parent send is on (`routing`) goes into
//! its folder's strip, and the folder's volume, pan and mute apply to the
//! sum; at the top it goes to the master. The old engine's `share`
//! (`render/node.rs:986`): edge 0 is the parent, else the master.
//!
//! **Pan modes, laws and width** ([`PanMode`], [`Panning`], [`Matrix`]):
//! REAPER's four modes and its law as a centre gain, each strip's own or
//! the project's. [`Mixer::matrix`] is what a strip does to a stereo
//! signal under all of them; [`Mixer::mix`] stays the old engine's
//! balance at 0 dB, which the matrix equals at the default settings.
//!
//! **Solo** ([`SoloMode`]): in place (the old engine's rule, the default)
//! or ignoring routing; exclusive solo as a setting as well as an action;
//! a solo-safe strip (REAPER's solo defeat) is never silenced by another's
//! solo.
//!
//! **A track's look** ([`Look`]): its colour and icon. Here, not on
//! `track`, because the strip is where they're shown and set (the mixer,
//! the track panel), and this keeps a colour change out of every crate
//! that only needs names and folders.
//!
//! **MIDI ports** ([`MidiPort`]): a strip numbers its MIDI input and output
//! as REAPER does; the port itself is kept beside the number, so a track
//! hears the same keyboard wherever it's listed ([`ListedPorts`]).
//!
//! [`view`]: where the mixer's strips are scrolled ([`MixerViewAction`]), a
//! window's own.
//!
//! **Not here:** groups and VCAs (`group`, which builds on this crate:
//! ganged edits and the VCA rule), the automation mode a fader writes in
//! (`automation`), mix snapshots (`mix-snapshot`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod pan;
mod ports;
mod solo;
pub mod view;

use alloc::{collections::BTreeMap, string::String, vec, vec::Vec};

use routing::{Channels, Routing};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

pub use pan::{DualPan, MAX_PAN_LAW, MIN_PAN_LAW, Matrix, PanMode, Panning, mono};
pub use ports::{ListedPorts, MidiPort, TrackPorts, input_device};
pub use solo::Pass;
pub use view::{MixerViewAction, MixerViewError};

/// The loudest a strip's volume goes: 4 is about +12 dB.
pub const MAX_GAIN: f64 = 4.0;

/// The lowest and highest input trim, dB: a console's preamp range around
/// unity (old Studio had no trim; ±24 dB covers a quiet DI to a hot bus).
pub const MIN_TRIM: f64 = -24.0;
pub const MAX_TRIM: f64 = 24.0;

/// The most characters a track's notes hold.
pub const MAX_NOTES: usize = 4096;

/// The input trim as a hand on it names it: decibels, with no writer, and not
/// the trim-volume envelope, which is a gain.
pub const INPUT_TRIM: &str = "input_trim_db";

/// How an armed track hears its input: REAPER's `I_RECMON`. Monitoring is
/// an armed track's only (the owner, 2026-12-02: "you shouldn't be able to
/// monitor something without it being record enabled"): a track not armed
/// never hears its input, whatever this says. Set on a track not armed, it
/// is kept, and takes effect when the track is armed (a session saved with
/// tracks monitoring unarmed opens as it was, those tracks silent on their
/// input). [`Strip::hears_input`] is the rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Monitoring {
    /// Never.
    #[default]
    Off,
    /// Always.
    On,
    /// Except while playing (tape-style).
    Auto,
}

/// What an armed track does with its input when the project records:
/// REAPER's `I_RECMODE`, its two kinds a person picks between.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Record {
    /// Writes its input to a take.
    #[default]
    Input,
    /// Writes nothing: armed only to play through it (a Signal instrument,
    /// an amp chain), its input heard as its monitoring says. REAPER's
    /// "record: disable (input monitoring only)".
    MonitorOnly,
}

/// What a track records from: REAPER's `I_RECINPUT`, simplified as the old
/// `RecordInput` was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// One of the sound card's inputs, from 0.
    Audio { channel: u32 },
    /// Two of the sound card's inputs side by side, left and right: this
    /// one, from 0, and the next (REAPER's stereo flag, `I_RECINPUT & 1024`).
    Stereo { channel: u32 },
    /// MIDI from one device (or every one) on one channel (or every one).
    /// A device is the n-th hardware MIDI input the computer lists, from
    /// 0, as REAPER numbers it; [`VIRTUAL_KEYBOARD`] is the software
    /// keyboard a play surface or an agent plays into. The port kept
    /// beside the number ([`TrackPorts`]) decides which device it is.
    Midi {
        #[serde(default)]
        device: Option<u8>,
        #[serde(default)]
        channel: Option<u8>,
    },
}

/// The MIDI input device that is the virtual keyboard (a play surface's,
/// an agent's), as REAPER numbers its own: 62, past every device it
/// encodes for hardware (63 is every input).
pub const VIRTUAL_KEYBOARD: u8 = 62;

/// Where a track's MIDI goes out: REAPER's `I_MIDIHWOUT`. A device is
/// numbered as REAPER numbers it, the n-th MIDI output the computer lists
/// (as [`Input::Midi`]'s device is the n-th input), 0 to 31; the port kept
/// beside the number ([`TrackPorts`]) decides which it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct MidiOutput {
    pub device: u8,
    /// The channel (1 to 16) every message is moved to, or none: each
    /// keeps its own.
    #[serde(default)]
    pub channel: Option<u8>,
}

/// The highest MIDI output device REAPER encodes (`I_MIDIHWOUT` keeps 5
/// bits of it).
pub const MAX_MIDI_OUTPUT_DEVICE: u8 = 31;

/// The loudness a fader was locked at: what it's checked against from then on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LockedLevel {
    /// The loudest three seconds asked for, LUFS.
    pub target_lufs: f64,
    /// What it came to when it was locked, LUFS.
    pub measured_lufs: f64,
    /// How far from the target still counts as on it, LU.
    #[serde(default = "level_tolerance")]
    pub tolerance_lu: f64,
}

/// A lock's tolerance when none is said, LU: what a meter shows as no change.
pub const LEVEL_TOLERANCE: f64 = 0.1;

fn level_tolerance() -> f64 {
    LEVEL_TOLERANCE
}

impl LockedLevel {
    /// How far `lufs` is from the target, LU: up is louder.
    #[must_use]
    pub fn drift(&self, lufs: f64) -> f64 {
        lufs - self.target_lufs
    }

    /// Whether `lufs` still counts as the target. The edge counts: -23.1 is within 0.1 of -23.
    #[must_use]
    pub fn holds(&self, lufs: f64) -> bool {
        self.drift(lufs).abs() <= self.tolerance_lu + 1e-9
    }

    fn check(&self) -> Result<(), MixerError> {
        let level = |lufs: f64| (-150.0..=24.0).contains(&lufs);
        if level(self.target_lufs) && level(self.measured_lufs) && (0.0..=24.0).contains(&self.tolerance_lu) {
            Ok(())
        } else {
            Err(MixerError::NoSuchLevel)
        }
    }
}

/// A fader as a recall puts it back: its gain, and its lock with the level kept in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fader {
    pub gain: f64,
    pub locked: bool,
    pub level: Option<LockedLevel>,
}

/// One channel strip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Strip {
    /// Volume as a gain: 1 is unchanged, 0 is silent, up to [`MAX_GAIN`].
    #[serde(default = "unity")]
    pub gain: f64,
    /// Protect the manual fader and its automation from writes.
    #[serde(default)]
    pub volume_locked: bool,
    /// The level it was locked at, when it was locked at one. Gone with the lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_level: Option<LockedLevel>,
    /// −1 is hard left, 0 the middle, 1 hard right.
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub soloed: bool,
    /// Polarity inverted (REAPER's `IPHASE`).
    #[serde(default)]
    pub inverted: bool,
    /// Armed to record. A track's only.
    #[serde(default)]
    pub armed: bool,
    /// A track's only.
    #[serde(default)]
    pub monitoring: Monitoring,
    /// What it records from, or nothing. A track's only.
    #[serde(default)]
    pub input: Option<Input>,
    /// Its input trim, dB ([`MIN_TRIM`] to [`MAX_TRIM`]): a gain on what
    /// the track itself plays and hears (its items, its input), before its
    /// chain, so a hot or quiet source is levelled before it meets a
    /// plug-in. Not on what other tracks send it. A track's only.
    #[serde(default)]
    pub trim: f64,
    /// Stereo width, −1 (sides swapped) to 1 (as it is), 0 mono: REAPER's
    /// `D_WIDTH`. Acts in [`PanMode::StereoPan`].
    #[serde(default = "unity")]
    pub width: f64,
    /// Its own pan mode, or the project's ([`Mixer::pan_mode`]).
    #[serde(default)]
    pub pan_mode: Option<PanMode>,
    /// Its own pan law as the gain at the centre, or the project's.
    #[serde(default)]
    pub pan_law: Option<f64>,
    /// Its two pans in [`PanMode::DualPan`].
    #[serde(default)]
    pub dual: DualPan,
    /// Never silenced by another track's solo: REAPER's solo defeat
    /// (`MUTESOLO`'s third field). A track's only.
    #[serde(default)]
    pub solo_safe: bool,
    /// Which channel of its parent (or the master) its parent send lands
    /// on, from 0: REAPER's `C_MAINSEND_OFFS` (`MAINSEND`'s second field).
    /// A track's only.
    #[serde(default)]
    pub parent_offset: u32,
    /// Where its MIDI goes out, or nowhere. A track's only.
    #[serde(default)]
    pub midi_output: Option<MidiOutput>,
    /// What it does with its input when the project records, armed. A
    /// track's only.
    #[serde(default)]
    pub record: Record,
}

impl Strip {
    /// Whether its input is heard now: armed, with an input, and its
    /// monitoring on, or on auto while stopped or recording (tape style).
    /// A track not armed never hears its input.
    #[must_use]
    pub fn hears_input(&self, playing: bool, recording: bool) -> bool {
        self.armed
            && self.input.is_some()
            && match self.monitoring {
                Monitoring::Off => false,
                Monitoring::On => true,
                Monitoring::Auto => recording || !playing,
            }
    }

    /// Whether a recording writes its input: armed and recording it (not
    /// [`Record::MonitorOnly`]). An armed track with no input chosen
    /// records the sound card's first (REAPER's default for a new track).
    #[must_use]
    pub fn records(&self) -> bool {
        self.armed && self.record == Record::Input
    }
}

fn unity() -> f64 {
    1.0
}

/// A track's look: its colour, its icon, its notes, and where it's shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    /// `0xRRGGBB`, or none (the theme's).
    #[serde(default)]
    pub color: Option<u32>,
    /// The icon's name or file, as the track panel finds it (REAPER's
    /// `TRACKIMGFN`), or none.
    #[serde(default)]
    pub icon: Option<String>,
    /// What someone wrote about it (a mic, a take, what to fix), up to
    /// [`MAX_NOTES`] characters, or none.
    #[serde(default)]
    pub notes: Option<String>,
    /// Left out of the arrangement's track panel and its lanes (REAPER's
    /// "show in TCP" off): it still plays, and the mixer still shows it
    /// unless [`hidden_in_mixer`](Look::hidden_in_mixer).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub hidden_in_arrangement: bool,
    /// Left out of the mixer (REAPER's "show in mixer" off): it still plays.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub hidden_in_mixer: bool,
}

/// One of the master's hardware outputs (REAPER's `MASTERHWOUT`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MasterOutput {
    /// Which outputs of the sound card, from 0.
    pub outputs: Channels,
    #[serde(default = "unity")]
    pub gain: f64,
    #[serde(default)]
    pub muted: bool,
}

impl Default for MasterOutput {
    /// The sound card's first two outputs, at unity.
    fn default() -> MasterOutput {
        MasterOutput {
            outputs: Channels { start: 0, count: 2 },
            gain: 1.0,
            muted: false,
        }
    }
}

fn first_outputs() -> Vec<MasterOutput> {
    vec![MasterOutput::default()]
}

/// How a solo is heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SoloMode {
    /// In place, through its routing: the old engine's rule ([`Pass`]).
    #[default]
    InPlace,
    /// Straight to the master, ignoring where it's routed (REAPER's plain
    /// solo): only what's soloed is heard, each as a listen.
    IgnoreRouting,
    /// Listen before the fader on the monitor pair only.
    Pfl,
    /// Listen after the fader and pan on the monitor pair only.
    Afl,
}

/// Editing a fader is guarded. A deliberate recall restores the gain and
/// the lock, in order, even if the fader was locked on either side.
pub fn restore_volume(id: StripId, from: Fader, to: Fader) -> Vec<MixerAction> {
    let mut actions = Vec::new();
    let lock = |locked, level| MixerAction::SetVolumeLocked { id, locked, level };
    if from.locked && (!to.locked || from.gain != to.gain) {
        actions.push(lock(false, None));
    }
    if from.gain != to.gain {
        actions.push(MixerAction::SetVolume { id, gain: to.gain });
    }
    if to.locked && (!from.locked || from.gain != to.gain || from.level != to.level) {
        actions.push(lock(true, to.level));
    }
    actions
}

impl Strip {
    /// Its fader and lock, as [`restore_volume`] takes them.
    #[must_use]
    pub fn fader(&self) -> Fader {
        Fader {
            gain: self.gain,
            locked: self.volume_locked,
            level: self.locked_level,
        }
    }
}

impl Default for Strip {
    /// Unity, centred, nothing pressed.
    fn default() -> Strip {
        Strip {
            gain: 1.0,
            volume_locked: false,
            locked_level: None,
            pan: 0.0,
            muted: false,
            soloed: false,
            inverted: false,
            armed: false,
            monitoring: Monitoring::Off,
            input: None,
            trim: 0.0,
            width: 1.0,
            pan_mode: None,
            pan_law: None,
            dual: DualPan::default(),
            solo_safe: false,
            parent_offset: 0,
            midi_output: None,
            record: Record::Input,
        }
    }
}

impl Strip {
    /// The strip with its volume and pan brought into range.
    fn tidy(mut self) -> Strip {
        self.gain = if self.gain.is_nan() { 1.0 } else { self.gain.clamp(0.0, MAX_GAIN) };
        self.pan = if self.pan.is_nan() { 0.0 } else { self.pan.clamp(-1.0, 1.0) };
        self.input = self.input.filter(|input| check_input(*input).is_ok());
        self.midi_output = self.midi_output.filter(|output| check_midi_output(*output).is_ok());
        self.width = if self.width.is_nan() { 1.0 } else { self.width.clamp(-1.0, 1.0) };
        self.trim = if self.trim.is_nan() {
            0.0
        } else {
            self.trim.clamp(MIN_TRIM, MAX_TRIM)
        };
        self.pan_law = self.pan_law.filter(|law| check_pan_law(*law).is_ok());
        let side = |pan: f64| if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
        self.dual = DualPan {
            left: side(self.dual.left),
            right: side(self.dual.right),
        };
        self.parent_offset = self.parent_offset.min(routing::MAX_CHANNELS - 2);
        self
    }
}

/// Which strip: the master's or a track's. As JSON a track's is its id
/// (`3`), the master's is `"master"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StripId {
    Track(TrackId),
    Master(MasterWord),
}

/// The word that names the master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MasterWord {
    Master,
}

impl StripId {
    pub const MASTER: StripId = StripId::Master(MasterWord::Master);
}

impl From<TrackId> for StripId {
    fn from(track: TrackId) -> StripId {
        StripId::Track(track)
    }
}

/// What a strip's volume, pan, mute and solo come to: a gain for each side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mix {
    pub left: f32,
    pub right: f32,
}

impl Mix {
    /// Silent: muted, or not part of what's soloed.
    pub const SILENT: Mix = Mix { left: 0.0, right: 0.0 };
    /// Unchanged.
    pub const UNITY: Mix = Mix { left: 1.0, right: 1.0 };

    /// A strip's volume panned by its pan, turned over if its polarity is.
    fn of_strip(strip: &Strip) -> Mix {
        let sign = if strip.inverted { -1.0 } else { 1.0 };
        Mix::of(sign * strip.gain, strip.pan)
    }

    /// `gain` panned to `pan` by the [`balance`] law.
    pub fn of(gain: f64, pan: f64) -> Mix {
        let (left, right) = balance(pan);
        Mix {
            left: (gain * left) as f32,
            right: (gain * right) as f32,
        }
    }
}

/// A stereo signal's gains at `pan` (−1 left … 1 right): stereo balance
/// with a 0 dB law, REAPER's default and the old engine's only law
/// (`render/mod.rs:2536`). Centred both sides pass at unity; panned, the
/// far side is turned down and the near side is left as it is. (The old
/// engine once used a constant-power law, −3 dB a side at the centre, and a
/// centred kick summed through folders and buses lost 3 dB a stage.)
pub fn balance(pan: f64) -> (f64, f64) {
    let pan = if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
}

/// The master's strip and every track's, and the mixer's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mixer {
    #[serde(default)]
    pub master: Strip,
    /// Tracks whose strip isn't the default, by track.
    #[serde(default)]
    tracks: BTreeMap<TrackId, Strip>,
    /// Tracks with a colour or icon, by track.
    #[serde(default)]
    looks: BTreeMap<TrackId, Look>,
    /// The MIDI ports of tracks that keep one, by track.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ports: BTreeMap<TrackId, TrackPorts>,
    /// The pan mode of every strip without its own (REAPER's project
    /// `PANMODE`).
    #[serde(default)]
    pub pan_mode: PanMode,
    /// The pan law, as the gain at the centre, of every strip without its
    /// own (REAPER's project `PANLAW`): 1, 0 dB, as the old engine had it.
    #[serde(default = "unity")]
    pub pan_law: f64,
    #[serde(default)]
    pub solo_mode: SoloMode,
    /// Soloing a track unsolos every other.
    #[serde(default)]
    pub exclusive_solo: bool,
    /// Where the master goes: none is nowhere (a render still hears it).
    #[serde(default = "first_outputs")]
    pub master_outputs: Vec<MasterOutput>,
    /// The track the mix is compared with; none, the song's own reference
    /// tracks (those named so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<TrackId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track_views: Vec<track::TrackView>,
}

/// The mixer's own settings, as a description or a document holds them
/// apart from the strips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Settings {
    #[serde(default)]
    pub pan_mode: PanMode,
    #[serde(default = "unity")]
    pub pan_law: f64,
    #[serde(default)]
    pub solo_mode: SoloMode,
    #[serde(default)]
    pub exclusive_solo: bool,
    #[serde(default = "first_outputs")]
    pub master_outputs: Vec<MasterOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<TrackId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub track_views: Vec<track::TrackView>,
}

impl Default for Settings {
    fn default() -> Settings {
        Mixer::default().settings()
    }
}

impl Default for Mixer {
    /// Every strip the default, balance at 0 dB, solo in place, the master
    /// to the first two outputs.
    fn default() -> Mixer {
        Mixer {
            master: Strip::default(),
            tracks: BTreeMap::new(),
            looks: BTreeMap::new(),
            ports: BTreeMap::new(),
            pan_mode: PanMode::Balance,
            pan_law: 1.0,
            solo_mode: SoloMode::InPlace,
            exclusive_solo: false,
            master_outputs: first_outputs(),
            reference: None,
            track_views: Vec::new(),
        }
    }
}

impl Mixer {
    /// The mixer to play from whatever a merged document or an importer
    /// holds, against `tracks`: a strip for a track that isn't there is
    /// dropped, volumes and pans are brought into range, a bad input is
    /// cleared, and the master never arms, monitors or records.
    pub fn from_parts(master: Strip, strips: impl IntoIterator<Item = (TrackId, Strip)>, tracks: &Tracks) -> Mixer {
        let mut mixer = Mixer {
            master: Strip {
                armed: false,
                monitoring: Monitoring::Off,
                input: None,
                ..master.tidy()
            },
            ..Mixer::default()
        };
        for (track, strip) in strips {
            if tracks.get(track).is_some() {
                mixer.set(track, strip.tidy());
            }
        }
        mixer
    }

    /// Its settings.
    pub fn settings(&self) -> Settings {
        Settings {
            pan_mode: self.pan_mode,
            pan_law: self.pan_law,
            solo_mode: self.solo_mode,
            exclusive_solo: self.exclusive_solo,
            master_outputs: self.master_outputs.clone(),
            reference: self.reference,
            track_views: self.track_views.clone(),
        }
    }

    /// This mixer with `settings`, a law out of range put back to 0 dB, an
    /// output that can't be dropped, and a reference not in `tracks` none.
    pub fn with_settings(mut self, settings: Settings, tracks: &Tracks) -> Mixer {
        self.track_views = settings.track_views;
        self.reference = settings.reference.filter(|track| tracks.get(*track).is_some());
        self.pan_mode = settings.pan_mode;
        self.pan_law = if check_pan_law(settings.pan_law).is_ok() {
            settings.pan_law
        } else {
            1.0
        };
        self.solo_mode = settings.solo_mode;
        self.exclusive_solo = settings.exclusive_solo;
        self.master_outputs = settings
            .master_outputs
            .into_iter()
            .filter(|output| check_output(output).is_ok())
            .collect();
        self
    }

    /// The actions that take this mixer's settings to `to`'s.
    pub fn settings_actions(&self, to: &Settings) -> Vec<MixerAction> {
        let from = self.settings();
        let mut out = Vec::new();
        if from.pan_mode != to.pan_mode || from.pan_law != to.pan_law {
            out.push(MixerAction::SetDefaultPanning {
                mode: to.pan_mode,
                law: to.pan_law,
            });
        }
        if from.track_views != to.track_views {
            out.push(MixerAction::SetTrackViews {
                views: to.track_views.clone(),
            });
        }
        if from.solo_mode != to.solo_mode {
            out.push(MixerAction::SetSoloMode { mode: to.solo_mode });
        }
        if from.exclusive_solo != to.exclusive_solo {
            out.push(MixerAction::SetExclusiveSolo { on: to.exclusive_solo });
        }
        if from.master_outputs != to.master_outputs {
            out.push(MixerAction::SetMasterOutputs {
                outputs: to.master_outputs.clone(),
            });
        }
        if from.reference != to.reference {
            out.push(MixerAction::SetReference { track: to.reference });
        }
        out
    }

    /// This mixer with these looks, those for tracks not in `tracks` left
    /// out (an importer's or a merged document's).
    pub fn with_looks(mut self, looks: impl IntoIterator<Item = (TrackId, Look)>, tracks: &Tracks) -> Mixer {
        for (track, look) in looks {
            if tracks.get(track).is_some() {
                self.set_look(track, look);
            }
        }
        self
    }

    /// A track's look: none unless it's been given one.
    pub fn look(&self, track: TrackId) -> Look {
        self.looks.get(&track).cloned().unwrap_or_default()
    }

    /// The tracks with a colour or icon.
    pub fn looks(&self) -> impl Iterator<Item = (TrackId, &Look)> {
        self.looks.iter().map(|(track, look)| (*track, look))
    }

    fn set_look(&mut self, track: TrackId, look: Look) {
        if look == Look::default() {
            self.looks.remove(&track);
        } else {
            self.looks.insert(track, look);
        }
    }

    /// This mixer with these MIDI ports, those for tracks not in `tracks`,
    /// or beside no device's number, left out (an importer's or a merged
    /// document's). After the strips.
    pub fn with_ports(mut self, ports: impl IntoIterator<Item = (TrackId, TrackPorts)>, tracks: &Tracks) -> Mixer {
        for (track, ports) in ports {
            if tracks.get(track).is_some() {
                self.set_ports(track, ports);
            }
        }
        self
    }

    /// The MIDI ports a track's input and output are, where they're kept.
    pub fn ports(&self, track: TrackId) -> &TrackPorts {
        self.ports.get(&track).unwrap_or(&ports::NO_PORTS)
    }

    fn set_ports(&mut self, track: TrackId, ports: TrackPorts) {
        let ports = ports.fitting(&self.strip(track));
        if ports == TrackPorts::default() {
            self.ports.remove(&track);
        } else {
            self.ports.insert(track, ports);
        }
    }

    /// A track's strip: the default unless it's been changed.
    pub fn strip(&self, track: TrackId) -> Strip {
        self.tracks.get(&track).copied().unwrap_or_default()
    }

    /// The tracks whose strip isn't the default, with their strips.
    pub fn strips(&self) -> impl Iterator<Item = (TrackId, &Strip)> {
        self.tracks.iter().map(|(track, strip)| (*track, strip))
    }

    /// A playback copy including the members of soloed control groups.
    /// Exclusive solo applies to button presses, never to group expansion.
    pub fn with_solo_followers(&self, followers: impl IntoIterator<Item = TrackId>) -> Mixer {
        let mut mix = self.clone();
        for id in followers {
            mix.set(
                id,
                Strip {
                    soloed: true,
                    ..self.strip(id)
                },
            );
        }
        mix
    }

    /// Whether any track is soloed.
    pub fn soloing(&self) -> bool {
        self.tracks.values().any(|strip| strip.soloed)
    }

    /// The mixer without `track`'s strip: what removing a track does here.
    pub fn without_track(&self, track: TrackId) -> Mixer {
        let mut next = self.clone();
        next.tracks.remove(&track);
        next.looks.remove(&track);
        next.ports.remove(&track);
        next.reference = next.reference.filter(|reference| *reference != track);
        next
    }

    /// A strip's panning, the project's mode and law put in where it has
    /// none of its own.
    pub fn panning(&self, strip: &Strip) -> Panning {
        Panning {
            mode: strip.pan_mode.unwrap_or(self.pan_mode),
            law: strip.pan_law.unwrap_or(self.pan_law),
            pan: strip.pan,
            width: strip.width,
            dual: strip.dual,
        }
    }

    /// What `track`'s fader does to a stereo signal under its pan mode, law
    /// and width: silent as [`mix`](Self::mix) is, otherwise its panning's
    /// matrix times its volume, negative when its polarity is inverted. At
    /// the default settings its diagonal is [`mix`](Self::mix)'s.
    pub fn matrix(&self, tracks: &Tracks, routing: &Routing, track: TrackId) -> Matrix {
        let strip = self.strip(track);
        if tracks.get(track).is_none() || strip.muted || self.pass(tracks, routing, track) == Pass::Off {
            return Matrix::SILENT;
        }
        self.strip_matrix(&strip)
    }

    /// The master's, as [`matrix`](Self::matrix).
    pub fn master_matrix(&self) -> Matrix {
        if self.master.muted {
            Matrix::SILENT
        } else {
            self.strip_matrix(&self.master)
        }
    }

    fn strip_matrix(&self, strip: &Strip) -> Matrix {
        let sign = if strip.inverted { -1.0 } else { 1.0 };
        self.panning(strip).matrix().scaled(sign * strip.gain)
    }

    fn set(&mut self, track: TrackId, strip: Strip) {
        if strip == Strip::default() {
            self.tracks.remove(&track);
        } else {
            self.tracks.insert(track, strip);
        }
    }

    /// What `track`'s fader does to its sound: muted or [`Pass::Off`] is
    /// silent; otherwise its volume panned by [`balance`], each side's gain
    /// negative when its polarity is inverted. Where the sound goes is
    /// [`pass`](Self::pass).
    pub fn mix(&self, tracks: &Tracks, routing: &Routing, track: TrackId) -> Mix {
        let strip = self.strip(track);
        if tracks.get(track).is_none() || strip.muted || self.pass(tracks, routing, track) == Pass::Off {
            return Mix::SILENT;
        }
        Mix::of_strip(&strip)
    }

    /// The master's fader.
    pub fn master_mix(&self) -> Mix {
        if self.master.muted {
            Mix::SILENT
        } else {
            Mix::of_strip(&self.master)
        }
    }

    /// What `track` does while something is soloed or a folder it's in is
    /// muted, [`Pass::On`] when neither is. The old engine's rule for solo
    /// (`render/graph.rs`, `solo_mask`), and REAPER's for a muted folder:
    /// everything inside is silent, its sends to elsewhere too.
    pub fn pass(&self, tracks: &Tracks, routing: &Routing, track: TrackId) -> Pass {
        let Some(at) = tracks.index_of(track) else { return Pass::Off };
        if self.in_a_muted_folder(tracks, track) {
            return Pass::Off;
        }
        match self.solo_passes(tracks, routing) {
            Some(passes) => passes[at],
            None => Pass::On,
        }
    }

    /// What every track does while something is soloed or a folder is
    /// muted, in track order; `None` when neither is.
    pub fn passes(&self, tracks: &Tracks, routing: &Routing) -> Option<Vec<Pass>> {
        let silenced: Vec<bool> = tracks.all().iter().map(|track| self.in_a_muted_folder(tracks, track.id)).collect();
        let soloing = self.solo_passes(tracks, routing);
        if soloing.is_none() && !silenced.contains(&true) {
            return None;
        }
        let mut passes = soloing.unwrap_or_else(|| alloc::vec![Pass::On; silenced.len()]);
        for (pass, silenced) in passes.iter_mut().zip(silenced) {
            if silenced {
                *pass = Pass::Off;
            }
        }
        Some(passes)
    }

    /// Whether a folder `track` is in, at any depth, is muted.
    pub fn in_a_muted_folder(&self, tracks: &Tracks, track: TrackId) -> bool {
        let parent = |id: TrackId| tracks.get(id).and_then(|track| track.parent);
        // At most as deep as there are tracks, whatever a merge left.
        core::iter::successors(parent(track), |id| parent(*id))
            .take(tracks.all().len())
            .any(|id| self.strip(id).muted)
    }

    fn solo_passes(&self, tracks: &Tracks, routing: &Routing) -> Option<Vec<Pass>> {
        let strips: Vec<Strip> = tracks.all().iter().map(|track| self.strip(track.id)).collect();
        let soloed: Vec<bool> = strips.iter().map(|strip| strip.soloed).collect();
        let safe: Vec<bool> = strips.iter().map(|strip| strip.solo_safe).collect();
        match self.solo_mode {
            SoloMode::Pfl | SoloMode::Afl => None,
            SoloMode::InPlace => solo::passes(tracks, routing, &soloed, &safe),
            // Each straight to the master: the folders on the way are off.
            SoloMode::IgnoreRouting => soloed.contains(&true).then(|| {
                let heard = soloed.iter().zip(&safe).map(|(soloed, safe)| *soloed || *safe);
                heard.map(|heard| if heard { Pass::Monitor } else { Pass::Off }).collect()
            }),
        }
    }

    /// The mixer after `action` with these `tracks`, or why it's refused.
    pub fn apply(&self, tracks: &Tracks, action: &MixerAction) -> Result<Mixer, MixerError> {
        let mut next = self.clone();
        let track_strip = |id: TrackId| {
            if tracks.get(id).is_some() {
                Ok(self.strip(id))
            } else {
                Err(MixerError::NoSuchTrack { id })
            }
        };
        let strip = |id: StripId| match id {
            StripId::Master(_) => Ok(self.master),
            StripId::Track(track) => track_strip(track),
        };
        let mut put = |id: StripId, strip: Strip| match id {
            StripId::Master(_) => next.master = strip,
            StripId::Track(track) => next.set(track, strip),
        };
        match action {
            MixerAction::SetVolumeLocked { id, locked, level } => {
                let level = level.filter(|_| *locked);
                level.as_ref().map_or(Ok(()), LockedLevel::check)?;
                put(
                    *id,
                    Strip {
                        volume_locked: *locked,
                        locked_level: level,
                        ..strip(*id)?
                    },
                );
            }
            MixerAction::SetVolume { id, gain } => {
                let current = strip(*id)?;
                if current.volume_locked {
                    return Err(MixerError::Locked);
                }
                check_gain(*gain)?;
                put(*id, Strip { gain: *gain, ..current });
            }
            MixerAction::SetPan { id, pan } => {
                check_pan(*pan)?;
                put(*id, Strip { pan: *pan, ..strip(*id)? });
            }
            MixerAction::SetMute { id, muted } => put(
                *id,
                Strip {
                    muted: *muted,
                    ..strip(*id)?
                },
            ),
            MixerAction::SetPolarity { id, inverted } => put(
                *id,
                Strip {
                    inverted: *inverted,
                    ..strip(*id)?
                },
            ),
            MixerAction::SetSolo { id, soloed } => {
                let strip = Strip {
                    soloed: *soloed,
                    ..track_strip(*id)?
                };
                if *soloed && self.exclusive_solo {
                    for (other, strip) in self.strips().filter(|(other, _)| other != id) {
                        put(other.into(), Strip { soloed: false, ..*strip });
                    }
                }
                put((*id).into(), strip);
            }
            MixerAction::SoloOnly { id } => {
                let soloed = Strip {
                    soloed: true,
                    ..track_strip(*id)?
                };
                for (other, strip) in self.strips().filter(|(other, _)| other != id) {
                    put(other.into(), Strip { soloed: false, ..*strip });
                }
                put((*id).into(), soloed);
            }
            MixerAction::ClearSolo => {
                for (track, strip) in self.strips() {
                    put(track.into(), Strip { soloed: false, ..*strip });
                }
            }
            MixerAction::MuteAll { muted } => {
                for track in tracks.all() {
                    put(
                        track.id.into(),
                        Strip {
                            muted: *muted,
                            ..self.strip(track.id)
                        },
                    );
                }
            }
            MixerAction::ArmAll { armed } => {
                let all = tracks.all().iter().filter(|track| !armed || is_recorded_with_all(track, tracks));
                for track in all {
                    let was = self.strip(track.id);
                    // A track of notes isn't given the sound card's.
                    let first = (track.kind != Some(track::TrackKind::Midi)).then_some(Input::Audio { channel: 0 });
                    put(
                        track.id.into(),
                        Strip {
                            armed: *armed,
                            input: if *armed { was.input.or(first) } else { was.input },
                            ..was
                        },
                    );
                }
            }
            MixerAction::SetRecordArm { id, armed } => put(
                (*id).into(),
                Strip {
                    armed: *armed,
                    ..track_strip(*id)?
                },
            ),
            MixerAction::SetMonitoring { id, monitoring } => put(
                (*id).into(),
                Strip {
                    monitoring: *monitoring,
                    ..track_strip(*id)?
                },
            ),
            MixerAction::SetRecord { id, record } => put(
                (*id).into(),
                Strip {
                    record: *record,
                    ..track_strip(*id)?
                },
            ),
            MixerAction::SetInput { id, input, port } => {
                if let Some(input) = input {
                    check_input(*input)?;
                }
                put(
                    (*id).into(),
                    Strip {
                        input: *input,
                        ..track_strip(*id)?
                    },
                );
                next.set_ports(
                    *id,
                    TrackPorts {
                        input: port.clone(),
                        ..self.ports(*id).clone()
                    },
                );
            }
            MixerAction::SetMidiOutput { id, output, port } => {
                if let Some(output) = output {
                    check_midi_output(*output)?;
                }
                put(
                    (*id).into(),
                    Strip {
                        midi_output: *output,
                        ..track_strip(*id)?
                    },
                );
                next.set_ports(
                    *id,
                    TrackPorts {
                        output: port.clone(),
                        ..self.ports(*id).clone()
                    },
                );
            }
            MixerAction::SetWidth { id, width } => {
                if !(-1.0..=1.0).contains(width) {
                    return Err(MixerError::WidthOutOfRange { width: *width });
                }
                put(
                    *id,
                    Strip {
                        width: *width,
                        ..strip(*id)?
                    },
                );
            }
            MixerAction::SetPanMode { id, mode } => put(
                *id,
                Strip {
                    pan_mode: *mode,
                    ..strip(*id)?
                },
            ),
            MixerAction::SetPanLaw { id, law } => {
                if let Some(law) = law {
                    check_pan_law(*law)?;
                }
                put(
                    *id,
                    Strip {
                        pan_law: *law,
                        ..strip(*id)?
                    },
                );
            }
            MixerAction::SetDualPan { id, left, right } => {
                check_pan(*left)?;
                check_pan(*right)?;
                put(
                    *id,
                    Strip {
                        dual: DualPan {
                            left: *left,
                            right: *right,
                        },
                        ..strip(*id)?
                    },
                );
            }
            MixerAction::SetSoloSafe { id, safe } => put(
                (*id).into(),
                Strip {
                    solo_safe: *safe,
                    ..track_strip(*id)?
                },
            ),
            MixerAction::SetParentOffset { id, offset } => {
                if *offset > routing::MAX_CHANNELS - 2 {
                    return Err(MixerError::OffsetOutOfRange { offset: *offset });
                }
                put(
                    (*id).into(),
                    Strip {
                        parent_offset: *offset,
                        ..track_strip(*id)?
                    },
                );
            }
            MixerAction::SetDefaultPanning { mode, law } => {
                check_pan_law(*law)?;
                next.pan_mode = *mode;
                next.pan_law = *law;
            }
            MixerAction::SetTrackViews { views } => next.track_views.clone_from(views),
            MixerAction::SetSoloMode { mode } => next.solo_mode = *mode,
            MixerAction::SetExclusiveSolo { on } => next.exclusive_solo = *on,
            MixerAction::SetReference { track } => {
                track.map(track_strip).transpose()?;
                next.reference = *track;
            }
            MixerAction::SetColor { id, color } => {
                track_strip(*id)?;
                if color.is_some_and(|color| color > 0xFF_FF_FF) {
                    return Err(MixerError::BadColor {
                        color: color.unwrap_or_default(),
                    });
                }
                next.set_look(
                    *id,
                    Look {
                        color: *color,
                        ..self.look(*id)
                    },
                );
            }
            MixerAction::SetTrim { id, db } => {
                if !(MIN_TRIM..=MAX_TRIM).contains(db) {
                    return Err(MixerError::TrimOutOfRange { db: *db });
                }
                let at = StripId::Track(*id);
                put(
                    at,
                    Strip {
                        trim: *db,
                        ..track_strip(*id)?
                    },
                );
            }
            MixerAction::SetNotes { id, notes } => {
                track_strip(*id)?;
                let length = notes.as_ref().map_or(0, |notes| notes.chars().count());
                if length > MAX_NOTES {
                    return Err(MixerError::NotesTooLong { length });
                }
                let notes = notes.clone().filter(|notes| !notes.trim().is_empty());
                next.set_look(*id, Look { notes, ..self.look(*id) });
            }
            MixerAction::SetIcon { id, icon } => {
                track_strip(*id)?;
                if icon.as_ref().is_some_and(|icon| icon.trim().is_empty()) {
                    return Err(MixerError::EmptyIcon);
                }
                next.set_look(
                    *id,
                    Look {
                        icon: icon.clone(),
                        ..self.look(*id)
                    },
                );
            }
            MixerAction::SetShownInArrangement { id, shown } => {
                track_strip(*id)?;
                next.set_look(
                    *id,
                    Look {
                        hidden_in_arrangement: !*shown,
                        ..self.look(*id)
                    },
                );
            }
            MixerAction::SetShownInMixer { id, shown } => {
                track_strip(*id)?;
                next.set_look(
                    *id,
                    Look {
                        hidden_in_mixer: !*shown,
                        ..self.look(*id)
                    },
                );
            }
            MixerAction::SetMasterOutputs { outputs } => {
                for output in outputs {
                    check_output(output)?;
                }
                next.master_outputs.clone_from(outputs);
            }
        }
        Ok(next)
    }
}

/// Whether `track` is armed with every other: it holds sound or notes of
/// its own, and isn't what the others play to.
fn is_recorded_with_all(track: &track::Track, tracks: &Tracks) -> bool {
    use track::TrackKind as K;
    let of_its_own = matches!(track.kind, None | Some(K::Audio | K::Midi | K::Mixed));
    let holds_tracks = tracks.all().iter().any(|other| other.parent == Some(track.id));
    let played_to = |word: &str| {
        ["click", "count", "cue", "cues", "guide", "guides", "reference"]
            .iter()
            .any(|name| word.eq_ignore_ascii_case(name))
    };
    of_its_own && !holds_tracks && !track.name.split(|c: char| !c.is_alphanumeric()).any(played_to)
}

fn check_pan_law(law: f64) -> Result<(), MixerError> {
    if (MIN_PAN_LAW..=MAX_PAN_LAW).contains(&law) {
        Ok(())
    } else {
        Err(MixerError::PanLawOutOfRange { law })
    }
}

/// An output pair (or one, or more) the sound card can have, at a gain a
/// fader can reach.
fn check_output(output: &MasterOutput) -> Result<(), MixerError> {
    let Channels { start, count } = output.outputs;
    let fits = count >= 1 && start.checked_add(count).is_some_and(|end| end <= routing::MAX_CHANNELS);
    if !fits || !(0.0..=MAX_GAIN).contains(&output.gain) {
        return Err(MixerError::BadOutput { output: *output });
    }
    Ok(())
}

fn check_gain(gain: f64) -> Result<(), MixerError> {
    if (0.0..=MAX_GAIN).contains(&gain) {
        Ok(())
    } else {
        Err(MixerError::GainOutOfRange { gain })
    }
}

fn check_pan(pan: f64) -> Result<(), MixerError> {
    if (-1.0..=1.0).contains(&pan) {
        Ok(())
    } else {
        Err(MixerError::PanOutOfRange { pan })
    }
}

/// The highest input REAPER encodes (`I_RECINPUT` keeps 10 bits of it), and
/// MIDI channels are 1 to 16.
fn check_input(input: Input) -> Result<(), MixerError> {
    let ok = match input {
        Input::Audio { channel } => channel < 1024,
        Input::Stereo { channel } => channel < 1023,
        Input::Midi { channel, .. } => channel.is_none_or(|channel| (1..=16).contains(&channel)),
    };
    if ok { Ok(()) } else { Err(MixerError::BadInput { input }) }
}

/// A device REAPER can encode, and a channel 1 to 16.
fn check_midi_output(output: MidiOutput) -> Result<(), MixerError> {
    let ok = output.device <= MAX_MIDI_OUTPUT_DEVICE && output.channel.is_none_or(|channel| (1..=16).contains(&channel));
    if ok { Ok(()) } else { Err(MixerError::BadMidiOutput { output }) }
}

/// Everything anyone can do to the strips. As JSON an action is
/// `{"action": "set_volume", "id": 3, "gain": 0.5}`; the master's id is
/// `"master"`.
///
/// Covers the old `TRACK_SET` (volume, pan, mute, solo, phase, monitor),
/// `TRACK_ARM` (record arm and input), and the Tracks service's
/// `set_solo_exclusive`, `clear_all_solo`, `mute_all`/`unmute_all` and
/// `set_color`; and what REAPER's track has that the old engine didn't
/// act on: width, pan mode and law, dual pan, solo defeat, the parent
/// send's channel, the icon, the master's hardware outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MixerAction {
    /// Store the named layouts with the song. Recall is a window action.
    SetTrackViews { views: Vec<track::TrackView> },
    /// Set a strip's volume as a gain: 1 unchanged, 0 silent, at most 4.
    SetVolume { id: StripId, gain: f64 },
    /// Lock or unlock a fader. Existing automation still plays. `level`:
    /// the loudness it's locked at, kept with the lock.
    SetVolumeLocked {
        id: StripId,
        locked: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<LockedLevel>,
    },
    /// Set a strip's pan: −1 hard left, 0 middle, 1 hard right.
    SetPan { id: StripId, pan: f64 },
    /// Mute or unmute a strip.
    SetMute { id: StripId, muted: bool },
    /// Invert a strip's polarity, or not.
    SetPolarity { id: StripId, inverted: bool },
    /// Solo or unsolo a track. While any track is soloed, only what's
    /// soloed, what's inside it and its way to the master sound.
    SetSolo { id: TrackId, soloed: bool },
    /// Solo one track and unsolo every other.
    SoloOnly { id: TrackId },
    /// Unsolo every track.
    ClearSolo,
    /// Mute, or unmute, every track (not the master).
    MuteAll { muted: bool },
    /// Arm a track to record, or disarm it.
    SetRecordArm { id: TrackId, armed: bool },
    /// Arm every track that records, one with no input on the first; or
    /// disarm every track. Folders, lights, and the tracks named for the
    /// click, the count, a cue, the guide or the reference aren't armed.
    ArmAll { armed: bool },
    /// How an armed track hears its input: off, on, or auto (not while
    /// playing). Set unarmed, kept for when it is armed.
    SetMonitoring { id: TrackId, monitoring: Monitoring },
    /// Whether an armed track writes its input when the project records,
    /// or only plays through it.
    SetRecord { id: TrackId, record: Record },
    /// What a track records from, or nothing. `port` is the MIDI device
    /// meant, kept so the track finds it again wherever it's listed; left
    /// out, the one listed at the input's number now.
    SetInput {
        id: TrackId,
        #[serde(default)]
        input: Option<Input>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<MidiPort>,
    },
    /// Where a track's MIDI goes out, or nowhere. `port` is the output
    /// meant, as [`SetInput`](MixerAction::SetInput)'s is.
    SetMidiOutput {
        id: TrackId,
        #[serde(default)]
        output: Option<MidiOutput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<MidiPort>,
    },
    /// Set a strip's stereo width: −1 sides swapped, 0 mono, 1 as it is.
    SetWidth { id: StripId, width: f64 },
    /// Set a track's input trim, dB, −24 to 24: a gain on what the track
    /// plays and records, before its chain.
    SetTrim { id: TrackId, db: f64 },
    /// Give a strip its own pan mode, or (none) the project's.
    SetPanMode {
        id: StripId,
        #[serde(default)]
        mode: Option<PanMode>,
    },
    /// Give a strip its own pan law (the gain at the centre, 0.25 to 2),
    /// or (none) the project's.
    SetPanLaw {
        id: StripId,
        #[serde(default)]
        law: Option<f64>,
    },
    /// Set a strip's two pans for dual pan, each −1 to 1.
    SetDualPan { id: StripId, left: f64, right: f64 },
    /// Make a track solo-safe (never silenced by another's solo), or not.
    SetSoloSafe { id: TrackId, safe: bool },
    /// Which channel of its parent a track's parent send lands on.
    SetParentOffset { id: TrackId, offset: u32 },
    /// The pan mode and law of every strip without its own.
    SetDefaultPanning { mode: PanMode, law: f64 },
    /// Solo in place, or ignoring routing.
    SetSoloMode { mode: SoloMode },
    /// Whether soloing a track unsolos every other.
    SetExclusiveSolo { on: bool },
    /// A track's colour (`0xRRGGBB`), or none.
    SetColor {
        id: TrackId,
        #[serde(default)]
        color: Option<u32>,
    },
    /// A track's icon, or none.
    SetIcon {
        id: TrackId,
        #[serde(default)]
        icon: Option<String>,
    },
    /// A track's notes, or none (empty text is none).
    SetNotes {
        id: TrackId,
        #[serde(default)]
        notes: Option<String>,
    },
    /// A track shown in the arrangement (its panel and lanes), or left out
    /// of it: REAPER's "show in TCP". It still plays.
    SetShownInArrangement { id: TrackId, shown: bool },
    /// A track shown in the mixer, or left out of it: REAPER's "show in
    /// mixer". It still plays.
    SetShownInMixer { id: TrackId, shown: bool },
    /// Where the master goes: its hardware outputs, each with its gain and
    /// mute. None is nowhere.
    SetMasterOutputs { outputs: Vec<MasterOutput> },
    /// The track the mix is compared with, or (none) the song's own
    /// reference tracks.
    SetReference {
        #[serde(default)]
        track: Option<TrackId>,
    },
}

/// Why a mixer action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MixerError {
    #[error("Locked")]
    Locked,
    #[error("a fader is locked at a level from -150 to 24 LUFS, within 24 LU of it")]
    NoSuchLevel,
    #[error("there's no track {}", id.0)]
    NoSuchTrack { id: TrackId },
    #[error("a gain of {gain} is outside 0 to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("a pan of {pan} is outside −1 to 1")]
    PanOutOfRange { pan: f64 },
    #[error("that input doesn't exist: an audio input is 0 to 1023, a MIDI channel 1 to 16")]
    BadInput { input: Input },
    #[error("that MIDI output doesn't exist: a device is 0 to {MAX_MIDI_OUTPUT_DEVICE}, a channel 1 to 16")]
    BadMidiOutput { output: MidiOutput },
    #[error("a width of {width} is outside −1 to 1")]
    WidthOutOfRange { width: f64 },
    #[error("a trim of {db} dB is outside {MIN_TRIM} to {MAX_TRIM}")]
    TrimOutOfRange { db: f64 },
    #[error("notes of {length} characters are longer than {MAX_NOTES}")]
    NotesTooLong { length: usize },
    #[error("a pan law of {law} is outside {MIN_PAN_LAW} to {MAX_PAN_LAW} (the gain at the centre)")]
    PanLawOutOfRange { law: f64 },
    #[error("a parent channel of {offset} is past the last pair")]
    OffsetOutOfRange { offset: u32 },
    #[error("{color:#x} isn't a colour: 0xRRGGBB")]
    BadColor { color: u32 },
    #[error("an icon needs a name")]
    EmptyIcon,
    #[error("the master can't go to those outputs at that gain")]
    BadOutput { output: MasterOutput },
}

/// A meter's reading: one strip's levels as linear magnitudes (not dB),
/// after its fader: each side's block peak and its decaying hold (the old
/// `TrackLevels`), the block's RMS, and how many blocks have gone over full
/// scale since the meter began. A Measurement: read at the reader's pace,
/// never stored.
///
/// Clip hold is the reader's: it keeps the `clips` it last acknowledged,
/// and shows a clip while the meter's count is past it
/// ([`Levels::clipped_since`]); nothing travels back to the audio thread.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Levels {
    pub peak_left: f32,
    pub peak_right: f32,
    pub hold_left: f32,
    pub hold_right: f32,
    #[serde(default)]
    pub rms_left: f32,
    #[serde(default)]
    pub rms_right: f32,
    /// Blocks that went over full scale on either side, so far.
    #[serde(default)]
    pub clips: u64,
    /// How alike the two sides were over the last block: 1 the same, 0
    /// unrelated (or silent), −1 one the other turned over.
    #[serde(default)]
    pub correlation: f32,
    /// Its loudness, where the strip measures it (the master always).
    #[serde(default)]
    pub loudness: Option<Loudness>,
}

/// How much a hold falls each block: about half a second after a transient
/// at a hundred blocks a second (the old `metering::HOLD_DECAY`).
pub const HOLD_DECAY: f32 = 0.96;

/// A strip's loudness (EBU R128, ITU-R BS.1770): momentary (400 ms),
/// short-term (3 s) and integrated (gated, since it was last reset) in
/// LUFS, and the true peak (oversampled, the louder side) in dBTP.
/// −200 is silence or nothing measured yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Loudness {
    pub momentary: f32,
    pub short_term: f32,
    pub integrated: f32,
    pub true_peak: f32,
}

impl Levels {
    /// The reading after a block whose peaks were `left` and `right`: the
    /// holds fall by [`HOLD_DECAY`] and are caught up by a higher peak
    /// (`TrackMeter::write`).
    pub fn after_block(self, left: f32, right: f32) -> Levels {
        Levels {
            peak_left: left,
            peak_right: right,
            hold_left: (self.hold_left * HOLD_DECAY).max(left),
            hold_right: (self.hold_right * HOLD_DECAY).max(right),
            ..self
        }
    }

    /// Whether either side went over full scale.
    pub fn clipped(&self) -> bool {
        self.peak_left > 1.0 || self.peak_right > 1.0
    }

    /// Whether the meter has clipped since the reader acknowledged
    /// `acknowledged` clips: a clip indicator held until it's cleared (the
    /// reader clears it by keeping this reading's `clips`).
    pub fn clipped_since(&self, acknowledged: u64) -> bool {
        self.clips > acknowledged
    }
}

/// The JSON Schema of [`MixerAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MixerAction)
}

#[cfg(test)]
mod tests;
