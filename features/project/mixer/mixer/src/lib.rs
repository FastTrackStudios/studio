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
//! **Not here:** groups and VCAs (`GroupFamily`), width and the other
//! REAPER pan modes, sidechain keys in the solo rule (`with_keys`), the
//! automation mode a fader writes in (`automation`), mix snapshots and
//! variants.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod solo;

use alloc::{collections::BTreeMap, vec::Vec};

use routing::Routing;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

pub use solo::Pass;

/// The loudest a strip's volume goes: 4 is about +12 dB.
pub const MAX_GAIN: f64 = 4.0;

/// When a track's input is heard: REAPER's `I_RECMON`.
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

/// What a track records from: REAPER's `I_RECINPUT`, simplified as the old
/// `RecordInput` was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// One of the sound card's inputs, from 0.
    Audio { channel: u32 },
    /// MIDI from one device (or every one) on one channel (or every one).
    Midi {
        #[serde(default)]
        device: Option<u8>,
        #[serde(default)]
        channel: Option<u8>,
    },
}

/// One channel strip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Strip {
    /// Volume as a gain: 1 is unchanged, 0 is silent, up to [`MAX_GAIN`].
    #[serde(default = "unity")]
    pub gain: f64,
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
}

fn unity() -> f64 {
    1.0
}

impl Default for Strip {
    /// Unity, centred, nothing pressed.
    fn default() -> Strip {
        Strip {
            gain: 1.0,
            pan: 0.0,
            muted: false,
            soloed: false,
            inverted: false,
            armed: false,
            monitoring: Monitoring::Off,
            input: None,
        }
    }
}

impl Strip {
    /// The strip with its volume and pan brought into range.
    fn tidy(mut self) -> Strip {
        self.gain = if self.gain.is_nan() { 1.0 } else { self.gain.clamp(0.0, MAX_GAIN) };
        self.pan = if self.pan.is_nan() { 0.0 } else { self.pan.clamp(-1.0, 1.0) };
        self.input = self.input.filter(|input| check_input(*input).is_ok());
        self
    }
}

/// Which strip: the master's or a track's. As JSON a track's is its id
/// (`3`), the master's is `"master"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StripId {
    Track(TrackId),
    Master(MasterWord),
}

/// The word that names the master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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

/// The master's strip and every track's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mixer {
    #[serde(default)]
    pub master: Strip,
    /// Tracks whose strip isn't the default, by track.
    #[serde(default)]
    tracks: BTreeMap<TrackId, Strip>,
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
            tracks: BTreeMap::new(),
        };
        for (track, strip) in strips {
            if tracks.get(track).is_some() {
                mixer.set(track, strip.tidy());
            }
        }
        mixer
    }

    /// A track's strip: the default unless it's been changed.
    pub fn strip(&self, track: TrackId) -> Strip {
        self.tracks.get(&track).copied().unwrap_or_default()
    }

    /// The tracks whose strip isn't the default, with their strips.
    pub fn strips(&self) -> impl Iterator<Item = (TrackId, &Strip)> {
        self.tracks.iter().map(|(track, strip)| (*track, strip))
    }

    /// Whether any track is soloed.
    pub fn soloing(&self) -> bool {
        self.tracks.values().any(|strip| strip.soloed)
    }

    /// The mixer without `track`'s strip: what removing a track does here.
    pub fn without_track(&self, track: TrackId) -> Mixer {
        let mut next = self.clone();
        next.tracks.remove(&track);
        next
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
        if self.master.muted { Mix::SILENT } else { Mix::of_strip(&self.master) }
    }

    /// What `track` does while something is soloed, [`Pass::On`] when
    /// nothing is. The old engine's rule (`render/graph.rs`, `solo_mask`).
    pub fn pass(&self, tracks: &Tracks, routing: &Routing, track: TrackId) -> Pass {
        let Some(at) = tracks.index_of(track) else { return Pass::Off };
        match self.passes(tracks, routing) {
            Some(passes) => passes[at],
            None => Pass::On,
        }
    }

    /// What every track does while something is soloed, in track order;
    /// `None` when nothing is.
    pub fn passes(&self, tracks: &Tracks, routing: &Routing) -> Option<Vec<Pass>> {
        let soloed: Vec<bool> = tracks.all().iter().map(|track| self.strip(track.id).soloed).collect();
        solo::passes(tracks, routing, &soloed)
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
            MixerAction::SetVolume { id, gain } => {
                check_gain(*gain)?;
                put(*id, Strip { gain: *gain, ..strip(*id)? });
            }
            MixerAction::SetPan { id, pan } => {
                check_pan(*pan)?;
                put(*id, Strip { pan: *pan, ..strip(*id)? });
            }
            MixerAction::SetMute { id, muted } => put(*id, Strip { muted: *muted, ..strip(*id)? }),
            MixerAction::SetPolarity { id, inverted } => put(*id, Strip { inverted: *inverted, ..strip(*id)? }),
            MixerAction::SetSolo { id, soloed } => put((*id).into(), Strip { soloed: *soloed, ..track_strip(*id)? }),
            MixerAction::SoloOnly { id } => {
                let soloed = Strip { soloed: true, ..track_strip(*id)? };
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
                    put(track.id.into(), Strip { muted: *muted, ..self.strip(track.id) });
                }
            }
            MixerAction::SetRecordArm { id, armed } => put((*id).into(), Strip { armed: *armed, ..track_strip(*id)? }),
            MixerAction::SetMonitoring { id, monitoring } => put(
                (*id).into(),
                Strip {
                    monitoring: *monitoring,
                    ..track_strip(*id)?
                },
            ),
            MixerAction::SetInput { id, input } => {
                if let Some(input) = input {
                    check_input(*input)?;
                }
                put((*id).into(), Strip { input: *input, ..track_strip(*id)? });
            }
        }
        Ok(next)
    }
}

