//! The project: everything a song's document holds, and the one way to
//! change it.
//!
//! - [`ProjectState`]: the tracks and the items on them, the tempo map, the
//!   markers and regions, the routing, the mixer's strips, the effect
//!   chains and the automation, as plain values. As JSON it's also the
//!   **neutral description** a project is opened from (`engine open
//!   song.json`, and every test fixture): `{"tracks": [...], "items":
//!   [...], ...}`, each track carrying its strip (`gain`, `pan`, `muted`…)
//!   as step 2's did.
//! - [`ProjectAction`]: an action of one of those contracts, or undo/redo,
//!   and [`ProjectState::apply`]: each part changed by its own contract's
//!   rule, and what depends on something removed removed with it (a
//!   track's items, sends, strip, effects and envelopes).
//! - [`Project`]: the service whoever holds the document implements.
//!
//! **An importer's seam**: whatever reads another format builds a
//! [`ProjectState`] (through [`Parts`]) and runs
//! [`ProjectState::building_actions`] as one step.
//!
//! Kept by `project-document` (in memory) and `session-history` (a session
//! folder: the history in `.session-history`, and `<name>.session`, the
//! project as text, written and read by `session-text`).
//!
//! **Not here yet** (today's document has them; each has a home): ext
//! state, checkpoints and branches, autosave, migrating the old `.session`
//! formats, the drift check against the engine. Presence and the window's
//! view are `timeline`'s, never the document's.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

pub mod lanes;

use automation::{Automation, AutomationAction, AutomationError, Envelope, Target};
use fx_chain::{ChainSlots, FxAction, FxChains, FxError};
use item::{Item, ItemAction, ItemError, Items};
use marker::{MarkerAction, MarkerError, Marks};
use mixer::{Mixer, MixerAction, MixerError, Strip, StripId};
use recording::{RecordingAction, RecordingError, RecordingSettings};
use routing::{Routing, RoutingAction, RoutingError, Send};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::{TempoAction, TempoError, TempoMap};
use track::{Track, TrackAction, TrackError, TrackId, Tracks};

use self::lanes::{Compings, LaneAction, OwnedComping, Owner, TakesAction};

/// The project, as values: what's shown and played.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Parts", into = "Parts")]
pub struct ProjectState {
    pub tracks: Tracks,
    pub items: Items,
    pub tempo: TempoMap,
    pub marks: Marks,
    pub routing: Routing,
    pub mixer: Mixer,
    pub fx: FxChains,
    pub automation: Automation,
    /// Every track's lanes and comps, and every item's takes.
    pub compings: Compings,
    /// How it records.
    pub recording: RecordingSettings,
}

/// A track and its channel strip, as a description has them: one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackEntry {
    #[serde(flatten)]
    pub track: Track,
    #[serde(flatten)]
    pub strip: Strip,
}

impl From<Track> for TrackEntry {
    fn from(track: Track) -> TrackEntry {
        TrackEntry {
            track,
            strip: Strip::default(),
        }
    }
}

/// A project as an importer or a merged document has it, before it's made
/// valid: the JSON description. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    #[serde(default)]
    pub tracks: Vec<TrackEntry>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub tempo: TempoMap,
    #[serde(default)]
    pub marks: Marks,
    #[serde(default)]
    pub sends: Vec<Send>,
    /// Tracks whose parent send is off.
    #[serde(default)]
    pub parent_send_off: Vec<TrackId>,
    #[serde(default)]
    pub master: Strip,
    #[serde(default)]
    pub fx: Vec<ChainSlots>,
    #[serde(default)]
    pub envelopes: Vec<Envelope>,
    /// Each owner's lanes and comps: a track's, an item's takes.
    #[serde(default)]
    pub compings: Vec<OwnedComping>,
    #[serde(default)]
    pub recording: RecordingSettings,
}

