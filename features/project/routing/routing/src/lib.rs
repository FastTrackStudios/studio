//! Where each track's sound goes besides its fader: sends to other tracks
//! (a bus, a return), sends to the sound card's outputs, and whether it
//! goes to its folder (or, at the top, the master) at all. Values and pure
//! functions, so the engine's graph, the mixer's routing view and every
//! test agree on one routing graph.
//!
//! - [`Send`]: one route out of a track, with its level, pan, mute, where
//!   it's tapped ([`Tap`]) and which channels it takes and lands on: the
//!   old `TrackRoute` (`daw-proto/src/routing/route.rs` at `6985ad98f`),
//!   a send and a hardware output being one type as they were there.
//!   A receive is a send seen from where it lands ([`Routing::receives`]).
//! - [`Routing`]: every send, and the tracks whose parent send is off
//!   (REAPER's `MAINSEND 0`).
//! - [`way_out`]: which of a track's sends is its output.
//! - [`RoutingAction`]: everything anyone can do to the routing, and
//!   [`Routing::apply`]: what each does, and when it's refused.
//!
//! **The rule:** the routing graph never loops. Its edges are every send
//! between tracks (muted ones too: they can be unmuted) and every track
//! into its folder while its parent send is on (off, it doesn't feed the
//! folder: REAPER lets a folder send to such a child). A send that would
//! close a loop is refused (`SEND_ADD`: "Refused when it would feed back
//! (`to` feeds `from`, or is inside it)"), and so is turning a parent send
//! on, or a folder move ([`Routing::check`], which the project runs after
//! every track action), that would.
//!
//! **The other rule:** what only the players may hear never reaches the
//! house. A track marked so ([`Ears`]: a click, a count, a guide) has no way
//! to the master, which is the house's mix, nor to an output that isn't
//! said to be for the players' ears ([`Routing::reaches_house`], muted sends
//! too). Whatever would open one is refused, a folder move as much as a
//! send; a merged song that holds one has that track's ways out cut.
//!
//! **Not here:** the master's own hardware outputs (the master isn't a
//! track yet), a parent send's channel offset (`MAINSEND`'s second field),
//! send automation (`automation`), the phones bus.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

/// A send. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SendId(pub u64);

/// The loudest a send goes: 4 is about +12 dB, as a track's fader.
pub const MAX_GAIN: f64 = 4.0;
/// The most channels a track has: REAPER's.
pub const MAX_CHANNELS: u32 = 128;

/// Where in the track a send takes its sound from: REAPER's `I_SENDMODE`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tap {
    /// After the fader and pan (REAPER's 0): it follows the fader.
    #[default]
    PostFader,
    /// After the effects, before the fader (REAPER's 3).
    PreFader,
    /// The track's input, before its effects (REAPER's 1).
    PreFx,
}

impl Tap {
    /// From REAPER's `I_SENDMODE`: 0 post-fader, 1 pre-FX, 2 and 3 post-FX.
    pub fn from_reaper(mode: i32) -> Tap {
        match mode {
            1 => Tap::PreFx,
            2 | 3 => Tap::PreFader,
            _ => Tap::PostFader,
        }
    }

    pub fn to_reaper(self) -> i32 {
        match self {
            Tap::PostFader => 0,
            Tap::PreFx => 1,
            Tap::PreFader => 3,
        }
    }
}

/// A run of channels, from `start` (0 is the first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Channels {
    pub start: u32,
    pub count: u32,
}

impl Channels {
    /// The first two: a stereo pair.
    pub const STEREO: Channels = Channels { start: 0, count: 2 };

    /// Whether they have a channel in common.
    #[must_use]
    pub fn meet(self, other: Channels) -> bool {
        self.start < other.start + other.count && other.start < self.start + self.count
    }

    fn is_valid(self) -> bool {
        self.count >= 1 && self.start.checked_add(self.count).is_some_and(|end| end <= MAX_CHANNELS)
    }
}

