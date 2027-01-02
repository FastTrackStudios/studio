//! The project as a Loro document (1.18.0, the version today's Studio
//! pins, whose documents it will have to read), used directly, as
//! daw-lite's `timeline-doc` does: the layout every holder of the document
//! shares (`project-document` in memory, `session-history` on disk), so
//! their documents are one format.
//!
//! Every action goes the same way: the contract's [`ProjectState::apply`]
//! decides what the project is afterwards, and [`write`] stores the
//! difference between before and after. Nothing here names an action, so a
//! new action, or a new kind of item, needs no code in this crate.
//!
//! Laid out so merges come out right: tracks, items, markers, regions,
//! sends, effects and envelopes are maps by id, one field per fact (a
//! track's strip and parent send are fields of the track; an item kind's
//! own fields are under `data`), and the track order and each chain's
//! effect order are movable lists, so two people reordering at once never
//! duplicate one. A track's look is fields of the track too, and its MIDI
//! ports are inside the input and output they're beside; groups and
//! mix snapshots are maps by id (a snapshot's contents one value), the
//! snapshots' order a movable list;
//! the mixer's settings, the grouping switch and the snapshot head are
//! values of the song. The tempo map, a track's lanes and comps, an item's stretch
//! markers and a group's members are kept part by part ([`parts`]). An envelope's points are records of their own
//! (`envelope-points`, by `<envelope>/<point>`), one field per fact, so two
//! people on one envelope merge point by point (automation 14): concurrent
//! adds both stay, a delete beats a concurrent move, and two moves of one
//! point keep each one's latest field (time from one, value from the
//! other). A document from before kept an envelope's points inside its
//! record: they're read from there until its first write moves them. Lighting: each fixture
//! type (by name), each patched fixture (by number), each cue list and each
//! cue (`list/cue`) is a record of its own, the patch's groups and focus
//! points records by name, with movable lists for every order; the patch's
//! venue and the show's name, profile and venue are records of one.
//!
//! Undo is the document's, per copy: each person's copy undoes its own
//! steps and leaves everyone else's alone. One action, or one batch, is
//! one step. An action that is no step ([`Undo::Unstepped`]) is committed
//! under an origin the undo leaves out (`UNSTEPPED`): it takes such a
//! change as it does someone else's, so the steps either side stay right.
//!
//! Two people making something at once take one number for two things, and
//! a map keeps one of them: the copy whose thing is gone puts it back under
//! a fresh number when it takes the other's change in (`rescue`).

mod key;
mod parts;
mod past;
mod revert;
pub use past::DocumentStep;
mod remade;
mod rescue;
mod schema;
pub use schema::{Newer, SCHEMA};
mod together;

use std::collections::{BTreeMap, BTreeSet};

use automation::Envelope;
use effect_chains::old::{ChainSlots, Slot};
use group::{Group, Groups};
use item::{Fade, Item, ItemId, KindData, KindValue};
use loro::{
    ChangeMeta, ContainerTrait, EncodedBlobMode, ExportMode, ID, LoroDoc, LoroError, LoroMap, LoroMovableList, LoroResult, LoroValue,
    UndoManager, VersionVector,
};
use marker::{Marker, Marks, Region};
use midi_conventions::chart;
use mix_snapshot::{MixSnapshots, Snapshot, SnapshotId};
use mixer::{Look, MidiPort, Strip, TrackPorts};
use project::{HistoryAction, Parts, ProjectAction, ProjectError, ProjectRefusal, ProjectState, RevertAction, TrackEntry, Undo};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempo_map::TempoMap;
use track::{Track, TrackId};

/// Where the document keeps things, named once.
const TRACKS: &str = "tracks";
const ORDER: &str = "track-order";
const ITEMS: &str = "items";
const DATA: &str = "data";
/// A dense MIDI source at creation, never mutated. Subsequent changes
/// still have one CRDT register per note in DATA (null removes a note).
const INITIAL_MIDI: &str = "initial_midi";
const MIDI_SOURCES: &str = "midi_sources";
/// An item's takes as a document from before [`OWN_TAKE`] has them: one
/// value. Read as the ground what's under `OWN_TAKE` is laid on, and never
/// written.
const TAKES: &str = "takes";
/// A take's own fields, beside its item's. `take/<lane>` says which take is
/// there, by an id of its own (null: none; missing: the older document's,
/// [`OLDER`]), and `take/<lane>/<id>/<name>` is a fact of that take: a field
/// of its data, or its `.offset`, `.rating` or `.markers` (null: it has
/// none). One key a fact, so two people tuning, rating and marking one
/// item's takes all keep what they did; an id a take, so one made where
/// another was, or by two people at once, is never a mix of both.
const OWN_TAKE: &str = "take/";
const OLDER: &str = "0";
/// The take made of an item's own content, as it's first rated or marked:
/// the same whoever makes it.
const OWN_CONTENT: &str = "own";
const SONG: &str = "song";
const TEMPO: &str = "tempo";
const RECORDING: &str = "recording";
const RULER_LANES: &str = "ruler-lanes";
const TIMEBASE: &str = "timebase";
const MASTER: &str = "master";
const MARKERS: &str = "markers";
const REGIONS: &str = "regions";
const SENDS: &str = "sends";
const EFFECTS: &str = "effects";
const EFFECT_ORDER: &str = "effect-order";
const ENVELOPES: &str = "envelopes";
/// Each envelope's points, by `<envelope>/<point>`.
const ENVELOPE_POINTS: &str = "envelope-points";
/// What was edited of the points an envelope from before holds in its own
/// record, by `<envelope>/<point>` ([`envelopes_from_before`]).
const POINT_EDITS: &str = "envelope-point-edits";
const COMPINGS: &str = "compings";
const GROUPS: &str = "groups";
const SNAPSHOTS: &str = "mix-snapshots";
const SNAPSHOT_ORDER: &str = "mix-snapshot-order";
const MIXING: &str = "mixing";
const GANGING: &str = "ganging";
const SNAPSHOT_HEAD: &str = "mix-snapshot-head";
const SNAPSHOT_COMPARING: &str = "mix-snapshot-comparing";
/// What no snapshot changes, by strip.
const RECALL_SAFES: &str = "recall-safes";
const EDIT_GROUPS: &str = "edit-groups";
const EDIT_GROUP_ORDER: &str = "edit-group-order";
const EDIT_EVENTS: &str = "edit-events";
const EDIT_ZONES: &str = "edit-zones";
const EDIT_JUDGED: &str = "edit-judged";
const FIXTURE_TYPES: &str = "fixture-types";
const PATCH: &str = "patch";
const PATCHED: &str = "patched-fixtures";
const FIXTURE_GROUPS: &str = "fixture-groups";
const FIXTURE_GROUP_ORDER: &str = "fixture-group-order";
const FOCUS_POINTS: &str = "focus-points";
const FOCUS_POINT_ORDER: &str = "focus-point-order";
const SHOW: &str = "show";
const SHOW_LIBRARY: &str = "show-library";
const PATCH_BINDINGS: &str = "patch-bindings";
const CUE_LISTS: &str = "cue-lists";
const CUE_LIST_ORDER: &str = "cue-list-order";
const CUES: &str = "cues";
const CUE_ORDER: &str = "cue-order";
const TRACK_REGIONS: &str = "track-regions";
const TRACK_MARKERS: &str = "track-markers";
const POINTS: &str = "points-of-interest";
const VARIANT_GROUPS: &str = "mix-variant-groups";
const VARIANT_ORDER: &str = "mix-variant-order";
const VARIANTS_ACTIVE: &str = "mix-variants-active";
const COMP_HOLDS: &str = "comp-holds";
const KEY: &str = "key";
const CHART: &str = "chart";
/// The chart's text as Loro text: two people typing in it at once merge
/// character by character, and each undoes their own typing. Whether the
/// chart has text at all is the song value `chart-text-on`; a document
/// from before kept the text in `chart`'s value, read until its first write.
const CHART_TEXT: &str = "chart-text";
const CHART_TEXT_ON: &str = "chart-text-on";
/// The typed chart (`chart-document`): its header a song value, its
/// sections in order, and a record a section, bar and chord, one field a
/// fact: two people changing one chord's push and its marks both land.
const CHART_HEADER: &str = "chart-header";
const CHART_SECTION_ORDER: &str = "chart-section-order";
const CHART_SECTIONS: &str = "chart-sections";
const CHART_BARS: &str = "chart-bars";
const CHART_CHORDS: &str = "chart-chords";
/// What linked sections share: a record each, its bars a list of their own.
const CHART_CONTENTS: &str = "chart-contents";
const SAFETY: &str = "light-safety";
/// The lighting check's declared findings (`lighting_declared.*`), one value.
const DECLARED: &str = "lighting-declared";
/// Comments on the mix and their replies, a record each by its id.
const COMMENTS: &str = "comments";
/// The track template the song goes by (`song_tracks.*`), one value.
const SONG_TRACKS: &str = "song-tracks";
/// What scripts keep with the song, a record each by its track, section
/// and key.
const SCRIPT_STATE: &str = "script-state";
/// The grid clips are launched from, a record for each scene and each slot.
const CLIP_GRID: &str = "clip-grid";
/// The seek pre-roll (`seek_preroll.*`), one value.
const SEEK_PREROLL: &str = "seek-preroll";
/// What MIDI sends where playing starts in the middle (`midi_chase.*`), one
/// value.
const MIDI_CHASE: &str = "midi-chase";
/// The show's typed palettes and schemes (`palette.*`), one value.
const PALETTES: &str = "palettes";
/// The show's desk (`desk.*`) as one value: a document from before its
/// columns were records of their own (read, never written now).
const DESK: &str = "desk";
/// The desk's columns, a record each by id, and their order (#1149: a
/// whole desk rewritten for one entry made a placement's history the
/// size of the desk).
const DESK_COLUMNS: &str = "desk-columns";
const DESK_ORDER: &str = "desk-order";
/// The desk's saved looks, a record each by id, and their order; its
/// energy levels, one value.
const DESK_LOOKS: &str = "desk-looks";
const DESK_LOOK_ORDER: &str = "desk-look-order";
const DESK_ENERGIES: &str = "desk-energies";
/// The desk's live FX palettes (hit, build, fill), one value.
const DESK_LIVE_FX: &str = "desk-live-fx";
/// The desk's library effects' tags and its colour presets, a value each.
const DESK_EFFECT_TAGS: &str = "desk-effect-tags";
const DESK_COLOUR_PRESETS: &str = "desk-colour-presets";
/// The song's Ignition plan and intent cues, a value each (their JSON).
const DESK_PLAN: &str = "desk-plan";
const DESK_CUES: &str = "desk-cues";
/// The show's palettes, a record each by `kind/name`, and their order; the
/// schemes and the one in use stay the one `palettes` value.
const PALETTE_RECORDS: &str = "palette-records";
const PALETTE_ORDER: &str = "palette-order";
const LEVELERS: &str = "levelers";
/// What notes are called, a record an owner (`track-3`, `item-7`).
const NOTE_MAPS: &str = "note-maps";
const POOLS: &str = "automation-pools";
/// Each track's automation mode that isn't trim-read, by track id (`master`
/// for the master's).
const AUTOMATION_MODES: &str = "automation-modes";
const AUTOMATION_ITEMS: &str = "automation-items";
const LIVE_TRACKS: &str = "live-tracks";
const SIGNAL_CHAINS: &str = "signal-chains";
const SIGNAL_BLOCKS: &str = "signal-blocks";
const SIGNAL_BLOCK_ORDER: &str = "signal-block-order";

/// The origin of a commit that is no undo step. Local: never kept or sent.
const UNSTEPPED: &str = "unstepped";

/// How much done apart is a song of its own rather than the first steps of
/// two people in an empty one ([`LoroProject::holds_another`]): a track with
/// its strip is some twenty.
pub const A_SONG: usize = 1000;

/// One part of an edit's write, timed by name.
fn part<T>(part: &'static str, work: impl FnOnce() -> T) -> T {
    tracing::debug_span!("document.edit", part).in_scope(work)
}

fn validated(shown: &ProjectState, before: &ProjectState, actions: &[ProjectAction], mending: bool) -> Result<ProjectState, ProjectError> {
    let mut after = part("apply", || key::apply(shown, actions))?;
    let changed = if mending {
        mend_recordings(before, &mut after);
        before.changed_items(&after)
    } else {
        part("prints", || project::prints::mark_changes(before, &mut after))?
    };
    after.items.publish_changes(&before.items, changed);
    Ok(after)
}

/// A fully validated local edit. Only this crate can construct one.
pub struct PreparedBatch {
    version: VersionVector,
    actions: Vec<ProjectAction>,
    after: ProjectState,
}

impl PreparedBatch {
    /// Read-only input for speculative playback. Never a document publication.
    #[must_use]
    pub fn result(&self) -> &ProjectState {
        &self.after
    }
}

/// One copy of the project as a Loro document, with its own undo: what
/// `project-document` and `session-history` each hold behind a lock.
pub struct LoroProject {
    doc: LoroDoc,
    undo: UndoManager,
    past: past::Past,
    /// Whether steps are being gathered into one ([`begin_group`](Self::begin_group)).
    grouping: bool,
    /// Something in the group made a step: what's no step on its own joins
    /// it from then on.
    group_steps: bool,
    /// The last project read from the document, and the document's state
    /// then: read again only when the document has changed since. A
    /// window and the engine each read the project every frame, and
    /// reading 25,000 items out of the document took 0.4 s each time.
    seen: std::sync::Mutex<Option<(loro::Frontiers, ProjectState)>>,
    /// The project as it's shown where that isn't as read: a chart two people
    /// changed at once, laid from the text that holds both changes
    /// (`session_chart::together`). None: it's as read.
    laid: std::sync::Mutex<Option<(loro::Frontiers, Option<ProjectState>)>>,
    /// The items as last read from the document, and whether the document's
    /// items have changed since (told by a subscription): an edit to
    /// anything else (a solo) reads the project again without reading
    /// 25,000 items again, which was 0.45 s of every such edit.
    items: std::sync::Mutex<Option<Vec<Item>>>,
    items_changed: std::sync::Arc<std::sync::Mutex<ItemsChanged>>,
    _items_watch: loro::Subscription,
    /// The top-level parts changed since the project was last read.
    roots_changed: std::sync::Arc<std::sync::Mutex<ChangedRoots>>,
    _roots_watch: loro::Subscription,
    /// What this copy made, to put back when somebody else's takes its
    /// place ([`receive`](Self::receive)).
    made: std::sync::Arc<std::sync::Mutex<rescue::Made>>,
    _made_watch: loro::Subscription,
    /// Where the document was before it first put something of ours back,
    /// until that's handed on ([`take_put_back`](Self::take_put_back)).
    put_back_since: Option<VersionVector>,
    /// What the last undo or redo left as somebody else had made it.
    skipped: Option<project::Skipped>,
    /// What of this copy's was replaced, not told yet.
    told: Vec<project::Replaced>,
}

/// Which of the document's items changed since they were last read: those
/// keys (a clip moved is one item read again, not 25,000), or all of them
/// (nothing read yet, or a change that doesn't say which).
#[derive(Debug, Clone, PartialEq)]
enum ItemsChanged {
    All,
    Keys(BTreeSet<String>),
}

impl ItemsChanged {
    fn none() -> ItemsChanged {
        ItemsChanged::Keys(BTreeSet::new())
    }

    fn add(&mut self, key: Option<String>) {
        match (self, key) {
            (ItemsChanged::Keys(keys), Some(key)) => {
                keys.insert(key);
            }
            (changed, None) => *changed = ItemsChanged::All,
            (ItemsChanged::All, Some(_)) => {}
        }
    }
}

#[derive(Default)]
struct ChangedRoots {
    choices: BTreeSet<String>,
    parts: BTreeSet<String>,
    gains: BTreeSet<String>,
    names: BTreeSet<String>,
}

impl ChangedRoots {
    // All fields belong to one frontier. Apply to a private copy so a
    // refusal in any group leaves the previous complete read untouched.
    fn patch(&self, doc: &LoroDoc, was: &ProjectState, items: item::Items) -> Option<ProjectState> {
        if self.parts.iter().any(|root| !matches!(root.as_str(), MASTER | ITEMS))
            || self.parts.is_empty() && self.choices.is_empty() && self.gains.is_empty() && self.names.is_empty()
        {
            return None;
        }
        let mut project = was.clone();
        project.items = items;
        if !self.choices.is_empty() && !self.refresh_choices(doc, &mut project) {
            return None;
        }
        if (self.parts.contains(MASTER) || !self.gains.is_empty() || !self.names.is_empty()) && !self.refresh_strips(doc, &mut project) {
            return None;
        }
        #[cfg(any(test, debug_assertions))]
        {
            #[cfg(test)]
            let count = PART_READS.get();
            let reference = view(doc);
            #[cfg(test)]
            PART_READS.set(count);
            assert!(reference == project, "incremental project differs from the full read");
        }
        Some(project)
    }

    fn refresh_choices(&self, doc: &LoroDoc, project: &mut ProjectState) -> bool {
        let mut compings = project.compings.clone();
        let records = doc.get_map(COMPINGS);
        for key in &self.choices {
            let Some(owner) = owner(key) else { return false };
            let Some(value) = records.get(key) else { return false };
            let Some(comping) = read_record(&value.get_deep_value()) else {
                return false;
            };
            if owner_key(owner) != *key || !compings.replace_on_same_lanes(owner, comping) {
                return false;
            }
        }
        project.compings = compings;
        true
    }

    // A new track, a removal or any other field goes through read_parts.
    // Neither a name nor a fader can change routing or item validity.
    fn refresh_strips(&self, doc: &LoroDoc, project: &mut ProjectState) -> bool {
        let mut mixer = project.mixer.clone();
        if self.parts.contains(MASTER) {
            mixer.master = mixer::Mixer::from_parts(read_master(doc), [], &project.tracks).master;
        }
        let mut tracks = project.tracks.clone();
        for key in self.gains.union(&self.names) {
            let Ok(id) = key.parse::<u64>() else { return false };
            if id.to_string() != *key {
                return false;
            }
            let Some(value) = doc.get_map(TRACKS).get(key) else { return false };
            let Some(track) = read_record::<TrackRecord>(&value.get_deep_value()) else {
                return false;
            };
            if self.names.contains(key) {
                let action = track::TrackAction::RenameTrack {
                    id: TrackId(id),
                    name: track.name,
                };
                let Ok(next) = tracks.apply(&action) else { return false };
                tracks = next;
            }
            if self.gains.contains(key) {
                let action = mixer::MixerAction::SetVolume {
                    id: TrackId(id).into(),
                    gain: track.strip.gain,
                };
                let Ok(next) = mixer.apply(&tracks, &action) else { return false };
                mixer = next;
            }
        }
        project.tracks = tracks;
        project.mixer = mixer;
        true
    }
}

/// A subscription that notes each top-level part that changes.
fn watch_roots(doc: &LoroDoc, roots: std::sync::Arc<std::sync::Mutex<ChangedRoots>>) -> loro::Subscription {
    doc.subscribe_root(std::sync::Arc::new(move |event: loro::event::DiffEvent<'_>| {
        let mut roots = roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for diff in &event.events {
            let root = diff.path.first().map_or(diff.target, |(id, _)| id);
            match root {
                loro::ContainerID::Root { name, .. } => {
                    if name.as_str() == COMPINGS
                        && let [_, (_, loro::Index::Key(key))] = diff.path
                        && let loro::event::Diff::Map(delta) = &diff.diff
                        && !delta.updated.is_empty()
                        && delta.updated.keys().all(|field| matches!(&**field, "active" | "auditioned"))
                    {
                        roots.choices.insert(key.to_string());
                    } else if name.as_str() == TRACKS
                        && let [_, (_, loro::Index::Key(key))] = diff.path
                        && let loro::event::Diff::Map(delta) = &diff.diff
                        && !delta.updated.is_empty()
                        && delta.updated.keys().all(|field| matches!(&**field, "gain" | "name"))
                    {
                        if delta.updated.contains_key("gain") {
                            roots.gains.insert(key.to_string());
                        }
                        if delta.updated.contains_key("name") {
                            roots.names.insert(key.to_string());
                        }
                    } else {
                        roots.parts.insert(name.to_string());
                    }
                }
                // A container that isn't under a root: say the items did,
                // so the next read is a whole one.
                loro::ContainerID::Normal { .. } => {
                    roots.parts.insert(ITEMS.to_owned());
                    roots.parts.insert(COMPINGS.to_owned());
                }
            }
        }
    }))
}

/// A subscription that notes each item that changes: an event on the items
/// map says which keys it set; one inside an item says whose it is by its
/// path (the step after the items map).
fn watch_items(doc: &LoroDoc, changed: std::sync::Arc<std::sync::Mutex<ItemsChanged>>) -> loro::Subscription {
    let items = loro::ContainerTrait::id(&doc.get_map(ITEMS));
    doc.subscribe_root(std::sync::Arc::new(move |event: loro::event::DiffEvent<'_>| {
        let mut changed = changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for diff in &event.events {
            if *diff.target == items {
                match &diff.diff {
                    loro::event::Diff::Map(delta) => delta.updated.keys().for_each(|key| changed.add(Some(key.to_string()))),
                    _ => changed.add(None),
                }
            } else if let Some(at) = diff.path.iter().position(|(id, _)| *id == items) {
                let key = match diff.path.get(at + 1) {
                    Some((_, loro::Index::Key(key))) => Some(key.to_string()),
                    _ => None,
                };
                changed.add(key);
            }
        }
    }))
}

impl LoroProject {
    /// Limit future undo history growth on this local copy.
    pub fn limit_undo(&mut self, steps: usize) {
        self.past.limit(steps);
        self.undo.set_max_undo_steps(steps.max(1));
    }

    /// A new, empty copy. `peer` is different on every device and for every person.
    pub fn new(peer: u64) -> LoroProject {
        Self::observe(LoroDoc::new(), peer)
    }

    /// Restore a fresh copy before attaching edit observers. There is no
    /// previous view to invalidate or local edit to rescue on initial load.
    pub fn restore(peer: u64, changes: &[Vec<u8>]) -> Result<Self, LoroError> {
        let doc = LoroDoc::new();
        doc.import_batch(changes)?;
        Ok(Self::observe(doc, peer))
    }

    /// A local window starts at this read, with independent edits and
    /// undo. Forking shares the snapshot storage without replaying the log.
    /// Pending dependencies are not part of a fork: use normal sync then.
    pub fn for_window(&self, peer: u64) -> Option<Self> {
        if self.is_empty() || self.doc.export_pending_updates().ok()?.is_some() {
            return None;
        }
        let copy = Self::observe(self.doc.fork(), peer);
        (copy.doc.oplog_vv() == self.doc.oplog_vv() && copy.adopt(&self.at(), self.raw())).then_some(copy)
    }

    fn observe(doc: LoroDoc, peer: u64) -> Self {
        doc.set_peer_id(peer).expect("a peer id");
        doc.set_record_timestamp(true);
        let mut undo = UndoManager::new(&doc);
        undo.set_merge_interval(0); // one step is one undo
        undo.add_exclude_origin_prefix(UNSTEPPED);
        undo.add_exclude_origin_prefix("undo");
        let items_changed = std::sync::Arc::new(std::sync::Mutex::new(ItemsChanged::All));
        let _items_watch = watch_items(&doc, items_changed.clone());
        let roots_changed: std::sync::Arc<std::sync::Mutex<ChangedRoots>> = std::sync::Arc::default();
        let _roots_watch = watch_roots(&doc, roots_changed.clone());
        let made: std::sync::Arc<std::sync::Mutex<rescue::Made>> = std::sync::Arc::default();
        let _made_watch = rescue::watch_made(&doc, &mut undo, made.clone());
        LoroProject {
            doc,
            undo,
            past: past::Past::new(peer),
            skipped: None,
            told: Vec::new(),
            grouping: false,
            group_steps: false,
            seen: std::sync::Mutex::new(None),
            laid: std::sync::Mutex::new(None),
            items: std::sync::Mutex::new(None),
            items_changed,
            _items_watch,
            roots_changed,
            _roots_watch,
            made,
            _made_watch,
            put_back_since: None,
        }
    }

    /// The project as this copy has it, made valid by the contract's rules,
    /// and a chart two people changed at once laid from both changes.
    pub fn state(&self) -> ProjectState {
        let read = self.raw();
        self.shown(&self.doc.state_frontiers(), read)
    }

    /// `read`, read at `at`, as it's shown: laid again once for each `at`.
    fn shown(&self, at: &loro::Frontiers, read: ProjectState) -> ProjectState {
        let mut laid = self.laid.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if laid.as_ref().is_none_or(|(of, _)| of != at) {
            *laid = Some((at.clone(), settled(&read)));
        }
        laid.as_ref().and_then(|(_, laid)| laid.clone()).unwrap_or(read)
    }

    /// Placement and kind-specific data leave owner and lane references
    /// intact. A tempo correction still requires the validating read.
    fn same_references(was: &ProjectState, item: &Item) -> bool {
        let Some(old) = was.items.get(item.id) else { return false };
        let mut moved = old.clone();
        moved.data = item.data.clone();
        moved.position = item.position;
        moved.beats = item.beats;
        let place = item.placed(was.timebases.resolve(item.timebase, item.track));
        &moved == item && item.snap_offset <= item.length && place.retime(&was.tempo) == place
    }

