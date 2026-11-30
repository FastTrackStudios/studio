//! The project: everything a song's document holds, and the one way to
//! change it.
//!
//! - [`ProjectState`]: the tracks and the items on them, the tempo map, the
//!   markers and regions, the routing, the mixer's strips, looks and
//!   settings, the groups and VCAs, the mix snapshots, the effect chains
//!   and the automation, as plain values. As JSON it's also the
//!   **neutral description** a project is opened from (`engine open
//!   song.json`, and every test fixture): `{"tracks": [...], "items":
//!   [...], ...}`, each track carrying its strip (`gain`, `pan`, `muted`…)
//!   as step 2's did.
//! - [`ProjectAction`]: an action of one of those contracts, or undo/redo,
//!   and [`ProjectState::apply`]: each part changed by its own contract's
//!   rule, and what depends on something removed removed with it (a
//!   track's items, sends, strip, effects and envelopes). A grouped gesture
//!   ([`ProjectAction::Grouped`]) is the gang rule's list of mixer actions
//!   (`group::Groups::ganged`) and a snapshot recall its list of mixer,
//!   routing and effect actions (`mix_snapshot::recall`), each one step;
//!   a plain mixer action moves only its own strip.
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
use editing::{Editing, EditingAction, EditingError};
use fixture::{FixtureAction, FixtureError, FixtureLibrary};
use fx_chain::{ChainSlots, FxAction, FxChains, FxError};
use group::{GroupAction, GroupError, Groups};
use item::{Item, ItemAction, ItemError, Items};
use marker::{MarkerAction, MarkerError, Marks};
use mix_snapshot::{Change, Mix, MixSnapshots, SnapshotAction, SnapshotError};
use mixer::{Look, Mixer, MixerAction, MixerError, Strip, StripId};
use patch::{Patch, PatchAction, PatchError};
use recording::{RecordingAction, RecordingError, RecordingSettings};
use routing::{Routing, RoutingAction, RoutingError, Send};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use show::{CueList, ShowAction, ShowDocument, ShowError};
use tempo_map::{TempoAction, TempoError, TempoMap};
use timebase::Placed;
use timebase::{Timebase, TimebaseAction, TimebaseError, Timebases};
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
    pub groups: Groups,
    pub snapshots: MixSnapshots,
    /// The project's default item timebase and each track's override.
    pub timebases: Timebases,
    /// The edit groups: tracks edited as one, their events, zones and settings.
    pub editing: Editing,
    /// The lighting fixture types the show uses.
    pub fixtures: FixtureLibrary,
    /// Where each lighting fixture is on the wire and in the room.
    pub patch: Patch,
    /// The lighting show: its cue lists.
    pub show: ShowDocument,
}

/// A track, its channel strip and its look, as a description has them:
/// one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackEntry {
    #[serde(flatten)]
    pub track: Track,
    #[serde(flatten)]
    pub strip: Strip,
    #[serde(flatten)]
    pub look: Look,
    /// Its items' timebase, when it isn't the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timebase: Option<Timebase>,
}