impl Default for Channels {
    fn default() -> Channels {
        Channels::STEREO
    }
}

/// Where a send lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    /// Into another track's input, on these of its channels.
    Track { track: TrackId, channels: Channels },
    /// Out of the sound card, on these of its outputs.
    Hardware { outputs: Channels },
}

/// Which MIDI a send carries: REAPER's MIDI send flags (`MidiChannelMapping`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct MidiRoute {
    /// Only this channel (1 to 16), or every one.
    #[serde(default)]
    pub from_channel: Option<u8>,
    /// Put on this channel (1 to 16), or left on its own.
    #[serde(default)]
    pub to_channel: Option<u8>,
}

impl MidiRoute {
    fn is_valid(self) -> bool {
        let channel_ok = |channel: Option<u8>| channel.is_none_or(|channel| (1..=16).contains(&channel));
        channel_ok(self.from_channel) && channel_ok(self.to_channel)
    }
}

/// One route out of a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Send {
    pub id: SendId,
    pub from: TrackId,
    pub to: Destination,
    /// Level as a gain: 1 unchanged (the default), 0 silent, up to [`MAX_GAIN`].
    #[serde(default = "unity")]
    pub gain: f64,
    /// −1 hard left, 0 the middle (the default), 1 hard right.
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    /// Summed to mono before it's panned.
    #[serde(default)]
    pub mono: bool,
    /// Polarity inverted.
    #[serde(default)]
    pub inverted: bool,
    #[serde(default)]
    pub tap: Tap,
    /// The track's channels it takes, or none (a MIDI-only send).
    #[serde(default = "stereo")]
    pub audio: Option<Channels>,
    /// The MIDI it carries, or none.
    #[serde(default)]
    pub midi: Option<MidiRoute>,
    /// Whether it's its track's way out, in place of its folder or the
    /// master (what its output button chose), or one beside that, an
    /// effect's. None where nobody said: an import, an older song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<bool>,
}

/// What a send's [`output`](Send::output) is set to, to go from `now` to
/// `wanted`: one no longer said to be the way out is one beside it.
#[must_use]
pub fn said_output(now: Option<bool>, wanted: Option<bool>) -> Option<bool> {
    match wanted {
        None => (now == Some(true)).then_some(false),
        said => said.filter(|_| now != wanted),
    }
}

/// Which of one track's `sends` is its way out, while it plays into neither
/// its folder nor the master: the one made as it; else, of those that could
/// be, the first that passes the sound on as loud as it is.
pub fn way_out<'a>(sends: impl IntoIterator<Item = &'a Send>) -> Option<&'a Send> {
    let ways = sends
        .into_iter()
        .filter(|send| send.output.unwrap_or_else(|| send.could_be_output()));
    ways.min_by_key(|send| (send.output != Some(true), !send.as_loud()))
}

fn unity() -> f64 {
    1.0
}

fn stereo() -> Option<Channels> {
    Some(Channels::STEREO)
}

impl Send {
    /// A post-fader stereo send at unity, centred, from `from` to `to`'s first pair.
    pub fn to_track(id: SendId, from: TrackId, to: TrackId) -> Send {
        Send::new(
            id,
            from,
            Destination::Track {
                track: to,
                channels: Channels::STEREO,
            },
        )
    }

    /// The same, to the sound card's first pair of outputs.
    pub fn to_hardware(id: SendId, from: TrackId) -> Send {
        Send::new(id, from, Destination::Hardware { outputs: Channels::STEREO })
    }

    /// A post-fader stereo send at unity, centred, from `from` to `to`.
    pub fn new(id: SendId, from: TrackId, to: Destination) -> Send {
        Send {
            id,
            from,
            to,
            gain: 1.0,
            pan: 0.0,
            muted: false,
            mono: false,
            inverted: false,
            tap: Tap::PostFader,
            audio: Some(Channels::STEREO),
            midi: None,
            output: None,
        }
    }