fn check_gain(gain: f64) -> Result<(), MixerError> {
    if (0.0..=MAX_GAIN).contains(&gain) { Ok(()) } else { Err(MixerError::GainOutOfRange { gain }) }
}

fn check_pan(pan: f64) -> Result<(), MixerError> {
    if (-1.0..=1.0).contains(&pan) { Ok(()) } else { Err(MixerError::PanOutOfRange { pan }) }
}

/// The highest input REAPER encodes (`I_RECINPUT` keeps 10 bits of it), and
/// MIDI channels are 1 to 16.
fn check_input(input: Input) -> Result<(), MixerError> {
    let ok = match input {
        Input::Audio { channel } => channel < 1024,
        Input::Midi { channel, .. } => channel.is_none_or(|channel| (1..=16).contains(&channel)),
    };
    if ok { Ok(()) } else { Err(MixerError::BadInput { input }) }
}

/// Everything anyone can do to the strips. As JSON an action is
/// `{"action": "set_volume", "id": 3, "gain": 0.5}`; the master's id is
/// `"master"`.
///
/// Covers the old `TRACK_SET` (volume, pan, mute, solo, phase, monitor),
/// `TRACK_ARM` (record arm and input), and the Tracks service's
/// `set_solo_exclusive`, `clear_all_solo`, `mute_all`/`unmute_all`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MixerAction {
    /// Set a strip's volume as a gain: 1 unchanged, 0 silent, at most 4.
    SetVolume { id: StripId, gain: f64 },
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
    /// When a track's input is heard: off, on, or auto (not while playing).
    SetMonitoring { id: TrackId, monitoring: Monitoring },
    /// What a track records from, or nothing.
    SetInput {
        id: TrackId,
        #[serde(default)]
        input: Option<Input>,
    },
}

/// Why a mixer action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MixerError {
    #[error("there's no track {}", id.0)]
    NoSuchTrack { id: TrackId },
    #[error("a gain of {gain} is outside 0 to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("a pan of {pan} is outside −1 to 1")]
    PanOutOfRange { pan: f64 },
    #[error("that input doesn't exist: an audio input is 0 to 1023, a MIDI channel 1 to 16")]
    BadInput { input: Input },
}

/// A meter's reading: one track's levels as linear magnitudes (not dB),
/// each side's block peak and its decaying hold. A Measurement: read at
/// the reader's pace, never stored (the old `TrackLevels`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Levels {
    pub peak_left: f32,
    pub peak_right: f32,
    pub hold_left: f32,
    pub hold_right: f32,
}

/// How much a hold falls each block: about half a second after a transient
/// at a hundred blocks a second (the old `metering::HOLD_DECAY`).
pub const HOLD_DECAY: f32 = 0.96;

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
        }
    }

    /// Whether either side went over full scale.
    pub fn clipped(&self) -> bool {
        self.peak_left > 1.0 || self.peak_right > 1.0
    }
}

/// The JSON Schema of [`MixerAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MixerAction)
}

#[cfg(test)]
mod tests;