impl From<Track> for TrackEntry {
    fn from(track: Track) -> TrackEntry {
        TrackEntry {
            track,
            strip: Strip::default(),
            look: Look::default(),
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
    /// Each owner's lanes and comps: a track's, an item's takes.
    #[serde(default)]
    pub compings: Vec<OwnedComping>,
    #[serde(default)]
    pub recording: RecordingSettings,
    /// The mixer's settings: pan mode and law, solo mode, master outputs.
    #[serde(default)]
    pub mixing: mixer::Settings,
    #[serde(default)]
    pub groups: Groups,
    #[serde(default)]
    pub snapshots: MixSnapshots,
    /// The edit groups, each made valid against the tracks and their lanes.
    #[serde(default)]
    pub editing: Editing,
    /// The lighting fixture types, the patch and the show, each kept as
    /// its own contract keeps what it reads.
    #[serde(default)]
    pub fixtures: FixtureLibrary,
    #[serde(default)]
    pub patch: Patch,
    #[serde(default)]
    pub show: ShowDocument,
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
        let looks: Vec<(TrackId, Look)> = parts.tracks.iter().map(|entry| (entry.track.id, entry.look.clone())).collect();
        let overrides: Vec<(TrackId, Timebase)> = parts
            .tracks
            .iter()
            .filter_map(|entry| Some((entry.track.id, entry.timebase?)))
            .collect();
        let tracks = Tracks::from_tracks(parts.tracks.into_iter().map(|entry| entry.track));
        let timebases = Timebases::from_parts(parts.timebase, overrides, &tracks);
        let items = Items::from_items(parts.items);
        let routing = Routing::from_parts(parts.sends, parts.parent_send_off, &tracks);
        let mixer = Mixer::from_parts(parts.master, strips, &tracks)
            .with_looks(looks, &tracks)
            .with_settings(parts.mixing);
        let groups = Groups::from_parts(
            parts.groups.all().map(|(id, group)| (id, group.clone())),
            parts.groups.ganging,
            &tracks,
        );
        let snapshots = MixSnapshots::from_parts(
            parts.snapshots.all().map(|(id, snapshot)| (id, snapshot.clone())),
            parts.snapshots.head,
        );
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
            groups,
            snapshots,
            timebases,
            editing: Editing::from_groups(parts.editing.groups().iter().cloned()),
            fixtures: FixtureLibrary::from_types(parts.fixtures.types().cloned()).0,
            patch: Patch::from_parts(
                parts.patch.venue.clone(),
                parts.patch.fixtures().cloned(),
                parts.patch.groups().to_vec(),
                parts.patch.focus_points().to_vec(),
            ),
            show: ShowDocument::from_lists(parts.show.name, parts.show.profile, parts.show.venue, parts.show.lists),
        };
        for owned in parts.compings {
            if project.has_owner(owned.owner) && project.compings.get(owned.owner).is_none() {
                project.compings.set(owned.owner, owned.comping);
            }
        }
        // An item on a lane its track doesn't have is on none.
        let items = project.items.all().iter().cloned().map(|mut item| {
            if item
                .lane
                .is_some_and(|lane| !project.compings.has_lane(Owner::Track(item.track), lane))
            {
                item.lane = None;
            }
            item
        });
        project.items = Items::from_items(items.collect::<Vec<_>>());
        // An edit group's tracks are tracks, its lanes their lanes.
        let gone: Vec<TrackId> = project
            .editing
            .groups()
            .iter()
            .flat_map(|group| group.tracks.iter().map(|t| t.track))
            .filter(|track| project.tracks.get(*track).is_none())
            .collect();
        for track in gone {
            project.editing = project.editing.without_track(track);
        }
        project.editing = project.editing.retain_lanes(|track, lanes| project.has_edit_lanes(track, lanes));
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
                    look: project.mixer.look(track.id),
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
            compings: project.compings.all().to_vec(),
            recording: project.recording,
            mixing: project.mixer.settings(),
            groups: project.groups,
            snapshots: project.snapshots,
            timebase: project.timebases.project,
            editing: project.editing,
            fixtures: project.fixtures,
            patch: project.patch,
            show: project.show,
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

    /// Whether both lanes an edit works between are `track`'s.
    pub fn has_edit_lanes(&self, track: TrackId, lanes: &editing::EditLanes) -> bool {
        let owner = Owner::Track(track);
        self.compings.has_lane(owner, lanes.source) && self.compings.has_lane(owner, lanes.edit)
    }

    /// Drop what depends on something that's gone: sends and strips of
    /// removed tracks, chains of removed tracks and items, envelopes on
    /// any of those.
    fn settle(mut self, before: &Tracks) -> ProjectState {
        for gone in before.all().iter().filter(|track| self.tracks.get(track.id).is_none()) {
            self.routing = self.routing.without_track(gone.id);
            self.mixer = self.mixer.without_track(gone.id);
            self.groups = self.groups.without_track(gone.id);
            self.timebases = self.timebases.clone().without_track(gone.id);
            self.editing = self.editing.without_track(gone.id);
        }
        self.fx = self.fx.with_owners(&self.tracks, &self.items);
        let automation = self.automation.retain_targets(|target| self.has_target(target));
        self.automation = automation;
        let owners: Vec<Owner> = self
            .compings
            .all()
            .iter()
            .map(|owned| owned.owner)
            .filter(|owner| !self.has_owner(*owner))
            .collect();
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
                next.items = Items::from_items(
                    self.items
                        .all()
                        .iter()
                        .filter(|item| next.tracks.get(item.track).is_some())
                        .cloned(),
                );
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
                    | ItemAction::SlipItem { .. }
                    | ItemAction::SetFades { .. }
                    | ItemAction::SetItemMute { .. }
                    | ItemAction::SetItemData { .. }
                    | ItemAction::SetItemLane { .. }
                    | ItemAction::SetTake { .. }
                    | ItemAction::ClearTake { .. }
                    | ItemAction::RateTake { .. }
                    | ItemAction::AddTakeMarker { .. }
                    | ItemAction::MoveTakeMarker { .. }
                    | ItemAction::RemoveTakeMarker { .. }
                    | ItemAction::SetFadeShape { .. }
                    | ItemAction::SetItemOffset { .. }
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
            ProjectAction::Grouped { grouped } => {
                for action in self.groups.ganged(&self.mixer, grouped) {
                    next.mixer = next.mixer.apply(&self.tracks, &action)?;
                }
            }
            ProjectAction::Group(action) => next.groups = self.groups.apply(&self.tracks, action)?,
            ProjectAction::Snapshot(action) => {
                let mix = Mix {
                    tracks: &self.tracks,
                    mixer: &self.mixer,
                    routing: &self.routing,
                    fx: &self.fx,
                };
                let (snapshots, recall) = self.snapshots.apply(action, mix)?;
                next.snapshots = snapshots;
                for change in recall.changes {
                    next = next.apply(&change.into())?;
                }
            }
            ProjectAction::Fx(action) => {
                next.fx = self.fx.apply(&self.tracks, &self.items, action)?;
                next = next.settle(&self.tracks);
            }
            ProjectAction::Automation(action) => {
                let target = match action {
                    AutomationAction::AddEnvelope { envelope } => Some(&envelope.target),
                    AutomationAction::SetEnvelopeTarget { target, .. } => Some(target),
                    _ => None,
                };
                if let Some(target) = target.filter(|target| !self.has_target(target)) {
                    return Err(ProjectRefusal::NoSuchTarget { target: target.clone() }.into());
                }
                next.automation = self.automation.apply(action)?;
            }
            ProjectAction::Lanes(action) => {
                next = self.apply_lanes(action)?;
                // A lane gone takes it out of any group track that edits between it.
                let editing = next.editing.retain_lanes(|track, lanes| next.has_edit_lanes(track, lanes));
                next.editing = editing;
            }
            ProjectAction::Editing(action) => {
                let tracks: Vec<TrackId> = match action {
                    EditingAction::AddEditGroup { group } => group.tracks.iter().map(|t| t.track).collect(),
                    EditingAction::SetGroupTracks { tracks, .. } => tracks.iter().map(|t| t.track).collect(),
                    _ => Vec::new(),
                };
                if let Some(id) = tracks.into_iter().find(|track| self.tracks.get(*track).is_none()) {
                    return Err(TrackError::NoSuchTrack { id }.into());
                }
                let lanes = match action {
                    EditingAction::AddEditGroup { group } => group.tracks.iter().filter_map(|t| Some((t.track, t.lanes?))).collect(),
                    EditingAction::SetGroupTracks { tracks, .. } => tracks.iter().filter_map(|t| Some((t.track, t.lanes?))).collect(),
                    EditingAction::SetTrackLanes {
                        track, lanes: Some(lanes), ..
                    } => alloc::vec![(*track, *lanes)],
                    _ => Vec::new(),
                };
                for (track, lanes) in lanes {
                    for lane in [lanes.source, lanes.edit] {
                        if !self.compings.has_lane(Owner::Track(track), lane) {
                            return Err(ProjectRefusal::NoSuchLane {
                                owner: Owner::Track(track),
                                lane,
                            }
                            .into());
                        }
                    }
                }
                next.editing = self.editing.apply(action)?;
            }
            // A type a fixture uses is the patch's to keep.
            ProjectAction::Fixture(action) => {
                let fixtures = self.fixtures.apply(action)?;
                self.patch.check_library(&self.fixtures, &fixtures)?;
                next.fixtures = fixtures;
            }
            ProjectAction::Patch(action) => next.patch = self.patch.apply(&self.fixtures, action)?,
            ProjectAction::Show(action) => next.show = self.show.apply(action)?,
            ProjectAction::Takes(action) => next = self.apply_takes(action)?,
            ProjectAction::Recording(action) => next.recording = self.recording.apply(action)?,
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
        actions.extend(
            tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| track.parent.is_some())
                .map(|(n, track)| {
                    TrackAction::MoveTrack {
                        id: track.id,
                        to: n as u32,
                        parent: track.parent,
                    }
                    .into()
                }),
        );
        let owned = |track: bool| {
            self.compings
                .all()
                .iter()
                .filter(move |owned| matches!(owned.owner, Owner::Track(_)) == track)
                .flat_map(|owned| lanes::building_actions(owned.owner, &owned.comping))
                .map(ProjectAction::Lanes)
        };
        // A track's lanes before the items on them; the tempo map before
        // the items too (an item added pins its beats on it); an item's
        // takes after it.
        actions.extend(owned(true));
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
        actions.extend(
            self.items
                .all()
                .iter()
                .map(|item| ItemAction::AddItem { item: item.clone() }.into()),
        );
        actions.extend(owned(false));
        actions.extend(
            self.marks
                .markers()
                .iter()
                .map(|marker| MarkerAction::AddMarker { marker: marker.clone() }.into()),
        );
        actions.extend(
            self.marks
                .regions()
                .iter()
                .map(|region| MarkerAction::AddRegion { region: region.clone() }.into()),
        );
        actions.extend(
            self.marks
                .lanes()
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(lane, name)| {
                    MarkerAction::NameRulerLane {
                        lane: lane as u32,
                        name: name.clone(),
                    }
                    .into()
                }),
        );
        // Parent sends off first: a send may only be loop-free because one is.
        actions.extend(
            self.routing
                .parent_send_off()
                .iter()
                .map(|track| RoutingAction::SetParentSend { track: *track, on: false }.into()),
        );
        actions.extend(
            self.routing
                .sends()
                .iter()
                .map(|send| RoutingAction::AddSend { send: send.clone() }.into()),
        );
        actions.extend(strip_actions(StripId::MASTER, &Strip::default(), &self.mixer.master));
        for (track, strip) in self.mixer.strips() {
            actions.extend(strip_actions(track.into(), &Strip::default(), strip));
        }
        for (id, look) in self.mixer.looks() {
            if look.color.is_some() {
                actions.push(MixerAction::SetColor { id, color: look.color }.into());
            }
            if look.icon.is_some() {
                actions.push(
                    MixerAction::SetIcon {
                        id,
                        icon: look.icon.clone(),
                    }
                    .into(),
                );
            }
        }
        actions.extend(
            Mixer::default()
                .settings_actions(&self.mixer.settings())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(self.groups.building_actions().into_iter().map(ProjectAction::from));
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
        actions.extend(self.automation.envelopes().iter().map(|envelope| {
            AutomationAction::AddEnvelope {
                envelope: envelope.clone(),
            }
            .into()
        }));
        actions.extend(
            RecordingSettings::default()
                .actions_to(&self.recording)
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(self.snapshots.building_actions().into_iter().map(ProjectAction::from));
        // Edit groups last: their tracks and their tracks' lanes are there by then.
        actions.extend(
            self.editing
                .groups()
                .iter()
                .map(|group| EditingAction::AddEditGroup { group: group.clone() }.into()),
        );
        actions.extend(self.lighting_building_actions());
        actions
    }

    /// The fixture types, the patch and the show, from nothing. A fixture
    /// is added unpatched and then given its addresses, forced: a patch
    /// may hold a conflict (reported), which only `force` makes again.
    fn lighting_building_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        actions.extend(self.fixtures.types().map(|t| FixtureAction::AddType { fixture_type: t.clone() }.into()));
        if !self.patch.venue.is_empty() {
            actions.push(PatchAction::SetVenue { venue: self.patch.venue.clone() }.into());
        }
        for patched in self.patch.fixtures() {
            let chan = patched.fixture.chan;
            actions.push(
                PatchAction::AddFixture {
                    fixture: patched.fixture.clone(),
                    address: None,
                    force: true,
                }
                .into(),
            );
            if !patched.addresses.is_empty() {
                let addresses = patched.addresses.clone();
                actions.push(PatchAction::SetAddresses { chan, addresses, force: true }.into());
            }
            if patched.placement.is_some() {
                let placement = patched.placement.clone();
                actions.push(PatchAction::SetPlacement { chan, placement }.into());
            }
            if !patched.label.is_empty() {
                actions.push(PatchAction::SetLabel { chan, label: patched.label.clone() }.into());
            }
            if !patched.gel.is_empty() {
                actions.push(PatchAction::SetGel { chan, gel: patched.gel.clone() }.into());
            }
            if !patched.tags.is_empty() {
                actions.push(PatchAction::SetTags { chan, tags: patched.tags.clone() }.into());
            }
        }
        actions.extend(self.patch.groups().iter().map(|group| PatchAction::AddFixtureGroup { group: group.clone() }.into()));
        actions.extend(self.patch.focus_points().iter().map(|point| PatchAction::SetFocusPoint { point: point.clone() }.into()));
        let show = &self.show;
        if !show.name.is_empty() {
            actions.push(ShowAction::RenameShow { name: show.name.clone() }.into());
        }
        if !show.profile.is_empty() {
            actions.push(ShowAction::SetProfile { profile: show.profile.clone() }.into());
        }
        if !show.venue.is_empty() {
            actions.push(ShowAction::SetShowVenue { venue: show.venue.clone() }.into());
        }
        for list in &show.lists {
            actions.extend(list_building_actions(list));
        }
        actions
    }