    /// It said to be one beside its track's way out (an effect's).
    #[must_use]
    pub fn beside(self) -> Send {
        Send {
            output: Some(false),
            ..self
        }
    }

    /// Whether it could be its track's way out, where nobody said: its
    /// sound, after the fader, onto the other end's first pair (or the sound
    /// card), not muted.
    #[must_use]
    pub fn could_be_output(&self) -> bool {
        let whole = match self.to {
            Destination::Track { channels, .. } => channels.start == 0,
            Destination::Hardware { .. } => true,
        };
        self.audio.is_some() && !self.muted && self.tap == Tap::PostFader && whole
    }

    /// Whether it passes the sound on as loud as it is, as an effect's send
    /// seldom does.
    #[must_use]
    pub fn as_loud(&self) -> bool {
        (self.gain - 1.0).abs() < 1e-9
    }

    /// The track it lands on, if it lands on one.
    pub fn to_track_id(&self) -> Option<TrackId> {
        match self.to {
            Destination::Track { track, .. } => Some(track),
            Destination::Hardware { .. } => None,
        }
    }

    fn check(&self) -> Result<(), RoutingError> {
        check_gain(self.gain)?;
        check_pan(self.pan)?;
        let landing = match self.to {
            Destination::Track { channels, .. } => channels,
            Destination::Hardware { outputs } => outputs,
        };
        for channels in self.audio.into_iter().chain([landing]) {
            if !channels.is_valid() {
                return Err(RoutingError::BadChannels { channels });
            }
        }
        if let Some(midi) = self.midi.filter(|midi| !midi.is_valid()) {
            return Err(RoutingError::BadMidiChannel { midi });
        }
        Ok(())
    }
}

fn check_gain(gain: f64) -> Result<(), RoutingError> {
    if (0.0..=MAX_GAIN).contains(&gain) {
        Ok(())
    } else {
        Err(RoutingError::GainOutOfRange { gain })
    }
}

fn check_pan(pan: f64) -> Result<(), RoutingError> {
    if (-1.0..=1.0).contains(&pan) {
        Ok(())
    } else {
        Err(RoutingError::PanOutOfRange { pan })
    }
}

/// Every send, and which tracks don't go to their parent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Routing {
    /// By id.
    #[serde(default)]
    sends: Vec<Send>,
    /// By id: tracks whose parent send is off: they reach their folder (or the
    /// master) only through their sends. Every other track's is on.
    #[serde(default)]
    parent_send_off: Vec<TrackId>,
    /// What only the players may hear, and where they hear it.
    #[serde(default, skip_serializing_if = "Ears::is_empty")]
    ears: Ears,
}

/// Who hears an output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// The room. Every output, unless it's said otherwise.
    #[default]
    House,
    /// The players alone: in-ears, a drummer's headphones.
    Ears,
}

/// The tracks only the players may hear, and the outputs they hear.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ears {
    /// By id.
    #[serde(default)]
    pub tracks: Vec<TrackId>,
    /// Outputs of the sound card, by the first of them, none twice.
    #[serde(default)]
    pub outputs: Vec<Channels>,
}

impl Ears {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.outputs.is_empty()
    }

    /// Who hears `outputs`: the players only if all of them are theirs.
    #[must_use]
    pub fn audience(&self, outputs: Channels) -> Audience {
        let theirs = |channel: u32| self.outputs.iter().any(|run| (run.start..run.start + run.count).contains(&channel));
        if (outputs.start..outputs.start + outputs.count).all(theirs) {
            Audience::Ears
        } else {
            Audience::House
        }
    }

    /// `outputs` are `audience`'s from now on.
    fn give(&mut self, outputs: Channels, audience: Audience) {
        let end = |run: Channels| run.start + run.count;
        // What's left of each run either side of `outputs`.
        let mut runs: Vec<Channels> = Vec::new();
        for run in &self.outputs {
            for (from, to) in [(run.start, end(*run).min(outputs.start)), (run.start.max(end(outputs)), end(*run))] {
                if from < to {
                    runs.push(Channels {
                        start: from,
                        count: to - from,
                    });
                }
            }
        }
        if audience == Audience::Ears {
            runs.push(outputs);
        }
        runs.sort_by_key(|run| run.start);
        self.outputs = runs;
    }
}

