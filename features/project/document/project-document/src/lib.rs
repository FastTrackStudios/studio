//! The project as a shared document: Loro (1.18.0, the version today's
//! Studio pins, whose documents it will have to read), used directly, as
//! daw-lite's `timeline-doc` does.
//!
//! Every action goes the same way: the contract's [`ProjectState::apply`]
//! decides what the project is afterwards, and [`write`] stores the
//! difference between before and after. Nothing here names an action, so a
//! new action, or a new kind of item, needs no code in this crate.
//!
//! Laid out so merges come out right: tracks and items are maps by id, one
//! field per fact (a kind's own fields too, under `data`), and the track
//! order is a movable list, so two people reordering at once never
//! duplicate a track.
//!
//! Undo is the document's, per copy: each person's copy undoes its own
//! steps and leaves everyone else's alone. One action, or one batch, is
//! one step.

use std::sync::{Mutex, PoisonError};

use item::{Fade, Item, ItemId, KindData, KindValue};
use loro::{ExportMode, LoroDoc, LoroMap, LoroMovableList, LoroResult, LoroValue, UndoManager, VersionVector};
use project::{HistoryAction, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use track::{Track, TrackAction, TrackError, TrackId, Tracks};

/// Where the document keeps things, named once.
const TRACKS: &str = "tracks";
const ORDER: &str = "track-order";
const ITEMS: &str = "items";
const DATA: &str = "data";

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

// ── reading ─────────────────────────────────────────────────────────────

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

/// The project in `doc`, made valid. A track or item missing a field it
/// can't do without (a merge can leave one) is left out.
fn view(doc: &LoroDoc) -> ProjectState {
    let LoroValue::Map(tracks) = doc.get_map(TRACKS).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    let order: Vec<String> = doc
        .get_movable_list(ORDER)
        .to_vec()
        .into_iter()
        .filter_map(|id| match id {
            LoroValue::String(id) => Some(id.to_string()),
            _ => None,
        })
        .collect();
    // In order, then any the order list doesn't have yet.
    let ids = order
        .iter()
        .filter(|id| tracks.contains_key(id.as_str()))
        .cloned()
        .chain(tracks.keys().filter(|id| !order.contains(id)).cloned());
    let tracks = ids.filter_map(|key| {
        let LoroValue::Map(fields) = tracks.get(&key)? else { return None };
        Some(Track {
            id: TrackId(key.parse().ok()?),
            name: text(fields, "name").unwrap_or_default(),
            parent: number(fields, "parent").map(|parent| TrackId(parent as u64)),
            gain: number(fields, "gain").unwrap_or(1.0),
            pan: number(fields, "pan").unwrap_or(0.0),
            muted: flag(fields, "muted"),
            soloed: flag(fields, "soloed"),
        })
    });
    let LoroValue::Map(items) = doc.get_map(ITEMS).get_deep_value() else {
        unreachable!("a map's value is a map")
    };
    let items = items.iter().filter_map(|(key, fields)| {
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
            fade_in: Fade::linear(number(fields, "fade_in").unwrap_or(0.0)),
            fade_out: Fade::linear(number(fields, "fade_out").unwrap_or(0.0)),
            muted: flag(fields, "muted"),
            data,
        })
    });
    ProjectState::from_parts(tracks, items)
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

/// The fields of one record, as the document stores them.
fn track_fields(track: &Track) -> Vec<(&'static str, LoroValue)> {
    vec![
        ("name", LoroValue::from(track.name.as_str())),
        (
            "parent",
            track.parent.map_or(LoroValue::Null, |parent| LoroValue::I64(parent.0 as i64)),
        ),
        ("gain", LoroValue::Double(track.gain)),
        ("pan", LoroValue::Double(track.pan)),
        ("muted", LoroValue::Bool(track.muted)),
        ("soloed", LoroValue::Bool(track.soloed)),
    ]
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
    ]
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
/// different people to different fields both survive a merge.
pub fn write(doc: &LoroDoc, before: &ProjectState, after: &ProjectState) -> LoroResult<()> {
    let tracks = doc.get_map(TRACKS);
    for track in after.tracks.all() {
        let was = before.tracks.get(track.id);
        if was != Some(track) {
            write_record(&tracks, &track.id.0.to_string(), was.map(track_fields), track_fields(track))?;
        }
    }
    for gone in before.tracks.all().iter().filter(|track| after.tracks.get(track.id).is_none()) {
        tracks.delete(&gone.id.0.to_string())?;
    }
    write_order(
        &doc.get_movable_list(ORDER),
        &after.tracks.all().iter().map(|track| track.id.0.to_string()).collect::<Vec<_>>(),
    )?;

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