    /// The actions that empty this project: every envelope, effect, send,
    /// mark and item, every track (those inside folders before their
    /// folders), and the tempo map and the master back as a new song has
    /// them. Opening a project runs these and its building actions as one
    /// step, so it's one undo.
    pub fn clearing_actions(&self) -> Vec<ProjectAction> {
        let mut actions: Vec<ProjectAction> = Vec::new();
        actions.extend(self.snapshots.all().map(|(id, _)| SnapshotAction::DeleteSnapshot { id }.into()));
        actions.extend(self.show.lists.iter().map(|list| ShowAction::RemoveList { list: list.id }.into()));
        for (empty, action) in [
            (self.show.name.is_empty(), ShowAction::RenameShow { name: String::new() }),
            (self.show.profile.is_empty(), ShowAction::SetProfile { profile: String::new() }),
            (self.show.venue.is_empty(), ShowAction::SetShowVenue { venue: String::new() }),
        ] {
            if !empty {
                actions.push(action.into());
            }
        }
        actions.extend(self.patch.fixtures().map(|p| PatchAction::RemoveFixture { chan: p.fixture.chan }.into()));
        actions.extend(self.patch.groups().iter().map(|g| PatchAction::RemoveFixtureGroup { name: g.name.clone() }.into()));
        actions.extend(self.patch.focus_points().iter().map(|p| PatchAction::RemoveFocusPoint { name: p.name.clone() }.into()));
        if !self.patch.venue.is_empty() {
            actions.push(PatchAction::SetVenue { venue: String::new() }.into());
        }
        actions.extend(self.fixtures.types().map(|t| FixtureAction::RemoveType { name: t.name.clone() }.into()));
        actions.extend(
            self.editing
                .groups()
                .iter()
                .map(|group| EditingAction::RemoveEditGroup { id: group.id }.into()),
        );
        actions.extend(self.groups.all().map(|(id, _)| GroupAction::DeleteGroup { id }.into()));
        if !self.groups.ganging {
            actions.push(GroupAction::SetGanging { on: true }.into());
        }
        actions.extend(
            self.automation
                .envelopes()
                .iter()
                .map(|envelope| AutomationAction::RemoveEnvelope { id: envelope.id }.into()),
        );
        for chain in self.fx.chains() {
            actions.extend(chain.slots.iter().map(|slot| FxAction::RemoveEffect { id: slot.id }.into()));
        }
        actions.extend(
            self.routing
                .sends()
                .iter()
                .map(|send| RoutingAction::RemoveSend { id: send.id }.into()),
        );
        actions.extend(
            self.marks
                .markers()
                .iter()
                .map(|marker| MarkerAction::RemoveMarker { id: marker.id }.into()),
        );
        actions.extend(
            self.marks
                .regions()
                .iter()
                .map(|region| MarkerAction::RemoveRegion { id: region.id }.into()),
        );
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
            actions.extend(
                leaves
                    .iter()
                    .map(|track| ProjectAction::from(TrackAction::RemoveTrack { id: track.id })),
            );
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
        actions.extend(
            self.recording
                .actions_to(&RecordingSettings::default())
                .into_iter()
                .map(ProjectAction::from),
        );
        actions.extend(
            self.mixer
                .settings_actions(&mixer::Settings::default())
                .into_iter()
                .map(ProjectAction::from),
        );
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
pub fn strip_actions(id: StripId, from: &Strip, to: &Strip) -> Vec<ProjectAction> {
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
    if from.width != to.width {
        actions.push(MixerAction::SetWidth { id, width: to.width });
    }
    if from.pan_mode != to.pan_mode {
        actions.push(MixerAction::SetPanMode { id, mode: to.pan_mode });
    }
    if from.pan_law != to.pan_law {
        actions.push(MixerAction::SetPanLaw { id, law: to.pan_law });
    }
    if from.dual != to.dual {
        actions.push(MixerAction::SetDualPan {
            id,
            left: to.dual.left,
            right: to.dual.right,
        });
    }
    if let StripId::Track(track) = id {
        if from.solo_safe != to.solo_safe {
            actions.push(MixerAction::SetSoloSafe {
                id: track,
                safe: to.solo_safe,
            });
        }
        if from.parent_offset != to.parent_offset {
            actions.push(MixerAction::SetParentOffset {
                id: track,
                offset: to.parent_offset,
            });
        }
        if from.soloed != to.soloed {
            actions.push(MixerAction::SetSolo {
                id: track,
                soloed: to.soloed,
            });
        }
        if from.armed != to.armed {
            actions.push(MixerAction::SetRecordArm {
                id: track,
                armed: to.armed,
            });
        }
        if from.monitoring != to.monitoring {
            actions.push(MixerAction::SetMonitoring {
                id: track,
                monitoring: to.monitoring,
            });
        }
        if from.input != to.input {
            actions.push(MixerAction::SetInput {
                id: track,
                input: to.input,
            });
        }
    }
    actions.into_iter().map(ProjectAction::from).collect()
}

impl ProjectState {
    /// Where the song ends, in seconds: `render::song_end`, the latest of
    /// where its last item ends (muted ones too), its last marker and its
    /// last region's end, or an `=END` marker; 0 with none of them. A
    /// whole-song render runs from 0 to here. (The old engine counted
    /// items only, `engine-listen/src/mix_measure.rs:954` at `6985ad98f`,
    /// so a song of markers alone rendered nothing.)
    pub fn end(&self) -> f64 {
        render::song_end(self.items.all().iter().map(Item::end).fold(0.0, f64::max), &self.marks)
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
    /// A mixer gesture with its groups: the action and what it does to
    /// every track that follows the one it moves (`{"grouped": {...}}`).
    Grouped {
        grouped: MixerAction,
    },
    Group(GroupAction),
    Snapshot(SnapshotAction),
    Fx(FxAction),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction),
    Timebase(TimebaseAction),
    Editing(EditingAction),
    Fixture(FixtureAction),
    Patch(PatchAction),
    Show(ShowAction),
    History(HistoryAction),
}

/// The grouped mixer gesture as a front end names it, `grouped.gang`:
/// `{"action": "gang", "grouped": {"action": "set_volume", …}}`. The same
/// as [`ProjectAction::Grouped`]: the gesture and what it does to every
/// track that follows the one it moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Gesture {
    Gang {
        /// A mixer action (`mixer.*`), as the mixer reads it.
        #[schemars(schema_with = "a_mixer_action")]
        grouped: MixerAction,
    },
}

/// `grouped`'s schema: an object the mixer reads, named by its own
/// contract (`mixer.*`), not by this one.
fn a_mixer_action(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "description": "a mixer action, as the mixer reads it: {\"action\": \"set_volume\", …}",
        "required": ["action"]
    })
}