impl From<Parts> for ProjectState {
    /// The project to show and play from whatever a merged document or an
    /// importer holds: each part made valid by its own rule, against the
    /// parts it depends on. An item whose track is gone is kept, and plays
    /// nowhere until it's moved; a send, strip, chain or envelope whose
    /// owner is gone is dropped.
    fn from(parts: Parts) -> ProjectState {
        let strips: Vec<(TrackId, Strip)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.strip)).collect();
        let tracks = Tracks::from_tracks(parts.tracks.into_iter().map(|entry| entry.track));
        let items = Items::from_items(parts.items);
        let routing = Routing::from_parts(parts.sends, parts.parent_send_off, &tracks);
        let mixer = Mixer::from_parts(parts.master, strips, &tracks);
        let fx = FxChains::from_parts(parts.fx, &tracks, &items);
        let mut project = ProjectState {
            tracks,
            items,
            tempo: parts.tempo,
            marks: parts.marks,
            routing,
            mixer,
            fx,
            automation: Automation::default(),
            compings: Compings::default(),
            recording: parts.recording,
        };
        for owned in parts.compings {
            if project.has_owner(owned.owner) && project.compings.get(owned.owner).is_none() {
                project.compings.set(owned.owner, owned.comping);
            }
        }
        // An item on a lane its track doesn't have is on none.
        let items = project.items.all().iter().cloned().map(|mut item| {
            if item.lane.is_some_and(|lane| !project.compings.has_lane(Owner::Track(item.track), lane)) {
                item.lane = None;
            }
            item
        });
        project.items = Items::from_items(items.collect::<Vec<_>>());
        project.automation = Automation::from_envelopes(parts.envelopes).retain_targets(|target| project.has_target(target));
        project
    }
}

impl From<ProjectState> for Parts {
    fn from(project: ProjectState) -> Parts {
        Parts {
            tracks: project
                .tracks
                .all()
                .iter()
                .map(|track| TrackEntry {
                    track: track.clone(),
                    strip: project.mixer.strip(track.id),
                })
                .collect(),
            items: project.items.all().to_vec(),
            tempo: project.tempo,
            marks: project.marks,
            sends: project.routing.sends().to_vec(),
            parent_send_off: project.routing.parent_send_off().to_vec(),
            master: project.mixer.master,
            fx: project.fx.chains().to_vec(),
            envelopes: project.automation.envelopes().to_vec(),
            compings: project.compings.all().to_vec(),
            recording: project.recording,
        }
    }
}

impl ProjectState {
    /// Tracks and items, everything else as a new song has it. Each made
    /// valid by its own rule.
    pub fn from_parts(tracks: impl IntoIterator<Item = Track>, items: impl IntoIterator<Item = Item>) -> ProjectState {
        Parts {
            tracks: tracks.into_iter().map(TrackEntry::from).collect(),
            items: items.into_iter().collect(),
            ..Parts::default()
        }
        .into()
    }

    /// Whether the parameter an envelope moves is there.
    pub fn has_target(&self, target: &Target) -> bool {
        match target {
            Target::SendVolume(send) | Target::SendPan(send) | Target::SendMute(send) => self.routing.send(*send).is_some(),
            Target::ItemVolume(item) | Target::ItemPan(item) | Target::ItemMute(item) | Target::ItemPitch(item) => {
                self.items.get(*item).is_some()
            }
            Target::Parameter { slot, .. } => self.fx.slot(*slot).is_some(),
            Target::MasterVolume | Target::MasterPan => true,
            Target::Volume(_)
            | Target::VolumePreFx(_)
            | Target::Pan(_)
            | Target::PanPreFx(_)
            | Target::Width(_)
            | Target::WidthPreFx(_)
            | Target::Mute(_)
            | Target::Other { .. } => target.track().is_some_and(|track| self.tracks.get(track).is_some()),
        }
    }

    /// Drop what depends on something that's gone: sends and strips of
    /// removed tracks, chains of removed tracks and items, envelopes on
    /// any of those.
    fn settle(mut self, before: &Tracks) -> ProjectState {
        for gone in before.all().iter().filter(|track| self.tracks.get(track.id).is_none()) {
            self.routing = self.routing.without_track(gone.id);
            self.mixer = self.mixer.without_track(gone.id);
        }
        self.fx = self.fx.with_owners(&self.tracks, &self.items);
        let automation = self.automation.retain_targets(|target| self.has_target(target));
        self.automation = automation;
        let owners: Vec<Owner> = self.compings.all().iter().map(|owned| owned.owner).filter(|owner| !self.has_owner(*owner)).collect();
        self.compings.retain(|owner| !owners.contains(&owner));
        self
    }

