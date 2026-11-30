//! The project as a shared document: Loro (1.18.0, the version today's
//! Studio pins, whose documents it will have to read), used directly, as
//! daw-lite's `timeline-doc` does.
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
//! duplicate one. The tempo map is one value, as the old session document
//! kept it, and so are an envelope's points: two people editing one
//! envelope at once keep the later edit whole.
//!
//! Undo is the document's, per copy: each person's copy undoes its own
//! steps and leaves everyone else's alone. One action, or one batch, is
//! one step.

use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

use automation::Envelope;
use fx_chain::{ChainSlots, Slot};
use item::{Fade, Item, ItemId, KindData, KindValue};
use loro::{ExportMode, LoroDoc, LoroMap, LoroMovableList, LoroResult, LoroValue, UndoManager, VersionVector};
use marker::{Marker, Marks, Region};
use mixer::Strip;
use project::{HistoryAction, Parts, ProjectAction, ProjectError, ProjectRefusal, ProjectState, TrackEntry};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempo_map::TempoMap;
use track::{Track, TrackAction, TrackError, TrackId, Tracks};

/// Where the document keeps things, named once.
const TRACKS: &str = "tracks";
const ORDER: &str = "track-order";
const ITEMS: &str = "items";
const DATA: &str = "data";
const SONG: &str = "song";
const TEMPO: &str = "tempo";
const RULER_LANES: &str = "ruler-lanes";
const TIMEBASE: &str = "timebase";
const MASTER: &str = "master";
const MARKERS: &str = "markers";
const REGIONS: &str = "regions";
const SENDS: &str = "sends";
const EFFECTS: &str = "effects";
const EFFECT_ORDER: &str = "effect-order";
const ENVELOPES: &str = "envelopes";

/// Something that wants to know the project changed: the engine.
type Follower = Box<dyn Fn(&ProjectState) + Send + Sync>;

/// One person's copy of the project.
pub struct ProjectDocument {
    inner: Mutex<Copy>,
    followers: Mutex<Vec<Follower>>,
}

struct Copy {
    doc: LoroDoc,
    undo: UndoManager,
}

impl ProjectDocument {
    /// A new, empty copy. `peer` is different on every device and for every person.
    pub fn new(peer: u64) -> ProjectDocument {
        let doc = LoroDoc::new();
        doc.set_peer_id(peer).expect("a peer id");
        let mut undo = UndoManager::new(&doc);
        undo.set_merge_interval(0); // one step is one undo
        ProjectDocument {
            inner: Mutex::new(Copy { doc, undo }),
            followers: Mutex::new(Vec::new()),
        }
    }

    fn copy(&self) -> std::sync::MutexGuard<'_, Copy> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Call `follower` with the project after every change to this copy:
    /// an action, an undo, or changes from another copy.
    pub fn on_change(&self, follower: impl Fn(&ProjectState) + Send + Sync + 'static) {
        self.followers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(follower));
    }

    fn changed(&self) {
        let followers = self.followers.lock().unwrap_or_else(PoisonError::into_inner);
        if followers.is_empty() {
            return;
        }
        let project = self.state();
        for follower in followers.iter() {
            follower(&project);
        }
    }

    /// The project as this copy has it, made valid by the contract's rules.
    pub fn state(&self) -> ProjectState {
        view(&self.copy().doc)
    }

    /// Run actions as one step. Returns the bytes of the change, to send
    /// to every other copy. Undo and redo are steps of their own; in a
    /// batch with other actions they're refused as nothing to undo.
    pub fn execute_all(&self, actions: &[ProjectAction]) -> Result<Vec<u8>, ProjectError> {
        let change = {
            let mut copy = self.copy();
            let version = copy.doc.oplog_vv();
            match actions {
                [ProjectAction::History(history)] => {
                    let done = match history {
                        HistoryAction::Undo => copy.undo.undo(),
                        HistoryAction::Redo => copy.undo.redo(),
                    };
                    if !done.unwrap_or(false) {
                        return Err(nothing_to(*history));
                    }
                }
                _ => {
                    if let Some(ProjectAction::History(history)) = actions.iter().find(|action| matches!(action, ProjectAction::History(_)))
                    {
                        return Err(nothing_to(*history));
                    }
                    let before = view(&copy.doc);
                    let after = before.apply_all(actions)?;
                    write(&copy.doc, &before, &after).expect("an edit to our own document");
                    copy.doc.commit();
                }
            }
            changes_since(&copy.doc, &version)
        };
        self.changed();
        Ok(change)
    }

    /// Take in changes from other copies, as one batch.
    pub fn import_all(&self, changes: &[Vec<u8>]) {
        if let Err(error) = self.copy().doc.import_batch(changes) {
            // Bytes that aren't changes (corrupt, or not ours) are dropped.
            debug_assert!(false, "import failed: {error}");
        }
        self.changed();
    }

    /// What this copy has seen, encoded.
    pub fn version(&self) -> Vec<u8> {
        self.copy().doc.oplog_vv().encode()
    }

    /// What this copy has that a copy at `their_version` lacks.
    pub fn missing_from(&self, their_version: &[u8]) -> Vec<u8> {
        let theirs = VersionVector::decode(their_version).unwrap_or_default();
        changes_since(&self.copy().doc, &theirs)
    }
}