impl From<Gesture> for ProjectAction {
    fn from(gesture: Gesture) -> ProjectAction {
        match gesture {
            Gesture::Gang { grouped } => ProjectAction::Grouped { grouped },
        }
    }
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
    Group(GroupAction),
    Snapshot(SnapshotAction),
    Fx(FxAction),
    Automation(AutomationAction),
    Lanes(LaneAction),
    Takes(TakesAction),
    Recording(RecordingAction),
    Timebase(TimebaseAction),
    Editing(EditingAction),
    Fixture(FixtureAction),
    Patch(PatchAction),
    Show(ShowAction)
);

impl From<Change> for ProjectAction {
    fn from(change: Change) -> ProjectAction {
        match change {
            Change::Mixer(action) => action.into(),
            Change::Routing(action) => action.into(),
            Change::Fx(action) => action.into(),
        }
    }
}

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
            AutomationAction as A, FxAction as F, GroupAction as G, ItemAction as I, MarkerAction as M, MixerAction as X,
            RoutingAction as R, SnapshotAction as S, TempoAction as E, TrackAction as T,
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
                I::SlipItem { .. } => "Slip item",
                I::SetFades { .. } => "Item fades",
                I::SetItemMute { .. } => "Mute item",
                I::SetItemData { .. } => "Edit item",
                I::SetItemLane { .. } => "Move item to lane",
                I::SetTake { .. } | I::ClearTake { .. } => "Edit take",
                I::RateTake { .. } => "Rate take",
                I::AddTakeMarker { .. } | I::MoveTakeMarker { .. } | I::RemoveTakeMarker { .. } => "Take marker",
                I::SetFadeShape { .. } => "Fade shape",
                I::SetItemOffset { .. } => "Item offset",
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
                M::SetMarkerNumber { .. } | M::SetRegionNumber { .. } => "Number mark",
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
                R::SetSendRoute { .. } => "Reroute send",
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
                X::SetWidth { .. } => "Track width",
                X::SetPanMode { .. } | X::SetPanLaw { .. } | X::SetDualPan { .. } | X::SetDefaultPanning { .. } => "Pan mode",
                X::SetSoloSafe { .. } | X::SetSoloMode { .. } | X::SetExclusiveSolo { .. } => "Solo mode",
                X::SetParentOffset { .. } => "Parent channel",
                X::SetColor { .. } => "Track colour",
                X::SetIcon { .. } => "Track icon",
                X::SetMasterOutputs { .. } => "Master outputs",
            },
            ProjectAction::Grouped { grouped } => return ProjectAction::Mixer(grouped.clone()).undo(),
            ProjectAction::Group(action) => match action {
                G::CreateGroup { .. } | G::PutGroup { .. } => "Add group",
                G::DeleteGroup { .. } => "Remove group",
                G::RenameGroup { .. } => "Rename group",
                G::SetGroupEnabled { .. } | G::SetGanging { .. } => "Grouping",
                G::SetLinked { .. } | G::SetMemberRole { .. } | G::SetModifier { .. } => "Group settings",
                G::AddMember { .. } | G::RemoveMember { .. } => "Group members",
                G::AssignVca { .. } | G::UnassignVca { .. } => "VCA",
            },
            ProjectAction::Snapshot(action) => match action {
                S::TakeSnapshot { .. } | S::UpdateSnapshot { .. } | S::KeepSnapshot { .. } => "Take mix snapshot",
                S::RecallSnapshot { .. } => "Recall mix snapshot",
                S::CompareSnapshot { .. } => "Compare mix snapshot",
                S::RenameSnapshot { .. } | S::MoveSnapshot { .. } => "Mix snapshots",
                S::DeleteSnapshot { .. } => "Remove mix snapshot",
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
                F::SetParameter { .. } | F::RemoveParameter { .. } => "Effect parameter",
                F::SetEffectState { .. } => "Effect state",
            },
            ProjectAction::Lanes(action) => lanes::undo_name(&action.action),
            ProjectAction::Takes(TakesAction::ExplodeTakes { .. }) => "Explode takes to lanes",
            ProjectAction::Takes(TakesAction::ImplodeTakes { .. }) => "Implode lanes to takes",
            ProjectAction::Timebase(_) => "Timebase",
            ProjectAction::Fixture(action) => match action {
                FixtureAction::AddType { .. } => "Add fixture type",
                FixtureAction::ReplaceType { .. } | FixtureAction::AddAlias { .. } => "Edit fixture type",
                FixtureAction::RemoveType { .. } => "Remove fixture type",
            },
            ProjectAction::Patch(action) => match action {
                PatchAction::AddFixture { .. } | PatchAction::AddFixtures { .. } => "Add fixture",
                PatchAction::RemoveFixture { .. } => "Remove fixture",
                PatchAction::SetAddresses { .. } => "Patch fixture",
                PatchAction::SetType { .. }
                | PatchAction::RenumberFixture { .. }
                | PatchAction::SetName { .. }
                | PatchAction::SetLabel { .. }
                | PatchAction::SetGel { .. }
                | PatchAction::SetTags { .. } => "Edit fixture",
                PatchAction::SetPlacement { .. } => "Hang fixture",
                PatchAction::AddFixtureGroup { .. }
                | PatchAction::SetFixtureGroup { .. }
                | PatchAction::RenameFixtureGroup { .. }
                | PatchAction::RemoveFixtureGroup { .. }
                | PatchAction::MoveFixtureGroup { .. } => "Fixture group",
                PatchAction::SetFocusPoint { .. } | PatchAction::RemoveFocusPoint { .. } => "Focus point",
                PatchAction::SetVenue { .. } => "Venue",
            },
            ProjectAction::Show(action) => match action {
                ShowAction::RenameShow { .. } | ShowAction::SetProfile { .. } | ShowAction::SetShowVenue { .. } => "Show",
                ShowAction::AddList { .. } => "Add cue list",
                ShowAction::RemoveList { .. } => "Remove cue list",
                ShowAction::RenameList { .. } | ShowAction::SetListPlayback { .. } | ShowAction::SetTriggers { .. } => "Cue list",
                ShowAction::AddCue { .. } | ShowAction::CopyCue { .. } => "Add cue",
                ShowAction::DeleteCue { .. } => "Delete cue",
                ShowAction::MoveCue { .. } => "Move cue",
                ShowAction::RenumberCues { .. } | ShowAction::SetCueNumber { .. } => "Number cues",
                ShowAction::Record { .. } => "Record cue",
                ShowAction::ReplaceCues { .. } => "Replace cues",
                ShowAction::SetCueName { .. }
                | ShowAction::SetCueNote { .. }
                | ShowAction::SetCueAppearance { .. }
                | ShowAction::SetTiming { .. }
                | ShowAction::SetTrigger { .. }
                | ShowAction::SetPosition { .. }
                | ShowAction::SetMoveInBlack { .. }
                | ShowAction::SetTracking { .. }
                | ShowAction::SetRelease { .. }
                | ShowAction::SetCommands { .. }
                | ShowAction::SetValues { .. }
                | ShowAction::AddPart { .. }
                | ShowAction::ReplacePart { .. }
                | ShowAction::RemovePart { .. }
                | ShowAction::SetEffectParam { .. } => "Edit cue",
            },
            ProjectAction::Editing(action) => match action {
                EditingAction::AddEditGroup { .. } => "Add edit group",
                EditingAction::RemoveEditGroup { .. } => "Remove edit group",
                EditingAction::RenameEditGroup { .. }
                | EditingAction::SetGroupTracks { .. }
                | EditingAction::SetTrackLanes { .. }
                | EditingAction::LinkGroup { .. } => "Edit group",
                EditingAction::SetPreset { .. }
                | EditingAction::SetSettings { .. }
                | EditingAction::SetDetectSettings { .. }
                | EditingAction::SetNoteMap { .. }
                | EditingAction::SetPlan { .. } => "Edit settings",
                EditingAction::AddEvent { .. }
                | EditingAction::RemoveEditEvents { .. }
                | EditingAction::MoveEvent { .. }
                | EditingAction::MarkEvents { .. }
                | EditingAction::RenameEvents { .. }
                | EditingAction::ReplaceFound { .. }
                | EditingAction::SetPlaced { .. } => "Edit events",
                EditingAction::AddZone { .. }
                | EditingAction::EditZone { .. }
                | EditingAction::RemoveZone { .. }
                | EditingAction::ReplaceFoundZones { .. } => "Edit zones",
            },
            ProjectAction::Automation(action) => match action {
                A::AddEnvelope { .. } => "Add envelope",
                A::RemoveEnvelope { .. } => "Remove envelope",
                A::SetEnvelopeMode { .. } => "Automation mode",
                A::SetEnvelopeTarget { .. } => "Envelope target",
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
    Group(#[from] GroupError),
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Fx(#[from] FxError),
    #[error(transparent)]
    Automation(#[from] AutomationError),
    #[error(transparent)]
    Comping(#[from] comping::CompingError),
    #[error(transparent)]
    Recording(#[from] RecordingError),
    #[error(transparent)]
    Timebase(#[from] TimebaseError),
    #[error(transparent)]
    Editing(#[from] EditingError),
    #[error(transparent)]
    Fixture(#[from] FixtureError),
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error(transparent)]
    Show(#[from] ShowError),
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

/// A cue list from nothing: added, its playback and triggers set, its
/// cues put in whole (`replace_cues` takes any cue `add_cue` does, numbers
/// as they are).
pub fn list_building_actions(list: &CueList) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = alloc::vec![
        ShowAction::AddList {
            list: list.id,
            name: list.name.clone(),
        }
        .into()
    ];
    if list.wrap || !list.restart.is_first() {
        actions.push(
            ShowAction::SetListPlayback {
                list: list.id,
                wrap: list.wrap,
                restart: list.restart,
            }
            .into(),
        );
    }
    if !list.triggers.is_empty() {
        actions.push(
            ShowAction::SetTriggers {
                list: list.id,
                triggers: list.triggers.clone(),
            }
            .into(),
        );
    }
    if !list.cues.is_empty() {
        actions.push(
            ShowAction::ReplaceCues {
                list: list.id,
                cues: list.cues.clone(),
            }
            .into(),
        );
    }
    actions
}

#[cfg(test)]
mod tests;
