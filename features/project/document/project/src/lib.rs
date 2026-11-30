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
//! Items keep their places by their **timebase** (`timebase`): after a
//! tempo edit an item whose timebase is a beats mode stays on its beats
//! and its seconds follow; after any other edit its beats are pinned again
//! from its seconds. The project's default and each track's override are
//! [`ProjectState::timebases`].
//!
//! **Not here yet** (today's document has them; each has a home): takes
//! and lanes (`take`), ext state, checkpoints and branches, autosave and
//! the journal, the old `.session` formats and their migration, the drift
//! check against the engine. Presence and the window's view are
//! `timeline`'s, never the document's.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use automation::{Automation, AutomationAction, AutomationError, Envelope, Target};
use fx_chain::{ChainSlots, FxAction, FxChains, FxError};
use item::{Item, ItemAction, ItemError, Items};
use marker::{MarkerAction, MarkerError, Marks};
use mixer::{Mixer, MixerAction, MixerError, Strip, StripId};
use routing::{Routing, RoutingAction, RoutingError, Send};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::{TempoAction, TempoError, TempoMap};
use timebase::Placed;
use timebase::{Timebase, TimebaseAction, TimebaseError, Timebases};
use track::{Track, TrackAction, TrackError, TrackId, Tracks};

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
    /// The project's default item timebase and each track's override.
    pub timebases: Timebases,
}

/// A track and its channel strip, as a description has them: one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackEntry {
    #[serde(flatten)]
    pub track: Track,
    #[serde(flatten)]
    pub strip: Strip,
    /// Its items' timebase, when it isn't the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timebase: Option<Timebase>,
}