    /// The project as it's read from the document, a chart two people changed
    /// at once only [said](chart::MERGED) to be: what [`adopt`](Self::adopt) takes.
    pub fn raw(&self) -> ProjectState {
        let now = self.doc.state_frontiers();
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, project)) = seen.as_ref()
            && *at == now
        {
            return project.clone();
        }
        let roots = std::mem::take(&mut *self.roots_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        // Only some items changed (or none), and nothing they're made valid
        // against: the last read's items, those that changed read again,
        // the rest of the project read and made valid around them.
        if let Some((_, was)) = seen.as_ref()
            && !roots.parts.contains(COMPINGS)
            && !roots.parts.contains(SONG)
        {
            let keys = std::mem::replace(
                &mut *self.items_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                ItemsChanged::none(),
            );
            if let ItemsChanged::Keys(keys) = keys {
                let _span = tracing::info_span!("project.read.partly", items = keys.len(), parts = roots.parts.len()).entered();
                let mut changed = Vec::with_capacity(keys.len());
                let mut independent = !roots.parts.contains(ITEMS) || !keys.is_empty();
                let mut items = was.items.clone();
                let map = self.doc.get_map(ITEMS);
                for key in &keys {
                    let Ok(id) = key.parse::<u64>() else {
                        independent = false;
                        continue;
                    };
                    let read = map.get(key).and_then(|value| item_of(&self.doc, key, &value.get_deep_value()));
                    // As `Items::from_items` keeps an item: valid, its takes by lane.
                    let read = read.and_then(|item| item::Items::from_items([item]).all().first().cloned());
                    independent = independent
                        && read
                            .as_ref()
                            .is_some_and(|item| item.id == ItemId(id) && Self::same_references(was, item));
                    changed.push(ItemId(id));
                    items.restore(ItemId(id), read);
                }
                // The raw items kept for a whole read are now behind: read again then.
                *self.items.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                if independent && let Some(mut project) = roots.patch(&self.doc, was, items.clone()) {
                    project.items.publish_changes(&was.items, changed);
                    *seen = Some((now, project.clone()));
                    return project;
                }
                tracing::debug!(target: "project::changes", full_parts = 1, "validate changed owners");
                let project = ProjectState::from_parts_with_items(read_parts(&self.doc, Vec::new()), items);
                *seen = Some((now, project.clone()));
                return project;
            }
            *self.items_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ItemsChanged::All;
        }
        tracing::debug!(target: "project::changes", full_project = 1, "rebuild project");
        let mut project = view_with(&self.doc, self.items_now());
        // Items the same as last read keep being the same list (shared):
        // whoever compares this project with the last (every view does)
        // compares one pointer, not 25,000 items, after a change elsewhere.
        if let Some((_, was)) = seen.as_ref()
            && !was.items.shares(&project.items)
            && was.items == project.items
        {
            project.items = was.items.clone();
        }
        *seen = Some((now, project.clone()));
        project
    }

    /// Whether the copy has nothing in it yet (no change made or taken in).
    pub fn is_empty(&self) -> bool {
        self.doc.oplog_vv().is_empty()
    }

    /// How many changes the copy holds (a session opened is thousands; a
    /// copy that has only taken in a few is cheap to send whole).
    pub fn changes(&self) -> usize {
        self.doc.len_changes()
    }

    /// The project as last read, if it has been, whatever has changed since:
    /// never a read.
    pub fn last_read(&self) -> Option<ProjectState> {
        let seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        seen.map(|(at, read)| self.shown(&at, read))
    }

    /// Whether the last read is the project as it is now: [`state`](Self::state)
    /// then reads nothing.
    pub fn is_read(&self) -> bool {
        let now = self.doc.state_frontiers();
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|(at, _)| *at == now)
    }

    /// Which state of the document this copy is at, encoded: two copies at
    /// the same one read the same project.
    pub fn at(&self) -> Vec<u8> {
        self.doc.state_frontiers().encode()
    }

    /// `project`, [read](Self::raw) by another copy at `at` (its [`at`](Self::at)), taken as
    /// this copy's read when this copy is at the same state: a read made on
    /// another thread saves this one making it. Whether it was taken.
    pub fn adopt(&self, at: &[u8], project: ProjectState) -> bool {
        let now = self.doc.state_frontiers();
        if loro::Frontiers::decode(at).ok().as_ref() != Some(&now) {
            return false;
        }
        self.start_from_read();
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *seen = Some((now, project));
        true
    }

    fn start_from_read(&self) {
        // What changed up to here is in the read taken: the next read starts
        // from it (its items; the raw items kept for a whole read are behind).
        *self.roots_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ChangedRoots::default();
        *self.items_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ItemsChanged::none();
        *self.items.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// A fork with a borrowed read has not necessarily decoded its item map.
    /// Give the reader a handle to the same map, so the first move doesn't
    /// have to decode every key. No item values or history are requested.
    pub fn prepare_items(&self) -> impl FnOnce() -> usize + Send + 'static {
        // Reading the length can use Loro's cached snapshot value. The
        // first write also checks whether the record is still attached,
        // which needs the reverse child index of the parent map.
        let first = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .and_then(|(_, song)| song.items.all().first().map(|item| item.id));
        let doc = self.doc.clone();
        move || {
            let items = doc.get_map(ITEMS);
            if let Some(id) = first
                && let Some(record) = items
                    .get(&id.0.to_string())
                    .and_then(|value| value.into_container().ok()?.into_map().ok())
            {
                let _ = loro::ContainerTrait::is_deleted(&record);
            }
            items.len()
        }
    }

    /// The document's items: as last read, with those changed since read
    /// again (all of them the first time, or after a change that didn't
    /// say whose).
    fn items_now(&self) -> Vec<Item> {
        let mut kept = self.items.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = std::mem::replace(
            &mut *self.items_changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            ItemsChanged::none(),
        );
        match (kept.as_mut(), changed) {
            (Some(items), ItemsChanged::Keys(keys)) => {
                if !keys.is_empty() {
                    let map = self.doc.get_map(ITEMS);
                    let ids: BTreeSet<u64> = keys.iter().filter_map(|key| key.parse().ok()).collect();
                    items.retain(|item| !ids.contains(&item.id.0));
                    items.extend(
                        keys.iter()
                            .filter_map(|key| item_of(&self.doc, key, &map.get(key)?.get_deep_value())),
                    );
                }
                items.clone()
            }
            _ => {
                let items = read_items(&self.doc);
                *kept = Some(items.clone());
                items
            }
        }
    }

    /// Run actions as one step. Returns the bytes of the change, to send
    /// to every other copy or to keep. Undo and redo are steps of their
    /// own; in a batch with other actions they're refused as nothing to undo.
    /// Actions that are all [`Undo::Unstepped`] make no step and keep redo.
    pub fn execute_all(&mut self, actions: &[ProjectAction]) -> Result<Vec<u8>, ProjectError> {
        self.execute_showing(actions, None, |_, _| {})
    }

    /// Run actions as [`execute_all`](Self::execute_all) does, but as no
    /// step: a change nobody asked for (where the song's media is, now it
    /// has moved), which an undo mustn't take back in place of what they did.
    pub fn mend(&mut self, actions: &[ProjectAction]) -> Result<Vec<u8>, ProjectError> {
        self.executed(actions, true, None, |_, _| {})
    }

    /// Read one version for a prediction. Run the returned computation
    /// outside the document lock. Invalid predictions have no side effects.
    pub fn prepare_batch(&self, actions: Vec<ProjectAction>) -> impl FnOnce() -> Option<PreparedBatch> + use<> {
        let version = self.doc.oplog_vv();
        let shown = self.state();
        let before = self.raw();
        move || {
            let after = validated(&shown, &before, &actions, false).ok()?;
            Some(PreparedBatch { version, actions, after })
        }
    }

    /// Show a validated, independent step before encoding the change.
    /// The callback runs under the writer lock and must never wait on it.
    pub fn execute_showing(
        &mut self,
        actions: &[ProjectAction],
        prepared: Option<PreparedBatch>,
        show: impl FnOnce(&ProjectState, &ProjectState),
    ) -> Result<Vec<u8>, ProjectError> {
        self.executed(actions, false, prepared, show)
    }

    fn executed(
        &mut self,
        actions: &[ProjectAction],
        mending: bool,
        prepared: Option<PreparedBatch>,
        show: impl FnOnce(&ProjectState, &ProjectState),
    ) -> Result<Vec<u8>, ProjectError> {
        if let Some(newer) = self.newer() {
            return Err(ProjectRefusal::SchemaTooNew { needs: newer.needs }.into());
        }
        let version = self.doc.oplog_vv();
        match actions {
            [ProjectAction::History(history)] => {
                if *history == HistoryAction::Undo {
                    self.check_track_removal()?;
                }
                if self.step_past_others(*history)? {
                    return Ok(changes_since(&self.doc, &version));
                }
                let done = self.personal_step(*history);
                // A step Loro couldn't take back isn't silence: it's said,
                // and nothing has changed.
                let done = done.unwrap_or_else(|error| {
                    tracing::error!(%error, ?history, "a step couldn't be taken back or done again");
                    false
                });
                if !done {
                    return Err(nothing_to(*history));
                }
            }
            _ => {
                self.skipped = None;
                if let Some(ProjectAction::History(history)) = actions.iter().find(|action| matches!(action, ProjectAction::History(_))) {
                    return Err(nothing_to(*history));
                }
                let reverted = match actions {
                    [ProjectAction::Revert(RevertAction::RevertStep { step, keep_later })] => Some(self.reverted(*step, *keep_later)?),
                    _ if actions.iter().any(|action| matches!(action, ProjectAction::Revert(_))) => {
                        return Err(ProjectRefusal::RevertAlone.into());
                    }
                    _ => None,
                };
                // From what's shown, over what's there: a chart laid again is written with it.
                let shown = part("state", || self.state());
                let before = part("raw", || self.raw());
                let mut after = match (&reverted, prepared) {
                    (Some(reverted), _) => reverted.after.clone(),
                    (None, Some(ready)) if ready.version == version && ready.actions == actions => ready.after,
                    (None, _) => part("validated", || validated(&shown, &before, actions, mending))?,
                };
                let passes = number_passes(&self.doc, actions, &mut after);
                self.start_from_read();
                let changed = after.items.changed_since(&before.items);
                if !mending && !self.grouping && actions.iter().any(|action| action.undo() != Undo::Unstepped) {
                    part("show", || show(&shown, &after));
                }
                part("write", || write_changed(&self.doc, &before, &after, &changed)).expect("an edit to our own document");
                schema::stamp(&self.doc).expect("a number in our own document");
                if let Some(reverted) = &reverted {
                    revert::same_passes(&self.doc, &reverted.passes).expect("a span in our own document");
                }
                for (key, pass) in passes {
                    self.doc
                        .get_map(PASSES)
                        .insert(&key, json(&pass))
                        .expect("a span in our own document");
                }
                drop(changed);
                let steps = !mending && actions.iter().any(|action| action.undo() != Undo::Unstepped);
                if self.grouping && steps && !self.group_steps {
                    // A group begun already: this joins it.
                    let _ = self.undo.group_start();
                    self.group_steps = true;
                }
                // Inside a group's step it joins it: left out, it would cut
                // the group in two.
                if !steps && !self.group_steps {
                    self.doc.set_next_commit_origin(UNSTEPPED);
                } else {
                    part("mark", || {
                        self.past.mark(
                            &self.doc,
                            &version,
                            self.grouping,
                            (&before, &after, actions),
                            reverted.as_ref().map(|reverted| reverted.title.as_str()),
                        );
                    });
                }
                part("commit", || self.doc.commit());
                // What the rules made of it is what the document now reads
                // as: kept, so the next read isn't the whole project again.
                *self.laid.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((self.doc.state_frontiers(), None));
                *self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((self.doc.state_frontiers(), after));
            }
        }
        Ok(part("encode", || changes_since(&self.doc, &version)))
    }

    /// Take in changes from other copies (or from where they were kept),
    /// as one batch. Bytes that aren't changes (corrupt, or not ours) are
    /// refused, and nothing of them is taken. For a history taken in whole:
    /// nothing is put back, as [`receive`](Self::receive) does.
    pub fn import_all(&mut self, changes: &[Vec<u8>]) -> Result<(), LoroError> {
        let taken = self.doc.import_batch(changes).map(drop);
        self.made
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .forget_replaced();
        taken
    }

    /// What this copy has seen, encoded.
    pub fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }

    /// Whether this copy has all that a copy at `their_version` has; bytes
    /// that aren't a version, it hasn't.
    pub fn includes(&self, their_version: &[u8]) -> bool {
        VersionVector::decode(their_version).is_ok_and(|theirs| self.doc.oplog_vv().includes_vv(&theirs))
    }

    /// Whether a copy at version `this` has all that one at `other` has;
    /// bytes that aren't a version, it hasn't.
    pub fn covers(this: &[u8], other: &[u8]) -> bool {
        let read = |version| VersionVector::decode(version).ok();
        read(this).zip(read(other)).is_some_and(|(this, other)| this.includes_vv(&other))
    }

    /// The same for what `author` did alone.
    pub fn includes_of(&self, author: u64, their_version: &[u8]) -> bool {
        VersionVector::decode(their_version).is_ok_and(|theirs| {
            let has = self.doc.oplog_vv().get(&author).copied().unwrap_or(0);
            theirs.get(&author).is_none_or(|end| *end <= has)
        })
    }

    /// Whether all `change` adds to this copy is by authors `theirs` knows;
    /// not so for bytes that aren't a change, or that hold a whole copy.
    pub fn adds_only_by(&self, change: &[u8], theirs: impl Fn(u64) -> bool) -> bool {
        let Ok(meta) = LoroDoc::decode_import_blob_meta(change, true) else {
            return false;
        };
        let here = self.doc.oplog_vv();
        meta.mode == EncodedBlobMode::Updates
            && meta
                .partial_end_vv
                .iter()
                .all(|(peer, end)| theirs(*peer) || here.get(peer).is_some_and(|known| known >= end))
    }

    /// Who does what's done in this copy.
    pub fn author(&self) -> u64 {
        self.doc.peer_id()
    }

    /// Who has done what here, for others' changes to be held to. Taken with
    /// this copy held; the looking, which a large change makes long, isn't.
    pub fn begun(&self) -> Begun {
        Begun {
            has: self.doc.oplog_vv(),
            let_in: BTreeSet::new(),
        }
    }

    /// Whether another song was mixed into this one: two beginnings, each
    /// with much done that knows nothing of the other. Two people who began
    /// an empty song together have a step or two apart, not a song.
    pub fn holds_another(&self) -> bool {
        let authors: Vec<u64> = self.doc.oplog_vv().keys().copied().collect();
        let beginnings: Vec<ID> = authors
            .iter()
            .filter_map(|author| begins(&self.doc, *author).map(|_| ID::new(*author, 0)))
            .collect();
        if beginnings.len() < 2 {
            return false;
        }
        let mut changes: Vec<ChangeMeta> = Vec::new();
        let heads: Vec<ID> = self.doc.oplog_frontiers().iter().collect();
        let walked = self.doc.travel_change_ancestors(&heads, &mut |change| {
            changes.push(change);
            std::ops::ControlFlow::Continue(())
        });
        if walked.is_err() {
            return false;
        }
        changes.sort_by_key(|change| (change.lamport, change.id.peer));
        // What each change knows of, by the beginnings it goes back to.
        let mut known: BTreeMap<(u64, i32), BTreeSet<usize>> = BTreeMap::new();
        let mut apart = vec![0usize; beginnings.len()];
        for change in &changes {
            let mut from: BTreeSet<usize> = beginnings.iter().position(|begins| *begins == change.id).into_iter().collect();
            let before = (change.id.counter > 0).then(|| ID::new(change.id.peer, change.id.counter - 1));
            for id in change.deps.iter().chain(before) {
                if let Some(theirs) = known.range((id.peer, i32::MIN)..=(id.peer, id.counter)).next_back() {
                    from.extend(theirs.1);
                }
            }
            if let [only] = from.iter().copied().collect::<Vec<_>>()[..] {
                apart[only] += change.len;
            }
            known.insert((change.id.peer, change.id.counter), from);
        }
        apart.iter().filter(|done| **done >= A_SONG).count() >= 2
    }

    /// Whether this copy has just what a copy at `version` has. Asked of
    /// the version read and not its bytes, which are in no order.
    pub fn is_at(&self, version: &[u8]) -> bool {
        VersionVector::decode(version).is_ok_and(|at| self.doc.oplog_vv() == at)
    }

    /// The version this copy and one at `their_version` were last one at:
    /// all that both have. None when they began apart.
    #[must_use]
    pub fn met(&self, their_version: &[u8]) -> Option<Vec<u8>> {
        let theirs = VersionVector::decode(their_version).ok()?;
        let mut both = VersionVector::default();
        for (author, end) in self.doc.oplog_vv().iter() {
            if let Some(there) = theirs.get(author) {
                both.set_end(ID::new(*author, *end.min(there)));
            }
        }
        (!both.is_empty()).then(|| both.encode())
    }

    /// Who began it, of a document only one has written in: the lowest of
    /// several.
    #[must_use]
    pub fn first_author(&self) -> Option<u64> {
        self.doc.oplog_vv().keys().copied().min()
    }

    /// All that was ever done here, as text that is the same wherever the
    /// same was done. The bytes of a change aren't: a map in it is written in
    /// whatever order it happened to be held.
    pub fn history(&self) -> String {
        let all = self
            .doc
            .export_json_updates(&VersionVector::default(), &self.doc.oplog_vv())
            .expect("our own history");
        let mut text = String::new();
        by_name(&serde_json::to_value(&all).expect("our own history serializes"), &mut text);
        text
    }

    /// What this copy has that a copy at `their_version` lacks.
    pub fn missing_from(&self, their_version: &[u8]) -> Vec<u8> {
        let theirs = VersionVector::decode(their_version).unwrap_or_default();
        changes_since(&self.doc, &theirs)
    }

    /// What this copy has that a copy at `their_version` lacks, or `None`
    /// when they have all of it: the `sync` contract's answer to "here is
    /// what I have". Empty bytes are a copy with nothing. `Err` for bytes
    /// that aren't a version, which are never read as "nothing".
    pub fn updates_since(&self, their_version: &[u8]) -> Result<Option<Vec<u8>>, NotAVersion> {
        let theirs = if their_version.is_empty() {
            VersionVector::default()
        } else {
            VersionVector::decode(their_version).map_err(|_| NotAVersion)?
        };
        if theirs.includes_vv(&self.doc.oplog_vv()) {
            return Ok(None);
        }
        // A shallow copy (opened from a shallow snapshot) keeps no history
        // before where it was folded: a copy that hasn't reached that point
        // can't be sent the steps after it, which build on steps this copy
        // no longer has (Loro's export carries none of the song then, and
        // the import takes it without error). It gets the copy as it is,
        // folded the same way, as old Studio sent a newcomer its shallow
        // snapshot.
        if self.folded_past(&theirs) {
            return Ok(Some(self.shallow_snapshot()));
        }
        Ok(Some(changes_since(&self.doc, &theirs)))
    }

    /// Whether this copy is shallow and folded at a point a copy at
    /// `theirs` hasn't reached: what it lacks can't be sent as changes
    /// (they'd carry none of the song), only as the copy itself.
    fn folded_past(&self, theirs: &VersionVector) -> bool {
        self.doc.is_shallow() && !self.doc.shallow_since_frontiers().iter().all(|id| theirs.includes_id(id))
    }

    /// [`folded_past`](Self::folded_past) for a copy at `their_version` (a
    /// [`version`](Self::version)): it's sent [`shallow_snapshot`](Self::shallow_snapshot),
    /// taken in by a copy with nothing, not [`missing_from`](Self::missing_from).
    pub fn is_folded_past(&self, their_version: &[u8]) -> bool {
        self.folded_past(&VersionVector::decode(their_version).unwrap_or_default())
    }

    /// Take in changes from other copies one by one: every one that is a
    /// change is taken in (once, however often it comes), and the index of
    /// the first that isn't is returned. Loro refuses bytes that aren't
    /// changes before taking anything of them.
    ///
    /// Something made here that somebody else's, made at the same time,
    /// took the place of is put back under a number of its own, as a step
    /// of this copy's which nobody has yet: [`take_put_back`](Self::take_put_back).
    pub fn receive(&mut self, changes: &[Vec<u8>]) -> Result<(), RefusedChange> {
        let _span = tracing::info_span!(
            "project.receive",
            changes = changes.len(),
            bytes = changes.iter().map(Vec::len).sum::<usize>()
        )
        .entered();
        // A local import already supplied the cached project. Start there
        // for the first edit from a window, but keep any unread arrivals.
        if self.is_read() {
            self.start_from_read();
        }
        let before = self.before_taking_in();
        let mut refused = None;
        for (index, change) in changes.iter().enumerate() {
            // What this copy has all of already (a whole session sent again
            // to a copy that has it): told by its header, never decoded (a
            // session's was 0.4 s to take in again for nothing).
            if self.doc.import(change).is_err() && refused.is_none() {
                refused = Some(RefusedChange { index });
            }
        }
        // One this build can't edit is left to the others.
        if let Some(before) = before.filter(|_| self.newer().is_none()) {
            let taken_in = self.doc.oplog_vv();
            self.settle_together(&before);
            self.put_back_lost(&before);
            if self.doc.oplog_vv() != taken_in {
                self.put_back_since.get_or_insert(taken_in);
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// What [`receive`](Self::receive) put back of ours since this was last
    /// asked, for the others.
    pub fn take_put_back(&mut self) -> Option<Vec<u8>> {
        self.put_back_since.take().map(|since| changes_since(&self.doc, &since))
    }

    /// A fast snapshot can replace replay of a complete prefix only.
    /// Loro stores out-of-order changes separately from snapshot data.
    pub fn replay_snapshot(&self) -> Option<Vec<u8>> {
        if self.doc.export_pending_updates().ok()?.is_some() {
            return None;
        }
        self.doc.export(ExportMode::Snapshot).ok()
    }

    /// The whole document, history and all, as one value to keep: what a
    /// new copy imports to be this one.
    pub fn snapshot(&self) -> Vec<u8> {
        self.doc.export(ExportMode::Snapshot).expect("an export of our own document")
    }

    /// The document as it is now with none of its history before now: what
    /// a store keeps once it has let go of the steps that led here. A copy
    /// that imports it can't go back past it, nor take in a change made
    /// before it.
    pub fn shallow_snapshot(&self) -> Vec<u8> {
        self.doc
            .export(ExportMode::shallow_snapshot(&self.doc.oplog_frontiers()))
            .expect("an export of our own document")
    }

    /// The project as this copy had it at `version` (a [`version`](Self::version)
    /// taken then), or none when it can't go back there (a version it never
    /// had, or one before what a shallow snapshot kept).
    pub fn state_at(&self, version: &[u8]) -> Option<ProjectState> {
        let vv = VersionVector::decode(version).ok()?;
        if !self.doc.oplog_vv().includes_vv(&vv) {
            return None;
        }
        let at = self.doc.vv_to_frontiers(&vv);
        let fork = self.doc.fork_at(&at).ok()?;
        let project = view(&fork);
        Some(settled(&project).unwrap_or(project))
    }

    /// Recover a previously validated edit on a disposable fork. Importing
    /// rendered session text can reassign item positions and identities.
    /// Return the update only if reading it back gives the exact state.
    pub fn recovered(&self, peer: u64, target: &ProjectState) -> Option<(Self, Vec<u8>)> {
        let next = self.for_window(peer)?;
        let before = self.version();
        write(&next.doc, &next.raw(), target).ok()?;
        next.doc.commit();
        if next.state() != *target {
            return None;
        }
        let update = next.missing_from(&before);
        Some((next, update))
    }

    /// How many steps there are to undo.
    pub fn undo_count(&self) -> usize {
        self.undo.undo_count()
    }

    /// How many steps there are to do again.
    pub fn redo_count(&self) -> usize {
        self.undo.redo_count()
    }

    /// The action that ends the compare of mix snapshots in progress here,
    /// when there's one.
    pub fn ending_compare(&self) -> Option<ProjectAction> {
        let (id, _) = self.raw().snapshots.comparing?;
        Some(ProjectAction::Snapshot(mix_snapshot::SnapshotAction::CompareSnapshot { id }))
    }

    /// From now until [`end_group`](Self::end_group), this copy's steps undo
    /// and redo as one (a named step). One with nothing of a step in it is
    /// none.
    pub fn begin_group(&mut self) {
        // Already gathering: the steps keep joining the one group.
        self.grouping = true;
    }

    /// The steps since [`begin_group`](Self::begin_group) are one undo now.
    pub fn end_group(&mut self) {
        if self.group_steps {
            self.undo.group_end();
        }
        self.past.end();
        self.grouping = false;
        self.group_steps = false;
    }
}

/// Bytes given as a version that aren't one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAVersion;

/// The first of the changes given that isn't a change of this document,
/// by its place among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedChange {
    pub index: usize,
}

/// What undo or redo says when there's nothing to do.
fn nothing_to(history: HistoryAction) -> ProjectError {
    ProjectError::Project(match history {
        HistoryAction::Undo => ProjectRefusal::NothingToUndo,
        HistoryAction::Redo => ProjectRefusal::NothingToRedo,
    })
}

/// `project` with a chart laid again, when the document says two people changed
/// it at once. Only a MIDI item is a chart: the rest aren't looked into.
fn settled(project: &ProjectState) -> Option<ProjectState> {
    let merged = |item: &Item| item.kind == "midi" && item.data.contains_key(chart::MERGED);
    project
        .items
        .all()
        .iter()
        .any(merged)
        .then(|| session_chart::together::settled(project))?
}

/// `value` as JSON, each object's fields by name.
fn by_name(value: &serde_json::Value, text: &mut String) {
    match value {
        serde_json::Value::Array(values) => {
            text.push('[');
            for value in values {
                by_name(value, text);
                text.push(',');
            }
            text.push(']');
        }
        serde_json::Value::Object(fields) => {
            text.push('{');
            for (name, value) in fields.iter().collect::<BTreeMap<_, _>>() {
                text.push_str(&format!("{name:?}:"));
                by_name(value, text);
                text.push(',');
            }
            text.push('}');
        }
        plain => text.push_str(&plain.to_string()),
    }
}

/// What `base` is with both what `ours` and what `theirs` changed of it, as
/// two copies of one document would come together: each field its own, so
/// only the same field changed in both is one or the other; two things made
/// with one number are both there ([`rescue`]).
#[must_use]
pub fn merged(base: &ProjectState, ours: &ProjectState, theirs: &ProjectState) -> ProjectState {
    come_together(base, ours, theirs, false)
}

/// [`merged`], where `theirs` stands wherever only one of the two can: the
/// same field changed in both, and a number both gave to something new. So
/// what `theirs` made is found under its own number afterwards, and what
/// `ours` made there has another.
#[must_use]
pub fn merged_with_theirs_first(base: &ProjectState, ours: &ProjectState, theirs: &ProjectState) -> ProjectState {
    come_together(base, ours, theirs, true)
}

fn come_together(base: &ProjectState, ours: &ProjectState, theirs: &ProjectState, theirs_stands: bool) -> ProjectState {
    const OWN: &str = "a document of our own";
    let mut copy = LoroProject::new(1);
    write(&copy.doc, &ProjectState::default(), base).expect(OWN);
    copy.doc.commit();
    let mut other = LoroProject::new(2);
    other.import_all(&[copy.snapshot()]).expect(OWN);
    write(&copy.doc, base, ours).expect(OWN);
    copy.doc.commit();
    if theirs_stands {
        // The later of two changes is the one with more before it: as much
        // as all of `ours`, in a text no song reads.
        let much: i32 = copy.doc.oplog_vv().values().sum();
        let room = " ".repeat(usize::try_from(much).unwrap_or_default());
        other.doc.get_text("before theirs").insert(0, &room).expect(OWN);
    }
    write(&other.doc, base, theirs).expect(OWN);
    other.doc.commit();
    // Each puts back what it lost, which the other then has to hear: two
    // at once keep one of the two each round, so it ends. (A version's bytes
    // are in no order of their own: compared as what they say.)
    while copy.doc.oplog_vv() != other.doc.oplog_vv() {
        other.receive(&[copy.missing_from(&other.version())]).expect(OWN);
        copy.receive(&[other.missing_from(&copy.version())]).expect(OWN);
    }
    copy.state()
}

/// What a document held at one moment, by who did it
/// ([`LoroProject::begun`]); nothing by default.
#[derive(Debug, Clone, Default)]
pub struct Begun {
    has: VersionVector,
    /// Authors whose beginnings are the document's though they aren't in it.
    let_in: BTreeSet<u64>,
}

/// What a change has that rests on nothing the document has: something done
/// in an empty copy, or a whole other song, which taking it in would mix with
/// this one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beginning {
    /// Who began something.
    pub authors: Vec<u64>,
    /// How many steps were made from there on.
    pub much: usize,
}

impl Begun {
    /// The same, with what `authors` begin taken for the document's.
    #[must_use]
    pub fn letting_in(mut self, authors: &BTreeSet<u64>) -> Begun {
        self.let_in.extend(authors);
        self
    }

    /// Whether there's nothing in it.
    pub fn is_empty(&self) -> bool {
        self.has.is_empty()
    }

    /// The authors who did more in `change` than it has of them; nobody for
    /// bytes that aren't a change.
    pub fn lacks(&self, change: &[u8]) -> Vec<u64> {
        let Ok(meta) = LoroDoc::decode_import_blob_meta(change, true) else {
            return Vec::new();
        };
        let has = |author| self.has.get(author).copied().unwrap_or(0);
        let ends = meta.partial_end_vv.iter();
        ends.filter(|(author, end)| has(author) < **end)
            .map(|(author, _)| *author)
            .collect()
    }

    /// What `change` begins, by authors the document has nothing of; nothing
    /// for bytes that aren't a change.
    pub fn begins(&self, change: &[u8]) -> Beginning {
        let Ok(meta) = LoroDoc::decode_import_blob_meta(change, true) else {
            return Beginning::default();
        };
        let new: Vec<u64> = meta
            .partial_end_vv
            .keys()
            .copied()
            .filter(|author| {
                self.has.get(author).is_none()
                    && !self.let_in.contains(author)
                    && meta.partial_start_vv.get(author).is_none_or(|from| *from == 0)
            })
            .collect();
        if new.is_empty() {
            return Beginning::default();
        }
        // What rests on nothing goes in an empty copy; the rest waits there.
        // Detached: only who did what is read, no song is made of it.
        let apart = LoroDoc::new();
        apart.detach();
        if apart.import(change).is_err() {
            return Beginning::default();
        }
        // A song without its first steps, for one that has nothing.
        if self.is_empty() && apart.is_shallow() {
            return Beginning {
                authors: new,
                much: usize::MAX,
            };
        }
        let authors: Vec<u64> = new.into_iter().filter(|author| begins(&apart, *author).is_some()).collect();
        if authors.is_empty() {
            return Beginning::default();
        }
        // Theirs and everybody's who went on from there: a song is begun
        // with a few steps, and most of it done by others.
        let done = apart.oplog_vv();
        let much = done
            .iter()
            .map(|(author, steps)| usize::try_from(steps - self.has.get(author).copied().unwrap_or(0)).unwrap_or(0))
            .sum();
        Beginning { authors, much }
    }
}

/// `author`'s first change in `doc`, when it rests on nothing: the beginning
/// of a document.
fn begins(doc: &LoroDoc, author: u64) -> Option<ChangeMeta> {
    doc.get_change(ID::new(author, 0))
        .filter(|first| first.id.counter == 0 && first.deps.is_empty())
}

fn changes_since(doc: &LoroDoc, version: &VersionVector) -> Vec<u8> {
    doc.export(ExportMode::updates(version)).expect("an export of our own document")
}

// ── records: any value as one field per fact ───────────────────────────

/// A value's fields as the document stores them: each of its JSON
/// object's fields one Loro value.
type Fields = BTreeMap<String, LoroValue>;

fn fields_of(value: &impl Serialize) -> Fields {
    match serde_json::to_value(value).expect("our own values serialize") {
        serde_json::Value::Object(fields) => fields.iter().map(|(name, value)| (name.clone(), to_loro(value))).collect(),
        other => unreachable!("a record is an object, not {other}"),
    }
}

fn to_loro(value: &serde_json::Value) -> LoroValue {
    match value {
        serde_json::Value::Null => LoroValue::Null,
        serde_json::Value::Bool(flag) => LoroValue::Bool(*flag),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(whole) if !number.is_f64() => LoroValue::I64(whole),
            _ => LoroValue::Double(number.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(text) => LoroValue::from(text.as_str()),
        serde_json::Value::Array(values) => LoroValue::from(values.iter().map(to_loro).collect::<Vec<_>>()),
        serde_json::Value::Object(fields) => LoroValue::from(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), to_loro(value)))
                .collect::<std::collections::HashMap<_, _>>(),
        ),
    }
}

fn from_loro(value: &LoroValue) -> serde_json::Value {
    match value {
        LoroValue::Null | LoroValue::Container(_) | LoroValue::Binary(_) => serde_json::Value::Null,
        LoroValue::Bool(flag) => serde_json::Value::Bool(*flag),
        LoroValue::I64(whole) => serde_json::Value::from(*whole),
        LoroValue::Double(number) => serde_json::Number::from_f64(*number).map_or(serde_json::Value::Null, serde_json::Value::Number),
        LoroValue::String(text) => serde_json::Value::String(text.to_string()),
        LoroValue::List(values) => serde_json::Value::Array(values.iter().map(from_loro).collect()),
        LoroValue::Map(fields) => serde_json::Value::Object(fields.iter().map(|(name, value)| (name.clone(), from_loro(value))).collect()),
    }
}

/// A record read back, or `None` when a merge left it unreadable.
fn read_record<T: DeserializeOwned>(value: &LoroValue) -> Option<T> {
    let value = parts::whole(value).map_or_else(|| from_loro(value), |whole| from_loro(&whole));
    serde_json::from_value(value).ok()
}

/// Every record in the map `name`, by key.
fn read_records<T: DeserializeOwned>(doc: &LoroDoc, name: &str) -> Vec<(String, T)> {
    let LoroValue::Map(records) = doc.get_map(name).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    records
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), read_record(value)?)))
        .collect()
}

/// Write the fields of `after` that differ from `before` into `record`,
/// and delete the fields `after` no longer has.
fn write_fields(record: &LoroMap, before: Option<&Fields>, after: &Fields) -> LoroResult<()> {
    for (name, value) in after {
        if before.is_none_or(|before| before.get(name) != Some(value)) {
            if before.is_some() && parts::is_by_parts(name) && record.get(name).is_some() {
                parts::write(record, name, value)?;
            } else {
                record.insert(name, value.clone())?;
            }
        }
    }
    for name in before
        .into_iter()
        .flat_map(|before| before.keys())
        .filter(|name| !after.contains_key(*name))
    {
        record.delete(name)?;
    }
    Ok(())
}