/// The way what only the players may hear would come to the house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leak {
    pub track: TrackId,
    /// The outputs of the sound card, or none: the master.
    pub outputs: Option<Channels>,
}

impl Routing {
    /// The routing to play from whatever a merged document or an importer
    /// holds, against `tracks`: a send naming a track that isn't there, a
    /// repeated id, a value out of range, or a send that would close a
    /// loop with those kept before it, is dropped. Nothing else is refused.
    pub fn from_parts(
        sends: impl IntoIterator<Item = Send>,
        parent_send_off: impl IntoIterator<Item = TrackId>,
        tracks: &Tracks,
    ) -> Routing {
        let mut routing = Routing::default();
        for track in parent_send_off {
            if tracks.get(track).is_some() && !routing.parent_send_off.contains(&track) {
                routing.parent_send_off.push(track);
            }
        }
        routing.parent_send_off.sort();
        for send in sends {
            if routing.send(send.id).is_none() && routing.check_send(&send, tracks).is_ok() {
                routing.insert(send);
            }
        }
        routing
    }

    /// With `ears`, against `tracks`: a track that isn't there and channels
    /// out of range are dropped, and a track of the players' with a way to
    /// the house (a merge of two edits) has its ways out cut.
    #[must_use]
    pub fn with_ears(mut self, ears: Ears, tracks: &Tracks) -> Routing {
        for outputs in ears.outputs.into_iter().filter(|outputs| outputs.is_valid()) {
            self.ears.give(outputs, Audience::Ears);
        }
        self.ears.tracks = ears.tracks;
        self.ears.tracks.retain(|track| tracks.get(*track).is_some());
        self.ears.tracks.sort();
        self.ears.tracks.dedup();
        while let Some(leak) = self.reaches_house(tracks) {
            self.sends.retain(|send| send.from != leak.track);
            self.parent_send_off.push(leak.track);
            self.parent_send_off.sort();
            self.parent_send_off.dedup();
        }
        self
    }

    /// The tracks only the players may hear, and the outputs they hear.
    pub fn ears(&self) -> &Ears {
        &self.ears
    }

    /// A track only the players may hear that has a way to the house, through
    /// folders and sends, muted ones too.
    pub fn reaches_house(&self, tracks: &Tracks) -> Option<Leak> {
        self.ears.tracks.iter().find_map(|track| {
            let mut seen: Vec<TrackId> = Vec::new();
            let mut left = alloc::vec![*track];
            while let Some(at) = left.pop() {
                if seen.contains(&at) {
                    continue;
                }
                seen.push(at);
                if self.parent_send(at) {
                    match tracks.get(at).and_then(|track| track.parent) {
                        Some(folder) => left.push(folder),
                        None => {
                            return Some(Leak {
                                track: *track,
                                outputs: None,
                            });
                        }
                    }
                }
                for send in self.sends_from(at) {
                    match send.to {
                        Destination::Track { track, .. } => left.push(track),
                        Destination::Hardware { outputs } if self.ears.audience(outputs) == Audience::House => {
                            return Some(Leak {
                                track: *track,
                                outputs: Some(outputs),
                            });
                        }
                        Destination::Hardware { .. } => {}
                    }
                }
            }
            None
        })
    }

    fn check_house(&self, tracks: &Tracks) -> Result<(), RoutingError> {
        self.reaches_house(tracks).map_or(Ok(()), |leak| {
            Err(RoutingError::WouldReachHouse {
                track: leak.track,
                outputs: leak.outputs,
            })
        })
    }