    /// The project after `action`, or why it's refused. Undo and redo
    /// change nothing here: they're the document's (it keeps the history).
    pub fn apply(&self, action: &ProjectAction) -> Result<ProjectState, ProjectError> {
        let mut next = self.clone();
        match action {
            ProjectAction::Track(action) => {
                next.tracks = self.tracks.apply(action)?;
                // A removed track takes its items with it.
                next.items = Items::from_items(self.items.all().iter().filter(|item| next.tracks.get(item.track).is_some()).cloned());
                next = next.settle(&self.tracks);
                // A folder move mustn't close a loop through a send.
                next.routing.check(&next.tracks)?;
            }
            ProjectAction::Item(action) => {
                let onto = match action {
                    ItemAction::AddItem { item } => Some(item.track),
                    ItemAction::MoveItem { track, .. } => Some(*track),
                    ItemAction::RemoveItem { .. }
                    | ItemAction::TrimItem { .. }
                    | ItemAction::SplitItem { .. }
                    | ItemAction::SetRate { .. }
                    | ItemAction::SetFades { .. }
                    | ItemAction::SetItemMute { .. }
                    | ItemAction::SetItemData { .. }
                    | ItemAction::SetItemLane { .. }
                    | ItemAction::SetTake { .. }
                    | ItemAction::ClearTake { .. }
                    | ItemAction::RateTake { .. }
                    | ItemAction::AddTakeMarker { .. }
                    | ItemAction::MoveTakeMarker { .. }
                    | ItemAction::RemoveTakeMarker { .. } => None,
                };
                if let Some(track) = onto.filter(|track| self.tracks.get(*track).is_none()) {
                    return Err(ProjectRefusal::NoTrackForItem { track }.into());
                }
                if let ItemAction::SetTake { id, take } = action {
                    self.check_take_lane(*id, take.lane)?;
                }
                next.items = self.items.apply(action)?;
                match action {
                    ItemAction::AddItem { item } => next.check_item_lanes(item.id)?,
                    ItemAction::MoveItem { id, .. } | ItemAction::SetItemLane { id, .. } => next.check_item_lanes(*id)?,
                    // The second part has the same takes.
                    ItemAction::SplitItem { id, new_id, .. } => {
                        next.compings.set(Owner::Item(*new_id), self.comping(Owner::Item(*id)));
                    }
                    _ => {}
                }
                next = next.settle(&self.tracks);
            }
            ProjectAction::Tempo(action) => next.tempo = self.tempo.apply(action)?,
            ProjectAction::Marker(action) => next.marks = self.marks.apply(action)?,
            ProjectAction::Routing(action) => {
                next.routing = self.routing.apply(&self.tracks, action)?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Mixer(action) => next.mixer = self.mixer.apply(&self.tracks, action)?,
            ProjectAction::Fx(action) => {
                next.fx = self.fx.apply(&self.tracks, &self.items, action)?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Automation(action) => {
                if let AutomationAction::AddEnvelope { envelope } = action
                    && !self.has_target(&envelope.target)
                {
                    return Err(ProjectRefusal::NoSuchTarget {
                        target: envelope.target.clone(),
                    }
                    .into());
                }
                next.automation = self.automation.apply(action)?;
            }
            ProjectAction::Lanes(action) => next = self.apply_lanes(action)?,
            ProjectAction::Takes(action) => next = self.apply_takes(action)?,
            ProjectAction::Recording(action) => next.recording = self.recording.apply(action)?,
            ProjectAction::History(_) => {}
        }
        Ok(next)
    }

    /// Every action in turn, as one step: all of them, or the first refusal.
    pub fn apply_all(&self, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        actions.iter().try_fold(self.clone(), |project, action| project.apply(action))
    }

    /// The actions that build this project from an empty one: every track
    /// at the top level, in order, then each into its folder, every item,
    /// the tempo map, the marks, the parent sends that are off and the
    /// sends, every strip
    /// that isn't the default, every effect, every envelope. Run as one
    /// step, it's one undo.
    pub fn building_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        let tracks = self.tracks.all();
        actions.extend(tracks.iter().map(|track| {
            TrackAction::AddTrack {
                track: Track {
                    parent: None,
                    ..track.clone()
                },
            }
            .into()
        }));
        actions.extend(tracks.iter().enumerate().filter(|(_, track)| track.parent.is_some()).map(|(n, track)| {
            TrackAction::MoveTrack {
                id: track.id,
                to: n as u32,
                parent: track.parent,
            }
            .into()
        }));
        let owned = |track: bool| {
            self.compings
                .all()
                .iter()
                .filter(move |owned| matches!(owned.owner, Owner::Track(_)) == track)
                .flat_map(|owned| lanes::building_actions(owned.owner, &owned.comping))
                .map(ProjectAction::Lanes)
        };
        // A track's lanes before the items on them; an item's takes after it.
        actions.extend(owned(true));
        actions.extend(self.items.all().iter().map(|item| ItemAction::AddItem { item: item.clone() }.into()));
        actions.extend(owned(false));
        if self.tempo != TempoMap::default() {
            actions.push(
                TempoAction::ReplaceTempoMap {
                    bpm: self.tempo.bpm,
                    signature: self.tempo.signature,
                    points: self.tempo.points().to_vec(),
                }
                .into(),
            );
        }
        actions.extend(self.marks.markers().iter().map(|marker| MarkerAction::AddMarker { marker: marker.clone() }.into()));
        actions.extend(self.marks.regions().iter().map(|region| MarkerAction::AddRegion { region: region.clone() }.into()));
        actions.extend(self.marks.lanes().iter().enumerate().filter(|(_, name)| !name.is_empty()).map(|(lane, name)| {
            MarkerAction::NameRulerLane {
                lane: lane as u32,
                name: name.clone(),
            }
            .into()
        }));
        // Parent sends off first: a send may only be loop-free because one is.
        actions.extend(
            self.routing
                .parent_send_off()
                .iter()
                .map(|track| RoutingAction::SetParentSend { track: *track, on: false }.into()),
        );
        actions.extend(self.routing.sends().iter().map(|send| RoutingAction::AddSend { send: send.clone() }.into()));
        actions.extend(strip_actions(StripId::MASTER, &Strip::default(), &self.mixer.master));
        for (track, strip) in self.mixer.strips() {
            actions.extend(strip_actions(track.into(), &Strip::default(), strip));
        }
        for chain in self.fx.chains() {
            actions.extend(chain.slots.iter().map(|slot| {
                FxAction::AddEffect {
                    chain: chain.chain,
                    slot: slot.clone(),
                    at: None,
                }
                .into()
            }));
        }
        actions.extend(
            self.automation
                .envelopes()
                .iter()
                .map(|envelope| AutomationAction::AddEnvelope { envelope: envelope.clone() }.into()),
        );
        actions.extend(RecordingSettings::default().actions_to(&self.recording).into_iter().map(ProjectAction::from));
        actions
    }

    /// The actions that empty this project: every envelope, effect, send,
    /// mark and item, every track (those inside folders before their
    /// folders), and the tempo map and the master back as a new song has
    /// them. Opening a project runs these and its building actions as one
    /// step, so it's one undo.
    pub fn clearing_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        actions.extend(
            self.automation
                .envelopes()
                .iter()
                .map(|envelope| AutomationAction::RemoveEnvelope { id: envelope.id }.into()),
        );
        for chain in self.fx.chains() {
            actions.extend(chain.slots.iter().map(|slot| FxAction::RemoveEffect { id: slot.id }.into()));
        }
        actions.extend(self.routing.sends().iter().map(|send| RoutingAction::RemoveSend { id: send.id }.into()));
        actions.extend(self.marks.markers().iter().map(|marker| MarkerAction::RemoveMarker { id: marker.id }.into()));
        actions.extend(self.marks.regions().iter().map(|region| MarkerAction::RemoveRegion { id: region.id }.into()));
        actions.extend((0..self.marks.lanes().len()).map(|lane| {
            MarkerAction::NameRulerLane {
                lane: lane as u32,
                name: String::new(),
            }
            .into()
        }));
        actions.extend(self.items.all().iter().map(|item| ItemAction::RemoveItem { id: item.id }.into()));
        let mut left: Vec<&Track> = self.tracks.all().iter().collect();
        while !left.is_empty() {
            let (leaves, folders): (Vec<&Track>, Vec<&Track>) = left
                .iter()
                .partition(|track| !left.iter().any(|other| other.parent == Some(track.id)));
            // Folders are a tree (`Tracks` keeps them one), so each round has a leaf.
            assert!(!leaves.is_empty(), "folders form a tree");
            actions.extend(leaves.iter().map(|track| ProjectAction::from(TrackAction::RemoveTrack { id: track.id })));
            left = folders;
        }
        if self.tempo != TempoMap::default() {
            let new = TempoMap::default();
            actions.push(
                TempoAction::ReplaceTempoMap {
                    bpm: new.bpm,
                    signature: new.signature,
                    points: Vec::new(),
                }
                .into(),
            );
        }
        actions.extend(strip_actions(StripId::MASTER, &self.mixer.master, &Strip::default()));
        actions.extend(self.recording.actions_to(&RecordingSettings::default()).into_iter().map(ProjectAction::from));
        actions
    }
}