/// What undo or redo says when there's nothing to do.
fn nothing_to(history: HistoryAction) -> ProjectError {
    ProjectError::Project(match history {
        HistoryAction::Undo => ProjectRefusal::NothingToUndo,
        HistoryAction::Redo => ProjectRefusal::NothingToRedo,
    })
}

fn changes_since(doc: &LoroDoc, version: &VersionVector) -> Vec<u8> {
    doc.export(ExportMode::updates(version)).expect("an export of our own document")
}

impl project::Project for ProjectDocument {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        self.execute_all(&[action]).map(drop)
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        ProjectDocument::execute_all(self, &actions).map(drop)
    }

    fn state(&self) -> ProjectState {
        ProjectDocument::state(self)
    }
}

impl track::TrackList for ProjectDocument {
    fn execute(&self, action: TrackAction) -> Result<(), TrackError> {
        match self.execute_all(&[action.into()]) {
            Ok(_) => Ok(()),
            Err(ProjectError::Track(error)) => Err(error),
            Err(other) => unreachable!("a track action is refused only by the track rule: {other}"),
        }
    }

    fn tracks(&self) -> Tracks {
        self.state().tracks
    }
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
    serde_json::from_value(from_loro(value)).ok()
}

/// Every record in the map `name`, by key.
fn read_records<T: DeserializeOwned>(doc: &LoroDoc, name: &str) -> Vec<(String, T)> {
    let LoroValue::Map(records) = doc.get_map(name).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    records.iter().filter_map(|(key, value)| Some((key.clone(), read_record(value)?))).collect()
}