    /// Every send, by id.
    pub fn sends(&self) -> &[Send] {
        &self.sends
    }

    pub fn send(&self, id: SendId) -> Option<&Send> {
        self.sends.iter().find(|send| send.id == id)
    }

    /// The sends out of `track`.
    pub fn sends_from(&self, track: TrackId) -> impl Iterator<Item = &Send> {
        self.sends.iter().filter(move |send| send.from == track)
    }

    /// The sends into `track`: its receives.
    pub fn receives(&self, track: TrackId) -> impl Iterator<Item = &Send> {
        self.sends.iter().filter(move |send| send.to_track_id() == Some(track))
    }

    /// Whether `track` goes to its folder, or at the top to the master.
    pub fn parent_send(&self, track: TrackId) -> bool {
        !self.parent_send_off.contains(&track)
    }

    /// The tracks whose parent send is off.
    pub fn parent_send_off(&self) -> &[TrackId] {
        &self.parent_send_off
    }

    pub fn is_empty(&self) -> bool {
        self.sends.is_empty() && self.parent_send_off.is_empty() && self.ears.is_empty()
    }

    /// Whether sound from `from` can reach `to` (or `from` is `to`):
    /// through sends between tracks, muted or not, and into folders
    /// through parent sends that are on.
    pub fn feeds(&self, tracks: &Tracks, from: TrackId, to: TrackId) -> bool {
        let mut seen: Vec<TrackId> = Vec::new();
        let mut left = alloc::vec![from];
        while let Some(at) = left.pop() {
            if at == to {
                return true;
            }
            if seen.contains(&at) {
                continue;
            }
            seen.push(at);
            left.extend(tracks.get(at).and_then(|track| track.parent).filter(|_| self.parent_send(at)));
            left.extend(self.sends_from(at).filter_map(Send::to_track_id));
        }
        false
    }

    /// Whether the routing still holds with `tracks`: every send's tracks
    /// there, no loop, and no way to the house for what only the players may
    /// hear. The project runs it after every track action, so
    /// a folder move that would close a loop through a send is refused.
    pub fn check(&self, tracks: &Tracks) -> Result<(), RoutingError> {
        let mut kept = Routing {
            sends: Vec::new(),
            parent_send_off: self.parent_send_off.clone(),
            ears: self.ears.clone(),
        };
        for send in &self.sends {
            kept.check_send(send, tracks)?;
            kept.sends.push(send.clone());
        }
        kept.check_house(tracks)
    }

    /// The routing without `track`: its sends, the sends into it, its
    /// parent send. What removing a track does here.
    pub fn without_track(&self, track: TrackId) -> Routing {
        Routing {
            sends: self
                .sends
                .iter()
                .filter(|send| send.from != track && send.to_track_id() != Some(track))
                .cloned()
                .collect(),
            parent_send_off: self.parent_send_off.iter().copied().filter(|off| *off != track).collect(),
            ears: Ears {
                tracks: self.ears.tracks.iter().copied().filter(|ears| *ears != track).collect(),
                outputs: self.ears.outputs.clone(),
            },
        }
    }

    /// Whether `send` may join this routing: its values, its tracks, no loop.
    fn check_send(&self, send: &Send, tracks: &Tracks) -> Result<(), RoutingError> {
        send.check()?;
        if tracks.get(send.from).is_none() {
            return Err(RoutingError::NoSuchTrack { id: send.from });
        }
        if let Some(to) = send.to_track_id() {
            if tracks.get(to).is_none() {
                return Err(RoutingError::NoSuchTrack { id: to });
            }
            if self.feeds(tracks, to, send.from) {
                return Err(RoutingError::Feedback { from: send.from, to });
            }
        }
        Ok(())
    }

    fn insert(&mut self, send: Send) {
        let at = self.sends.partition_point(|other| other.id < send.id);
        self.sends.insert(at, send);
    }