/// The mixer actions that take a strip from `from` to `to`, one per field
/// that differs. A track's arm, monitoring and input only for a track.
fn strip_actions(id: StripId, from: &Strip, to: &Strip) -> Vec<ProjectAction> {
    let mut actions: Vec<MixerAction> = Vec::new();
    if from.gain != to.gain {
        actions.push(MixerAction::SetVolume { id, gain: to.gain });
    }
    if from.pan != to.pan {
        actions.push(MixerAction::SetPan { id, pan: to.pan });
    }
    if from.muted != to.muted {
        actions.push(MixerAction::SetMute { id, muted: to.muted });
    }
    if from.inverted != to.inverted {
        actions.push(MixerAction::SetPolarity { id, inverted: to.inverted });
    }
    if let StripId::Track(track) = id {
        if from.soloed != to.soloed {
            actions.push(MixerAction::SetSolo { id: track, soloed: to.soloed });
        }
        if from.armed != to.armed {
            actions.push(MixerAction::SetRecordArm { id: track, armed: to.armed });
        }
        if from.monitoring != to.monitoring {
            actions.push(MixerAction::SetMonitoring {
                id: track,
                monitoring: to.monitoring,
            });
        }
        if from.input != to.input {
            actions.push(MixerAction::SetInput { id: track, input: to.input });
        }
    }
    actions.into_iter().map(ProjectAction::from).collect()
}