impl From<Track> for TrackEntry {
    fn from(track: Track) -> TrackEntry {
        TrackEntry {
            track,
            strip: Strip::default(),
            timebase: None,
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
    /// The items' timebase where neither they nor their track say.
    #[serde(default)]
    pub timebase: Timebase,
}

impl From<Parts> for ProjectState {
    /// The project to show and play from whatever a merged document or an
    /// importer holds: each part made valid by its own rule, against the
    /// parts it depends on. An item whose track is gone is kept, and plays
    /// nowhere until it's moved; a send, strip, chain or envelope whose
    /// owner is gone is dropped.
    fn from(parts: Parts) -> ProjectState {
        let strips: Vec<(TrackId, Strip)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.strip)).collect();
        let overrides: Vec<(TrackId, Timebase)> = parts
            .tracks
            .iter()
            .filter_map(|entry| Some((entry.track.id, entry.timebase?)))
            .collect();
        let tracks = Tracks::from_tracks(parts.tracks.into_iter().map(|entry| entry.track));
        let timebases = Timebases::from_parts(parts.timebase, overrides, &tracks);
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
            timebases,
        };
        project.automation = Automation::from_envelopes(parts.envelopes).retain_targets(|target| project.has_target(target));
        // A beats item's beats are the truth: its seconds follow from them
        // and the tempo map, so a tempo edit and a move merged from two
        // people come out where both say.
        let tempo = project.tempo.clone();
        project.items = project.pinned_items(Some(&tempo));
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
                    timebase: project.timebases.track(track.id),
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
            timebase: project.timebases.project,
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
            self.timebases = self.timebases.clone().without_track(gone.id);
        }
        self.fx = self.fx.with_owners(&self.tracks, &self.items);
        let automation = self.automation.retain_targets(|target| self.has_target(target));
        self.automation = automation;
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
                    | ItemAction::SetFadeShape { .. }
                    | ItemAction::SlipItem { .. }
                    | ItemAction::SetItemTimebase { .. }
                    | ItemAction::SetItemRuler { .. }
                    | ItemAction::SetSnapOffset { .. }
                    | ItemAction::SetItemLock { .. }
                    | ItemAction::SetItemGroup { .. }
                    | ItemAction::SetLoopSource { .. }
                    | ItemAction::SetReverse { .. }
                    | ItemAction::SetPitch { .. }
                    | ItemAction::SetPreservePitch { .. }
                    | ItemAction::AddStretchMarker { .. }
                    | ItemAction::SetStretchMarker { .. }
                    | ItemAction::RemoveStretchMarker { .. }
                    | ItemAction::SetItemColor { .. }
                    | ItemAction::SetItemNotes { .. } => None,
                };
                if let Some(track) = onto.filter(|track| self.tracks.get(*track).is_none()) {
                    return Err(ProjectRefusal::NoTrackForItem { track }.into());
                }
                next.items = self.items.apply(action)?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Tempo(action) => {
                next.tempo = self.tempo.apply(action)?;
                // Items that keep their beats move with them.
                next.items = next.pinned_items(Some(&self.tempo));
            }
            ProjectAction::Timebase(action) => next.timebases = self.timebases.apply(&self.tracks, action)?,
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
            ProjectAction::History(_) => {}
        }
        if !matches!(action, ProjectAction::Tempo(_)) {
            next.items = next.pinned_items(None);
        }
        Ok(next)
    }

    /// The items with their places in beats as their timebases say. After
    /// a tempo edit (`was` the map before it) a beats item keeps its beats
    /// and its seconds follow ([`timebase::Placed::retime`]); after any
    /// other change its beats are pinned again from its seconds, keeping
    /// the stored ones when they're within a hair. A time item has none.
    fn pinned_items(&self, was: Option<&TempoMap>) -> Items {
        const SAME: f64 = 1e-9;
        let close = |a: f64, b: f64| (a - b).abs() <= SAME;
        Items::from_items(self.items.all().iter().map(|item| {
            let timebase = self.timebases.resolve(item.timebase, item.track);
            let mut item = item.clone();
            let placed = item.placed(timebase);
            match was {
                Some(was) => {
                    let pinned = Placed {
                        beats: placed.beats.or_else(|| placed.pin(was)),
                        ..placed
                    };
                    item.set_placed(&pinned.retime(&self.tempo));
                }
                None => {
                    let pin = placed.pin(&self.tempo);
                    item.beats = match (item.beats, pin) {
                        (Some(kept), Some(pin)) if close(kept.position, pin.position) && close(kept.length, pin.length) => Some(kept),
                        (_, pin) => pin,
                    };
                }
            }
            item
        }))
    }

    /// Every action in turn, as one step: all of them, or the first refusal.
    pub fn apply_all(&self, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        actions.iter().try_fold(self.clone(), |project, action| project.apply(action))
    }

    /// The actions that build this project from an empty one: every track
    /// at the top level, in order, then each into its folder, the tempo
    /// map, the timebases, every item, the marks, the parent sends that are off and the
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
        // The tempo map before the items: an item added pins its beats on it.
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
        if self.timebases.project != Timebase::default() {
            actions.push(
                TimebaseAction::SetProjectTimebase {
                    timebase: self.timebases.project,
                }
                .into(),
            );
        }
        actions.extend(self.timebases.tracks().map(|(track, timebase)| {
            TimebaseAction::SetTrackTimebase {
                track,
                timebase: Some(timebase),
            }
            .into()
        }));
        actions.extend(self.items.all().iter().map(|item| ItemAction::AddItem { item: item.clone() }.into()));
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
        if self.timebases.project != Timebase::default() {
            actions.push(
                TimebaseAction::SetProjectTimebase {
                    timebase: Timebase::default(),
                }
                .into(),
            );
        }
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
    Timebase(TimebaseAction),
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
    Timebase(TimebaseAction)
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
                I::SetFadeShape { .. } => "Fade shape",
                I::SlipItem { .. } => "Slip item",
                I::SetItemTimebase { .. } => "Item timebase",
                I::SetItemRuler { .. } => "Item tempo",
                I::SetSnapOffset { .. } => "Snap offset",
                I::SetItemLock { .. } => "Lock item",
                I::SetItemGroup { .. } => "Group items",
                I::SetLoopSource { .. } => "Loop source",
                I::SetReverse { .. } => "Reverse item",
                I::SetPitch { .. } | I::SetPreservePitch { .. } => "Item pitch",
                I::AddStretchMarker { .. } | I::SetStretchMarker { .. } | I::RemoveStretchMarker { .. } => "Stretch marker",
                I::SetItemColor { .. } => "Item colour",
                I::SetItemNotes { .. } => "Item notes",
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
            ProjectAction::Timebase(_) => "Timebase",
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
    Timebase(#[from] TimebaseError),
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