    fn send_mut(&mut self, id: SendId) -> Result<&mut Send, RoutingError> {
        self.sends
            .iter_mut()
            .find(|send| send.id == id)
            .ok_or(RoutingError::NoSuchSend { id })
    }

    /// The routing after `action` with these `tracks`, or why it's refused.
    pub fn apply(&self, tracks: &Tracks, action: &RoutingAction) -> Result<Routing, RoutingError> {
        let mut next = self.clone();
        match action {
            RoutingAction::AddSend { send } => {
                if self.send(send.id).is_some() {
                    return Err(RoutingError::SendExists { id: send.id });
                }
                self.check_send(send, tracks)?;
                next.insert(send.clone());
            }
            RoutingAction::RemoveSend { id } => {
                next.send_mut(*id)?;
                next.sends.retain(|send| send.id != *id);
            }
            RoutingAction::SetSendRoute { id, from, to } => {
                let mut send = next.send_mut(*id)?.clone();
                next.sends.retain(|other| other.id != *id);
                (send.from, send.to) = (*from, *to);
                // Checked against every other send: the route mustn't close a loop.
                next.check_send(&send, tracks)?;
                next.insert(send);
            }
            RoutingAction::SetSendLevel { id, gain } => {
                check_gain(*gain)?;
                next.send_mut(*id)?.gain = *gain;
            }
            RoutingAction::SetSendPan { id, pan } => {
                check_pan(*pan)?;
                next.send_mut(*id)?.pan = *pan;
            }
            RoutingAction::SetSendMute { id, muted } => next.send_mut(*id)?.muted = *muted,
            RoutingAction::SetSendMono { id, mono } => next.send_mut(*id)?.mono = *mono,
            RoutingAction::SetSendPolarity { id, inverted } => next.send_mut(*id)?.inverted = *inverted,
            RoutingAction::SetSendTap { id, tap } => next.send_mut(*id)?.tap = *tap,
            RoutingAction::SetSendOutput { id, output } => next.send_mut(*id)?.output = Some(*output),
            RoutingAction::SetSendChannels { id, audio, to } => {
                let send = next.send_mut(*id)?;
                send.audio = *audio;
                match (&mut send.to, to) {
                    (Destination::Track { channels, .. }, Some(to)) => *channels = *to,
                    (Destination::Hardware { outputs }, Some(to)) => *outputs = *to,
                    (_, None) => {}
                }
                send.check()?;
            }
            RoutingAction::SetSendMidi { id, midi } => {
                let send = next.send_mut(*id)?;
                send.midi = *midi;
                send.check()?;
            }
            RoutingAction::SetParentSend { track, on } => {
                if tracks.get(*track).is_none() {
                    return Err(RoutingError::NoSuchTrack { id: *track });
                }
                next.parent_send_off.retain(|off| off != track);
                if !on {
                    next.parent_send_off.push(*track);
                    next.parent_send_off.sort();
                }
                // On again, it mustn't close a loop through a send.
                next.check(tracks)?;
            }
            RoutingAction::SetEarsOnly { track, on } => {
                if tracks.get(*track).is_none() {
                    return Err(RoutingError::NoSuchTrack { id: *track });
                }
                next.ears.tracks.retain(|ears| ears != track);
                if *on {
                    next.ears.tracks.push(*track);
                    next.ears.tracks.sort();
                }
            }
            RoutingAction::SetOutputAudience { outputs, audience } => {
                if !outputs.is_valid() {
                    return Err(RoutingError::BadChannels { channels: *outputs });
                }
                next.ears.give(*outputs, *audience);
            }
        }
        next.check_house(tracks)?;
        Ok(next)
    }
}