impl ProjectState {
    /// Where the song ends, in seconds: where its last item ends, muted
    /// ones too; 0 with no items. A whole-song render runs from 0 to here.
    /// The old engine's rule (`engine-listen/src/mix_measure.rs:954`,
    /// `song_end`, at `6985ad98f`).
    pub fn end(&self) -> f64 {
        self.items.all().iter().map(Item::end).fold(0.0, f64::max)
    }

    /// How many frames a whole-song render is at `rate`: [`end`](Self::end)
    /// in frames, rounded to the nearest (`mix_measure.rs:326`).
    pub fn song_frames(&self, rate: u32) -> u64 {
        // `+ 0.5` then truncating rounds a non-negative number to the
        // nearest; `f64::round` isn't in `core`.
        (self.end() * f64::from(rate) + 0.5) as u64
    }
}

/// Taking back and doing again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HistoryAction {
    /// Take back your own last step, leaving everyone else's alone.
    Undo,
    /// Do again the last step you took back.
    Redo,
}

/// Everything anyone can do to the project. As JSON each is the inner
/// action as it is, `{"action": "set_mute", "id": 2, "muted": true}`: every
/// contract's action names are different, so each reads as exactly one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ProjectAction {
    Track(TrackAction),
    Item(ItemAction),
    Tempo(TempoAction),
    Marker(MarkerAction),
    Routing(RoutingAction),
    Mixer(MixerAction),
    Fx(FxAction),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction),
    History(HistoryAction),
}

macro_rules! from_actions {
    ($($variant:ident($action:ty)),*) => {$(
        impl From<$action> for ProjectAction {
            fn from(action: $action) -> ProjectAction {
                ProjectAction::$variant(action)
            }
        }
    )*};
}
from_actions!(
    Track(TrackAction),
    Item(ItemAction),
    Tempo(TempoAction),
    Marker(MarkerAction),
    Routing(RoutingAction),
    Mixer(MixerAction),
    Fx(FxAction),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction)
);

/// How an action relates to undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undo {
    /// Changes the document: one undo step, with this name.
    Step(&'static str),
    /// Moves through the history itself.
    History,
}