/// Store the difference between two keyed sets of records in `map`: a
/// changed record field by field, a new one whole, a gone one deleted.
fn write_records(map: &LoroMap, before: &BTreeMap<String, Fields>, after: &BTreeMap<String, Fields>) -> LoroResult<()> {
    for (key, fields) in after {
        let was = before.get(key);
        if was == Some(fields) {
            continue;
        }
        let record = match (was, map.get(key).and_then(|value| value.into_container().ok()?.into_map().ok())) {
            (Some(_), Some(record)) => record,
            _ => map.insert_container(key, LoroMap::new())?,
        };
        write_fields(&record, was.filter(|_| map.get(key).is_some()), fields)?;
    }
    for gone in before.keys().filter(|key| !after.contains_key(*key)) {
        map.delete(gone)?;
    }
    Ok(())
}

/// The envelopes (by key) of a document from before: their points are in
/// their own records, and what's edited of them since is beside them
/// ([`POINT_EDITS`]). They stay there: moved into records of their own by the
/// first edit, undoing that edit would take away what others did to them
/// since, and two people's first edits at once would move them twice.
fn envelopes_from_before(doc: &LoroDoc) -> BTreeSet<String> {
    let envelopes = doc.get_map(ENVELOPES);
    let holds_points = |key: &str| {
        let record = envelopes.get(key).and_then(|value| value.into_container().ok()?.into_map().ok());
        record.is_some_and(|record| record.get("points").is_some())
    };
    let mut from_before: BTreeSet<String> = envelopes
        .keys()
        .filter(|key| holds_points(key.as_str()))
        .map(|key| key.to_string())
        .collect();
    if !from_before.is_empty() {
        // One edited before they were kept beside has only what has a record.
        for key in doc.get_map(ENVELOPE_POINTS).keys() {
            if let Some((envelope, _)) = key.split_once('/') {
                from_before.remove(envelope);
            }
        }
    }
    from_before
}

/// Store what changed of the points of envelopes from before: each changed
/// point whole, and each deleted one as gone.
fn write_point_edits(doc: &LoroDoc, before: &BTreeMap<String, Fields>, after: &BTreeMap<String, Fields>) -> LoroResult<()> {
    let edits = doc.get_map(POINT_EDITS);
    for (key, fields) in after.iter().filter(|(key, fields)| before.get(*key) != Some(*fields)) {
        write_fields(&edits.insert_container(key, LoroMap::new())?, None, fields)?;
    }
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        edits.insert_container(key, LoroMap::new())?.insert("gone", true)?;
    }
    Ok(())
}

/// What became of a point of an envelope from before.
#[derive(Deserialize)]
#[serde(untagged)]
enum PointEdit {
    Gone {
        #[expect(dead_code, reason = "it's there, which says it")]
        gone: bool,
    },
    Is(curve::Point),
}

/// The records of `map` by the envelope and the point they're of.
fn by_envelope<T: DeserializeOwned>(doc: &LoroDoc, map: &str) -> BTreeMap<u64, Vec<(automation::PointId, T)>> {
    let mut points: BTreeMap<u64, Vec<(automation::PointId, T)>> = BTreeMap::new();
    for (key, point) in read_records::<T>(doc, map) {
        let Some((envelope, id)) = key.split_once('/') else { continue };
        let (Ok(envelope), Ok(id)) = (envelope.parse::<u64>(), id.parse::<u64>()) else {
            continue;
        };
        points.entry(envelope).or_default().push((automation::PointId(id), point));
    }
    points
}

const PASSES: &str = "automation-passes";

/// A pass and its point records share one undo step. The key names the
/// envelope and first point. The span survives edits to individual points.
#[derive(Serialize, Deserialize)]
struct Pass {
    start: f64,
    end: f64,
    count: u64,
    // Lamport clock, peer (hex keeps all 64 bits in Loro), action in batch.
    order: (u64, String, usize),
}

fn number_passes(doc: &LoroDoc, actions: &[ProjectAction], after: &mut ProjectState) -> Vec<(String, Pass)> {
    let mut passes = Vec::new();
    let mut offset = 0;
    for (index, action) in actions.iter().enumerate().rev() {
        let ProjectAction::Automation(automation::AutomationAction::WritePoints { id, points }) = action else {
            continue;
        };
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            continue;
        };
        let Some(mut lane) = after.automation.get(*id).cloned() else {
            continue;
        };
        let peer = doc.peer_id();
        let clock = doc
            .oplog_frontiers()
            .iter()
            .filter_map(|id| doc.get_change(id))
            .map(|change| u64::from(change.lamport) + change.len as u64)
            .max()
            .unwrap_or_default();
        let counter = doc.oplog_vv().get(&peer).copied().unwrap_or_default() as u64;
        // Reserve the upper half of the person's counter space for passes.
        // Walk backwards so the last write in a batch owns its whole span.
        let start = first.at;
        let end = last.at;
        let base = automation::PointId::of_person(peer as u32, (1 << 39) + counter + offset);
        let prefix = format!("{}/", id.0);
        let mut count = 0;
        for (point, point_id) in lane.points.iter().zip(&mut lane.point_ids) {
            if !(start..=end).contains(&point.at)
                || points.binary_search_by(|written| written.at.total_cmp(&point.at)).is_err()
                || passes
                    .iter()
                    .any(|(key, pass): &(String, Pass)| key.starts_with(&prefix) && (pass.start..=pass.end).contains(&point.at))
            {
                continue;
            }
            *point_id = automation::PointId(base.0 + count);
            count += 1;
        }
        if count != 0 {
            offset += count;
            after.automation.put(lane);
            passes.push((
                format!("{}/{}", id.0, base.0),
                Pass {
                    start,
                    end,
                    count,
                    order: (clock, format!("{peer:016x}"), index),
                },
            ));
        }
    }
    passes
}

/// Sweep in time order. Only competing passes replace one another. A
/// manually placed point has no pass and keeps its ordinary merge rule.
fn resolve_passes(points: &mut Vec<(automation::PointId, curve::Point)>, mut passes: Vec<(automation::PointId, Pass)>) {
    if passes.len() < 2 {
        return;
    }
    passes.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
    let owners: BTreeMap<_, _> = passes.iter().map(|(first, pass)| (first.0, pass)).collect();
    let mut starts = passes.iter().peekable();
    let mut active = BTreeMap::new();
    points.retain(|(id, point)| {
        while let Some((_, pass)) = starts.next_if(|(_, pass)| pass.start <= point.at) {
            active.insert(&pass.order, pass.end);
        }
        while active.last_key_value().is_some_and(|(_, end)| *end < point.at) {
            active.pop_last();
        }
        let Some((&first, owner)) = owners.range(..=id.0).next_back() else {
            return true;
        };
        id.0 - first >= owner.count || active.last_key_value().is_none_or(|(&order, _)| order <= &owner.order)
    });
}

/// Every envelope, its points read from their own records (by
/// `<envelope>/<point>`, in time order, ties by id); one with none there
/// keeps the points its record held (a document from before), with what
/// was edited of them since.
fn read_envelopes(doc: &LoroDoc) -> Vec<Envelope> {
    let mut passes = by_envelope::<Pass>(doc, PASSES);
    let mut points = by_envelope::<curve::Point>(doc, ENVELOPE_POINTS);
    let mut edits = by_envelope::<PointEdit>(doc, POINT_EDITS);
    read_records::<Envelope>(doc, ENVELOPES)
        .into_iter()
        .map(|(_, mut envelope)| {
            let own = points.remove(&envelope.id.0).or_else(|| {
                let edits = edits.remove(&envelope.id.0)?;
                envelope.number_points();
                let mut held: BTreeMap<_, _> = envelope.identified().map(|(id, point)| (id, *point)).collect();
                for (id, edit) in edits {
                    match edit {
                        PointEdit::Is(point) => held.insert(id, point),
                        PointEdit::Gone { .. } => held.remove(&id),
                    };
                }
                Some(held.into_iter().collect())
            });
            if let Some(mut own) = own {
                own.sort_by(|a, b| a.1.at.total_cmp(&b.1.at).then(a.0.cmp(&b.0)));
                if let Some(writes) = passes.remove(&envelope.id.0) {
                    resolve_passes(&mut own, writes);
                }
                envelope.point_ids = own.iter().map(|(id, _)| *id).collect();
                envelope.points = own.into_iter().map(|(_, point)| point).collect();
            }
            envelope
        })
        .collect()
}