/// Everything anyone can do to the routing. As JSON an action is
/// `{"action": "set_send_level", "id": 3, "gain": 0.5}`.
///
/// Covers the old `SEND_ADD` (add_send), `SEND_SET` (the setters),
/// `SEND_REMOVE` (remove_send), and the Routing service's setters,
/// `set_parent_send_enabled` among them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RoutingAction {
    /// Add a send: to a track (refused if it would feed back) or to hardware.
    AddSend { send: Send },
    /// Take a send off.
    RemoveSend { id: SendId },
    /// Send from another track, or to another place, its level, pan and
    /// the rest kept. Refused where it would close a loop.
    SetSendRoute { id: SendId, from: TrackId, to: Destination },
    /// Set a send's level as a gain: 1 unchanged, 0 silent, at most 4.
    SetSendLevel { id: SendId, gain: f64 },
    /// Set a send's pan: −1 hard left, 0 middle, 1 hard right.
    SetSendPan { id: SendId, pan: f64 },
    /// Mute a send, or let it through.
    SetSendMute { id: SendId, muted: bool },
    /// Sum a send to mono, or not.
    SetSendMono { id: SendId, mono: bool },
    /// Invert a send's polarity, or not.
    SetSendPolarity { id: SendId, inverted: bool },
    /// Where a send takes its sound: post-fader, pre-fader (post-FX) or pre-FX.
    SetSendTap { id: SendId, tap: Tap },
    /// Whether a send is its track's way out (what its output button says),
    /// not one beside it.
    SetSendOutput { id: SendId, output: bool },
    /// The channels a send takes (none: MIDI only), and those it lands on
    /// (left as they are when not given).
    SetSendChannels {
        id: SendId,
        #[serde(default)]
        audio: Option<Channels>,
        #[serde(default)]
        to: Option<Channels>,
    },
    /// The MIDI a send carries, or none.
    SetSendMidi {
        id: SendId,
        #[serde(default)]
        midi: Option<MidiRoute>,
    },
    /// Whether a track goes to its folder (or the master) as well as its sends.
    SetParentSend { track: TrackId, on: bool },
    /// Only the players may hear this track (a click, a count, a guide), or
    /// anyone. Refused while it has a way to the master or to an output of
    /// the house; from then on, whatever would open one is.
    SetEarsOnly { track: TrackId, on: bool },
    /// Who hears these outputs of the sound card: the room (`house`, as every
    /// output is until it's said) or the players alone (`ears`).
    SetOutputAudience { outputs: Channels, audience: Audience },
}

/// Why a routing action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RoutingError {
    #[error("there's no send {}", id.0)]
    NoSuchSend { id: SendId },
    #[error("send {} already exists", id.0)]
    SendExists { id: SendId },
    #[error("there's no track {}", id.0)]
    NoSuchTrack { id: TrackId },
    #[error("a send from track {} to track {} would feed back: {} already reaches {}", from.0, to.0, to.0, from.0)]
    Feedback { from: TrackId, to: TrackId },
    #[error("a send level of {gain} is outside 0 to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("a send pan of {pan} is outside −1 to 1")]
    PanOutOfRange { pan: f64 },
    #[error("channels {} to {} aren't between 1 and {MAX_CHANNELS}", channels.start + 1, channels.start + channels.count)]
    BadChannels { channels: Channels },
    #[error("track {} is for the players' ears only, and would reach {}", track.0, House(*outputs))]
    WouldReachHouse { track: TrackId, outputs: Option<Channels> },
    #[error("a MIDI channel must be 1 to 16")]
    BadMidiChannel { midi: MidiRoute },
}

/// The house's outputs (none: the master), in words.
struct House(Option<Channels>);

impl core::fmt::Display for House {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            None => f.write_str("the master, which the house hears"),
            Some(outputs) => write!(
                f,
                "outputs {} to {}, which the house hears",
                outputs.start + 1,
                outputs.start + outputs.count
            ),
        }
    }
}

/// The JSON Schema of [`RoutingAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(RoutingAction)
}

#[cfg(test)]
mod tests;