impl ProjectAction {
    /// How this action relates to undo, and what its step is called.
    pub fn undo(&self) -> Undo {
        use {
            AutomationAction as A, FxAction as F, ItemAction as I, MarkerAction as M, MixerAction as X, RoutingAction as R,
            TempoAction as E, TrackAction as T,
        };
        Undo::Step(match self {
            ProjectAction::History(_) => return Undo::History,
            ProjectAction::Track(action) => match action {
                T::AddTrack { .. } => "Add track",
                T::RemoveTrack { .. } => "Remove track",
                T::RenameTrack { .. } => "Rename track",
                T::MoveTrack { .. } => "Move track",
            },
            ProjectAction::Item(action) => match action {
                I::AddItem { .. } => "Add item",
                I::RemoveItem { .. } => "Remove item",
                I::MoveItem { .. } => "Move item",
                I::TrimItem { .. } => "Trim item",
                I::SplitItem { .. } => "Split item",
                I::SetRate { .. } => "Item rate",
                I::SetFades { .. } => "Item fades",
                I::SetItemMute { .. } => "Mute item",
                I::SetItemData { .. } => "Edit item",
                I::SetItemLane { .. } => "Move item to lane",
                I::SetTake { .. } | I::ClearTake { .. } => "Edit take",
                I::RateTake { .. } => "Rate take",
                I::AddTakeMarker { .. } | I::MoveTakeMarker { .. } | I::RemoveTakeMarker { .. } => "Take marker",
            },
            ProjectAction::Tempo(action) => match action {
                E::SetTempoAt { .. } | E::SetPointTempo { .. } | E::SetSongTempo { .. } => "Tempo",
                E::AddTempoPoint { .. } => "Add tempo change",
                E::RemoveTempoPoint { .. } => "Remove tempo change",
                E::MoveTempoPoint { .. } => "Move tempo change",
                E::SetPointSignature { .. } | E::SetSongSignature { .. } => "Meter",
                E::SetPointShape { .. } => "Tempo shape",
                E::ReplaceTempoMap { .. } => "Tempo map",
            },
            ProjectAction::Marker(action) => match action {
                M::AddMarker { .. } => "Add marker",
                M::RemoveMarker { .. } => "Remove marker",
                M::MoveMarker { .. } => "Move marker",
                M::RenameMarker { .. } => "Rename marker",
                M::SetMarkerColor { .. } | M::SetRegionColor { .. } => "Colour",
                M::SetMarkerLane { .. } | M::SetRegionLane { .. } => "Ruler lane",
                M::AddRegion { .. } => "Add region",
                M::RemoveRegion { .. } => "Remove region",
                M::SetRegionBounds { .. } => "Move region",
                M::RenameRegion { .. } => "Rename region",
                M::NameRulerLane { .. } => "Name ruler lane",
            },
            ProjectAction::Routing(action) => match action {
                R::AddSend { .. } => "Add send",
                R::RemoveSend { .. } => "Remove send",
                R::SetSendLevel { .. } => "Send level",
                R::SetSendPan { .. } => "Send pan",
                R::SetSendMute { .. } => "Mute send",
                R::SetSendMono { .. } => "Send mono",
                R::SetSendPolarity { .. } => "Send polarity",
                R::SetSendTap { .. } => "Send tap",
                R::SetSendChannels { .. } => "Send channels",
                R::SetSendMidi { .. } => "Send MIDI",
                R::SetParentSend { .. } => "Parent send",
            },
            ProjectAction::Mixer(action) => match action {
                X::SetVolume { .. } => "Track volume",
                X::SetPan { .. } => "Track pan",
                X::SetMute { .. } | X::MuteAll { .. } => "Mute track",
                X::SetPolarity { .. } => "Polarity",
                X::SetSolo { .. } | X::SoloOnly { .. } | X::ClearSolo => "Solo track",
                X::SetRecordArm { .. } => "Arm track",
                X::SetMonitoring { .. } => "Monitoring",
                X::SetInput { .. } => "Track input",
            },
            ProjectAction::Fx(action) => match action {
                F::AddEffect { .. } => "Add effect",
                F::RemoveEffect { .. } => "Remove effect",
                F::MoveEffect { .. } => "Move effect",
                F::ReplaceEffect { .. } => "Replace effect",
                F::RenameEffect { .. } => "Rename effect",
                F::SetEffectEnabled { .. } => "Bypass effect",
                F::SetEffectOffline { .. } => "Effect offline",
                F::SetEffectWet { .. } => "Effect wet",
                F::SetParameter { .. } => "Effect parameter",
                F::SetEffectState { .. } => "Effect state",
            },
            ProjectAction::Lanes(action) => lanes::undo_name(&action.action),
            ProjectAction::Takes(TakesAction::ExplodeTakes { .. }) => "Explode takes to lanes",
            ProjectAction::Takes(TakesAction::ImplodeTakes { .. }) => "Implode lanes to takes",
            ProjectAction::Automation(action) => match action {
                A::AddEnvelope { .. } => "Add envelope",
                A::RemoveEnvelope { .. } => "Remove envelope",
                A::SetEnvelopeMode { .. } => "Automation mode",
                A::ShowEnvelope { .. } | A::SetLaneHeight { .. } => "Automation lane",
                A::SetEnvelopeArmed { .. } => "Arm envelope",
                A::AddPoint { .. } | A::RemovePoint { .. } | A::SetPoint { .. } => "Edit automation",
                A::WritePoints { .. } => "Write automation",
                A::ClearPoints { .. } => "Clear automation",
            },
            ProjectAction::Recording(action) => match action {
                RecordingAction::SetRecordMode { .. } => "Record mode",
                RecordingAction::SetTakeLanePolicy { .. } => "Take lanes",
                RecordingAction::SetPreRoll { .. } | RecordingAction::DoublePreRoll | RecordingAction::HalvePreRoll => "Pre-roll",
                RecordingAction::SetCountIn { .. } => "Count-in",
                RecordingAction::SetRecordOffset { .. } => "Record offset",
            },
        })
    }
}