fn keyed<'a, T: Serialize + 'a>(records: impl IntoIterator<Item = (u64, &'a T)>) -> BTreeMap<String, Fields> {
    records
        .into_iter()
        .map(|(id, record)| (id.to_string(), fields_of(record)))
        .collect()
}

fn read_list(doc: &LoroDoc, name: &str) -> Vec<String> {
    doc.get_movable_list(name)
        .to_vec()
        .into_iter()
        .filter_map(|id| match id {
            LoroValue::String(id) => Some(id.to_string()),
            _ => None,
        })
        .collect()
}

/// Keys in the order `order` has them, then any it doesn't have yet.
fn in_order<T>(order: &[String], mut records: Vec<(String, T)>) -> Vec<T> {
    records.sort_by_key(|(key, _)| order.iter().position(|id| id == key).unwrap_or(usize::MAX));
    records.into_iter().map(|(_, record)| record).collect()
}

// ── reading ─────────────────────────────────────────────────────────────

/// A track as the document keeps it: who it is, its strip, and whether it
/// goes to its parent. Records from before the strip moved to the mixer
/// (name, parent, gain, pan, muted, soloed) read the same way.
#[derive(Serialize, Deserialize)]
struct TrackRecord {
    #[serde(default)]
    name: String,
    #[serde(default)]
    parent: Option<TrackId>,
    #[serde(flatten)]
    strip: Strip,
    #[serde(flatten)]
    look: Look,
    #[serde(default = "yes")]
    parent_send: bool,
    /// Its items' timebase, when it isn't the project's.
    #[serde(default)]
    timebase: Option<timebase::Timebase>,
    /// How tall it's drawn, when not the look's height.
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    edit_locked: bool,
    /// [`track::TrackKind::word`]. A word this Studio doesn't know reads as none.
    #[serde(default)]
    kind: Option<String>,
}

fn yes() -> bool {
    true
}

/// Where in a track's record its two MIDI ports are kept: each inside the
/// value that has its device's number, so the two are one fact. A merge of
/// two people's picks, or an older Studio writing a number alone, leaves a
/// whole pick, never one device's number with another's port.
const INPUT_PORT: &str = "/input/midi/port";
const OUTPUT_PORT: &str = "/midi_output/port";

/// The MIDI ports in a track's record; none in one from before they were
/// kept.
fn read_ports(record: &serde_json::Value) -> TrackPorts {
    let port = |at: &str| MidiPort::deserialize(record.pointer(at)?).ok();
    TrackPorts {
        input: port(INPUT_PORT),
        output: port(OUTPUT_PORT),
    }
}

/// A track's record with its MIDI ports put where [`read_ports`] reads them.
fn with_ports(record: &TrackRecord, ports: &TrackPorts) -> serde_json::Value {
    let mut record = serde_json::to_value(record).expect("our own values serialize");
    for (at, port) in [(INPUT_PORT, &ports.input), (OUTPUT_PORT, &ports.output)] {
        let device = at
            .strip_suffix("/port")
            .and_then(|device| record.pointer_mut(device)?.as_object_mut());
        if let (Some(port), Some(device)) = (port, device) {
            device.insert("port".into(), serde_json::to_value(port).expect("our own values serialize"));
        }
    }
    record
}

/// An effect as the document keeps it: the slot and the chain it's in.
#[derive(Serialize, Deserialize)]
struct EffectRecord {
    chain: effect_chains::Owner,
    #[serde(flatten)]
    slot: Slot,
}

fn number(fields: &loro::LoroMapValue, name: &str) -> Option<f64> {
    as_number(fields.get(name)?)
}

fn as_number(value: &LoroValue) -> Option<f64> {
    match value {
        LoroValue::Double(n) => Some(*n),
        LoroValue::I64(n) => Some(*n as f64),
        _ => None,
    }
}

fn flag(fields: &loro::LoroMapValue, name: &str) -> bool {
    matches!(fields.get(name), Some(LoroValue::Bool(true)))
}

fn text(fields: &loro::LoroMapValue, name: &str) -> Option<String> {
    match fields.get(name)? {
        LoroValue::String(text) => Some(text.to_string()),
        _ => None,
    }
}

/// The project in `doc`, made valid by the contract's rules. A record
/// missing a field it can't do without (a merge can leave one) is left out.
fn view(doc: &LoroDoc) -> ProjectState {
    view_with(doc, read_items(doc))
}

/// [`view`] with the document's items already read.
fn view_with(doc: &LoroDoc, items: Vec<Item>) -> ProjectState {
    let _span = tracing::info_span!("project.read").entered();
    let parts = read_parts(doc, items);
    let _span = tracing::info_span!("project.validate").entered();
    parts.into()
}

fn read_master(doc: &LoroDoc) -> Strip {
    read_record(&doc.get_map(MASTER).get_deep_value()).unwrap_or_default()
}

#[cfg(test)]
std::thread_local! {
    static PART_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The document's parts as they're stored, items already read.
fn read_parts(doc: &LoroDoc, items: Vec<Item>) -> Parts {
    #[cfg(test)]
    PART_READS.set(PART_READS.get() + 1);
    let _span = tracing::info_span!("project.parts").entered();
    let tracks: Vec<(TrackId, TrackRecord, TrackPorts)> = in_order(
        &read_list(doc, ORDER),
        read_records::<serde_json::Value>(doc, TRACKS)
            .into_iter()
            .filter_map(|(key, value)| {
                let (id, ports) = (TrackId(key.parse().ok()?), read_ports(&value));
                Some((key, (id, serde_json::from_value(value).ok()?, ports)))
            })
            .collect(),
    );
    let parent_send_off = tracks
        .iter()
        .filter(|(_, record, _)| !record.parent_send)
        .map(|(id, ..)| *id)
        .collect();
    let tracks = tracks
        .into_iter()
        .map(|(id, record, ports)| TrackEntry {
            track: Track {
                id,
                name: record.name,
                parent: record.parent,
                edit_locked: record.edit_locked,
                kind: record.kind.as_deref().and_then(track::TrackKind::from_word),
                height: record.height,
            },
            strip: record.strip,
            look: record.look,
            ports,
            timebase: record.timebase,
        })
        .collect();
    let song = doc.get_map(SONG);
    let tempo = parts::read(&song, TEMPO)
        .and_then(|value| read_record::<TempoMap>(&value))
        .unwrap_or_default();
    let recording = song
        .get(RECORDING)
        .and_then(|value| read_record(&value.into_value().ok()?))
        .unwrap_or_default();
    let lanes: Vec<String> = song
        .get(RULER_LANES)
        .and_then(|value| read_record(&value.into_value().ok()?))
        .unwrap_or_default();
    let timebase = song
        .get(TIMEBASE)
        .and_then(|value| read_record(&value.into_value().ok()?))
        .unwrap_or_default();
    let master = read_master(doc);
    let value = |name: &str| song.get(name).and_then(|value| value.into_value().ok());
    let mixing = value(MIXING).and_then(|value| read_record(&value)).unwrap_or_default();
    let ganging = value(GANGING).is_none_or(|value| value != LoroValue::Bool(false));
    // Made valid against the tracks by `ProjectState::from`.
    let groups: serde_json::Map<String, serde_json::Value> = read_records::<Group>(doc, GROUPS)
        .into_iter()
        .filter_map(|(key, group)| Some((key, serde_json::to_value(group).ok()?)))
        .collect();
    let groups: Groups = serde_json::from_value(serde_json::json!({ "groups": groups, "ganging": ganging })).unwrap_or_default();
    let snapshots: Vec<(SnapshotId, Snapshot)> = in_order(
        &read_list(doc, SNAPSHOT_ORDER),
        read_records::<Snapshot>(doc, SNAPSHOTS)
            .into_iter()
            .filter_map(|(key, snapshot)| Some((key.clone(), (SnapshotId(key.parse().ok()?), snapshot))))
            .collect(),
    );
    let head = value(SNAPSHOT_HEAD).and_then(|value| read_record::<SnapshotId>(&value));
    let comparing = value(SNAPSHOT_COMPARING).and_then(|value| read_record::<(SnapshotId, Snapshot)>(&value));
    let markers = read_records::<Marker>(doc, MARKERS).into_iter().map(|(_, marker)| marker);
    let regions = read_records::<Region>(doc, REGIONS).into_iter().map(|(_, region)| region);
    Parts {
        tracks,
        items,
        tempo,
        marks: Marks::from_parts(markers, regions, lanes),
        sends: read_records::<routing::Send>(doc, SENDS)
            .into_iter()
            .map(|(_, send)| send)
            .collect(),
        parent_send_off,
        master,
        effects: tracing::info_span!("project.parts.effects").in_scope(|| read_owned_chains(doc)),
        fx: Vec::new(),
        envelopes: read_envelopes(doc),
        ears: song_value(doc, "ears").unwrap_or_default(),
        leave_points: song_value(doc, "leave-points").unwrap_or_default(),
        automation_modes: read_records::<automation::OwnedMode>(doc, AUTOMATION_MODES)
            .into_iter()
            .map(|(_, mode)| mode)
            .collect(),
        compings: tracing::info_span!("project.parts.compings")
            .in_scope(|| read_records::<comping::Comping>(doc, COMPINGS))
            .into_iter()
            .filter_map(|(key, comping)| {
                Some(project::lanes::OwnedComping {
                    owner: owner(&key)?,
                    comping,
                })
            })
            .collect(),
        recording,
        mixing,
        groups,
        snapshots: MixSnapshots::from_parts(snapshots, head)
            .with_safes(
                read_records::<mix_snapshot::Safe>(doc, RECALL_SAFES)
                    .into_iter()
                    .map(|(_, safe)| safe),
            )
            .comparing(comparing),
        timebase,
        editing: tracing::info_span!("project.parts.editing").in_scope(|| read_editing(doc)),
        fixtures: fixture::FixtureLibrary::from_types(read_records::<fixture::FixtureType>(doc, FIXTURE_TYPES).into_iter().map(|(_, t)| t))
            .0,
        patch: read_patch(doc),
        show: show::ShowDocument {
            palettes: read_palettes(doc),
            desk: read_desk(doc),
            ..read_show(doc)
        },
        track_marks: read_track_marks(doc),
        points_of_interest: marker::PointsOfInterest::from_parts(
            read_records::<marker::PointOfInterest>(doc, POINTS).into_iter().map(|(_, p)| p),
        ),
        mix_variants: read_mix_variants(doc),
        comp_holds: read_records::<comping::CompHolds>(doc, COMP_HOLDS)
            .into_iter()
            .filter_map(|(key, holds)| Some((TrackId(key.parse().ok()?), holds)))
            .collect(),
        key: song_value(doc, KEY).unwrap_or_default(),
        chart: song_chart::SongChart {
            text: read_chart_text(doc),
            document: read_chart_document(doc),
        },
        safety: song_value(doc, SAFETY).unwrap_or_default(),
        levelers: {
            let levelers: serde_json::Map<String, serde_json::Value> =
                read_records::<serde_json::Value>(doc, LEVELERS).into_iter().collect();
            serde_json::from_value(serde_json::Value::Object(levelers)).unwrap_or_default()
        },
        automation_items: automation::AutomationItems::from_parts(
            read_records::<automation::Pool>(doc, POOLS).into_iter().map(|(_, pool)| pool),
            read_records::<automation::AutomationItem>(doc, AUTOMATION_ITEMS)
                .into_iter()
                .map(|(_, item)| item),
        ),
        live_tracks: song_value(doc, LIVE_TRACKS).unwrap_or_default(),
        note_maps: note_map::NoteMaps::from_maps(
            read_records::<note_map::NoteMap>(doc, NOTE_MAPS)
                .into_iter()
                .filter_map(|(key, map)| Some((note_map::MapOwner::keyed(&key)?, map))),
        ),
        declared: song_value(doc, DECLARED).unwrap_or_default(),
        seek_preroll: song_value(doc, SEEK_PREROLL).unwrap_or_default(),
        midi_chase: song_value(doc, MIDI_CHASE).unwrap_or_default(),
        song_tracks: song_value(doc, SONG_TRACKS).unwrap_or_default(),
        comments: read_comments(doc),
        script_state: read_records::<script_state::Entry>(doc, SCRIPT_STATE)
            .into_iter()
            .map(|(_, entry)| entry)
            .collect::<Vec<_>>()
            .into(),
        clip_grid: read_records::<clip_grid::Entry>(doc, CLIP_GRID)
            .into_iter()
            .map(|(_, entry)| entry)
            .collect::<Vec<_>>()
            .into(),
    }
}

/// The desk: its column records in their order; a document from before
/// them, its one value.
fn read_desk(doc: &LoroDoc) -> playback::Desk {
    let columns = read_records::<playback::Column>(doc, DESK_COLUMNS);
    let looks = read_records::<playback::Look>(doc, DESK_LOOKS);
    let energies: Vec<String> = song_value(doc, DESK_ENERGIES).unwrap_or_default();
    let live_fx: Vec<playback::LiveFx> = song_value(doc, DESK_LIVE_FX).unwrap_or_default();
    let effect_tags: Vec<playback::EffectTags> = song_value(doc, DESK_EFFECT_TAGS).unwrap_or_default();
    let presets: Vec<playback::ColourPreset> = song_value(doc, DESK_COLOUR_PRESETS).unwrap_or_default();
    let plan: String = song_value(doc, DESK_PLAN).unwrap_or_default();
    let cues: String = song_value(doc, DESK_CUES).unwrap_or_default();
    if columns.is_empty() && looks.is_empty() {
        return playback::Desk {
            energies,
            live_fx,
            effect_tags,
            presets,
            plan,
            cues,
            ..song_value(doc, DESK).unwrap_or_default()
        };
    }
    playback::Desk {
        columns: in_order(&read_list(doc, DESK_ORDER), columns),
        looks: in_order(&read_list(doc, DESK_LOOK_ORDER), looks),
        energies,
        live_fx,
        effect_tags,
        presets,
        plan,
        cues,
    }
}

/// The desk as column records: a changed column field by field, its order.
/// A document holding the desk as one value has it moved to records.
fn write_desk(doc: &LoroDoc, before: &playback::Desk, after: &playback::Desk) -> LoroResult<()> {
    let records = doc.get_map(DESK_COLUMNS);
    let moving = records.is_empty() && doc.get_map(SONG).get(DESK).is_some();
    if before == after && !moving {
        return Ok(());
    }
    let looks =
        |desk: &playback::Desk| -> BTreeMap<String, Fields> { desk.looks.iter().map(|l| (l.id.0.to_string(), fields_of(l))).collect() };
    let look_records = doc.get_map(DESK_LOOKS);
    let had = if look_records.is_empty() { BTreeMap::new() } else { looks(before) };
    write_records(&look_records, &had, &looks(after))?;
    write_order(
        &doc.get_movable_list(DESK_LOOK_ORDER),
        &after.looks.iter().map(|l| l.id.0.to_string()).collect::<Vec<_>>(),
    )?;
    write_song_value(doc, DESK_ENERGIES, &before.energies, &after.energies)?;
    write_song_value(doc, DESK_LIVE_FX, &before.live_fx, &after.live_fx)?;
    write_song_value(doc, DESK_EFFECT_TAGS, &before.effect_tags, &after.effect_tags)?;
    write_song_value(doc, DESK_COLOUR_PRESETS, &before.presets, &after.presets)?;
    write_song_value(doc, DESK_PLAN, &before.plan, &after.plan)?;
    write_song_value(doc, DESK_CUES, &before.cues, &after.cues)?;
    let keyed =
        |desk: &playback::Desk| -> BTreeMap<String, Fields> { desk.columns.iter().map(|c| (c.id.0.to_string(), fields_of(c))).collect() };
    let was = if records.is_empty() { BTreeMap::new() } else { keyed(before) };
    write_records(&records, &was, &keyed(after))?;
    write_order(
        &doc.get_movable_list(DESK_ORDER),
        &after.columns.iter().map(|c| c.id.0.to_string()).collect::<Vec<_>>(),
    )?;
    if moving {
        doc.get_map(SONG).delete(DESK)?;
    }
    Ok(())
}

/// A palette's record key: its kind and name.
fn palette_key(palette: &palette::Palette) -> String {
    format!(
        "{}/{}",
        serde_json::to_value(palette.kind())
            .ok()
            .and_then(|k| k.as_str().map(str::to_owned))
            .unwrap_or_default(),
        palette.name
    )
}

/// The palettes: their records in order, the schemes and the one in use
/// from the `palettes` value; a document from before the records, that
/// value whole.
fn read_palettes(doc: &LoroDoc) -> palette::Palettes {
    let base: palette::Palettes = song_value(doc, PALETTES).unwrap_or_default();
    let records = read_records::<palette::Palette>(doc, PALETTE_RECORDS);
    if records.is_empty() {
        return base;
    }
    palette::Palettes {
        palettes: in_order(&read_list(doc, PALETTE_ORDER), records),
        ..base
    }
}

/// The palettes as records (a changed one field by field) and their order,
/// the schemes and the one in use as the `palettes` value (its palettes
/// left out). A document holding them all as one value has them moved.
fn write_palettes(doc: &LoroDoc, before: &palette::Palettes, after: &palette::Palettes) -> LoroResult<()> {
    let records = doc.get_map(PALETTE_RECORDS);
    let rest = |palettes: &palette::Palettes| palette::Palettes {
        palettes: Vec::new(),
        ..palettes.clone()
    };
    let moving = records.is_empty() && song_value::<palette::Palettes>(doc, PALETTES).is_some_and(|old| !old.palettes.is_empty());
    if before == after && !moving {
        return Ok(());
    }
    let keyed = |palettes: &palette::Palettes| -> BTreeMap<String, Fields> {
        palettes.palettes.iter().map(|p| (palette_key(p), fields_of(p))).collect()
    };
    let was = if records.is_empty() { BTreeMap::new() } else { keyed(before) };
    write_records(&records, &was, &keyed(after))?;
    write_order(
        &doc.get_movable_list(PALETTE_ORDER),
        &after.palettes.iter().map(palette_key).collect::<Vec<_>>(),
    )?;
    if moving {
        doc.get_map(SONG).insert(
            PALETTES,
            to_loro(&serde_json::to_value(rest(after)).expect("our own values serialize")),
        )?;
        return Ok(());
    }
    write_song_value(doc, PALETTES, &rest(before), &rest(after))
}

/// A value of the song's, or `None` when it isn't there or a merge left it
/// unreadable.
fn song_value<T: DeserializeOwned>(doc: &LoroDoc, name: &str) -> Option<T> {
    doc.get_map(SONG).get(name).and_then(|value| read_record(&value.into_value().ok()?))
}

/// Each track's regions and markers, a record each keyed `track/id`.
fn read_track_marks(doc: &LoroDoc) -> marker::TrackMarks {
    let mut tracks: BTreeMap<TrackId, marker::OneTrack> = BTreeMap::new();
    let track_of = |key: &str| Some(TrackId(key.split_once('/')?.0.parse().ok()?));
    for (key, region) in read_records::<marker::TrackRegion>(doc, TRACK_REGIONS) {
        if let Some(track) = track_of(&key) {
            tracks.entry(track).or_default().regions.push(region);
        }
    }
    for (key, marker) in read_records::<marker::TrackMarker>(doc, TRACK_MARKERS) {
        if let Some(track) = track_of(&key) {
            tracks.entry(track).or_default().markers.push(marker);
        }
    }
    marker::TrackMarks::from_parts(tracks)
}

/// The variant groups, each a record (its variants with it), in order.
fn read_comments(doc: &LoroDoc) -> comment::Comments {
    comment::Comments::from_parts(
        read_records::<comment::Comment>(doc, COMMENTS)
            .into_iter()
            .map(|(_, comment)| comment),
    )
}

fn script_records(state: &script_state::ScriptState) -> BTreeMap<String, Fields> {
    let entries: Vec<(String, script_state::Entry)> = state
        .all()
        .map(|entry| {
            // The section's length first: a name can hold any character.
            let track = entry.track.map_or_else(|| "-".to_owned(), |track| track.0.to_string());
            (format!("{track}:{}:{}{}", entry.section.len(), entry.section, entry.key), entry)
        })
        .collect();
    named(entries.iter().map(|(name, entry)| (name.as_str(), entry)))
}

fn clip_records(grid: &clip_grid::ClipGrid) -> BTreeMap<String, Fields> {
    let entries: Vec<(String, clip_grid::Entry)> = grid.entries().map(|entry| (entry.key(), entry)).collect();
    named(entries.iter().map(|(name, entry)| (name.as_str(), entry)))
}

fn comment_records<'a>(comments: impl IntoIterator<Item = &'a comment::Comment>) -> BTreeMap<String, Fields> {
    named(comments.into_iter().map(|comment| (comment.id.0.as_str(), comment)))
}

/// What agents said, as it's stored: a reply still says whose comment it
/// answers while that one is taken back, so it answers it again once it's
/// done again.
fn agents_comments(doc: &LoroDoc) -> BTreeMap<String, Fields> {
    let comments: Vec<comment::Comment> = read_records(doc, COMMENTS).into_iter().map(|(_, comment)| comment).collect();
    comment_records(comments.iter().filter(|comment: &&comment::Comment| comment.by.agent))
}

fn read_mix_variants(doc: &LoroDoc) -> mix_variants::MixVariants {
    let groups: Vec<(String, (mix_variants::VariantGroupId, mix_variants::VariantGroup))> =
        read_records::<mix_variants::VariantGroup>(doc, VARIANT_GROUPS)
            .into_iter()
            .filter_map(|(key, group)| Some((key.clone(), (mix_variants::VariantGroupId(key.parse().ok()?), group))))
            .collect();
    let active = song_value(doc, VARIANTS_ACTIVE);
    mix_variants::MixVariants::from_parts(in_order(&read_list(doc, VARIANT_ORDER), groups), active)
}

fn track_mark_records(project: &ProjectState, regions: bool) -> BTreeMap<String, Fields> {
    project
        .track_marks
        .tracks()
        .flat_map(|(track, marks)| {
            let (r, m): (Vec<_>, Vec<_>) = (
                marks.regions.iter().map(|region| (region.id, fields_of(region))).collect(),
                marks.markers.iter().map(|marker| (marker.id, fields_of(marker))).collect(),
            );
            if regions { r } else { m }
                .into_iter()
                .map(move |(id, fields)| (format!("{}/{}", track.0, id.0), fields))
        })
        .collect()
}

/// A chart section as stored; its bars' order is a list of its own
/// ([`bar_order`]), so two people adding bars to it both land.
#[derive(Serialize, Deserialize)]
struct SectionRecord {
    region: marker::MarkId,
    note: Option<String>,
    key: Option<String>,
    after: Vec<String>,
    /// The content it's linked to, and its overrides.
    #[serde(default)]
    link: Option<chart_document::Link>,
}

/// A content as stored: its bars are [`content_bar_order`]'s.
#[derive(Serialize, Deserialize)]
struct ContentRecord {}

/// The list of content `id`'s bars, in order.
fn content_bar_order(id: u64) -> String {
    format!("{CHART_CONTENTS}-bars-of-{id}")
}

/// The list of section `id`'s bars, in order.
fn bar_order(id: u64) -> String {
    format!("{CHART_BARS}-of-{id}")
}

/// A chart bar as stored: a chord in it named by its id.
#[derive(Serialize, Deserialize)]
struct BarRecord {
    meter: Option<chart_document::Meter>,
    before: Vec<String>,
    events: Vec<EventRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EventRecord {
    Chord { id: u64 },
    Rest { length: chart_document::Length },
    Raw { text: String },
}

/// A chord as stored: each fact a field.
#[derive(Serialize, Deserialize)]
struct ChordRecord {
    symbol: String,
    length: chart_document::Length,
    push: Option<chart_document::Push>,
    marks: chart_document::Marks,
    cue: Option<String>,
}

/// The typed chart's records, keyed by id: sections, bars, chords, contents.
struct ChartRecords {
    sections: BTreeMap<String, Fields>,
    bars: BTreeMap<String, Fields>,
    chords: BTreeMap<String, Fields>,
    contents: BTreeMap<String, Fields>,
}

impl ChartRecords {
    /// `bar` as its record, its chords as theirs.
    fn put_bar(&mut self, bar: &chart_document::Bar) {
        let events = bar
            .events
            .iter()
            .map(|event| match event {
                chart_document::Event::Chord(chord) => {
                    let record = ChordRecord {
                        symbol: chord.symbol.clone(),
                        length: chord.length.clone(),
                        push: chord.push.clone(),
                        marks: chord.marks,
                        cue: chord.cue.clone(),
                    };
                    self.chords.insert(chord.id.0.to_string(), fields_of(&record));
                    EventRecord::Chord { id: chord.id.0 }
                }
                chart_document::Event::Rest { length } => EventRecord::Rest { length: length.clone() },
                chart_document::Event::Raw { text } => EventRecord::Raw { text: text.clone() },
            })
            .collect();
        let record = BarRecord {
            meter: bar.meter,
            before: bar.before.clone(),
            events,
        };
        self.bars.insert(bar.id.0.to_string(), fields_of(&record));
    }
}

fn chart_records(document: Option<&chart_document::ChartDocument>) -> ChartRecords {
    let mut records = ChartRecords {
        sections: BTreeMap::new(),
        bars: BTreeMap::new(),
        chords: BTreeMap::new(),
        contents: BTreeMap::new(),
    };
    for section in document.into_iter().flat_map(|d| d.sections.iter()) {
        let record = SectionRecord {
            region: section.region,
            note: section.note.clone(),
            key: section.key.clone(),
            after: section.after.clone(),
            link: section.link.clone(),
        };
        records.sections.insert(section.id.0.to_string(), fields_of(&record));
        for bar in &section.bars {
            records.put_bar(bar);
        }
    }
    for content in document.into_iter().flat_map(|d| d.contents.iter()) {
        records.contents.insert(content.id.0.to_string(), fields_of(&ContentRecord {}));
        for bar in &content.bars {
            records.put_bar(bar);
        }
    }
    records
}

/// Store the typed chart's difference: the header, the sections' order,
/// and each section, bar and chord field by field.
fn write_chart_document(
    doc: &LoroDoc,
    before: Option<&chart_document::ChartDocument>,
    after: Option<&chart_document::ChartDocument>,
) -> LoroResult<()> {
    if before == after {
        return Ok(());
    }
    let header = |d: Option<&chart_document::ChartDocument>| d.map(|d| d.header.clone());
    write_song_value(doc, CHART_HEADER, &header(before), &header(after))?;
    let (was, now) = (chart_records(before), chart_records(after));
    write_records(&doc.get_map(CHART_SECTIONS), &was.sections, &now.sections)?;
    write_records(&doc.get_map(CHART_BARS), &was.bars, &now.bars)?;
    write_records(&doc.get_map(CHART_CHORDS), &was.chords, &now.chords)?;
    write_records(&doc.get_map(CHART_CONTENTS), &was.contents, &now.contents)?;
    // Each content's bars; a content gone, emptied. Against the list as it's
    // stored, not as it was read: one that names a bar another copy took away
    // would show the next bar given that number twice.
    let put_bars = |list: &str, now: Vec<String>| {
        if read_list(doc, list) == now {
            return Ok(());
        }
        write_order(&doc.get_movable_list(list), &now)
    };
    let content_bars = |id: chart_document::ContentId| {
        after
            .and_then(|d| d.content(id))
            .map(|c| c.bars.iter().map(|bar| bar.id.0.to_string()).collect::<Vec<_>>())
    };
    let contents: BTreeSet<chart_document::ContentId> = before
        .into_iter()
        .chain(after)
        .flat_map(|d| d.contents.iter().map(|c| c.id))
        .collect();
    for id in contents {
        put_bars(&content_bar_order(id.0), content_bars(id).unwrap_or_default())?;
    }
    let order: Vec<String> = after
        .into_iter()
        .flat_map(|d| d.sections.iter().map(|s| s.id.0.to_string()))
        .collect();
    write_order(&doc.get_movable_list(CHART_SECTION_ORDER), &order)?;
    // Each section's bars; a section gone, emptied.
    let bars_of = |id: chart_document::SectionId| {
        after
            .and_then(|d| d.section(id))
            .map(|s| s.bars.iter().map(|bar| bar.id.0.to_string()).collect::<Vec<_>>())
    };
    let ids: BTreeSet<chart_document::SectionId> = before
        .into_iter()
        .chain(after)
        .flat_map(|d| d.sections.iter().map(|s| s.id))
        .collect();
    for id in ids {
        put_bars(&bar_order(id.0), bars_of(id).unwrap_or_default())?;
    }
    Ok(())
}

/// The typed chart from its records, when it has a header; what a merge
/// left unreadable (a bar naming a chord that's gone) is left out.
fn read_chart_document(doc: &LoroDoc) -> Option<chart_document::ChartDocument> {
    let header: chart_document::Header = song_value::<Option<chart_document::Header>>(doc, CHART_HEADER).flatten()?;
    let sections: BTreeMap<String, SectionRecord> = read_records(doc, CHART_SECTIONS).into_iter().collect();
    let bars: BTreeMap<String, BarRecord> = read_records(doc, CHART_BARS).into_iter().collect();
    let chords: BTreeMap<String, ChordRecord> = read_records(doc, CHART_CHORDS).into_iter().collect();
    let chord = |id: u64| {
        let record = chords.get(&id.to_string())?;
        Some(chart_document::Event::Chord(chart_document::Chord {
            id: chart_document::ChordId(id),
            symbol: record.symbol.clone(),
            length: record.length.clone(),
            push: record.push.clone(),
            marks: record.marks,
            cue: record.cue.clone(),
        }))
    };
    let bar = |id: u64| {
        let record = bars.get(&id.to_string())?;
        let events = record
            .events
            .iter()
            .filter_map(|event| match event {
                EventRecord::Chord { id } => chord(*id),
                EventRecord::Rest { length } => Some(chart_document::Event::Rest { length: length.clone() }),
                EventRecord::Raw { text } => Some(chart_document::Event::Raw { text: text.clone() }),
            })
            .collect();
        Some(chart_document::Bar {
            id: chart_document::BarId(id),
            events,
            meter: record.meter,
            before: record.before.clone(),
        })
    };
    let sections = read_list(doc, CHART_SECTION_ORDER)
        .into_iter()
        .filter_map(|key| {
            let record = sections.get(&key)?;
            let id: u64 = key.parse().ok()?;
            Some(chart_document::Section {
                id: chart_document::SectionId(id),
                region: record.region,
                note: record.note.clone(),
                key: record.key.clone(),
                bars: read_list(doc, &bar_order(id))
                    .iter()
                    .filter_map(|bar_id| bar(bar_id.parse().ok()?))
                    .collect(),
                after: record.after.clone(),
                link: record.link.clone(),
            })
        })
        .collect();
    let contents = doc
        .get_map(CHART_CONTENTS)
        .keys()
        .filter_map(|key| {
            let id: u64 = key.parse().ok()?;
            let bars = read_list(doc, &content_bar_order(id))
                .iter()
                .filter_map(|bar_id| bar(bar_id.parse().ok()?))
                .collect();
            Some(chart_document::Content {
                id: chart_document::ContentId(id),
                bars,
            })
        })
        .collect::<Vec<_>>();
    let mut contents = contents;
    contents.sort_by_key(|content| content.id);
    Some(chart_document::ChartDocument {
        header,
        sections,
        contents,
    })
}

/// The chart's text written as Loro text when it changed, as the
/// difference from what was there (`LoroText::update`): the characters
/// typed, not the whole text again.
fn write_chart_text(doc: &LoroDoc, before: Option<&str>, after: Option<&str>) -> LoroResult<()> {
    if before == after {
        return Ok(());
    }
    let text = doc.get_text(CHART_TEXT);
    text.update(after.unwrap_or(""), loro::UpdateOptions::default())
        .map_err(|why| match why {
            loro::UpdateTimeoutError::Loro(why) => why,
            loro::UpdateTimeoutError::Timeout => unreachable!("no timeout is asked for"),
        })?;
    let song = doc.get_map(SONG);
    if song.get(CHART_TEXT_ON).is_none() || before.is_some() != after.is_some() {
        song.insert(CHART_TEXT_ON, after.is_some())?;
    }
    Ok(())
}

/// The chart's text: its Loro text, or, in a document from before, the
/// text kept in `chart`'s value.
fn read_chart_text(doc: &LoroDoc) -> Option<String> {
    match doc.get_map(SONG).get(CHART_TEXT_ON).and_then(|on| on.into_value().ok()) {
        Some(LoroValue::Bool(true)) => Some(doc.get_text(CHART_TEXT).to_string()),
        Some(_) => None,
        None => song_value::<song_chart::SongChart>(doc, CHART).unwrap_or_default().text,
    }
}

/// Write a song value when it changed (or isn't there yet and isn't the default).
fn write_song_value<T: Serialize + PartialEq + Default>(doc: &LoroDoc, name: &str, before: &T, after: &T) -> LoroResult<()> {
    let song = doc.get_map(SONG);
    if before != after || song.get(name).is_none() && *after != T::default() {
        song.insert(name, to_loro(&serde_json::to_value(after).expect("our own values serialize")))?;
    }
    Ok(())
}

/// Track marks, points of interest, mix variants, comp holds, the key and
/// chart, the lighting safety rules, levelers, automation items and render-live tracks.
fn write_extras(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    if before.track_marks != after.track_marks {
        write_records(
            &doc.get_map(TRACK_REGIONS),
            &track_mark_records(before, true),
            &track_mark_records(after, true),
        )?;
        write_records(
            &doc.get_map(TRACK_MARKERS),
            &track_mark_records(before, false),
            &track_mark_records(after, false),
        )?;
    }
    if before.points_of_interest != after.points_of_interest {
        let points = |project: &ProjectState| keyed(project.points_of_interest.points().iter().map(|p| (p.id.0, p)));
        write_records(&doc.get_map(POINTS), &points(before), &points(after))?;
    }
    if before.comments != after.comments {
        write_records(
            &doc.get_map(COMMENTS),
            &comment_records(before.comments.all()),
            &comment_records(after.comments.all()),
        )?;
    }
    if before.script_state != after.script_state {
        write_records(
            &doc.get_map(SCRIPT_STATE),
            &script_records(&before.script_state),
            &script_records(&after.script_state),
        )?;
    }
    if before.clip_grid != after.clip_grid {
        write_records(
            &doc.get_map(CLIP_GRID),
            &clip_records(&before.clip_grid),
            &clip_records(&after.clip_grid),
        )?;
    }
    if before.mix_variants != after.mix_variants {
        let groups = |project: &ProjectState| keyed(project.mix_variants.all().map(|(id, group)| (id.0, group)));
        write_records(&doc.get_map(VARIANT_GROUPS), &groups(before), &groups(after))?;
        write_order(
            &doc.get_movable_list(VARIANT_ORDER),
            &after.mix_variants.all().map(|(id, _)| id.0.to_string()).collect::<Vec<_>>(),
        )?;
        write_song_value(doc, VARIANTS_ACTIVE, &before.mix_variants.active, &after.mix_variants.active)?;
    }
    let holds = |project: &ProjectState| keyed(project.comp_holds.iter().map(|(track, holds)| (track.0, holds)));
    write_records(&doc.get_map(COMP_HOLDS), &holds(before), &holds(after))?;
    write_song_value(doc, KEY, &before.key, &after.key)?;
    // The text as Loro text; the typed chart as records of its own.
    write_chart_text(doc, before.chart.text.as_deref(), after.chart.text.as_deref())?;
    write_chart_document(doc, before.chart.document.as_ref(), after.chart.document.as_ref())?;
    write_song_value(doc, SAFETY, &before.safety, &after.safety)?;
    write_palettes(doc, &before.show.palettes, &after.show.palettes)?;
    write_desk(doc, &before.show.desk, &after.show.desk)?;
    let levelers = |project: &ProjectState| keyed(project.levelers.tracks().map(|(track, leveler)| (track.0, leveler)));
    write_records(&doc.get_map(LEVELERS), &levelers(before), &levelers(after))?;
    let pools = |project: &ProjectState| keyed(project.automation_items.pools().iter().map(|pool| (pool.id.0, pool)));
    write_records(&doc.get_map(POOLS), &pools(before), &pools(after))?;
    let items = |project: &ProjectState| keyed(project.automation_items.items().iter().map(|item| (item.id.0, item)));
    write_records(&doc.get_map(AUTOMATION_ITEMS), &items(before), &items(after))?;
    write_song_value(doc, LIVE_TRACKS, &before.live_tracks, &after.live_tracks)?;
    let note_maps = |project: &ProjectState| {
        let maps = project.note_maps.all();
        maps.map(|(owner, map)| (owner.key(), fields_of(map))).collect::<BTreeMap<_, _>>()
    };
    write_records(&doc.get_map(NOTE_MAPS), &note_maps(before), &note_maps(after))?;
    write_song_value(doc, DECLARED, &before.declared, &after.declared)?;
    write_song_value(doc, "ears", before.routing.ears(), after.routing.ears())?;
    write_song_value(doc, "leave-points", &before.automation.leave_points, &after.automation.leave_points)?;
    write_song_value(doc, SEEK_PREROLL, &before.seek_preroll, &after.seek_preroll)?;
    write_song_value(doc, MIDI_CHASE, &before.midi_chase, &after.midi_chase)?;
    write_song_value(doc, SONG_TRACKS, &before.song_tracks, &after.song_tracks)
}

/// The patch: its fixtures by number, its groups and focus points in their
/// order, its venue a record of one.
fn read_patch(doc: &LoroDoc) -> patch::Patch {
    #[derive(Deserialize, Default)]
    struct Venue {
        #[serde(default)]
        venue: String,
    }
    let venue: Venue = read_record(&doc.get_map(PATCH).get_deep_value()).unwrap_or_default();
    let groups = in_order(
        &read_list(doc, FIXTURE_GROUP_ORDER),
        read_records::<patch::Group>(doc, FIXTURE_GROUPS),
    );
    let points = in_order(
        &read_list(doc, FOCUS_POINT_ORDER),
        read_records::<patch::FocusPoint>(doc, FOCUS_POINTS),
    );
    let fixtures = read_records::<patch::Patched>(doc, PATCHED).into_iter().map(|(_, patched)| patched);
    let patch = patch::Patch::from_parts(venue.venue, fixtures, groups, points);
    // Its role bindings, checked when they were stored: a refusal (a merge
    // left a role unnamed) keeps the patch without them.
    let bindings = bindings_of(&read_strings(doc, PATCH_BINDINGS));
    if bindings.is_empty() {
        patch
    } else {
        patch.set_bindings(&bindings).unwrap_or(patch)
    }
}

/// A map of strings: each key and its text.
fn read_strings(doc: &LoroDoc, name: &str) -> BTreeMap<String, String> {
    match from_loro(&doc.get_map(name).get_deep_value()) {
        serde_json::Value::Object(entries) => entries
            .into_iter()
            .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// `before`'s strings made `after`'s in `map`: each changed key set, each
/// gone key deleted (one record per entry, so two people's entries meet).
fn write_strings(map: &LoroMap, before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> LoroResult<()> {
    for (key, value) in after {
        if before.get(key) != Some(value) {
            map.insert(key, value.as_str())?;
        }
    }
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        map.delete(key)?;
    }
    Ok(())
}

/// The show's library as one string per entry: `effects/<name>` (and
/// bundles, looks, tricks, beams, scenes) its JSON, `colours` the list's,
/// `palettes` and `name` one each.
fn library_strings(library: &show::Library) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (kind, entries) in [
        ("effects", &library.effects),
        ("bundles", &library.bundles),
        ("looks", &library.looks),
        ("tricks", &library.tricks),
        ("beams", &library.beams),
        ("scenes", &library.scenes),
    ] {
        for (name, json) in entries {
            out.insert(format!("{kind}/{name}"), json.0.clone());
        }
    }
    if !library.colours.is_empty() {
        out.insert(
            "colours".into(),
            serde_json::to_string(&library.colours).expect("strings serialize"),
        );
    }
    if let Some(palettes) = &library.palettes {
        out.insert("palettes".into(), palettes.0.clone());
    }
    if !library.name.is_empty() {
        out.insert("name".into(), library.name.clone());
    }
    out
}

fn library_of(strings: &BTreeMap<String, String>) -> show::Library {
    let mut library = show::Library::default();
    for (key, text) in strings {
        let json = || show::Json(text.clone());
        match key.split_once('/') {
            Some(("effects", name)) => drop(library.effects.insert(name.into(), json())),
            Some(("bundles", name)) => drop(library.bundles.insert(name.into(), json())),
            Some(("looks", name)) => drop(library.looks.insert(name.into(), json())),
            Some(("tricks", name)) => drop(library.tricks.insert(name.into(), json())),
            Some(("beams", name)) => drop(library.beams.insert(name.into(), json())),
            Some(("scenes", name)) => drop(library.scenes.insert(name.into(), json())),
            _ => match key.as_str() {
                "colours" => library.colours = serde_json::from_str(text).unwrap_or_default(),
                "palettes" => library.palettes = Some(json()),
                "name" => library.name.clone_from(text),
                // A key a later version writes: left as it is.
                _ => {}
            },
        }
    }
    library
}

/// The patch's role bindings as one string per entry: `roles/<role>` its
/// selection's JSON, `focus/<role>` (and areas, canvases) the name.
fn binding_strings(bindings: &patch::Bindings) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = bindings
        .roles
        .iter()
        .map(|(role, selection)| {
            (
                format!("roles/{role}"),
                serde_json::to_string(selection).expect("a selection serializes"),
            )
        })
        .collect();
    for (kind, entries) in [
        ("focus", &bindings.focus),
        ("areas", &bindings.areas),
        ("canvases", &bindings.canvases),
    ] {
        out.extend(entries.iter().map(|(role, name)| (format!("{kind}/{role}"), name.clone())));
    }
    out
}

fn bindings_of(strings: &BTreeMap<String, String>) -> patch::Bindings {
    let mut bindings = patch::Bindings::default();
    for (key, text) in strings {
        match key.split_once('/') {
            Some(("roles", role)) => {
                if let Ok(selection) = serde_json::from_str(text) {
                    bindings.roles.insert(role.into(), selection);
                }
            }
            Some(("focus", role)) => drop(bindings.focus.insert(role.into(), text.clone())),
            Some(("areas", role)) => drop(bindings.areas.insert(role.into(), text.clone())),
            Some(("canvases", role)) => drop(bindings.canvases.insert(role.into(), text.clone())),
            _ => {}
        }
    }
    bindings
}

/// The show: its own fields a record of one, its lists in order, each
/// cue a record keyed `list/cue`, in one order across the lists.
fn read_show(doc: &LoroDoc) -> show::ShowDocument {
    let own: serde_json::Value = from_loro(&doc.get_map(SHOW).get_deep_value());
    let field = |name: &str| own.get(name).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
    let cues: Vec<(String, (String, serde_json::Value))> = read_records::<serde_json::Value>(doc, CUES)
        .into_iter()
        .map(|(key, cue)| (key.clone(), (key, cue)))
        .collect();
    let mut by_list: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
    for (key, cue) in in_order(&read_list(doc, CUE_ORDER), cues) {
        if let Some((list, _)) = key.split_once('/') {
            by_list.entry(list.into()).or_default().push(cue);
        }
    }
    let lists: Vec<(String, serde_json::Value)> = read_records(doc, CUE_LISTS);
    let lists = in_order(
        &read_list(doc, CUE_LIST_ORDER),
        lists.into_iter().map(|(key, list)| (key.clone(), (key, list))).collect(),
    );
    let lists = lists.into_iter().filter_map(|(key, mut list)| {
        let cues = by_list.remove(&key).unwrap_or_default();
        list.as_object_mut()?.insert("cues".into(), serde_json::Value::Array(cues));
        // A record a merge left unreadable is left out.
        serde_json::from_value::<show::CueList>(list).ok()
    });
    let show = show::ShowDocument::from_lists(field("name"), field("profile"), field("venue"), lists.collect::<Vec<_>>());
    // Its library, checked when it was stored: a refusal keeps the show
    // without it.
    let library = library_of(&read_strings(doc, SHOW_LIBRARY));
    if library.is_empty() {
        show
    } else {
        show.set_library(&library).unwrap_or(show)
    }
}

fn fixture_type_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .fixtures
        .types()
        .map(|t| (fixture::normalize(&t.name), fields_of(t)))
        .collect()
}

fn named<'a, T: Serialize + 'a>(records: impl IntoIterator<Item = (&'a str, &'a T)>) -> BTreeMap<String, Fields> {
    records
        .into_iter()
        .map(|(name, record)| (name.to_owned(), fields_of(record)))
        .collect()
}

/// A cue list's own fields: everything but its cues.
fn cue_list_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .show
        .lists
        .iter()
        .map(|list| {
            let mut fields = fields_of(list);
            fields.remove("cues");
            (list.id.0.to_string(), fields)
        })
        .collect()
}

// A cue's id and name are required. Leave the remaining fields to
// the same serde defaults used for old files and for cleared overrides.
fn cue_fields(cue: &show::Cue) -> Fields {
    static DEFAULTS: std::sync::LazyLock<Fields> = std::sync::LazyLock::new(|| {
        let mut fields = fields_of(&show::Cue::new(show::CueId(0), ""));
        fields.remove("id");
        fields.remove("name");
        fields
    });
    let mut fields = fields_of(cue);
    fields.retain(|name, value| DEFAULTS.get(name) != Some(value));
    fields
}

fn cue_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .show
        .lists
        .iter()
        .flat_map(|list| {
            list.cues
                .iter()
                .map(move |cue| (format!("{}/{}", list.id.0, cue.id.0), cue_fields(cue)))
        })
        .collect()
}

/// The show's own fields: its name, profile and venue (its lists and its
/// library are records of their own).
fn show_fields(project: &ProjectState) -> Fields {
    let mut fields = fields_of(&project.show);
    fields.remove("lists");
    fields.remove("library");
    // Their own records (`write_palettes`, `write_desk`): here, every edit
    // of the show wrote both whole again.
    fields.remove("palettes");
    fields.remove("desk");
    fields
}

fn write_lighting(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    if before.fixtures != after.fixtures {
        write_records(
            &doc.get_map(FIXTURE_TYPES),
            &fixture_type_records(before),
            &fixture_type_records(after),
        )?;
    }
    if before.patch != after.patch {
        let (was, will) = (&before.patch, &after.patch);
        if was.venue != will.venue {
            doc.get_map(PATCH).insert("venue", will.venue.as_str())?;
        }
        let fixtures = |patch: &patch::Patch| keyed(patch.fixtures().map(|p| (u64::from(p.fixture.chan), p)));
        write_records(&doc.get_map(PATCHED), &fixtures(was), &fixtures(will))?;
        let groups = |patch: &patch::Patch| named(patch.groups().iter().map(|g| (g.name.as_str(), g)));
        write_records(&doc.get_map(FIXTURE_GROUPS), &groups(was), &groups(will))?;
        write_order(
            &doc.get_movable_list(FIXTURE_GROUP_ORDER),
            &will.groups().iter().map(|g| g.name.clone()).collect::<Vec<_>>(),
        )?;
        let points = |patch: &patch::Patch| named(patch.focus_points().iter().map(|p| (p.name.as_str(), p)));
        write_records(&doc.get_map(FOCUS_POINTS), &points(was), &points(will))?;
        write_order(
            &doc.get_movable_list(FOCUS_POINT_ORDER),
            &will.focus_points().iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        )?;
        if was.bindings() != will.bindings() {
            write_strings(
                &doc.get_map(PATCH_BINDINGS),
                &binding_strings(was.bindings()),
                &binding_strings(will.bindings()),
            )?;
        }
    }
    if before.show != after.show {
        let own = doc.get_map(SHOW);
        let had = (!own.is_empty()).then(|| show_fields(before));
        write_fields(&own, had.as_ref(), &show_fields(after))?;
        // A document from before kept them here too: gone, read from their own.
        for stale in ["palettes", "desk"] {
            if own.get(stale).is_some() {
                own.delete(stale)?;
            }
        }
        write_records(&doc.get_map(CUE_LISTS), &cue_list_records(before), &cue_list_records(after))?;
        write_order(
            &doc.get_movable_list(CUE_LIST_ORDER),
            &after.show.lists.iter().map(|list| list.id.0.to_string()).collect::<Vec<_>>(),
        )?;
        write_records(&doc.get_map(CUES), &cue_records(before), &cue_records(after))?;
        let order: Vec<String> = after
            .show
            .lists
            .iter()
            .flat_map(|list| list.cues.iter().map(move |cue| format!("{}/{}", list.id.0, cue.id.0)))
            .collect();
        write_order(&doc.get_movable_list(CUE_ORDER), &order)?;
        if before.show.library != after.show.library {
            write_strings(
                &doc.get_map(SHOW_LIBRARY),
                &library_strings(&before.show.library),
                &library_strings(&after.show.library),
            )?;
        }
    }
    Ok(())
}

/// On first save outside the import folder, media paths change without
/// changing the recordings. Follow the same item and take identities.
fn mend_recordings(before: &ProjectState, after: &mut ProjectState) {
    if after.editing.groups().is_empty() {
        return;
    }
    let mut moved = BTreeMap::new();
    for item in before.items.all() {
        let Some(now) = after.items.get(item.id) else { continue };
        let takes = item.takes.iter().filter_map(|t| Some((&t.data, &now.take(t.lane)?.data)));
        for (was, is) in std::iter::once((&item.data, &now.data)).chain(takes) {
            if let (Some(KindValue::Text(from)), Some(KindValue::Text(to))) =
                (was.get(editing::service::SOURCE), is.get(editing::service::SOURCE))
                && from != to
                && !from.is_empty()
            {
                moved.insert(from.clone(), to.clone());
            }
        }
    }
    if moved.is_empty() {
        return;
    }
    let rename = |path: &mut String| {
        if let Some(to) = moved.get(path) {
            path.clone_from(to);
        }
    };
    after.editing = editing::Editing::from_groups(after.editing.groups().iter().cloned().map(|mut group| {
        for event in &mut group.events {
            rename(&mut event.take.0);
        }
        for refused in &mut group.refused {
            rename(&mut refused.take.0);
        }
        for pass in &mut group.passes {
            for range in &mut pass.ranges {
                rename(&mut range.source);
            }
            for event in std::sync::Arc::make_mut(&mut pass.waiting) {
                rename(&mut event.take.0);
            }
        }
        group
    }));
}