/// Write the fields of `after` that differ from `before` into `record`,
/// and delete the fields `after` no longer has.
fn write_fields(record: &LoroMap, before: Option<&Fields>, after: &Fields) -> LoroResult<()> {
    for (name, value) in after {
        if before.is_none_or(|before| before.get(name) != Some(value)) {
            record.insert(name, value.clone())?;
        }
    }
    for name in before.into_iter().flat_map(|before| before.keys()).filter(|name| !after.contains_key(*name)) {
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

fn keyed<'a, T: Serialize + 'a>(records: impl IntoIterator<Item = (u64, &'a T)>) -> BTreeMap<String, Fields> {
    records.into_iter().map(|(id, record)| (id.to_string(), fields_of(record))).collect()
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
    #[serde(default = "yes")]
    parent_send: bool,
    /// Its items' timebase, when it isn't the project's.
    #[serde(default)]
    timebase: Option<timebase::Timebase>,
}

fn yes() -> bool {
    true
}

/// An effect as the document keeps it: the slot and the chain it's in.
#[derive(Serialize, Deserialize)]
struct EffectRecord {
    chain: fx_chain::Chain,
    #[serde(flatten)]
    slot: Slot,
}

fn number(fields: &loro::LoroMapValue, name: &str) -> Option<f64> {
    match fields.get(name)? {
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
    let tracks: Vec<(String, TrackRecord)> = read_records(doc, TRACKS);
    let tracks: Vec<(TrackId, TrackRecord)> = in_order(
        &read_list(doc, ORDER),
        tracks.into_iter().filter_map(|(key, record)| Some((key.clone(), (TrackId(key.parse().ok()?), record)))).collect(),
    );
    let parent_send_off = tracks.iter().filter(|(_, record)| !record.parent_send).map(|(id, _)| *id).collect();
    let tracks = tracks
        .into_iter()
        .map(|(id, record)| TrackEntry {
            track: Track {
                id,
                name: record.name,
                parent: record.parent,
            },
            strip: record.strip,
            timebase: record.timebase,
        })
        .collect();
    let song = doc.get_map(SONG);
    let tempo = song.get(TEMPO).and_then(|value| read_record::<TempoMap>(&value.into_value().ok()?)).unwrap_or_default();
    let lanes: Vec<String> = song
        .get(RULER_LANES)
        .and_then(|value| read_record(&value.into_value().ok()?))
        .unwrap_or_default();
    let timebase = song
        .get(TIMEBASE)
        .and_then(|value| read_record(&value.into_value().ok()?))
        .unwrap_or_default();
    let master = read_record(&doc.get_map(MASTER).get_deep_value()).unwrap_or_default();
    let markers = read_records::<Marker>(doc, MARKERS).into_iter().map(|(_, marker)| marker);
    let regions = read_records::<Region>(doc, REGIONS).into_iter().map(|(_, region)| region);
    let effects: Vec<EffectRecord> = in_order(&read_list(doc, EFFECT_ORDER), read_records(doc, EFFECTS));
    let mut chains: Vec<ChainSlots> = Vec::new();
    for EffectRecord { chain, slot } in effects {
        match chains.iter_mut().find(|chains| chains.chain == chain) {
            Some(chains) => chains.slots.push(slot),
            None => chains.push(ChainSlots { chain, slots: vec![slot] }),
        }
    }
    Parts {
        tracks,
        items: read_items(doc),
        tempo,
        marks: Marks::from_parts(markers, regions, lanes),
        sends: read_records::<routing::Send>(doc, SENDS).into_iter().map(|(_, send)| send).collect(),
        parent_send_off,
        master,
        fx: chains,
        envelopes: read_records::<Envelope>(doc, ENVELOPES).into_iter().map(|(_, envelope)| envelope).collect(),
        timebase,
    }
    .into()
}

fn read_items(doc: &LoroDoc) -> Vec<Item> {
    let LoroValue::Map(items) = doc.get_map(ITEMS).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    items
        .iter()
        .filter_map(|(key, fields)| {
            let LoroValue::Map(fields) = fields else { return None };
            let data = match fields.get(DATA) {
                Some(LoroValue::Map(data)) => data
                    .iter()
                    .filter_map(|(name, value)| Some((name.clone(), kind_value(value)?)))
                    .collect(),
                _ => KindData::new(),
            };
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
                data,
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
                stretch_markers: field(fields, "stretch_markers").unwrap_or_default(),
                color: number(fields, "color").map(|color| color as u32),
                notes: text(fields, "notes").unwrap_or_default(),
            })
        })
        .collect()
}

/// A field holding a value of its own (a shape, a ruler, a list), or
/// `None` when it's missing or a merge left it unreadable.
fn field<T: DeserializeOwned>(fields: &loro::LoroMapValue, name: &str) -> Option<T> {
    read_record(fields.get(name)?)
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

// ── writing ─────────────────────────────────────────────────────────────

fn track_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .tracks
        .all()
        .iter()
        .map(|track| {
            let record = TrackRecord {
                name: track.name.clone(),
                parent: track.parent,
                strip: project.mixer.strip(track.id),
                parent_send: project.routing.parent_send(track.id),
                timebase: project.timebases.track(track.id),
            };
            (track.id.0.to_string(), fields_of(&record))
        })
        .collect()
}

fn effect_records(project: &ProjectState) -> BTreeMap<String, Fields> {
    project
        .fx
        .chains()
        .iter()
        .flat_map(|chains| {
            chains.slots.iter().map(|slot| {
                let record = EffectRecord {
                    chain: chains.chain,
                    slot: slot.clone(),
                };
                (slot.id.0.to_string(), fields_of(&record))
            })
        })
        .collect()
}

fn effect_order(project: &ProjectState) -> Vec<String> {
    project
        .fx
        .chains()
        .iter()
        .flat_map(|chains| chains.slots.iter().map(|slot| slot.id.0.to_string()))
        .collect()
}

fn item_fields(item: &Item) -> Vec<(&'static str, LoroValue)> {
    vec![
        ("track", LoroValue::I64(item.track.0 as i64)),
        ("kind", LoroValue::from(item.kind.as_str())),
        ("position", LoroValue::Double(item.position)),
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
        ("beats", json(&item.beats)),
        ("ruler", json(&item.ruler)),
        ("snap_offset", LoroValue::Double(item.snap_offset)),
        ("locked", LoroValue::Bool(item.locked)),
        ("group", item.group.map_or(LoroValue::Null, |group| LoroValue::I64(i64::from(group)))),
        ("loop_source", LoroValue::Bool(item.loop_source)),
        ("reversed", LoroValue::Bool(item.reversed)),
        ("pitch", LoroValue::Double(item.pitch)),
        ("preserve_pitch", LoroValue::Bool(item.preserve_pitch)),
        // One value: two people moving markers of one item at once keep the later edit whole.
        ("stretch_markers", json(&item.stretch_markers)),
        ("color", item.color.map_or(LoroValue::Null, |color| LoroValue::I64(i64::from(color)))),
        ("notes", LoroValue::from(item.notes.as_str())),
    ]
}

fn json(value: &impl Serialize) -> LoroValue {
    to_loro(&serde_json::to_value(value).expect("our own values serialize"))
}

/// Write the fields of `after` that differ from `before` (all of them for
/// a new record) into the record `key` of `map`.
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
    for (n, (name, value)) in after.into_iter().enumerate() {
        if before.as_ref().is_none_or(|before| before[n].1 != value) {
            record.insert(name, value)?;
        }
    }
    Ok(record)
}

/// Store the difference between two projects. No action is named here.
/// Only what changed is written, one field per fact, so edits by
/// different people to different fields all survive a merge.
pub fn write(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    write_records(&doc.get_map(TRACKS), &track_records(before), &track_records(after))?;
    write_order(
        &doc.get_movable_list(ORDER),
        &after.tracks.all().iter().map(|track| track.id.0.to_string()).collect::<Vec<_>>(),
    )?;
    write_items(doc, before, after)?;

    let song = doc.get_map(SONG);
    if before.tempo != after.tempo || song.get(TEMPO).is_none() && after.tempo != TempoMap::default() {
        song.insert(TEMPO, to_loro(&serde_json::to_value(&after.tempo).expect("a tempo map serializes")))?;
    }
    if before.timebases.project != after.timebases.project {
        song.insert(TIMEBASE, json(&after.timebases.project))?;
    }
    if before.marks.lanes() != after.marks.lanes() {
        song.insert(RULER_LANES, to_loro(&serde_json::to_value(after.marks.lanes()).expect("names serialize")))?;
    }
    if before.mixer.master != after.mixer.master {
        let master = doc.get_map(MASTER);
        let had = (!master.is_empty()).then(|| fields_of(&before.mixer.master));
        write_fields(&master, had.as_ref(), &fields_of(&after.mixer.master))?;
    }
    let markers = |marks: &Marks| keyed(marks.markers().iter().map(|marker| (marker.id.0, marker)));
    write_records(&doc.get_map(MARKERS), &markers(&before.marks), &markers(&after.marks))?;
    let regions = |marks: &Marks| keyed(marks.regions().iter().map(|region| (region.id.0, region)));
    write_records(&doc.get_map(REGIONS), &regions(&before.marks), &regions(&after.marks))?;
    let sends = |project: &ProjectState| keyed(project.routing.sends().iter().map(|send| (send.id.0, send)));
    write_records(&doc.get_map(SENDS), &sends(before), &sends(after))?;
    write_records(&doc.get_map(EFFECTS), &effect_records(before), &effect_records(after))?;
    write_order(&doc.get_movable_list(EFFECT_ORDER), &effect_order(after))?;
    let envelopes = |project: &ProjectState| keyed(project.automation.envelopes().iter().map(|envelope| (envelope.id.0, envelope)));
    write_records(&doc.get_map(ENVELOPES), &envelopes(before), &envelopes(after))?;
    Ok(())
}

fn write_items(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    let items = doc.get_map(ITEMS);
    for item in after.items.all() {
        let was = before.items.get(item.id);
        if was == Some(item) {
            continue;
        }
        let record = write_record(&items, &item.id.0.to_string(), was.map(item_fields), item_fields(item))?;
        let data = match (was, record.get(DATA).and_then(|value| value.into_container().ok()?.into_map().ok())) {
            (Some(_), Some(data)) => data,
            _ => record.insert_container(DATA, LoroMap::new())?,
        };
        let old = was.map(|was| &was.data);
        for (name, value) in &item.data {
            if old.is_none_or(|old| old.get(name) != Some(value)) {
                data.insert(name, loro_value(value))?;
            }
        }
        for name in old
            .into_iter()
            .flat_map(|old| old.keys())
            .filter(|name| !item.data.contains_key(*name))
        {
            data.delete(name)?;
        }
    }
    for gone in before.items.all().iter().filter(|item| after.items.get(item.id).is_none()) {
        items.delete(&gone.id.0.to_string())?;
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
    Ok(())
}