/// Why a project action was refused: its own contract's reason, or the
/// project's. (Several contracts share a word, `no_such_track`; as JSON an
/// error reads back as the first that has it.)
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectError {
    #[error(transparent)]
    Track(#[from] TrackError),
    #[error(transparent)]
    Item(#[from] ItemError),
    #[error(transparent)]
    Tempo(#[from] TempoError),
    #[error(transparent)]
    Marker(#[from] MarkerError),
    #[error(transparent)]
    Routing(#[from] RoutingError),
    #[error(transparent)]
    Mixer(#[from] MixerError),
    #[error(transparent)]
    Fx(#[from] FxError),
    #[error(transparent)]
    Automation(#[from] AutomationError),
    #[error(transparent)]
    Comping(#[from] comping::CompingError),
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Project(#[from] ProjectRefusal),
}

/// A refusal that's the project's own, not one contract's.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ProjectRefusal {
    #[error("there's no track {} to put an item on", track.0)]
    NoTrackForItem { track: TrackId },
    #[error("there's nothing for an envelope on {target:?} to move")]
    NoSuchTarget { target: Target },
    #[error("there's no {owner:?} to have lanes")]
    NoSuchOwner { owner: Owner },
    #[error("{owner:?} has no lane {}", lane.0)]
    NoSuchLane { owner: Owner, lane: comping::LaneId },
    #[error("items sit on lane {}: move or remove them first", lane.0)]
    LaneInUse { lane: comping::LaneId },
    #[error("item {} has no takes to explode", item.0)]
    NoTakes { item: item::ItemId },
    #[error("exploding needs {expected} new item ids, not {got}")]
    WrongIdCount { expected: u32, got: u32 },
    #[error("only two or more items exactly over each other on different lanes of one track implode")]
    CantImplode,
    #[error("there's nothing of yours to undo")]
    NothingToUndo,
    #[error("there's nothing to redo")]
    NothingToRedo,
    #[error("the project file couldn't be read: {why}")]
    Unreadable { why: String },
}

/// The project, as everything outside the document sees it: the engine's
/// front ends, an importer, a test. Whoever holds the document implements
/// it (`project-document`); a test hands over the generated `FakeProject`.
#[architect::service(fake)]
pub trait Project {
    /// Run an action: one step. `Err` is why it was refused, and nothing changed.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError>;

    /// Run several actions as one step: all of them or none, one undo.
    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError>;

    /// The project as it is now.
    #[traced(skip)]
    fn state(&self) -> ProjectState;
}

/// The JSON Schema of [`ProjectAction`]: every action of every part, and undo and redo.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectAction)
}

#[cfg(test)]
mod tests;