/// The edit groups: each group's own fields by its id, in their order;
/// its events and zones each a record of their own, keyed `group/id`, and
/// so is each stroke refused, place accepted and class's own detection
/// (`group/list/what`).
fn read_editing(doc: &LoroDoc) -> editing::Editing {
    // Read one at a time: one that isn't a hit (a merge's leftover, a later
    // version's) is left out alone, never the group with it.
    let mut events: BTreeMap<String, Vec<editing::Event>> = BTreeMap::new();
    for (key, event) in read_records(doc, EDIT_EVENTS) {
        if let Some((group, _)) = key.split_once('/') {
            events.entry(group.into()).or_default().push(event);
        }
    }
    let mut zones: BTreeMap<String, Vec<editing::Zone>> = BTreeMap::new();
    for (key, zone) in read_records(doc, EDIT_ZONES) {
        if let Some((group, _)) = key.split_once('/') {
            zones.entry(group.into()).or_default().push(zone);
        }
    }
    let mut judged: BTreeMap<String, Judged> = BTreeMap::new();
    for (key, entry) in read_records::<serde_json::Value>(doc, EDIT_JUDGED) {
        let mut parts = key.splitn(3, '/');
        if let (Some(group), Some(list), Some(what)) = (parts.next(), parts.next(), parts.next()) {
            judged.entry(group.into()).or_default().take(list, what, entry);
        }
    }
    let groups: Vec<(String, serde_json::Value)> = read_records(doc, EDIT_GROUPS);
    let groups = in_order(
        &read_list(doc, EDIT_GROUP_ORDER),
        groups.into_iter().map(|(key, group)| (key.clone(), (key, group))).collect(),
    );
    editing::Editing::from_groups(groups.into_iter().filter_map(|(key, mut group)| {
        let fields = group.as_object_mut()?;
        fields.remove("events");
        fields.remove("zones");
        judged.remove(&key).unwrap_or_default().join(fields);
        let mut group = edit_group_of(fields)?;
        group.events = events.remove(&key).unwrap_or_default();
        group.zones = zones.remove(&key).unwrap_or_default();
        group.sort_judged();
        Some(group)
    }))
}

/// The group its `fields` say. A field that can't be read is left out alone
/// (it's as in a new group, and stays in the document); none with no id.
fn edit_group_of(fields: &serde_json::Map<String, serde_json::Value>) -> Option<editing::EditGroup> {
    let group = |fields| serde_json::from_value(serde_json::Value::Object(fields)).ok();
    group(fields.clone()).or_else(|| {
        let mut kept = serde_json::Map::from_iter([("id".to_owned(), fields.get("id")?.clone())]);
        for (name, value) in fields {
            let mut with = kept.clone();
            with.insert(name.clone(), value.clone());
            if group(with.clone()).is_some() {
                kept = with;
            }
        }
        group(kept)
    })
}

/// A group's fields with a record an entry in [`EDIT_JUDGED`]. A document
/// from before kept each whole in the group's own record.
const JUDGED_FIELDS: [&str; 3] = ["refused", "accepted", "class_detect"];

/// One group's entries of [`EDIT_JUDGED`], as they're read.
#[derive(Default)]
struct Judged {
    refused: Vec<serde_json::Value>,
    accepted: Vec<serde_json::Value>,
    class_detect: serde_json::Map<String, serde_json::Value>,
}

impl Judged {
    fn take(&mut self, list: &str, what: &str, entry: serde_json::Value) {
        match list {
            "refused" if editing::Refused::deserialize(&entry).is_ok() => self.refused.push(entry),
            "accepted" if editing::Accepted::deserialize(&entry).is_ok() => self.accepted.push(entry),
            "class_detect" if editing::DetectPatch::deserialize(&entry).is_ok() => {
                self.class_detect.insert(what.into(), entry);
            }
            // A list or an entry a later version writes: left as it is.
            _ => {}
        }
    }

    /// Put into the group's `fields`, beside what an old document's record
    /// holds there.
    fn join(self, fields: &mut serde_json::Map<String, serde_json::Value>) {
        for (name, entries) in [("refused", self.refused), ("accepted", self.accepted)] {
            if let Some(all) = fields.entry(name).or_insert_with(|| serde_json::json!([])).as_array_mut() {
                all.extend(entries);
            }
        }
        if let Some(all) = fields
            .entry("class_detect")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
        {
            all.extend(self.class_detect);
        }
    }
}

/// Every group's entries of [`EDIT_JUDGED`], by `group/list/what`.
fn edit_judged_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .editing
        .groups()
        .iter()
        .flat_map(|group| {
            let id = group.id.0;
            let refused = group.refused.iter().map(move |stroke| {
                let mut key = format!("{id}/refused/{}@{}", stroke.class.0, stroke.at);
                if !stroke.take.0.is_empty() {
                    key.push('~');
                    key.push_str(&stroke.take.0);
                }
                (key, fields_of(stroke))
            });
            let accepted = group
                .accepted
                .iter()
                .map(move |place| (format!("{id}/accepted/{:?}@{}", place.kind, place.at), fields_of(place)));
            let detect = group
                .class_detect
                .iter()
                .map(move |(class, patch)| (format!("{id}/class_detect/{}", class.0), fields_of(patch)));
            refused.chain(accepted).chain(detect)
        })
        .collect()
}

/// Write the entries that changed. In a document from before, the lists
/// leave the groups' own records and every entry gets its own.
fn write_judged(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    let groups = doc.get_map(EDIT_GROUPS);
    let mut from_before = false;
    for group in after.editing.groups() {
        let record = groups
            .get(&group.id.0.to_string())
            .and_then(|value| value.into_container().ok()?.into_map().ok());
        let Some(record) = record else { continue };
        for name in JUDGED_FIELDS {
            if record.get(name).is_some() {
                record.delete(name)?;
                from_before = true;
            }
        }
    }
    let was = if from_before {
        BTreeMap::new()
    } else {
        edit_judged_records(before)
    };
    write_records(&doc.get_map(EDIT_JUDGED), &was, &edit_judged_records(after))
}

/// A group's own fields: everything with no record of its own.
fn edit_group_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .editing
        .groups()
        .iter()
        .map(|group| {
            let mut fields = fields_of(group);
            fields.remove("events");
            fields.remove("zones");
            for name in JUDGED_FIELDS {
                fields.remove(name);
            }
            (group.id.0.to_string(), fields)
        })
        .collect()
}

/// Keep required fields and overrides. The reader already supplies the
/// defaults. Comparing both sides this way makes a reset a field deletion,
/// preserving independent edits and undo on older, fully populated records.
fn event_fields(event: &editing::Event) -> Fields {
    static DEFAULTS: std::sync::LazyLock<Fields> = std::sync::LazyLock::new(|| {
        let event = editing::Event::new(editing::EventId(String::new()), editing::ClassLabel(String::new()), 0.);
        let mut fields = fields_of(&event);
        for name in ["id", "class", "at"] {
            fields.remove(name);
        }
        fields
    });
    let mut fields = fields_of(event);
    fields.retain(|name, value| DEFAULTS.get(name) != Some(value));
    fields
}

fn point_fields(point: &curve::Point) -> Fields {
    let mut fields = Fields::from([
        ("at".into(), LoroValue::Double(point.at)),
        ("value".into(), LoroValue::Double(point.value)),
    ]);
    if point.shape != curve::Shape::Linear {
        fields.insert("shape".into(), json(&point.shape));
    }
    if point.tension != 0. {
        fields.insert("tension".into(), LoroValue::Double(point.tension));
    }
    fields
}

fn edit_event_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .editing
        .groups()
        .iter()
        .flat_map(|group| {
            group
                .events
                .iter()
                .map(move |event| (format!("{}/{}", group.id.0, event.id.0), event_fields(event)))
        })
        .collect()
}

fn edit_zone_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .editing
        .groups()
        .iter()
        .flat_map(|group| {
            group
                .zones
                .iter()
                .map(move |zone| (format!("{}/{}", group.id.0, zone.id.0), fields_of(zone)))
        })
        .collect()
}

fn read_items(doc: &LoroDoc) -> Vec<Item> {
    let LoroValue::Map(items) = doc.get_map(ITEMS).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    items.iter().filter_map(|(key, fields)| item_of(doc, key, fields)).collect()
}

/// The item at `key` of the items map, from its value; `None` when it isn't
/// one (a merge left it unreadable).
fn item_of(doc: &LoroDoc, key: &str, fields: &LoroValue) -> Option<Item> {
    let LoroValue::Map(fields) = fields else { return None };
    let mut item = item_header(key, fields)?;
    if let Some(LoroValue::Map(data)) = fields.get(DATA) {
        if let Some(LoroValue::String(source)) = fields.get(INITIAL_MIDI) {
            let LoroValue::Map(initial) = doc.get_map(MIDI_SOURCES).get(source.as_str())?.into_value().ok()? else {
                return None;
            };
            item.data = kind_data(&initial);
            for (key, value) in data.iter() {
                if let Some(value) = kind_value(value) {
                    item.data.insert(key.clone(), value);
                } else if matches!(value, LoroValue::Null) {
                    item.data.remove(key);
                }
            }
        } else {
            item.data = kind_data(data);
        }
    }
    item.takes = takes_of(fields);
    Some(item)
}

/// The fields compared by `write_record`. A nudge needs the stored fades
/// but can skip decoding every MIDI note and alternate take.
fn item_header(key: &str, fields: &loro::LoroMapValue) -> Option<Item> {
    Some(Item {
        id: ItemId(key.parse().ok()?),
        track: TrackId(number(fields, "track")? as u64),
        kind: text(fields, "kind")?,
        position: number(fields, "position")?,
        length: number(fields, "length")?,
        offset: number(fields, "offset").unwrap_or(0.0),
        rate: number(fields, "rate").unwrap_or(1.0),
        fade_in: Fade {
            shape: field(fields, "fade_in_shape").unwrap_or_default(),
            curve: number(fields, "fade_in_curve").unwrap_or(0.0),
            ..Fade::linear(number(fields, "fade_in").unwrap_or(0.0))
        },
        fade_out: Fade {
            shape: field(fields, "fade_out_shape").unwrap_or_default(),
            curve: number(fields, "fade_out_curve").unwrap_or(0.0),
            ..Fade::linear(number(fields, "fade_out").unwrap_or(0.0))
        },
        muted: flag(fields, "muted"),
        data: KindData::new(),
        lane: number(fields, "lane").map(|lane| comping::LaneId(lane as u64)),
        takes: Vec::new(),
        timebase: field(fields, "timebase").unwrap_or_default(),
        beats: field(fields, "beats").unwrap_or_default(),
        ruler: field(fields, "ruler").unwrap_or_default(),
        snap_offset: number(fields, "snap_offset").unwrap_or(0.0),
        locked: flag(fields, "locked"),
        group: number(fields, "group").map(|group| group as u32),
        loop_source: flag(fields, "loop_source"),
        reversed: flag(fields, "reversed"),
        pitch: number(fields, "pitch").unwrap_or(0.0),
        preserve_pitch: !matches!(fields.get("preserve_pitch"), Some(LoroValue::Bool(false))),
        stretch_markers: parts::value_in(fields, "stretch_markers")
            .and_then(|markers| read_record(&markers))
            .unwrap_or_default(),
        color: number(fields, "color").map(|color| color as u32),
        name: text(fields, "name").unwrap_or_default(),
        notes: text(fields, "notes").unwrap_or_default(),
    })
}

/// An item's takes: those of an older document, with what's been written
/// since ([`OWN_TAKE`]) laid over them.
fn takes_of(fields: &loro::LoroMapValue) -> Vec<item::Take> {
    let mut takes: Vec<item::Take> = fields.get(TAKES).and_then(read_record).unwrap_or_default();
    let own: Vec<(&str, &LoroValue)> = fields
        .iter()
        .filter_map(|(key, value)| Some((key.strip_prefix(OWN_TAKE)?, value)))
        .collect();
    let mut ids: BTreeMap<u64, &str> = takes.iter().map(|take| (take.lane.0, OLDER)).collect();
    for (lane, there) in own.iter().filter_map(|(key, there)| Some((key.parse().ok()?, *there))) {
        takes.retain(|take| take.lane.0 != lane);
        ids.remove(&lane);
        if let LoroValue::String(id) = there {
            ids.insert(lane, id.as_str());
            takes.push(item::Take::new(comping::LaneId(lane), 0.0, KindData::new()));
        }
    }
    for (key, value) in own {
        let mut parts = key.splitn(3, '/');
        let (Some(lane), Some(id), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(lane) = lane.parse::<u64>() else { continue };
        // What's left of a take that isn't there any more is passed over.
        let take = takes.iter_mut().find(|take| take.lane.0 == lane);
        let Some(take) = take.filter(|_| ids.get(&lane) == Some(&id)) else {
            continue;
        };
        match name {
            ".offset" => take.offset = as_number(value).unwrap_or(0.0),
            ".color" => take.color = read_record(value).unwrap_or_default(),
            ".rating" => take.rating = read_record(value).unwrap_or_default(),
            ".markers" => take.markers = read_record(value).unwrap_or_default(),
            name => match kind_value(value) {
                Some(value) => {
                    take.data.insert(name.into(), value);
                }
                None => {
                    take.data.remove(name);
                }
            },
        }
    }
    takes
}

/// `take` as the facts [`takes_of`] reads, by name.
fn take_fields(take: &item::Take) -> BTreeMap<String, LoroValue> {
    let mut fields: BTreeMap<String, LoroValue> = take.data.iter().map(|(name, value)| (name.clone(), loro_value(value))).collect();
    fields.insert(".offset".into(), LoroValue::Double(take.offset));
    if let Some(color) = &take.color {
        fields.insert(".color".into(), json(color));
    }
    if let Some(rating) = &take.rating {
        fields.insert(".rating".into(), json(rating));
    }
    if !take.markers.is_empty() {
        fields.insert(".markers".into(), json(&take.markers));
    }
    fields
}

/// Write what of `item`'s takes differs from `was` into its `record`; `peer`
/// is the copy writing.
fn write_takes(record: &LoroMap, was: &[item::Take], item: &Item, peer: u64) -> LoroResult<()> {
    if was == item.takes {
        return Ok(());
    }
    let LoroValue::Map(held) = record.get_value() else {
        unreachable!("a map's value is a map")
    };
    for take in &item.takes {
        let lane = format!("{OWN_TAKE}{}", take.lane.0);
        let before = was.iter().find(|was| was.lane == take.lane);
        let id = match (before, held.get(&lane)) {
            (Some(_), Some(LoroValue::String(id))) => id.to_string(),
            (Some(_), _) => OLDER.to_owned(),
            (None, _) => {
                let id = if take.data == item.data && take.offset == item.offset {
                    OWN_CONTENT.to_owned()
                } else {
                    // The first this copy hasn't used on this lane.
                    (1..)
                        .map(|n| format!("{peer:x}.{n}"))
                        .find(|id| !held.keys().any(|key| key.starts_with(&format!("{lane}/{id}/"))))
                        .expect("a lane has fewer takes")
                };
                record.insert(&lane, id.as_str())?;
                id
            }
        };
        let (old, new) = (before.map(take_fields).unwrap_or_default(), take_fields(take));
        for (name, value) in new.iter().filter(|(name, value)| old.get(*name) != Some(*value)) {
            record.insert(&format!("{lane}/{id}/{name}"), value.clone())?;
        }
        for name in old.keys().filter(|name| !new.contains_key(*name)) {
            record.insert(&format!("{lane}/{id}/{name}"), LoroValue::Null)?;
        }
    }
    for gone in was.iter().filter(|was| item.takes.iter().all(|take| take.lane != was.lane)) {
        let lane = format!("{OWN_TAKE}{}", gone.lane.0);
        record.insert(&lane, LoroValue::Null)?;
        let own = format!("{lane}/");
        for key in held.keys().filter(|key| key.starts_with(&own)) {
            record.delete(key)?;
        }
    }
    Ok(())
}

/// A field holding a value of its own (a shape, a ruler, a list), or
/// `None` when it's missing or a merge left it unreadable.
fn field<T: DeserializeOwned>(fields: &loro::LoroMapValue, name: &str) -> Option<T> {
    read_record(fields.get(name)?)
}

/// An item's data: its chart's words put together, and said to be
/// [`MERGED`](chart::MERGED) when they and its MIDI aren't what anyone wrote.
fn kind_data(data: &loro::LoroMapValue) -> KindData {
    let mut read: KindData = data
        .iter()
        .filter(|(name, _)| *name != CHART_WRITTEN)
        .filter_map(|(name, value)| Some((name.clone(), kind_value(value)?)))
        .collect();
    if let Some(LoroValue::List(words)) = data.get(chart::SOURCE) {
        let text: String = words
            .iter()
            .filter_map(|word| match word {
                LoroValue::String(word) => Some(word.as_str()),
                _ => None,
            })
            .collect();
        read.insert(chart::SOURCE.into(), KindValue::Text(text));
        if data.get(CHART_WRITTEN) != Some(&written(&read)) {
            read.insert(chart::MERGED.into(), KindValue::Flag(true));
        }
    }
    read
}

/// Beside a chart's words: a number for the item's data as someone last wrote
/// it, all of it. Another once two people's writing has been joined.
const CHART_WRITTEN: &str = "chart:written";

fn written(data: &KindData) -> LoroValue {
    let number = data
        .iter()
        .flat_map(|(name, value)| {
            let value = match value {
                KindValue::Flag(flag) => vec![u8::from(*flag)],
                KindValue::Number(number) => number.to_bits().to_le_bytes().to_vec(),
                KindValue::Text(text) => text.clone().into_bytes(),
            };
            name.bytes().chain([0]).chain(value).chain([0])
        })
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    LoroValue::I64(number.cast_signed())
}

/// A chart's text kept word by word, so two people writing in two places of
/// it both keep their change, and in one place one of them does.
fn write_words(data: &LoroMap, text: &str) -> LoroResult<()> {
    let list = match data
        .get(chart::SOURCE)
        .and_then(|value| value.into_container().ok()?.into_movable_list().ok())
    {
        Some(list) => list,
        None => data.insert_container(chart::SOURCE, LoroMovableList::new())?,
    };
    let old: Vec<String> = list
        .to_vec()
        .into_iter()
        .map(|word| word.into_string().map(|word| word.to_string()).unwrap_or_default())
        .collect();
    for change in word_merge::changes(&old, &word_merge::words(text)).into_iter().rev() {
        let both = change.at.len().min(change.new.len());
        if change.at.len() > both {
            list.delete(change.at.start + both, change.at.len() - both)?;
        }
        for (n, word) in change.new.iter().enumerate().skip(both) {
            list.insert(change.at.start + n, *word)?;
        }
        for (n, word) in change.new[..both].iter().enumerate() {
            list.set(change.at.start + n, *word)?;
        }
    }
    Ok(())
}

fn kind_value(value: &LoroValue) -> Option<KindValue> {
    Some(match value {
        LoroValue::Bool(flag) => KindValue::Flag(*flag),
        LoroValue::Double(number) => KindValue::Number(*number),
        LoroValue::I64(number) => KindValue::Number(*number as f64),
        LoroValue::String(text) => KindValue::Text(text.to_string()),
        _ => return None,
    })
}

fn loro_value(value: &KindValue) -> LoroValue {
    match value {
        KindValue::Flag(flag) => LoroValue::Bool(*flag),
        KindValue::Number(number) => LoroValue::Double(*number),
        KindValue::Text(text) => LoroValue::from(text.as_str()),
    }
}

/// An owner as the document keys its comping: `track:3`, `item:9`.
fn owner_key(owner: project::lanes::Owner) -> String {
    match owner {
        project::lanes::Owner::Track(track) => format!("track:{}", track.0),
        project::lanes::Owner::Item(item) => format!("item:{}", item.0),
    }
}

fn owner(key: &str) -> Option<project::lanes::Owner> {
    let (kind, id) = key.split_once(':')?;
    let id: u64 = id.parse().ok()?;
    match kind {
        "track" => Some(project::lanes::Owner::Track(TrackId(id))),
        "item" => Some(project::lanes::Owner::Item(ItemId(id))),
        _ => None,
    }
}

// ── writing ─────────────────────────────────────────────────────────────

/// Both sides must select the same records when the track list is
/// unchanged. A master move has none, a strip move just its own. Adding,
/// removing or renaming tracks still compares the complete records.
fn track_records(project: &ProjectState, other: &ProjectState) -> BTreeMap<String, Fields> {
    // The other project's tracks by id, when the lists differ: a track is
    // written when its own record does, not when any track's does (each of
    // them turned into fields was 5 ms of every rename in a large song).
    let theirs: Option<std::collections::HashMap<TrackId, &track::Track>> =
        (project.tracks != other.tracks).then(|| other.tracks.all().iter().map(|track| (track.id, track)).collect());
    project
        .tracks
        .all()
        .iter()
        .filter(|track| {
            let id = track.id;
            theirs.as_ref().is_some_and(|theirs| theirs.get(&id) != Some(track))
                || project.mixer.strip(id) != other.mixer.strip(id)
                || project.mixer.look(id) != other.mixer.look(id)
                || project.mixer.ports(id) != other.mixer.ports(id)
                || project.routing.parent_send(id) != other.routing.parent_send(id)
                || project.timebases.track(id) != other.timebases.track(id)
        })
        .map(|track| {
            let record = TrackRecord {
                name: track.name.clone(),
                parent: track.parent,
                strip: project.mixer.strip(track.id),
                look: project.mixer.look(track.id),
                parent_send: project.routing.parent_send(track.id),
                timebase: project.timebases.track(track.id),
                edit_locked: track.edit_locked,
                kind: track.kind.map(|kind| kind.word().to_owned()),
                height: track.height,
            };
            let ports = project.mixer.ports(track.id);
            let fields = if *ports == TrackPorts::default() {
                fields_of(&record)
            } else {
                fields_of(&with_ports(&record, ports))
            };
            (track.id.0.to_string(), fields)
        })
        .collect()
}

/// How many of [`item_fields`] say where an item is: of two people moving
/// one, one's place stands whole (`together`).
const PLACE: usize = 4;

fn item_fields(item: &Item) -> Vec<(&'static str, LoroValue)> {
    vec![
        // Its place ([`PLACE`]).
        ("track", LoroValue::I64(item.track.0 as i64)),
        ("position", LoroValue::Double(item.position)),
        ("lane", item.lane.map_or(LoroValue::Null, |lane| LoroValue::I64(lane.0 as i64))),
        ("beats", json(&item.beats)),
        ("kind", LoroValue::from(item.kind.as_str())),
        ("length", LoroValue::Double(item.length)),
        ("offset", LoroValue::Double(item.offset)),
        ("rate", LoroValue::Double(item.rate)),
        ("fade_in", LoroValue::Double(item.fade_in.seconds)),
        ("fade_out", LoroValue::Double(item.fade_out.seconds)),
        ("muted", LoroValue::Bool(item.muted)),
        ("fade_in_shape", json(&item.fade_in.shape)),
        ("fade_in_curve", LoroValue::Double(item.fade_in.curve)),
        ("fade_out_shape", json(&item.fade_out.shape)),
        ("fade_out_curve", LoroValue::Double(item.fade_out.curve)),
        ("timebase", json(&item.timebase)),
        ("ruler", json(&item.ruler)),
        ("snap_offset", LoroValue::Double(item.snap_offset)),
        ("locked", LoroValue::Bool(item.locked)),
        (
            "group",
            item.group.map_or(LoroValue::Null, |group| LoroValue::I64(i64::from(group))),
        ),
        ("loop_source", LoroValue::Bool(item.loop_source)),
        ("reversed", LoroValue::Bool(item.reversed)),
        ("pitch", LoroValue::Double(item.pitch)),
        ("preserve_pitch", LoroValue::Bool(item.preserve_pitch)),
        // One value: two people moving markers of one item at once keep the later edit whole.
        ("stretch_markers", json(&item.stretch_markers)),
        (
            "color",
            item.color.map_or(LoroValue::Null, |color| LoroValue::I64(i64::from(color))),
        ),
        ("name", LoroValue::from(item.name.as_str())),
        ("notes", LoroValue::from(item.notes.as_str())),
    ]
}

fn json(value: &impl Serialize) -> LoroValue {
    to_loro(&serde_json::to_value(value).expect("our own values serialize"))
}

/// New slices need only the four required fields and overrides of the
/// reader's defaults. On existing records a reset must still be written,
/// so it wins over the earlier value and can be undone independently.
fn write_record(
    map: &LoroMap,
    key: &str,
    before: Option<Vec<(&'static str, LoroValue)>>,
    after: Vec<(&'static str, LoroValue)>,
) -> LoroResult<LoroMap> {
    let record = match (&before, map.get(key).and_then(|value| value.into_container().ok()?.into_map().ok())) {
        (Some(_), Some(record)) => record,
        _ => map.insert_container(key, LoroMap::new())?,
    };
    static DEFAULTS: std::sync::LazyLock<Vec<(&str, LoroValue)>> =
        std::sync::LazyLock::new(|| item_fields(&Item::new(ItemId(0), TrackId(0), "", 0., 1.)));
    let previous = before.as_deref().unwrap_or(&DEFAULTS);
    for (n, (name, value)) in after.into_iter().enumerate() {
        let required = matches!(name, "track" | "kind" | "position" | "length");
        if (before.is_none() && required) || previous[n].1 != value {
            if before.is_some() && parts::is_by_parts(name) && record.get(name).is_some() {
                parts::write(&record, name, &value)?;
            } else {
                record.insert(name, value)?;
            }
        }
    }
    Ok(record)
}

/// Store the difference between two projects. No action is named here.
/// Only what changed is written, one field per fact, so edits by
/// different people to different fields all survive a merge.
pub fn write(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    write_changed(doc, before, after, &before.changed_items(after))
}

fn write_changed(doc: &LoroDoc, before: &ProjectState, after: &ProjectState, changed: &[ItemId]) -> LoroResult<()> {
    // Each part compared before it's written: an edit to one item writes
    // that item, and turns no other part into Loro's values to find out
    // it didn't change (an item moved was 15 ms of writing nothing).
    let tracks_changed = before.tracks != after.tracks
        || before.mixer != after.mixer
        || before.routing != after.routing
        || before.timebases != after.timebases;
    let first = doc.get_map(TRACKS).is_empty();
    if tracks_changed || first {
        write_records(&doc.get_map(TRACKS), &track_records(before, after), &track_records(after, before))?;
    }
    if before.tracks != after.tracks || first {
        write_order(
            &doc.get_movable_list(ORDER),
            &after.tracks.all().iter().map(|track| track.id.0.to_string()).collect::<Vec<_>>(),
        )?;
    }
    if !changed.is_empty() {
        write_items(doc, before, after, changed)?;
    }

    let song = doc.get_map(SONG);
    if before.tempo != after.tempo || song.get(TEMPO).is_none() && after.tempo != TempoMap::default() {
        let tempo = to_loro(&serde_json::to_value(&after.tempo).expect("a tempo map serializes"));
        if song.get(TEMPO).is_some() {
            parts::write(&song, TEMPO, &tempo)?;
        } else {
            song.insert(TEMPO, tempo)?;
        }
    }
    if before.recording != after.recording {
        song.insert(
            RECORDING,
            to_loro(&serde_json::to_value(after.recording).expect("recording settings serialize")),
        )?;
    }
    if before.timebases.project != after.timebases.project {
        song.insert(TIMEBASE, json(&after.timebases.project))?;
    }
    if before.marks.lanes() != after.marks.lanes() {
        song.insert(
            RULER_LANES,
            to_loro(&serde_json::to_value(after.marks.lanes()).expect("names serialize")),
        )?;
    }
    if before.mixer.master != after.mixer.master {
        let master = doc.get_map(MASTER);
        let had = (!master.is_empty()).then(|| fields_of(&before.mixer.master));
        write_fields(&master, had.as_ref(), &fields_of(&after.mixer.master))?;
    }
    if before.marks != after.marks {
        let markers = |marks: &Marks| keyed(marks.markers().iter().map(|marker| (marker.id.0, marker)));
        write_records(&doc.get_map(MARKERS), &markers(&before.marks), &markers(&after.marks))?;
        let regions = |marks: &Marks| keyed(marks.regions().iter().map(|region| (region.id.0, region)));
        write_records(&doc.get_map(REGIONS), &regions(&before.marks), &regions(&after.marks))?;
    }
    if before.routing != after.routing {
        let sends = |project: &ProjectState| keyed(project.routing.sends().iter().map(|send| (send.id.0, send)));
        write_records(&doc.get_map(SENDS), &sends(before), &sends(after))?;
    }
    if before.effects != after.effects {
        write_chains(doc, before, after)?;
    }
    if before.automation != after.automation {
        // Those the edit left alone turn into no records: a song has
        // thousands of points, and a ride writes a few of one's.
        let touched = |project: &ProjectState, other: &ProjectState| -> Vec<Envelope> {
            let edited = |envelope: &&Envelope| other.automation.get(envelope.id) != Some(*envelope);
            project.automation.envelopes().iter().filter(edited).cloned().collect()
        };
        let (was, is) = (touched(before, after), touched(after, before));
        // An envelope's record without its points; its points records of their own.
        let envelopes = |of: &[Envelope]| -> BTreeMap<String, Fields> {
            of.iter()
                .map(|envelope| {
                    let mut fields = fields_of(envelope);
                    fields.remove("points");
                    fields.remove("point_ids");
                    (envelope.id.0.to_string(), fields)
                })
                .collect()
        };
        let from_before = envelopes_from_before(doc);
        // A new envelope with a gone one's number has none of its points.
        let edits = doc.get_map(POINT_EDITS);
        if !edits.is_empty() {
            let is_new = |id: u64| {
                let id = automation::EnvelopeId(id);
                before.automation.get(id).is_none() && after.automation.get(id).is_some()
            };
            let of_new = |key: &str| key.split_once('/').and_then(|(id, _)| id.parse().ok()).is_some_and(is_new);
            let old: Vec<String> = edits.keys().filter(|key| of_new(key.as_str())).map(|key| key.to_string()).collect();
            for key in old {
                edits.delete(&key)?;
            }
        }
        write_records(&doc.get_map(ENVELOPES), &envelopes(&was), &envelopes(&is))?;
        let points = |of: &[Envelope]| -> BTreeMap<String, Fields> {
            of.iter()
                .flat_map(|envelope| {
                    envelope
                        .identified()
                        .map(move |(point, at)| (format!("{}/{}", envelope.id.0, point.0), point_fields(at)))
                })
                .collect()
        };
        let (mut had, mut has) = (points(&was), points(&is));
        if !from_before.is_empty() {
            let of_old = |key: &str| key.split_once('/').is_some_and(|(envelope, _)| from_before.contains(envelope));
            let (mut old_had, mut old_has) = (BTreeMap::new(), BTreeMap::new());
            for (all, old) in [(&mut had, &mut old_had), (&mut has, &mut old_has)] {
                old.extend(
                    all.iter()
                        .filter(|(key, _)| of_old(key))
                        .map(|(key, point)| (key.clone(), point.clone())),
                );
                all.retain(|key, _| !of_old(key));
            }
            // One that's gone takes its points with it, in its own record.
            let still = |key: &str| {
                let envelope = key.split_once('/').and_then(|(envelope, _)| envelope.parse().ok());
                envelope.is_some_and(|envelope| after.automation.get(automation::EnvelopeId(envelope)).is_some())
            };
            old_had.retain(|key, _| still(key));
            write_point_edits(doc, &old_had, &old_has)?;
        }
        write_records(&doc.get_map(ENVELOPE_POINTS), &had, &has)?;
        let modes = |project: &ProjectState| -> BTreeMap<String, Fields> {
            project
                .automation
                .modes()
                .iter()
                .map(|owned| {
                    let key = match owned.owner {
                        automation::ModeOwner::Track(track) => track.0.to_string(),
                        automation::ModeOwner::Master => "master".into(),
                    };
                    (key, fields_of(&owned))
                })
                .collect()
        };
        write_records(&doc.get_map(AUTOMATION_MODES), &modes(before), &modes(after))?;
    }
    // An owner's lanes, its comps, its record lane and its choice: one
    // field each, so a rename and a swipe by two people both survive.
    let compings = |project: &ProjectState, other: &ProjectState| -> BTreeMap<String, Fields> {
        project
            .compings
            .all()
            .iter()
            .filter(|owned| other.compings.get(owned.owner) != Some(&owned.comping))
            .map(|owned| (owner_key(owned.owner), fields_of(&owned.comping)))
            .collect()
    };
    if before.compings != after.compings {
        write_records(&doc.get_map(COMPINGS), &compings(before, after), &compings(after, before))?;
    }
    if before.groups != after.groups {
        let groups = |project: &ProjectState| keyed(project.groups.all().map(|(id, group)| (u64::from(id.0), group)));
        write_records(&doc.get_map(GROUPS), &groups(before), &groups(after))?;
    }
    if before.snapshots != after.snapshots {
        let snapshots = |project: &ProjectState| keyed(project.snapshots.all().map(|(id, snapshot)| (id.0, snapshot)));
        write_records(&doc.get_map(SNAPSHOTS), &snapshots(before), &snapshots(after))?;
        write_order(
            &doc.get_movable_list(SNAPSHOT_ORDER),
            &after.snapshots.all().map(|(id, _)| id.0.to_string()).collect::<Vec<_>>(),
        )?;
        // The master's under 0, which no track has.
        let safes = |project: &ProjectState| {
            keyed(project.snapshots.safes().iter().map(|safe| match safe.strip {
                mixer::StripId::Track(track) => (track.0, safe),
                mixer::StripId::Master(_) => (0, safe),
            }))
        };
        write_records(&doc.get_map(RECALL_SAFES), &safes(before), &safes(after))?;
    }
    let settings = |project: &ProjectState| project.mixer.settings();
    // One set as its track went, on two devices, reads as none until a new
    // track takes the number: taken out as tracks change.
    let stale = before.tracks != after.tracks
        && song
            .get(MIXING)
            .and_then(|value| read_record::<mixer::Settings>(&value.into_value().ok()?))
            .is_some_and(|kept| kept.reference != after.mixer.reference);
    if stale || settings(before) != settings(after) || song.get(MIXING).is_none() && settings(after) != mixer::Settings::default() {
        song.insert(MIXING, to_loro(&serde_json::to_value(settings(after)).expect("settings serialize")))?;
    }
    if before.groups.ganging != after.groups.ganging || song.get(GANGING).is_none() && !after.groups.ganging {
        song.insert(GANGING, after.groups.ganging)?;
    }
    if before.snapshots.head != after.snapshots.head || song.get(SNAPSHOT_HEAD).is_none() && after.snapshots.head.is_some() {
        song.insert(
            SNAPSHOT_HEAD,
            to_loro(&serde_json::to_value(after.snapshots.head).expect("an id serializes")),
        )?;
    }
    // The mix as it was, to go back to: read again after another's edit,
    // the compare is still on.
    if before.snapshots.comparing != after.snapshots.comparing {
        song.insert(
            SNAPSHOT_COMPARING,
            to_loro(&serde_json::to_value(&after.snapshots.comparing).expect("a snapshot serializes")),
        )?;
    }
    // Edit groups: a group's fields one per fact, each event and zone a
    // record of its own (thousands a song), so two people marking two
    // events both keep their change.
    if before.editing != after.editing {
        write_records(&doc.get_map(EDIT_GROUPS), &edit_group_records(before), &edit_group_records(after))?;
        write_order(
            &doc.get_movable_list(EDIT_GROUP_ORDER),
            &after
                .editing
                .groups()
                .iter()
                .map(|group| group.id.0.to_string())
                .collect::<Vec<_>>(),
        )?;
        write_records(&doc.get_map(EDIT_EVENTS), &edit_event_records(before), &edit_event_records(after))?;
        write_records(&doc.get_map(EDIT_ZONES), &edit_zone_records(before), &edit_zone_records(after))?;
        write_judged(doc, before, after)?;
    }
    write_lighting(doc, before, after)?;
    write_extras(doc, before, after)
}

fn write_items(doc: &LoroDoc, before: &ProjectState, after: &ProjectState, changed: &[ItemId]) -> LoroResult<()> {
    let items = doc.get_map(ITEMS);
    for item in changed.iter().filter_map(|id| after.items.get(*id)) {
        let was = before.items.get(item.id);
        let key = item.id.0.to_string();
        // What the record itself says: read, an item whose fades don't fit it
        // is made to ([`Items::from_items`]), and what that changed is
        // written with whatever else does.
        let raw = was.and_then(|_| {
            let record = items.get(&key)?.into_container().ok()?.into_map().ok()?;
            let LoroValue::Map(fields) = record.get_value() else { return None };
            item_header(&key, &fields)
        });
        let record = write_record(&items, &key, raw.as_ref().or(was).map(item_fields), item_fields(item))?;
        let data = match (was, record.get(DATA).and_then(|value| value.into_container().ok()?.into_map().ok())) {
            (Some(_), Some(data)) => data,
            _ => record.insert_container(DATA, LoroMap::new())?,
        };
        write_takes(&record, was.map_or(&[], |was| &was.takes), item, doc.peer_id())?;
        // Splitting a drum performance can otherwise create tens of
        // thousands of map operations on the window thread. The original
        // and each split must remain independent even after a deletion.
        if was.is_none() && item.kind == "midi" && item.data.len() >= 512 && !item.data.contains_key(chart::SOURCE) {
            // Both halves initially play the same notes. Reuse only a
            // pristine source. Each half gets its own map of later edits.
            let source = before.items.all().iter().filter(|old| old.data.shares(&item.data)).find_map(|old| {
                let other = items.get(&old.id.0.to_string())?.into_container().ok()?.into_map().ok()?;
                let edits = other.get(DATA)?.into_container().ok()?.into_map().ok()?;
                if !edits.is_empty() {
                    return None;
                }
                other.get(INITIAL_MIDI)?.into_value().ok()
            });
            let source = if let Some(source) = source {
                source
            } else {
                // Container ids are unique across peers and item id reuse.
                let key = record.id().to_string();
                let initial = item
                    .data
                    .iter()
                    .map(|(key, v)| (key.clone(), loro_value(v)))
                    .collect::<std::collections::HashMap<_, _>>();
                doc.get_map(MIDI_SOURCES).insert(&key, LoroValue::from(initial))?;
                LoroValue::from(key)
            };
            record.insert(INITIAL_MIDI, source)?;
            continue;
        }
        let old = was.map(|was| &was.data);
        if old == Some(&item.data) {
            continue;
        }
        let based = record.get(INITIAL_MIDI).is_some();
        for (name, value) in &item.data {
            if old.is_some_and(|old| old.get(name) == Some(value)) || name == chart::MERGED {
                continue;
            }
            match value {
                KindValue::Text(text) if name == chart::SOURCE => write_words(&data, text)?,
                _ => data.insert(name, loro_value(value))?,
            }
        }
        // The chart written whole, its MIDI with its words.
        if matches!(item.data.get(chart::SOURCE), Some(KindValue::Text(_)))
            && !item.data.contains_key(chart::MERGED)
            && old != Some(&item.data)
        {
            data.insert(CHART_WRITTEN, written(&item.data))?;
        }
        for name in old
            .into_iter()
            .flat_map(|old| old.keys())
            .filter(|name| !item.data.contains_key(*name) && *name != chart::MERGED)
        {
            if based {
                data.insert(name, LoroValue::Null)?;
            } else {
                data.delete(name)?;
            }
        }
    }
    for &gone in changed.iter().filter(|id| after.items.get(**id).is_none()) {
        items.delete(&gone.0.to_string())?;
    }
    Ok(())
}

/// Make the order list hold `ids` in order, with as few moves as it takes.
fn write_order(list: &LoroMovableList, ids: &[String]) -> LoroResult<()> {
    let mut current: Vec<String> = list
        .to_vec()
        .into_iter()
        .map(|id| match id {
            LoroValue::String(id) => id.to_string(),
            _ => String::new(),
        })
        .collect();
    for at in (0..current.len()).rev() {
        if !ids.contains(&current[at]) {
            list.delete(at, 1)?;
            current.remove(at);
        }
    }
    for (to, id) in ids.iter().enumerate() {
        match current.iter().position(|other| other == id) {
            Some(from) if from == to => {}
            Some(from) => {
                list.mov(from, to)?;
                let moved = current.remove(from);
                current.insert(to, moved);
            }
            None => {
                list.insert(to, id.as_str())?;
                current.insert(to, id.clone());
            }
        }
    }
    // Two people who each put in the same one left it twice.
    if current.len() > ids.len() {
        list.delete(ids.len(), current.len() - ids.len())?;
    }
    Ok(())
}

// ── the project's effects as signal chains (beside the slots) ───────────
//
// The project's effects are `signal` chains: each
// block a record of its own (its owner, its layer and itself) keyed by its
// id, so two people editing two effects both keep their change; each
// chain's own fields (name, layers without their blocks, macros, bypass) a
// record keyed by its owner; one order for every block. A document with
// only slot records (every document before the move) reads its slots as
// flat chains, moved over on the document's first write.

/// A block as the document keeps it: whose, in which layer, and itself.
#[derive(Serialize, Deserialize)]
struct BlockRecord {
    owner: effect_chains::Owner,
    layer: String,
    block: signal::Block,
}

fn chain_key(owner: effect_chains::Owner) -> String {
    serde_json::to_string(&owner).expect("an owner serializes")
}

/// A chain's own fields: everything but its layers' blocks.
fn chain_records(chains: &[&effect_chains::OwnedChain]) -> BTreeMap<String, Fields> {
    chains
        .iter()
        .map(|owned| {
            let mut chain = owned.chain.clone();
            for layer in &mut chain.lanes {
                layer.blocks.clear();
            }
            (chain_key(owned.owner), fields_of(&chain))
        })
        .collect()
}

fn block_records(chains: &[&effect_chains::OwnedChain]) -> BTreeMap<String, Fields> {
    chains
        .iter()
        .flat_map(|owned| {
            owned.chain.lanes.iter().flat_map(move |layer| {
                layer.blocks.iter().map(move |block| {
                    let record = BlockRecord {
                        owner: owned.owner,
                        layer: layer.name.clone(),
                        block: block.clone(),
                    };
                    (block.id.clone(), fields_of(&record))
                })
            })
        })
        .collect()
}

fn block_order(chains: &effect_chains::EffectChains) -> Vec<String> {
    chains
        .chains()
        .iter()
        .flat_map(|owned| {
            owned
                .chain
                .lanes
                .iter()
                .flat_map(|layer| layer.blocks.iter().map(|block| block.id.clone()))
        })
        .collect()
}

/// The chains of `chains` that aren't in `other` as they are.
fn edited_chains<'c>(chains: &'c effect_chains::EffectChains, other: &effect_chains::EffectChains) -> Vec<&'c effect_chains::OwnedChain> {
    let edited = |owned: &&effect_chains::OwnedChain| other.chain(owned.owner) != Some(&owned.chain);
    chains.chains().iter().filter(edited).collect()
}

/// Whether a chain came or went between two sets of [`chain_records`], or has
/// other layers or modules: all that says where a block is. A macro turned
/// doesn't.
fn are_regrouped(before: &BTreeMap<String, Fields>, after: &BTreeMap<String, Fields>) -> bool {
    let same = |(was, is): (&Fields, &Fields)| was.get("lanes") == is.get("lanes");
    !before.keys().eq(after.keys()) || !before.values().zip(after.values()).all(same)
}

/// Store the difference between two sets of chains.
pub fn write_effect_chains(doc: &LoroDoc, before: &effect_chains::EffectChains, after: &effect_chains::EffectChains) -> LoroResult<()> {
    if before == after {
        return Ok(());
    }
    // The chains the edit left alone turn into no records: a song has
    // hundreds of effects, and a knob is one's.
    let (mut was, mut is) = (edited_chains(before, after), edited_chains(after, before));
    let (chains, chains_after) = (chain_records(&was), chain_records(&is));
    write_records(&doc.get_map(SIGNAL_CHAINS), &chains, &chains_after)?;
    let blocks = doc.get_map(SIGNAL_BLOCKS);
    let is_regrouped = are_regrouped(&chains, &chains_after);
    if is_regrouped {
        (was, is) = (before.chains().iter().collect(), after.chains().iter().collect());
    }
    let mut had = block_records(&was);
    if is_regrouped {
        // A block read out of a layer or a module that's gone still names it
        // in the document: written as it's read, or one made by that name now
        // would have it in every copy but this one.
        let module = |block: Option<&LoroValue>| match block {
            Some(LoroValue::Map(block)) => block.get("module").filter(|module| **module != LoroValue::Null).cloned(),
            _ => None,
        };
        for (key, fields) in &mut had {
            let Some(LoroValue::Map(held)) = blocks.get(key).map(|held| held.get_deep_value()) else {
                continue;
            };
            if let Some(layer) = held.get("layer") {
                fields.insert("layer".into(), layer.clone());
            }
            if let Some(block) = held.get("block").filter(|held| module(Some(held)) != module(fields.get("block"))) {
                fields.insert("block".into(), block.clone());
            }
        }
    }
    write_records(&blocks, &had, &block_records(&is))?;
    write_order(&doc.get_movable_list(SIGNAL_BLOCK_ORDER), &block_order(after))
}

/// The chains the document holds, kept as `EffectChains::from_parts`
/// keeps them against the owners `there` (see [`read_owned_chains`]).
pub fn read_effect_chains(doc: &LoroDoc, there: impl Fn(effect_chains::Owner) -> bool) -> effect_chains::EffectChains {
    effect_chains::EffectChains::from_parts(read_owned_chains(doc), there)
}

/// The slot records of a document written before chains (`effects`, by
/// slot id, with their order), owner by owner.
fn read_slot_records(doc: &LoroDoc) -> Vec<ChainSlots> {
    let effects: Vec<EffectRecord> = in_order(&read_list(doc, EFFECT_ORDER), read_records(doc, EFFECTS));
    let mut chains: Vec<ChainSlots> = Vec::new();
    for EffectRecord { chain, slot } in effects {
        match chains.iter_mut().find(|chains| chains.chain == chain) {
            Some(chains) => chains.slots.push(slot),
            None => chains.push(ChainSlots { chain, slots: vec![slot] }),
        }
    }
    chains
}

/// Every owner's chain as the document holds it: its chain records and
/// block records; and any slot record (a document from before chains, or
/// a slot an old copy added since) whose block the chains don't have,
/// put at the end of its owner's `Main` layer. A slot that doesn't map
/// (an effect id that isn't one) is left out.
pub fn read_owned_chains(doc: &LoroDoc) -> Vec<effect_chains::OwnedChain> {
    let mut owned = read_chain_records(doc);
    let has = |owned: &[effect_chains::OwnedChain], id: &str| {
        owned
            .iter()
            .any(|o| o.chain.lanes.iter().any(|layer| layer.blocks.iter().any(|block| block.id == id)))
    };
    for ChainSlots { chain: owner, slots } in read_slot_records(doc) {
        for slot in slots {
            let Ok(block) = effect_chains::slots::block_of(&slot) else {
                continue;
            };
            if has(&owned, &block.id) {
                continue;
            }
            let at = match owned.iter().position(|o| o.owner == owner) {
                Some(at) => at,
                None => {
                    owned.push(effect_chains::OwnedChain {
                        owner,
                        chain: effect_chains::new_chain(owner),
                    });
                    owned.len() - 1
                }
            };
            if let Some(main) = owned[at].chain.lanes.iter_mut().find(|layer| layer.name == signal::MAIN) {
                main.blocks.push(block);
            }
        }
    }
    owned
}

/// The chain records and block records alone, without the slot records.
fn read_chain_records(doc: &LoroDoc) -> Vec<effect_chains::OwnedChain> {
    let chains: Vec<(String, signal::Chain)> = read_records(doc, SIGNAL_CHAINS);
    let blocks: Vec<(String, BlockRecord)> = read_records(doc, SIGNAL_BLOCKS);
    let mut owned: Vec<effect_chains::OwnedChain> = chains
        .into_iter()
        .filter_map(|(key, chain)| {
            Some(effect_chains::OwnedChain {
                owner: serde_json::from_str(&key).ok()?,
                chain,
            })
        })
        .collect();
    for record in in_order(&read_list(doc, SIGNAL_BLOCK_ORDER), blocks) {
        let at = match owned.iter().position(|o| o.owner == record.owner) {
            Some(at) => at,
            None => {
                owned.push(effect_chains::OwnedChain {
                    owner: record.owner,
                    chain: effect_chains::new_chain(record.owner),
                });
                owned.len() - 1
            }
        };
        // One whose layer a merge took away (removed or renamed by one
        // person as another put the effect in it) is in the first.
        let lanes = &mut owned[at].chain.lanes;
        let named = lanes.iter().position(|layer| layer.name == record.layer).unwrap_or(0);
        if let Some(layer) = lanes.get_mut(named) {
            layer.blocks.push(record.block);
        }
    }
    owned
}

/// The project's effects stored as chains. A document that still holds
/// slot records is moved over on its first write: its chains written
/// whole, its slot records taken out (what they held is in the chains
/// now), so a block removed through the chains can't come back from one.
fn write_chains(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    let slots = doc.get_map(EFFECTS);
    if slots.is_empty() {
        return write_effect_chains(doc, &before.effects, &after.effects);
    }
    // Written against the chain records alone, so what came from a slot
    // record is written as a chain record.
    let stored = effect_chains::EffectChains::from_parts(read_chain_records(doc), |_| true);
    write_effect_chains(doc, &stored, &after.effects)?;
    let keys: Vec<String> = slots.keys().map(|key| key.to_string()).collect();
    for key in keys {
        slots.delete(&key)?;
    }
    let order = doc.get_movable_list(EFFECT_ORDER);
    if !order.is_empty() {
        order.delete(0, order.len())?;
    }
    Ok(())
}

#[cfg(test)]
mod signal_chains {
    use effect_chains::BlockId;
    use effect_chains::old::{ChainSlots, EffectId, FxAction, Slot};
    use effect_chains::{EffectChains, EffectsAction, Owner};
    use signal::{ChainAction, Layer, MAIN};

    use super::*;

    fn two_tracks() -> ProjectState {
        ProjectState::from_parts([Track::new(TrackId(1), "Vocal"), Track::new(TrackId(2), "Bass")], [])
    }

    fn layered() -> EffectChains {
        let slot = |n| Slot::new(BlockId(n), EffectId::new("clap:fts.eq"), "EQ");
        let fx = [
            ChainSlots {
                chain: Owner::Track(TrackId(1)),
                slots: vec![slot(1), slot(2)],
            },
            ChainSlots {
                chain: Owner::Master,
                slots: vec![slot(3)],
            },
        ];
        let project = two_tracks();
        let chains = effect_chains::slots::chains_of(&fx, |owner| match owner {
            Owner::Track(id) | Owner::Input(id) => project.tracks.get(id).is_some(),
            Owner::Item(id) => project.items.get(id).is_some(),
            Owner::Master | Owner::Monitoring | Owner::Mastering => true,
        });
        let parallel = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::AddLayer {
                layer: Layer {
                    name: "Parallel".into(),
                    ..Layer::default()
                },
                at: None,
            },
        };
        let chains = chains.apply(&parallel, |_| true).unwrap();
        let moved = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::MoveBlock {
                layer: MAIN.into(),
                block: "2".into(),
                to: 0,
                to_layer: Some("Parallel".into()),
            },
        };
        chains.apply(&moved, |_| true).unwrap()
    }

    #[test]
    fn chains_with_layers_are_stored_and_read_back() {
        let doc = LoroDoc::new();
        let chains = layered();
        write_effect_chains(&doc, &EffectChains::default(), &chains).unwrap();
        assert_eq!(read_effect_chains(&doc, |_| true), chains);
        let gone = chains
            .apply(
                &EffectsAction {
                    owner: Owner::Master,
                    action: ChainAction::RemoveBlock {
                        layer: MAIN.into(),
                        block: "3".into(),
                    },
                },
                |_| true,
            )
            .unwrap();
        write_effect_chains(&doc, &chains, &gone).unwrap();
        assert_eq!(read_effect_chains(&doc, |_| true), gone);
    }

    #[test]
    fn two_people_editing_two_blocks_both_keep_their_change() {
        let (one, other) = (LoroDoc::new(), LoroDoc::new());
        one.set_peer_id(1).unwrap();
        other.set_peer_id(2).unwrap();
        let chains = layered();
        write_effect_chains(&one, &EffectChains::default(), &chains).unwrap();
        other.import(&one.export(ExportMode::Snapshot).unwrap()).unwrap();
        let bypass = |block: &str| EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::BypassBlock {
                layer: MAIN.into(),
                block: block.into(),
                bypass: true,
            },
        };
        let wet = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::SetBlockWet {
                layer: "Parallel".into(),
                block: "2".into(),
                wet: 0.5,
            },
        };
        write_effect_chains(&one, &chains, &chains.apply(&bypass("1"), |_| true).unwrap()).unwrap();
        write_effect_chains(&other, &chains, &chains.apply(&wet, |_| true).unwrap()).unwrap();
        one.import(&other.export(ExportMode::Snapshot).unwrap()).unwrap();
        let both = read_effect_chains(&one, |_| true);
        assert!(both.block(1).unwrap().2.bypass && both.block(2).unwrap().2.wet == 0.5, "both kept");
    }

    #[test]
    fn old_slot_actions_in_a_history_are_stored_as_chains() {
        let mut old = LoroProject::new(1);
        let slot = Slot::new(BlockId(7), EffectId::new("clap:fts.comp"), "Comp");
        let actions = vec![
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vocal"),
            }
            .into(),
            FxAction::AddEffect {
                chain: Owner::Track(TrackId(1)),
                slot,
                at: None,
            }
            .into(),
            FxAction::AddEffect {
                chain: Owner::Master,
                slot: Slot::new(BlockId(8), EffectId::new("clap:fts.limit"), "Limit"),
                at: None,
            }
            .into(),
        ];
        old.execute_all(&actions).unwrap();
        let chains = read_effect_chains(&old.doc, |_| true);
        assert_eq!(chains, old.state().effects);
        assert!(old.doc.get_map(EFFECTS).is_empty(), "no slot records written");
        assert_eq!(
            chains.block(7).map(|(owner, layer, _)| (owner, layer)),
            Some((Owner::Track(TrackId(1)), MAIN))
        );
        assert_eq!(chains.block(8).map(|(owner, _, _)| owner), Some(Owner::Master));
    }
}

#[cfg(test)]
mod old_targets {
    use super::*;

    #[test]
    fn an_envelope_stored_with_its_old_target_still_loads() {
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vocal"),
            }
            .into()])
            .unwrap();
        // As a document from before the move to addresses stored it.
        let old = serde_json::json!({"id": 1, "target": {"volume": 1}, "points": [{"at": 0.0, "value": 0.5}], "visible": true});
        let record = project.doc.get_map(ENVELOPES).insert_container("1", LoroMap::new()).unwrap();
        for (name, value) in old.as_object().unwrap() {
            record.insert(name, to_loro(value)).unwrap();
        }
        let envelope = project
            .state()
            .automation
            .get(automation::EnvelopeId(1))
            .cloned()
            .expect("it loads");
        assert_eq!(envelope.target, automation::Target::Volume(TrackId(1)).address());
        assert!(envelope.visible);
    }

    /// Its points were in the envelope's own record: the first edit gives
    /// every one of them a record, not only the one edited.
    #[test]
    fn an_edit_to_an_envelope_from_before_keeps_its_other_points() {
        use automation::{AutomationAction as A, EnvelopeId, PointId};
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vocal"),
            }
            .into()])
            .unwrap();
        let points: Vec<_> = (0..4).map(|n| serde_json::json!({"at": f64::from(n), "value": 0.5})).collect();
        let target = automation::Target::Volume(TrackId(1)).address();
        for id in [1, 2] {
            let target = if id == 1 {
                target.clone()
            } else {
                automation::Target::Pan(TrackId(1)).address()
            };
            let old = serde_json::json!({"id": id, "target": target, "points": points, "visible": true});
            let record = project
                .doc
                .get_map(ENVELOPES)
                .insert_container(&id.to_string(), LoroMap::new())
                .unwrap();
            for (name, value) in old.as_object().unwrap() {
                record.insert(name, to_loro(value)).unwrap();
            }
        }
        project.doc.commit();
        let mut project = {
            let mut opened = LoroProject::new(2);
            opened.import_all(&[project.snapshot()]).unwrap();
            opened
        };
        let read = |project: &LoroProject, id: u64| -> Vec<(f64, f64)> {
            // As another copy opens it.
            let mut other = LoroProject::new(9);
            other.import_all(&[project.snapshot()]).unwrap();
            assert_eq!(other.state(), project.state());
            let state = other.state();
            let envelope = state.automation.get(EnvelopeId(id)).expect("the envelope");
            envelope.points.iter().map(|point| (point.at, point.value)).collect()
        };
        assert_eq!(read(&project, 1).len(), 4);
        project
            .execute_all(&[A::MovePoint {
                id: EnvelopeId(1),
                point: PointId(2),
                to: curve::Point::new(1.0, 0.9),
            }
            .into()])
            .unwrap();
        assert_eq!(read(&project, 1), [(0.0, 0.5), (1.0, 0.9), (2.0, 0.5), (3.0, 0.5)]);
        assert_eq!(read(&project, 2).len(), 4, "the other envelope's too");
        project
            .execute_all(&[A::DeletePoint {
                id: EnvelopeId(2),
                point: PointId(1),
            }
            .into()])
            .unwrap();
        assert_eq!(read(&project, 2), [(1.0, 0.5), (2.0, 0.5), (3.0, 0.5)]);
        assert_eq!(read(&project, 1).len(), 4);
        project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(read(&project, 2).len(), 4, "undone, all four again");

        // Two people's first edits at once: each is there, once.
        let mut other = LoroProject::new(3);
        other.import_all(&[project.snapshot()]).unwrap();
        let add = |person: u32, at: f64| -> ProjectAction {
            A::PlacePoint {
                id: EnvelopeId(2),
                point_id: PointId::of_person(person, 1),
                point: curve::Point::new(at, 0.7),
            }
            .into()
        };
        project.execute_all(&[add(1, 0.5)]).unwrap();
        other.execute_all(&[add(2, 1.5)]).unwrap();
        let (one, two) = (project.snapshot(), other.snapshot());
        project.receive(&[two]).unwrap();
        other.receive(&[one]).unwrap();
        assert_eq!(project.state(), other.state());
        assert_eq!(
            read(&project, 2).iter().map(|point| point.0).collect::<Vec<_>>(),
            [0.0, 0.5, 1.0, 1.5, 2.0, 3.0]
        );
        // One's taken back, the other's stays with the rest.
        project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(
            read(&project, 2).iter().map(|point| point.0).collect::<Vec<_>>(),
            [0.0, 1.0, 1.5, 2.0, 3.0]
        );
    }

    /// Two people on one envelope (automation 14), two copies of the
    /// document editing at once, then each importing the other's: points
    /// merge point by point.
    mod two_people {
        use super::*;
        use automation::{AutomationAction as A, Envelope, EnvelopeId, PointId};

        fn shared() -> (LoroProject, LoroProject) {
            let mut one = LoroProject::new(1);
            one.execute_all(&[
                track::TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Vocal"),
                }
                .into(),
                A::AddEnvelope {
                    envelope: Envelope {
                        points: vec![curve::Point::new(0.0, 1.0), curve::Point::new(4.0, 0.5)],
                        ..Envelope::new(EnvelopeId(1), automation::Target::Volume(TrackId(1)))
                    },
                }
                .into(),
            ])
            .unwrap();
            let mut two = LoroProject::new(2);
            two.import_all(&[one.snapshot()]).unwrap();
            (one, two)
        }

        fn merged(mut one: LoroProject, mut two: LoroProject) -> ProjectState {
            let (from_one, from_two) = (one.snapshot(), two.snapshot());
            one.import_all(&[from_two]).unwrap();
            two.import_all(&[from_one]).unwrap();
            assert_eq!(one.state(), two.state(), "both copies come out the same");
            one.state()
        }

        fn points(state: &ProjectState) -> Vec<(u64, f64, f64)> {
            let envelope = state.automation.get(EnvelopeId(1)).unwrap();
            envelope.identified().map(|(id, point)| (id.0, point.at, point.value)).collect()
        }

        #[test]
        fn sparse_points_and_events_reset_fields_on_old_records() {
            fn reset<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
                value: T,
                edited: T,
                sparse: fn(&T) -> Fields,
                count: usize,
            ) {
                let doc = LoroDoc::new();
                let record = doc.get_map("test");
                assert_eq!(sparse(&value).len(), count);
                write_fields(&record, None, &fields_of(&edited)).unwrap();
                write_fields(&record, Some(&sparse(&edited)), &sparse(&value)).unwrap();
                assert_eq!(read_record::<T>(&record.get_value()), Some(value));
            }
            let point = curve::Point::new(0., 0.);
            reset(
                point,
                curve::Point {
                    shape: curve::Shape::Bezier,
                    tension: 0.25,
                    ..point
                },
                point_fields,
                2,
            );
            let event = editing::Event::new(editing::EventId("hit".into()), editing::ClassLabel("kick".into()), 0.);
            let mut manual = event.clone();
            manual.note = "pickup".into();
            manual.velocity = Some(80);
            manual.confidence = 0.4;
            reset(event, manual, event_fields, 3);
        }

        fn pass(start: f64, value: f64) -> ProjectAction {
            A::WritePoints {
                id: EnvelopeId(1),
                points: (0..=4).map(|i| curve::Point::new(start + f64::from(i) * 0.5, value)).collect(),
            }
            .into()
        }

        #[test]
        fn a_pass_keeps_old_point_ids_and_its_own_through_undo_redo_and_reopen() {
            let (mut one, mut two) = shared();
            let old = points(&one.state());
            for copy in [&mut one, &mut two] {
                copy.execute_all(&[pass(0.5, 0.2)]).unwrap();
                let written = points(&copy.state());
                assert_eq!(written.len(), 7);
                assert_eq!(written.first(), old.first());
                assert_eq!(written.last(), old.last());
                copy.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
                assert_eq!(points(&copy.state()), old);
                copy.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap();
                assert_eq!(points(&copy.state()), written);
                let mut reopened = LoroProject::new(3);
                reopened.import_all(&[copy.snapshot()]).unwrap();
                assert_eq!(points(&reopened.state()), written);
            }
            let first = points(&one.state());
            let second = points(&two.state());
            assert!(first[1..6].iter().all(|point| second.iter().all(|other| point.0 != other.0)));
        }

        #[test]
        fn overlapping_passes_keep_the_outside_and_one_writer_inside() {
            let (mut one, mut two) = shared();
            one.execute_all(&[pass(0.5, 0.2)]).unwrap();
            two.execute_all(&[pass(1.25, 0.7)]).unwrap();
            let song = merged(one, two);
            let all = points(&song);
            let at = |time| all.iter().find(|p| p.1 == time).map(|p| p.2);
            assert_eq!(at(0.5), Some(0.2), "{all:?}");
            assert_eq!(at(3.25), Some(0.7), "{all:?}");
            let middle: Vec<_> = all.iter().filter(|p| (1.25..=2.5).contains(&p.1)).map(|p| p.2).collect();
            assert_eq!(middle, [0.7; 3], "{all:?}");
        }

        #[test]
        fn undoing_the_winning_pass_reveals_the_other_pass() {
            let (mut one, mut two) = shared();
            one.execute_all(&[pass(0.5, 0.2)]).unwrap();
            two.execute_all(&[pass(1.25, 0.7)]).unwrap();
            two.import_all(&[one.snapshot()]).unwrap();
            two.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
            assert_eq!(points(&two.state()), points(&one.state()));
        }

        #[test]
        fn separate_passes_keep_every_point_after_reopening() {
            let (mut one, mut two) = shared();
            one.execute_all(&[pass(0.5, 0.2)]).unwrap();
            two.execute_all(&[pass(5., 0.7)]).unwrap();
            let mut reopened = LoroProject::new(3);
            reopened.import_all(&[one.snapshot(), two.snapshot()]).unwrap();
            let all = points(&reopened.state());
            assert_eq!(all.iter().filter(|p| p.2 == 0.2).count(), 5);
            assert_eq!(all.iter().filter(|p| p.2 == 0.7).count(), 5);
        }

        #[test]
        fn undoing_a_pass_keeps_a_later_point_from_another_copy() {
            let (mut one, mut two) = shared();
            let first = one.execute_all(&[pass(0.5, 0.2)]).unwrap();
            two.import_all(&[first]).unwrap();
            let later = two
                .execute_all(&[A::PlacePoint {
                    id: EnvelopeId(1),
                    point_id: PointId::of_person(2, 1),
                    point: curve::Point::new(1.75, 0.8),
                }
                .into()])
                .unwrap();
            one.import_all(&[later]).unwrap();
            one.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
            let left = points(&one.state());
            assert_eq!(
                left.iter().map(|p| (p.1, p.2)).collect::<Vec<_>>(),
                [(0., 1.), (1.75, 0.8), (4., 0.5)]
            );
        }

        #[test]
        fn concurrent_point_adds_both_stay() {
            let (mut one, mut two) = shared();
            let (mine, theirs) = (PointId::of_person(1, 1), PointId::of_person(2, 1));
            one.execute_all(&[A::PlacePoint {
                id: EnvelopeId(1),
                point_id: mine,
                point: curve::Point::new(1.0, 0.8),
            }
            .into()])
                .unwrap();
            two.execute_all(&[A::PlacePoint {
                id: EnvelopeId(1),
                point_id: theirs,
                point: curve::Point::new(2.0, 0.6),
            }
            .into()])
                .unwrap();
            let state = merged(one, two);
            assert_eq!(
                points(&state),
                [(1, 0.0, 1.0), (mine.0, 1.0, 0.8), (theirs.0, 2.0, 0.6), (2, 4.0, 0.5)]
            );
        }

        #[test]
        fn a_delete_beats_a_move() {
            let (mut one, mut two) = shared();
            one.execute_all(&[A::DeletePoint {
                id: EnvelopeId(1),
                point: PointId(2),
            }
            .into()])
                .unwrap();
            two.execute_all(&[A::MovePoint {
                id: EnvelopeId(1),
                point: PointId(2),
                to: curve::Point::new(5.0, 0.25),
            }
            .into()])
                .unwrap();
            let state = merged(one, two);
            assert_eq!(points(&state), [(1, 0.0, 1.0)], "the deleted point stays deleted");
        }

        #[test]
        fn two_moves_of_one_point_keep_each_ones_change() {
            let (mut one, mut two) = shared();
            // One moves the point in time, the other changes its value.
            one.execute_all(&[A::MovePoint {
                id: EnvelopeId(1),
                point: PointId(2),
                to: curve::Point::new(6.0, 0.5),
            }
            .into()])
                .unwrap();
            two.execute_all(&[A::MovePoint {
                id: EnvelopeId(1),
                point: PointId(2),
                to: curve::Point::new(4.0, 0.2),
            }
            .into()])
                .unwrap();
            let state = merged(one, two);
            assert_eq!(
                points(&state),
                [(1, 0.0, 1.0), (2, 6.0, 0.2)],
                "the time from one, the value from the other"
            );
        }
    }

    /// A track's mode, the master's, and an envelope's point ids (out of
    /// their first order after a move) read back whole in another copy.
    #[test]
    fn track_modes_and_point_ids_read_back_in_another_copy() {
        use automation::{AutomationAction as A, Envelope, EnvelopeId, Mode, ModeOwner, PointId};
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[
                track::TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Vocal"),
                }
                .into(),
                A::AddEnvelope {
                    envelope: Envelope {
                        points: vec![curve::Point::new(0.0, 0.5), curve::Point::new(2.0, 1.0)],
                        bypassed: true,
                        ..Envelope::new(EnvelopeId(1), automation::Target::Volume(TrackId(1)))
                    },
                }
                .into(),
                A::MovePoint {
                    id: EnvelopeId(1),
                    point: PointId(1),
                    to: curve::Point::new(3.0, 0.25),
                }
                .into(),
                A::SetTrackMode {
                    owner: ModeOwner::Track(TrackId(1)),
                    mode: Mode::Latch,
                }
                .into(),
                A::SetTrackMode {
                    owner: ModeOwner::Master,
                    mode: Mode::Write,
                }
                .into(),
            ])
            .unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        let read = copy.state().automation;
        assert_eq!(read, project.state().automation);
        assert_eq!(read.get(EnvelopeId(1)).unwrap().point_ids, [PointId(2), PointId(1)]);
        assert_eq!(
            (read.mode_of(ModeOwner::Track(TrackId(1))), read.mode_of(ModeOwner::Master)),
            (Mode::Latch, Mode::Write)
        );
        // Set back to the default, the mode's record goes.
        project
            .execute_all(&[A::SetTrackMode {
                owner: ModeOwner::Master,
                mode: Mode::TrimRead,
            }
            .into()])
            .unwrap();
        let mut again = LoroProject::new(3);
        again.import_all(&[project.snapshot()]).unwrap();
        assert_eq!(again.state().automation.mode_of(ModeOwner::Master), Mode::TrimRead);
    }
}

#[cfg(test)]
mod slots_to_chains {
    use effect_chains::BlockId;
    use effect_chains::old::{EffectId, Slot};
    use effect_chains::{EffectsAction, Owner};
    use signal::{ChainAction, MAIN};

    use super::*;

    /// A document as a build from before chains stored it: a vocal track
    /// and, as slot records, an EQ (7) and a compressor (8) on it.
    fn old_document() -> LoroProject {
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vocal"),
            }
            .into()])
            .unwrap();
        put_slot(&project.doc, 7, "fts:eq");
        put_slot(&project.doc, 8, "fts:comp");
        project
    }

    /// A slot record, as an old build wrote one.
    fn put_slot(doc: &LoroDoc, id: u64, effect: &str) {
        let record = EffectRecord {
            chain: Owner::Track(TrackId(1)),
            slot: Slot::new(BlockId(id), EffectId::new(effect), effect),
        };
        let map = doc.get_map(EFFECTS);
        let row = map.insert_container(&id.to_string(), LoroMap::new()).unwrap();
        for (name, value) in fields_of(&record) {
            row.insert(&name, value).unwrap();
        }
        let order = doc.get_movable_list(EFFECT_ORDER);
        order.push(id.to_string()).unwrap();
    }

    fn ids(project: &LoroProject) -> Vec<String> {
        let state = project.state();
        state
            .effects
            .chain(Owner::Track(TrackId(1)))
            .map_or_else(Vec::new, |chain| chain.lanes[0].blocks.iter().map(|b| b.id.clone()).collect())
    }

    #[test]
    fn an_old_documents_slots_open_as_chains_and_its_first_write_moves_them_over() {
        let mut project = old_document();
        assert_eq!(ids(&project), ["7", "8"], "read as a chain, in order");
        let remove = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::RemoveBlock {
                layer: MAIN.into(),
                block: "7".into(),
            },
        };
        project.execute_all(&[remove.into()]).unwrap();
        assert!(project.doc.get_map(EFFECTS).is_empty(), "the slot records are gone");
        assert_eq!(ids(&project), ["8"], "and the removed block doesn't come back from one");
        // An old copy, still writing slots, adds one: it's merged in.
        put_slot(&project.doc, 9, "fts:gate");
        assert_eq!(ids(&project), ["8", "9"]);
    }

    /// A block record as a build from before a delay opened synced wrote it:
    /// what the block left out isn't in it.
    fn put_block(doc: &LoroDoc, id: &str, params: serde_json::Value) {
        let record = serde_json::json!({
            "owner": Owner::Track(TrackId(1)), "layer": MAIN,
            "block": {"id": id, "kind": {"signal": "delay"}, "params": params, "bypass": false},
        });
        let row = doc.get_map(SIGNAL_BLOCKS).insert_container(id, LoroMap::new()).unwrap();
        for (name, value) in fields_of(&record) {
            row.insert(&name, value).unwrap();
        }
        doc.get_movable_list(SIGNAL_BLOCK_ORDER).push(id.to_string()).unwrap();
    }

    #[test]
    fn an_old_documents_delays_keep_their_times_and_a_new_one_opens_synced() {
        let mut project = old_document();
        put_slot(&project.doc, 9, "fts:delay");
        put_block(&project.doc, "10", serde_json::json!({"1": 0.4}));
        let owner = Owner::Track(TrackId(1));
        let sync = |project: &LoroProject, id: &str| {
            let state = project.state();
            let params = &state.effects.chain(owner).unwrap().lanes[0].block(id).unwrap().params;
            (params["3"], params["4"], params["5"])
        };
        assert_eq!(sync(&project, "9"), (0.0, 0.5, 0.5), "a slot record's");
        assert_eq!(sync(&project, "10"), (0.0, 0.5, 0.5), "a block record's");
        let add = EffectsAction {
            owner,
            action: ChainAction::AddBlock {
                layer: MAIN.into(),
                block: signal::Block::signal("11", "delay"),
                at: None,
            },
        };
        project.execute_all(&[add.into()]).unwrap();
        // Through a save, all three as they were.
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        assert_eq!(sync(&copy, "9"), (0.0, 0.5, 0.5));
        assert_eq!(sync(&copy, "10"), (0.0, 0.5, 0.5));
        assert_eq!(sync(&copy, "11"), (1.0, 0.45, 0.45));
        assert_eq!(copy.state().effects, project.state().effects);
    }

    #[test]
    fn a_chain_with_two_layers_reads_back_whole_in_another_copy() {
        let mut project = old_document();
        let owner = Owner::Track(TrackId(1));
        let mut chain = effect_chains::new_chain(owner);
        chain.lanes[0].blocks.push(signal::Block::signal("7", "eq"));
        let mut wet = chain.lanes[0].clone();
        wet.name = "Wet".into();
        wet.blocks = vec![signal::Block::signal("8", "reverb")];
        chain.lanes.push(wet);
        let replace = EffectsAction {
            owner,
            action: ChainAction::ReplaceChain { chain },
        };
        project.execute_all(&[replace.into()]).unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        assert_eq!(copy.state().effects, project.state().effects);
        let layers = copy.state().effects.chain(owner).map(|chain| chain.lanes.len());
        assert_eq!(layers, Some(2));
        assert!(
            effect_chains::slots::flat_view(&copy.state().effects).chains().is_empty(),
            "a chain with layers isn't a slot list"
        );
    }
}

#[cfg(test)]
mod seen {
    use project::HistoryAction;

    use super::*;

    fn add(id: u64, name: &str) -> ProjectAction {
        track::TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }
        .into()
    }

    /// The project kept from the last read is the one a fresh read gives,
    /// whatever changed the document since: an edit, an undo and a redo,
    /// changes from another copy.
    #[test]
    fn a_kept_read_is_always_what_a_fresh_read_gives() {
        let mut here = LoroProject::new(1);
        let fresh = |copy: &LoroProject| view(&copy.doc);
        assert_eq!(here.state(), fresh(&here));
        here.execute_all(&[add(1, "Drums")]).unwrap();
        assert_eq!(here.state(), fresh(&here));
        assert_eq!(here.state().tracks.len(), 1, "read twice, the same");
        here.execute_all(&[add(2, "Bass")]).unwrap();
        here.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(here.state(), fresh(&here));
        assert_eq!(here.state().tracks.len(), 1, "undone");
        here.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap();
        assert_eq!(here.state().tracks.len(), 2, "redone");
        let mut there = LoroProject::new(2);
        there.execute_all(&[add(3, "Keys")]).unwrap();
        let theirs = there.missing_from(&here.version());
        assert_eq!(here.state().tracks.len(), 2);
        here.import_all(&[theirs]).unwrap();
        assert_eq!(here.state(), fresh(&here));
        assert_eq!(here.state().tracks.len(), 3, "the other copy's track arrived");
    }
}

#[cfg(test)]
mod items_kept {
    use item::ItemAction;
    use track::{Track, TrackAction, TrackId};

    use super::*;

    /// The project read from `copy` is what a full read of its document says.
    fn read_whole(copy: &LoroProject) {
        assert_eq!(copy.state(), view(&copy.doc), "the project kept is what the document says");
    }

    fn data(text: &str) -> KindData {
        let mut data = KindData::new();
        data.insert("source".into(), KindValue::Text(text.into()));
        data
    }

    #[test]
    fn an_item_shortened_by_one_and_faded_by_another_is_kept_and_edits_to_it_are_too() {
        const ID: ItemId = ItemId(1);
        let mut ours = LoroProject::new(1);
        let track = Track::new(TrackId(1), "Kick");
        let item = Item::new(ID, TrackId(1), "audio", 0.0, 4.0);
        ours.execute_all(&[TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()])
            .expect("a song");
        let mut theirs = LoroProject::new(2);
        theirs.import_all(&[ours.snapshot()]).expect("the song");
        let trim = |end| ItemAction::TrimItem { id: ID, start: 0.0, end };
        let fades = |fade_in, fade_out| ItemAction::SetFades { id: ID, fade_in, fade_out };
        let short = ours.execute_all(&[trim(2.0).into()]).expect("shortened");
        let faded = theirs.execute_all(&[fades(1.0, 3.0).into()]).expect("faded");
        ours.receive(&[faded]).expect("theirs, here");
        theirs.receive(&[short]).expect("ours, there");
        assert_eq!(ours.state(), theirs.state());
        let now = |copy: &LoroProject| {
            let item = copy.state().items.get(ID).cloned().expect("the item");
            (item.length, item.fade_in.seconds, item.fade_out.seconds)
        };
        assert_eq!(now(&ours), (2.0, 0.5, 1.5));
        // What it was made to is written with the next edit of it.
        for (edit, then) in [(fades(0.5, 0.0), (2.0, 0.5, 0.0)), (trim(4.0), (4.0, 0.5, 0.0))] {
            let change = ours.execute_all(&[edit.into()]).expect("an edit");
            theirs.receive(&[change]).expect("taken in");
            assert_eq!((now(&ours), now(&theirs)), (then, then));
            read_whole(&ours);
        }
    }

    #[test]
    fn dense_midi_split_and_concurrent_note_edits_survive_reopen() {
        let mut ours = LoroProject::new(1);
        let mut theirs = LoroProject::new(2);
        let mut item = Item::new(ItemId(1), TrackId(1), "midi", 0.0, 4.0);
        item.data = (0..1024).map(|i| (format!("note:{i}"), KindValue::Text(format!("{i}")))).collect();
        let initial = ours
            .execute_all(&[
                TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Drums"),
                }
                .into(),
                ItemAction::AddItem { item: item.clone() }.into(),
            ])
            .unwrap();
        let split = ours
            .execute_all(&[ItemAction::SplitItem {
                id: item.id,
                new_id: ItemId(2),
                at: 2.0,
            }
            .into()])
            .unwrap();
        assert!(split.len() < initial.len() / 2, "a split sent all the notes again");
        theirs.receive(&[initial, split]).unwrap();
        assert_eq!(theirs.state(), ours.state());
        let edit = |data| ItemAction::SetItemData { id: ItemId(2), data }.into();
        let mut left = item.data.clone();
        left.remove("note:1");
        let mut right = item.data.clone();
        right.insert("note:2".into(), KindValue::Text("edited".into()));
        let a = ours.execute_all(&[edit(left)]).unwrap();
        let b = theirs.execute_all(&[edit(right.clone())]).unwrap();
        ours.receive(&[b]).unwrap();
        theirs.receive(&[a]).unwrap();
        right.remove("note:1");
        assert_eq!(ours.state().items.get(ItemId(2)).unwrap().data, right);
        assert_eq!(ours.state().items.get(ItemId(1)).unwrap().data, item.data);
        assert_eq!(ours.state(), view(&theirs.doc));
        ours.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert!(ours.state().items.get(ItemId(2)).unwrap().data.contains_key("note:1"));
        ours.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap();
        assert_eq!(ours.state(), view(&theirs.doc));
    }

    #[test]
    fn the_items_read_once_are_kept_until_the_documents_items_change_here_or_from_another_copy() {
        let mut ours = LoroProject::new(1);
        let mut theirs = LoroProject::new(2);
        let send = |from: &mut LoroProject, actions: Vec<ProjectAction>, to: &mut LoroProject| {
            let change = from.execute_all(&actions).expect("an edit");
            to.receive(&[change]).expect("taken in");
            read_whole(from);
            read_whole(to);
        };
        send(
            &mut ours,
            vec![
                TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Kick"),
                }
                .into(),
            ],
            &mut theirs,
        );
        let item = |id: u64, at: f64| Item {
            data: data("Media/Kick.wav"),
            ..Item::new(ItemId(id), TrackId(1), "audio", at, 1.0)
        };
        send(
            &mut ours,
            vec![
                ItemAction::AddItem { item: item(1, 0.0) }.into(),
                ItemAction::AddItem { item: item(2, 1.0) }.into(),
            ],
            &mut theirs,
        );
        assert_eq!(theirs.state().items.all().len(), 2);
        // Something other than the items (a solo): the items kept, the rest read.
        send(
            &mut theirs,
            vec![
                mixer::MixerAction::SetSolo {
                    id: TrackId(1),
                    soloed: true,
                }
                .into(),
            ],
            &mut ours,
        );
        assert!(ours.state().mixer.strip(TrackId(1)).soloed);
        // An item's own field, and a field of its kind's data (a map inside it).
        send(
            &mut ours,
            vec![
                ItemAction::MoveItem {
                    id: ItemId(2),
                    track: TrackId(1),
                    position: 3.0,
                }
                .into(),
            ],
            &mut theirs,
        );
        assert_eq!(theirs.state().items.get(ItemId(2)).map(|item| item.position), Some(3.0));
        send(
            &mut theirs,
            vec![
                ItemAction::SetItemData {
                    id: ItemId(1),
                    data: data("Media/Kick 2.wav"),
                }
                .into(),
            ],
            &mut ours,
        );
        assert_eq!(
            ours.state().items.get(ItemId(1)).map(|item| item.data.clone()),
            Some(data("Media/Kick 2.wav"))
        );
        // Removed, and undone.
        send(&mut ours, vec![ItemAction::RemoveItem { id: ItemId(1) }.into()], &mut theirs);
        assert_eq!(theirs.state().items.all().len(), 1);
        send(&mut ours, vec![ProjectAction::History(HistoryAction::Undo)], &mut theirs);
        assert_eq!(theirs.state().items.all().len(), 2, "the removal undone, in both");
    }
}

#[cfg(test)]
mod items_read_again {
    use super::*;
    use item::ItemAction;

    fn keys(project: &LoroProject) -> ItemsChanged {
        project.items_changed.lock().unwrap().clone()
    }

    fn named(keys: &[&str]) -> ItemsChanged {
        ItemsChanged::Keys(keys.iter().map(|key| (*key).to_owned()).collect())
    }

    #[test]
    fn new_slice_omits_defaults_but_reset_and_undo_are_explicit() {
        let doc = LoroDoc::new();
        let map = doc.get_map(ITEMS);
        let original = Item::new(ItemId(1), TrackId(1), "audio", 0., 1.);
        let mut moved = original.clone();
        moved.position = 3.;
        moved.rate = 1.25;
        moved.preserve_pitch = false;
        let record = write_record(&map, "1", None, item_fields(&original)).unwrap();
        assert_eq!(record.len(), 4);
        let read = || item_of(&doc, "1", &record.get_deep_value()).unwrap();
        assert_eq!(read(), original);
        write_record(&map, "1", Some(item_fields(&original)), item_fields(&moved)).unwrap();
        assert_eq!(record.len(), 6);
        assert_eq!(read(), moved);
        write_record(&map, "1", Some(item_fields(&moved)), item_fields(&original)).unwrap();
        assert_eq!(read(), original);
        // A fully populated record from an older writer reads identically.
        for (key, value) in item_fields(&original) {
            record.insert(key, value).unwrap();
        }
        assert_eq!(read(), original);
    }

    fn imported_song() -> LoroProject {
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[
                track::TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Kit"),
                }
                .into(),
                ItemAction::AddItem {
                    item: Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0),
                }
                .into(),
            ])
            .unwrap();
        project
    }

    #[test]
    fn a_master_move_encodes_no_tracks_and_a_strip_move_only_its_own() {
        use mixer::{MixerAction, StripId};
        let mut host = imported_song();
        host.execute_all(&[track::TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Room"),
        }
        .into()])
            .unwrap();
        let before = host.state();
        let mut peer = host.for_window(2).unwrap();
        for (id, count) in [(StripId::MASTER, 0), (TrackId(2).into(), 1)] {
            let change = host.execute_all(&[MixerAction::SetVolume { id, gain: 0.5 }.into()]).unwrap();
            let after = host.state();
            assert_ne!(before, after);
            assert_eq!(track_records(&before, &after).len(), count);
            assert_eq!(track_records(&after, &before).len(), count);
            peer.receive(&[change]).unwrap();
            assert_eq!(peer.state(), after);
            let undo = host.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
            peer.receive(&[undo]).unwrap();
            assert_eq!(host.state(), before);
            assert_eq!(peer.state(), before);
        }
    }

    /// Whichever way they're compared, a track that is in both projects is
    /// picked in both or in neither: picked one way alone, it would be
    /// written as new over what others made of it, or taken away.
    #[test]
    fn a_change_to_the_tracks_picks_only_those_that_changed_from_both_sides() {
        use track::TrackAction;
        let mut host = imported_song();
        for id in 2..=4 {
            let track = Track::new(TrackId(id), format!("Track {id}"));
            host.execute_all(&[TrackAction::AddTrack { track }.into()]).unwrap();
        }
        let edits: [(TrackAction, &[&str], &[&str]); 4] = [
            (
                TrackAction::RenameTrack {
                    id: TrackId(2),
                    name: "Room".into(),
                },
                &["2"],
                &["2"],
            ),
            (
                TrackAction::AddTrack {
                    track: Track::new(TrackId(5), "New"),
                },
                &[],
                &["5"],
            ),
            (TrackAction::RemoveTrack { id: TrackId(3) }, &["3"], &[]),
            (
                TrackAction::MoveTrack {
                    id: TrackId(4),
                    to: 1,
                    parent: Some(TrackId(1)),
                },
                &["4"],
                &["4"],
            ),
        ];
        for (edit, was, is) in edits {
            let before = host.state();
            let mut peer = host.for_window(2).unwrap();
            let change = host.execute_all(&[edit.clone().into()]).unwrap();
            let after = host.state();
            let picked = |a, b| track_records(a, b).into_keys().collect::<Vec<_>>();
            assert_eq!(picked(&before, &after), was, "{edit:?}");
            assert_eq!(picked(&after, &before), is, "{edit:?}");
            peer.receive(&[change]).unwrap();
            assert_eq!(peer.state(), after, "{edit:?}");
        }
    }

    #[test]
    fn automation_follows_items_in_one_undo_and_remembers_the_switch() {
        use automation::{AutomationAction as A, Envelope, EnvelopeId, Target};
        let mut project = imported_song();
        let mut envelope = Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)));
        envelope.points = vec![curve::Point::new(0., 1.), curve::Point::new(0.5, 0.25), curve::Point::new(1., 1.)];
        project.execute_all(&[A::AddEnvelope { envelope }.into()]).unwrap();
        let before = project.state();
        let place = |copy| {
            ItemAction::PlaceItem {
                id: ItemId(1),
                track: TrackId(1),
                position: 2.,
                copy,
            }
            .into()
        };
        for copy in [None, Some(ItemId(2))] {
            project.execute_all(&[place(copy)]).unwrap();
            let now = project.state();
            let ride = now.automation.get(EnvelopeId(1)).unwrap();
            assert_eq!(ride.value_at(2.5), Some(0.25));
            assert_eq!(ride.value_at(0.5), Some(if copy.is_some() { 0.25 } else { 1. }));
            assert_eq!(now, view(&project.doc));
            project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
            assert_eq!(project.state(), before);
        }
        project.execute_all(&[A::SetAutomationFollowsItems { on: false }.into()]).unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        let off = copy.state();
        assert!(off.automation.leave_points);
        copy.execute_all(&[place(None)]).unwrap();
        assert_eq!(copy.state().automation, off.automation);
    }

    fn rename() -> ProjectAction {
        track::TrackAction::RenameTrack {
            id: TrackId(1),
            name: "Drums".into(),
        }
        .into()
    }

    #[test]
    fn edit_lock_name_and_notes_survive_snapshot_and_undo() {
        let mut doc = imported_song();
        let id = ItemId(1);
        let track = TrackId(1);
        doc.execute_all(&[
            ItemAction::RenameItem { id, name: "Quiet".into() }.into(),
            ItemAction::SetItemNotes {
                id,
                notes: "Keep this take".into(),
            }
            .into(),
            ItemAction::SetItemLock { id, locked: true }.into(),
            track::TrackAction::SetTrackType {
                id: track,
                kind: Some(track::TrackKind::Mixed),
            }
            .into(),
            track::TrackAction::SetTrackEditLock { id: track, locked: true }.into(),
        ])
        .unwrap();
        let saved = LoroProject::restore(3, &[doc.snapshot()]).unwrap().state();
        assert!(saved.tracks.get(track).unwrap().edit_locked);
        assert_eq!(saved.tracks.get(track).unwrap().kind, Some(track::TrackKind::Mixed));
        let clip = saved.items.get(id).unwrap();
        assert_eq!(clip.name, "Quiet");
        assert_eq!(clip.notes, "Keep this take");
        assert!(clip.locked);
        assert!(doc.execute_all(&[ItemAction::RemoveItem { id }.into()]).is_err());
        doc.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert!(!doc.state().tracks.get(track).unwrap().edit_locked);
        assert_eq!(doc.state().tracks.get(track).unwrap().kind, None);
        assert!(doc.state().items.get(id).unwrap().name.is_empty());
        doc.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap();
        assert_eq!(doc.state(), saved);
    }

    #[test]
    fn undo_depth_keeps_the_latest_steps() {
        let mut doc = imported_song();
        doc.limit_undo(2);
        for name in ["one", "two", "three"] {
            doc.execute_all(&[track::TrackAction::RenameTrack {
                id: TrackId(1),
                name: name.into(),
            }
            .into()])
                .unwrap();
        }
        assert_eq!(doc.undo_count(), 2);
        doc.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        doc.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(doc.undo_count(), 0);
    }

    #[test]
    fn faders_and_their_undo_do_not_read_unrelated_parts_on_either_copy() {
        let mut host = imported_song();
        let mut peer = LoroProject::new(2);
        peer.import_all(&[host.snapshot()]).unwrap();
        let before = host.state();
        assert_eq!(peer.state(), before);
        for id in [mixer::StripId::MASTER, TrackId(1).into()] {
            let volume = mixer::MixerAction::SetVolume { id, gain: 0.7834 };
            for action in [volume.into(), ProjectAction::History(HistoryAction::Undo)] {
                let reads = PART_READS.get();
                let bytes = host.execute_all(&[action]).unwrap();
                peer.receive(&[bytes]).unwrap();
                let local = host.state();
                assert_eq!(peer.state(), local);
                assert_eq!(PART_READS.get(), reads);
                assert_eq!(local, view(&host.doc));
                assert_eq!(local, view(&peer.doc));
            }
            assert_eq!(host.state(), before);
        }
    }

    #[test]
    fn switching_and_undoing_a_take_keeps_the_previous_item_read() {
        use comping::{CompingAction, Lane, LaneId};
        let mut host = imported_song();
        let change = |action| {
            ProjectAction::Lanes(project::lanes::LaneAction {
                owner: project::lanes::Owner::Track(TrackId(1)),
                action,
            })
        };
        let add = |id| {
            change(CompingAction::AddLane {
                lane: Lane::new(LaneId(id), id.to_string()),
                at: None,
            })
        };
        host.execute_all(&[add(1), add(2), change(CompingAction::PlayLane { lane: LaneId(1) })])
            .unwrap();
        let mut peer = LoroProject::new(2);
        peer.import_all(&[host.snapshot()]).unwrap();
        let there = peer.state();
        for action in [
            change(CompingAction::PlayLane { lane: LaneId(2) }),
            ProjectAction::History(HistoryAction::Undo),
        ] {
            let delta = host.execute_all(&[action]).unwrap();
            let reads = PART_READS.get();
            peer.receive(&[delta]).unwrap();
            let remote = peer.state();
            assert_eq!(PART_READS.get(), reads);
            assert!(remote.items.shares(&there.items));
            assert_eq!(remote, host.state());
            assert_eq!(remote, view(&peer.doc));
        }
        // A switch can also invalidate printed media in this very step.
        let mut data = there.items.get(ItemId(1)).unwrap().data.clone();
        data.insert("print_stale".into(), item::KindValue::Flag(true));
        let values = ItemAction::SetItemData { id: ItemId(1), data };
        for batch in [
            vec![change(CompingAction::PlayLane { lane: LaneId(2) }), values.into(), rename()],
            vec![ProjectAction::History(HistoryAction::Undo)],
        ] {
            let delta = host.execute_all(&batch).unwrap();
            let reads = PART_READS.get();
            peer.receive(&[delta]).unwrap();
            let remote = peer.state();
            assert_eq!(PART_READS.get(), reads);
            assert_eq!(remote, host.state());
            assert_eq!(remote, view(&peer.doc));
        }
        peer.receive(&[host.execute_all(&[add(3), rename()]).unwrap()]).unwrap();
        assert_eq!(peer.state(), view(&peer.doc));
    }

    #[test]
    fn a_name_and_fader_arriving_together_and_their_undo_keep_the_items() {
        let mut host = imported_song();
        let mut peer = LoroProject::new(2);
        peer.import_all(&[host.snapshot()]).unwrap();
        let before = host.state();
        let there = peer.state();
        let gain = mixer::MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain: 0.43,
        };
        for actions in [vec![rename(), gain.into()], vec![ProjectAction::History(HistoryAction::Undo)]] {
            let reads = PART_READS.get();
            peer.receive(&[host.execute_all(&actions).unwrap()]).unwrap();
            let local = host.state();
            let remote = peer.state();
            assert!(local.items.shares(&before.items));
            assert!(remote.items.shares(&there.items));
            assert_eq!(PART_READS.get(), reads);
            assert_eq!(local, remote);
            assert_eq!(remote, view(&peer.doc));
        }
        assert_eq!(host.state(), before);
    }

    #[test]
    fn a_window_can_fork_a_song_after_many_authors_have_edited_it() {
        let mut host = imported_song();
        for peer in 2..24 {
            let mut window = host.for_window(peer).expect("a complete history");
            assert_eq!(window.state(), host.state());
            assert_eq!(window.undo_count(), 0);
            window
                .execute_all(&[ItemAction::MoveItem {
                    id: ItemId(1),
                    track: TrackId(1),
                    position: peer as f64 + 0.5,
                }
                .into()])
                .unwrap();
            host.receive(&[window.missing_from(&host.version())]).unwrap();
            assert_eq!(host.state(), window.state());
        }
    }

    #[test]
    fn preparing_the_parent_index_writes_no_history_and_needs_no_item_read() {
        let host = imported_song();
        let mut window = host.for_window(2).unwrap();
        let version = window.version();
        let reads = PART_READS.get();
        let prepare = window.prepare_items();
        assert_eq!(prepare(), 1);
        assert_eq!(window.version(), version);
        assert_eq!(window.undo_count(), 0);
        assert_eq!(PART_READS.get(), reads);
        window
            .execute_all(&[ItemAction::MoveItem {
                id: ItemId(1),
                track: TrackId(1),
                position: 3.5,
            }
            .into()])
            .unwrap();
        window.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(window.state(), host.state());
    }

    #[test]
    fn moving_an_item_and_undoing_it_leave_unrelated_parts_unread() {
        let mut host = imported_song();
        let mut peer = LoroProject::new(2);
        peer.import_all(&[host.snapshot()]).unwrap();
        let before = host.state();
        assert_eq!(peer.state(), before);
        let movement = ItemAction::MoveItem {
            id: ItemId(1),
            track: TrackId(1),
            position: 3.25,
        };
        for action in [movement.clone().into(), ProjectAction::History(HistoryAction::Undo)] {
            let reads = PART_READS.get();
            peer.receive(&[host.execute_all(&[action]).unwrap()]).unwrap();
            let local = host.state();
            let remote = peer.state();
            assert_eq!(PART_READS.get(), reads);
            assert_eq!(local, remote);
            assert_eq!(remote, view(&peer.doc));
        }
        assert_eq!(host.state(), before);
        // An unread name in the same batch must not be lost.
        peer.receive(&[host.execute_all(&[rename(), movement.into()]).unwrap()]).unwrap();
        assert_eq!(peer.state(), view(&peer.doc));
        assert_eq!(peer.state(), host.state());
    }

    #[test]
    fn a_master_move_does_not_hide_an_unread_track_change() {
        let mut host = imported_song();
        let mut peer = LoroProject::new(2);
        peer.import_all(&[host.snapshot()]).unwrap();
        assert_eq!(peer.state(), host.state());
        let volume = mixer::MixerAction::SetVolume {
            id: mixer::StripId::MASTER,
            gain: 0.5,
        };
        for action in [rename(), volume.into()] {
            peer.receive(&[host.execute_all(&[action]).unwrap()]).unwrap();
        }
        assert_eq!(peer.state(), view(&peer.doc));
        assert_eq!(peer.state(), host.state());
    }

    #[test]
    fn undoing_a_track_edit_does_not_reread_the_imported_items() {
        let mut project = imported_song();
        let imported = project.state();
        project.execute_all(&[rename()]).unwrap();
        let renamed = project.state();
        project.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        assert_eq!(keys(&project), ItemsChanged::none());
        let restored = project.state();
        assert_eq!(restored, imported);
        assert!(restored.items.shares(&renamed.items));
        assert_eq!(restored, view(&project.doc));
    }

    #[test]
    fn the_first_track_edit_from_a_window_reuses_the_imported_items() {
        let mut project = imported_song();
        let imported = project.state();
        let mut window = LoroProject::new(2);
        window.import_all(&[project.snapshot()]).unwrap();
        let change = window.execute_all(&[rename()]).unwrap();
        project.receive(&[change]).unwrap();
        assert_eq!(keys(&project), ItemsChanged::none());
        let renamed = project.state();
        assert!(renamed.items.shares(&imported.items));
        assert_eq!(renamed, view(&project.doc));
        let undone = window.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
        project.receive(&[undone]).unwrap();
        assert_eq!(keys(&project), ItemsChanged::none());
        let restored = project.state();
        assert_eq!(restored, imported);
        assert!(restored.items.shares(&renamed.items));
        assert_eq!(restored, view(&project.doc));
        // Two arrivals before the next read must keep the first one's item change.
        let remove = window.execute_all(&[ItemAction::RemoveItem { id: ItemId(1) }.into()]).unwrap();
        project.receive(&[remove]).unwrap();
        project.receive(&[window.execute_all(&[rename()]).unwrap()]).unwrap();
        assert_eq!(project.state(), view(&project.doc));
        assert_eq!(project.items_now(), read_items(&project.doc));
    }

    #[test]
    fn an_edit_reads_only_its_items_again_and_the_project_is_as_a_full_read() {
        let mut ours = LoroProject::new(1);
        let mut actions: Vec<ProjectAction> = vec![
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Kit"),
            }
            .into(),
        ];
        actions.extend((1..=20).map(|n| {
            ItemAction::AddItem {
                item: Item::new(ItemId(n), TrackId(1), "audio", n as f64, 0.5),
            }
            .into()
        }));
        ours.execute_all(&actions).unwrap();
        assert_eq!(ours.state(), view(&ours.doc), "an edit here reads as the document does");
        let _ = ours.items_now();
        ours.execute_all(&[
            ItemAction::MoveItem {
                id: ItemId(3),
                track: TrackId(1),
                position: 30.0,
            }
            .into(),
            ItemAction::RemoveItem { id: ItemId(5) }.into(),
            ItemAction::AddItem {
                item: Item::new(ItemId(21), TrackId(1), "audio", 40.0, 1.0),
            }
            .into(),
        ])
        .unwrap();
        assert_eq!(keys(&ours), named(&["21", "3", "5"]), "the three items it touched, no more");
        assert_eq!(ours.state(), view(&ours.doc), "moved, gone and new, as a full read has them");
        // Another copy, taking in a change: the same, from what arrived.
        let mut theirs = LoroProject::new(2);
        theirs.import_all(&[ours.snapshot()]).unwrap();
        assert_eq!(theirs.state(), view(&theirs.doc));
        assert_eq!(ours.state(), view(&ours.doc), "and after more edits here");
        let change = ours
            .execute_all(&[ItemAction::MoveItem {
                id: ItemId(7),
                track: TrackId(1),
                position: 50.0,
            }
            .into()])
            .unwrap();
        theirs.receive(&[change]).unwrap();
        assert_eq!(keys(&theirs), named(&["7"]), "one item arrived");
        assert_eq!(theirs.state(), view(&theirs.doc));
        assert_eq!(theirs.state().items, ours.state().items);
        // A change to no item (a track renamed): read partly, the items shared.
        let before = theirs.state();
        let change = ours
            .execute_all(&[track::TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Drums".into(),
            }
            .into()])
            .unwrap();
        theirs.receive(&[change]).unwrap();
        let after = theirs.state();
        assert_eq!(after, view(&theirs.doc), "as a whole read has it");
        assert!(after.items.shares(&before.items), "the items not read again: the same list");
        assert_eq!(after.tracks.all()[0].name, "Drums");
        // Items moved and removed there, together: as a whole read has them.
        let change = ours
            .execute_all(&[
                ItemAction::MoveItem {
                    id: ItemId(8),
                    track: TrackId(1),
                    position: 60.0,
                }
                .into(),
                ItemAction::RemoveItem { id: ItemId(9) }.into(),
            ])
            .unwrap();
        theirs.receive(&[change]).unwrap();
        assert_eq!(theirs.state(), view(&theirs.doc));
    }
}

#[cfg(test)]
mod desk_records {
    use super::*;

    #[test]
    fn sparse_cue_reads_and_clears_older_explicit_values() {
        let doc = LoroDoc::new();
        let mut song = ProjectState::default();
        let mut list = show::CueList::new(show::CueListId(1), "Front");
        list.cues.push(show::Cue::new(show::CueId(2), "Blue"));
        song.show.lists.push(list);
        write_lighting(&doc, &ProjectState::default(), &song).unwrap();
        let record = doc.get_map(CUES).get("1/2").unwrap().into_container().unwrap().into_map().unwrap();
        assert_eq!(record.len(), 2);
        assert_eq!(read_show(&doc).lists, song.show.lists);
        let mut old = song.clone();
        let cue = &mut old.show.lists[0].cues[0];
        cue.fade_secs = 2.5;
        cue.block = true;
        write_fields(&record, None, &fields_of(cue)).unwrap();
        assert_eq!(read_show(&doc).lists, old.show.lists);
        write_lighting(&doc, &old, &song).unwrap();
        assert_eq!(read_show(&doc).lists, song.show.lists);
    }

    fn desk() -> playback::Desk {
        let column = |id: u32, name: &str| playback::Column::new(playback::ColumnId(id), name, None, playback::Family::Colour);
        playback::Desk {
            columns: vec![column(1, "Front colour"), column(2, "Back colour")],
            ..playback::Desk::default()
        }
    }

    fn palettes() -> palette::Palettes {
        palette::Palettes {
            palettes: vec![palette::Palette::new(
                "Red",
                palette::Body::Colour(palette::Colour::rgb(1.0, 0.0, 0.0)),
            )],
            ..palette::Palettes::default()
        }
    }

    /// A document from before the desk's columns and the palettes were
    /// records of their own (each one value, and copies in the show's
    /// fields) reads them; its next edit moves them to records, and an
    /// edit of one column writes that column, not the desk (#1149).
    #[test]
    fn a_desk_kept_as_one_value_reads_and_moves_to_records() {
        let mut doc = LoroProject::new(1);
        let song = doc.doc.get_map(SONG);
        song.insert(DESK, to_loro(&serde_json::to_value(desk()).unwrap())).unwrap();
        song.insert(PALETTES, to_loro(&serde_json::to_value(palettes()).unwrap())).unwrap();
        doc.doc.commit();
        *doc.seen.lock().unwrap() = None;
        let read = doc.state();
        assert_eq!(
            (read.show.desk.clone(), read.show.palettes.clone()),
            (desk(), palettes()),
            "the old form reads"
        );
        let entry = playback::Entry {
            id: playback::EntryId(1),
            name: "OFF".into(),
            content: playback::Content::Off,
            mode: playback::Mode::Latch,
            releases_all: false,
            tags: Vec::new(),
        };
        doc.execute_all(&[ProjectAction::Desk(playback::DeskAction::AddDeskEntry {
            column: playback::ColumnId(2),
            entry: entry.clone(),
            index: 0,
        })])
        .unwrap();
        assert!(
            doc.doc.get_map(SONG).get(DESK).is_none() && !doc.doc.get_map(DESK_COLUMNS).is_empty(),
            "moved to records"
        );
        *doc.seen.lock().unwrap() = None;
        let after = doc.state();
        assert_eq!(
            after.show.desk.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["Front colour", "Back colour"],
            "in order"
        );
        assert_eq!(after.show.desk.columns[1].entries, vec![entry.clone()]);
        assert_eq!(after.show.palettes, palettes(), "the palettes too");
        let one = doc
            .execute_all(&[ProjectAction::Desk(playback::DeskAction::AddDeskEntry {
                column: playback::ColumnId(1),
                entry,
                index: 0,
            })])
            .unwrap();
        assert!(one.len() < 2_000, "one column's change, {} bytes", one.len());
    }

    /// A desk's saved looks and its energy levels are kept and read back
    /// in order, a cell recorded and a look removed.
    #[test]
    fn a_desks_looks_are_records_of_their_own() {
        use playback::{CellColumn, DeskAction, Focus, Look, LookCell, LookId};
        let mut doc = LoroProject::new(1);
        let add = desk().actions().into_iter().map(ProjectAction::Desk).collect::<Vec<_>>();
        doc.execute_all(&add).unwrap();
        let entry = playback::Entry {
            id: playback::EntryId(1),
            name: "OFF".into(),
            content: playback::Content::Off,
            mode: playback::Mode::Latch,
            releases_all: false,
            tags: Vec::new(),
        };
        let cell = LookCell {
            energy: 2,
            focus: Focus::Lead,
            columns: vec![CellColumn {
                column: playback::ColumnId(2),
                live: vec![playback::EntryId(1)],
                params: playback::Params::default(),
            }],
        };
        doc.execute_all(&[
            ProjectAction::Desk(DeskAction::AddDeskEntry {
                column: playback::ColumnId(2),
                entry,
                index: 0,
            }),
            ProjectAction::Desk(DeskAction::AddLook {
                look: Look::new(LookId(1), "Walk-in"),
                index: 0,
            }),
            ProjectAction::Desk(DeskAction::AddLook {
                look: Look::new(LookId(2), "Verse"),
                index: 0,
            }),
            ProjectAction::Desk(DeskAction::RecordLookCell {
                look: LookId(1),
                cell: cell.clone(),
            }),
            ProjectAction::Desk(DeskAction::SetEnergies {
                names: vec!["Low".into(), "Mid".into(), "High".into()],
            }),
            ProjectAction::Desk(DeskAction::SetLiveFx {
                kind: playback::FxKind::Fill,
                tags: vec!["fill".into(), "strobe".into()],
            }),
            ProjectAction::Desk(DeskAction::SetLookFx {
                look: LookId(1),
                kind: playback::FxKind::Fill,
                include: vec![],
                exclude: vec!["strobe".into()],
            }),
            ProjectAction::Desk(DeskAction::SetEffectTags {
                effect: "chase".into(),
                tags: vec!["fill".into()],
            }),
            ProjectAction::Desk(DeskAction::SetColourPresets {
                presets: vec![playback::ColourPreset {
                    name: "Warm".into(),
                    colours: vec!["Amber".into()],
                }],
            }),
            ProjectAction::Desk(DeskAction::SetIgnitionPlan {
                plan: r#"{"song":"s","about":"a","preset":"warm","sections":[]}"#.into(),
            }),
            ProjectAction::Desk(DeskAction::SetIgnitionCues {
                cues: r#"{"song":"s","about":"a","cues":[]}"#.into(),
            }),
        ])
        .unwrap();
        *doc.seen.lock().unwrap() = None;
        let read = doc.state().show.desk;
        assert!(
            read.plan.contains("\"preset\":\"warm\"") && read.cues.contains("\"cues\""),
            "the song's plan and cues kept: {} {}",
            read.plan,
            read.cues
        );
        assert_eq!(
            read.looks.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["Verse", "Walk-in"],
            "in order"
        );
        assert_eq!(read.look(LookId(1)).unwrap().cells, vec![cell]);
        assert_eq!(read.energy_levels(), ["Low", "Mid", "High"]);
        assert_eq!(read.fx_palette(playback::FxKind::Fill), ["fill", "strobe"]);
        assert_eq!(
            read.fx_tags(Some(LookId(1)), playback::FxKind::Fill).not,
            ["strobe"],
            "the look leaves them out"
        );
        assert_eq!(read.tags_of_effect("chase"), ["fill"]);
        assert_eq!(read.presets.len(), 1);
        doc.execute_all(&[ProjectAction::Desk(DeskAction::RemoveLook { look: LookId(2) })])
            .unwrap();
        *doc.seen.lock().unwrap() = None;
        assert_eq!(doc.state().show.desk.looks.len(), 1);
    }
}

#[cfg(test)]
mod declared_findings {
    use super::*;

    /// The lighting check's declared findings are kept in the document:
    /// another copy, made from its snapshot, has them; let go of, gone.
    #[test]
    fn a_declaration_is_kept_and_let_go_of() {
        let mut project = LoroProject::new(1);
        let declared = show::Declared {
            id: 1,
            kind: "dark".into(),
            section: "(before the first section)".into(),
            from: 0.0,
            to: 5.6,
            reason: "count-in".into(),
            programmed: "0:0".into(),
        };
        project
            .execute_all(&[show::DeclaredAction::Declare {
                declared: declared.clone(),
            }
            .into()])
            .unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        assert_eq!(copy.state().declared.declared, vec![declared]);
        project.execute_all(&[show::DeclaredAction::Undeclare { id: 1 }.into()]).unwrap();
        let mut again = LoroProject::new(3);
        again.import_all(&[project.snapshot()]).unwrap();
        assert!(again.state().declared.declared.is_empty());
    }

    /// What no snapshot changes is the song's: another copy has it, two
    /// people's strips both stay, and it's undone.
    #[test]
    fn recall_safes_are_kept_and_two_peoples_both_stay() {
        use mix_snapshot::{Category, SnapshotAction};
        use mixer::StripId;
        let safe = |strip: StripId, only: &[Category]| {
            ProjectAction::from(SnapshotAction::SetRecallSafe {
                strips: [strip].into(),
                only: only.iter().copied().collect(),
            })
        };
        let mut one = LoroProject::new(1);
        let add = track::TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Kick"),
        };
        one.execute_all(&[add.into()]).unwrap();
        let mut two = LoroProject::new(2);
        two.import_all(&[one.snapshot()]).unwrap();
        one.execute_all(&[safe(TrackId(1).into(), &[Category::Volume])]).unwrap();
        two.execute_all(&[safe(StripId::MASTER, &[Category::Pan])]).unwrap();
        one.import_all(&[two.snapshot()]).unwrap();
        two.import_all(&[one.snapshot()]).unwrap();
        for copy in [&one, &two] {
            let snapshots = copy.state().snapshots.clone();
            assert_eq!(snapshots.safes().len(), 2);
            assert!(snapshots.is_safe(TrackId(1).into(), Category::Volume) && snapshots.is_safe(StripId::MASTER, Category::Pan));
        }
        one.execute_all(&[ProjectAction::History(project::HistoryAction::Undo)]).unwrap();
        assert!(!one.state().snapshots.is_safe(TrackId(1).into(), Category::Volume));
        assert!(one.state().snapshots.is_safe(StripId::MASTER, Category::Pan));
    }

    /// Hearing a kept mix against the one as it was is still on once the
    /// document is read again, so pressed again it goes back.
    #[test]
    fn a_compare_is_still_on_when_the_document_is_read_again() {
        use mix_snapshot::{SnapshotAction, SnapshotId};
        let mut project = LoroProject::new(1);
        let id = SnapshotId(1);
        let take = SnapshotAction::TakeSnapshot {
            id,
            name: "Mix 1".into(),
            scope: None,
            only: None,
            parent: None,
        };
        project.execute_all(&[take.into()]).unwrap();
        project.execute_all(&[SnapshotAction::CompareSnapshot { id }.into()]).unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        let comparing = |project: &LoroProject| project.state().snapshots.comparing.clone();
        assert_eq!(comparing(&copy).map(|(id, _)| id), Some(id));
        assert_eq!(comparing(&copy), comparing(&project));
        // The original mix now travels in SNAPSHOT_COMPARING. A peer's
        // cached read must never put it back after the author ends it.
        for step in [project::HistoryAction::Undo, project::HistoryAction::Redo] {
            let change = project.execute_all(&[ProjectAction::History(step)]).unwrap();
            copy.receive(&[change]).unwrap();
            assert_eq!(comparing(&copy), comparing(&project));
            assert_eq!(comparing(&copy).is_some(), step == project::HistoryAction::Redo);
        }
        copy.execute_all(&[SnapshotAction::CompareSnapshot { id }.into()]).unwrap();
        assert!(comparing(&copy).is_none());
    }

    /// What MIDI chases is the project's: another copy has it, and it's undone.
    #[test]
    fn the_midi_chase_is_kept() {
        let mut project = LoroProject::new(1);
        let off = midi_item::ChaseAction::SetMidiChase {
            what: midi_item::Chased::Pedal,
            on: false,
        };
        project.execute_all(&[off.into()]).unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        assert!(!copy.state().midi_chase.pedal);
        assert!(copy.state().midi_chase.notes);
    }

    /// The seek pre-roll is the project's: another copy has it.
    #[test]
    fn the_songs_own_track_template_is_kept() {
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[project::SongTracksAction::UseTemplate {
                template: Box::new(track_template::TrackTemplate {
                    name: "Live".into(),
                    tracks: vec![track_template::TemplateTrack::new("Band")],
                    metadata: Vec::new(),
                }),
            }
            .into()])
            .unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        let project::SongTracks::Own(template) = copy.state().song_tracks.clone() else {
            panic!("the song's own")
        };
        assert_eq!(template.name, "Live");
        assert_eq!(copy.state().song_tracks, project.state().song_tracks);
    }

    #[test]
    fn the_seek_preroll_is_kept() {
        let mut project = LoroProject::new(1);
        project
            .execute_all(&[
                project::SeekPrerollAction::SetForPlayback { on: false }.into(),
                project::SeekPrerollAction::SetLength { ms: 200 }.into(),
            ])
            .unwrap();
        let mut copy = LoroProject::new(2);
        copy.import_all(&[project.snapshot()]).unwrap();
        assert_eq!(
            copy.state().seek_preroll,
            project::SeekPreroll {
                playback: false,
                live_input: false,
                ms: 200
            }
        );
    }
}

#[cfg(test)]
mod tests;

#[test]
fn print_path_shared_bus_stays_open_and_source_edits_warn_across_reopen() {
    use item::{Item, ItemAction, ItemId, KindValue};
    use project::{HistoryAction, ProjectAction, ProjectState, prints};
    use track::{Track, TrackId};
    let tracks = [(1, None), (2, Some(1)), (3, Some(2)), (4, Some(1))].map(|(id, parent)| Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), "Drums")
    });
    let mut items: Vec<_> = (1..=4)
        .map(|id| {
            let mut i = Item::new(ItemId(id), TrackId(id), "audio", 0., 1.);
            i.data.insert("freeze_post_fx".into(), KindValue::Flag(true));
            i
        })
        .collect();
    items.push(Item::new(ItemId(5), TrackId(3), "audio", 0., 1.));
    let mut doc = LoroProject::new(1);
    doc.execute_all(&ProjectState::from_parts(tracks, items).building_actions())
        .unwrap();
    let switch = |doc: &mut LoroProject, id, live| {
        let edits: Vec<ProjectAction> = prints::switch(&doc.state(), TrackId(id), live)
            .into_iter()
            .map(Into::into)
            .collect();
        doc.execute_all(&edits).unwrap();
    };
    let muted = |d: &LoroProject| [1, 2, 3, 4].map(|id| d.state().items.get(ItemId(id)).unwrap().muted);
    switch(&mut doc, 3, true);
    assert_eq!(muted(&doc), [true, true, true, false]);
    doc.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(muted(&doc), [false; 4]);
    doc.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap();
    switch(&mut doc, 4, true);
    switch(&mut doc, 3, false);
    assert_eq!(muted(&doc), [true, false, false, true]);
    let mut saved = LoroProject::new(3);
    saved.import_all(&[doc.snapshot()]).unwrap();
    assert_eq!(muted(&saved), muted(&doc));
    switch(&mut saved, 4, false);
    assert_eq!(muted(&saved), [false; 4]);
    switch(&mut doc, 4, false);
    doc.execute_all(&[ItemAction::SetItemMute {
        id: ItemId(5),
        muted: true,
    }
    .into()])
        .unwrap();
    let mut reopened = LoroProject::new(2);
    reopened.import_all(&[doc.snapshot()]).unwrap();
    assert_eq!(
        [1, 2, 3, 4].map(|id| prints::stale(reopened.state().items.get(ItemId(id)).unwrap())),
        [true, true, true, false]
    );
    doc.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert!(!doc.state().items.all().iter().any(prints::stale));
}

#[test]
#[ignore = "set HISTORY_UPDATES to an ordered directory of update blobs"]
fn time_restoring_history() {
    use std::time::Instant;
    let mut paths = std::fs::read_dir(std::env::var_os("HISTORY_UPDATES").unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    let changes: Vec<_> = paths.iter().map(|path| std::fs::read(path).unwrap()).collect();
    assert!(!changes.is_empty());
    let mut snapshot = Vec::new();
    let mut reference = None;
    for mode in ["observed", "restore", "snapshot"] {
        let start = Instant::now();
        let doc = match mode {
            "observed" => {
                let mut doc = LoroProject::new(1);
                doc.import_all(&changes).unwrap();
                doc
            }
            "restore" => LoroProject::restore(1, &changes).unwrap(),
            _ => LoroProject::restore(1, std::slice::from_ref(&snapshot)).unwrap(),
        };
        let imported = start.elapsed();
        let state = doc.state();
        eprintln!("{mode}: import {imported:?}, through state {:?}", start.elapsed());
        if let Some(before) = &reference {
            assert!(before == &state);
        } else {
            reference = Some(state);
            let start = Instant::now();
            snapshot = doc.snapshot();
            eprintln!("snapshot {} bytes in {:?}", snapshot.len(), start.elapsed());
        }
    }
}

#[test]
fn restoring_before_observing_preserves_history_and_only_undoes_new_edits() {
    let add = |id| {
        ProjectAction::from(track::TrackAction::AddTrack {
            track: Track::new(TrackId(id), "Take"),
        })
    };
    let mut source = LoroProject::new(1);
    source.execute_all(&[add(1)]).unwrap();
    let first = source.version();
    let before = source.state();
    let base = source.snapshot();
    source.execute_all(&[add(2)]).unwrap();
    let tail = source.missing_from(&first);
    let mut restored = LoroProject::restore(2, &[base, tail]).unwrap();
    assert_eq!(restored.state(), source.state());
    assert_eq!(restored.state_at(&first), Some(before));
    assert_eq!(restored.undo_count(), 0);
    restored.execute_all(&[add(3)]).unwrap();
    source.execute_all(&[add(4)]).unwrap();
    restored.receive(&[source.missing_from(&restored.version())]).unwrap();
    restored.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(restored.state(), source.state());
    assert!(LoroProject::restore(3, &[vec![1, 2, 3]]).is_err());
}

#[test]
fn a_snapshot_cannot_skip_an_out_of_order_edit() {
    let mut source = LoroProject::new(1);
    let add = |id| {
        ProjectAction::from(track::TrackAction::AddTrack {
            track: Track::new(TrackId(id), "Take"),
        })
    };
    let empty = source.version();
    source.execute_all(&[add(1)]).unwrap();
    let first = source.version();
    let earlier = source.missing_from(&empty);
    source.execute_all(&[add(2)]).unwrap();
    let mut copy = LoroProject::restore(2, &[source.missing_from(&first)]).unwrap();
    assert!(copy.replay_snapshot().is_none());
    copy.import_all(&[earlier]).unwrap();
    assert!(copy.replay_snapshot().is_some());
    assert_eq!(copy.state(), source.state());
}
