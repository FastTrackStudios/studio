//! What two people did at the same moment, where a field a person is not
//! enough: the rules of `features/session/sync/CONFLICTS.md` that one copy
//! has to see to.
//!
//! - **A delete gives way to work inside.** Someone takes out a track or an
//!   item while somebody else edits it, or something on it: the copy of
//!   whoever was working puts it back as they had it.
//! - **One whole edit stands.** Two edits of many fields (two quantises)
//!   that overlap leave a mix, each field its latest writer's. The copy
//!   whose edit is the later puts its own values over the rest.
//! - **Whoever's work was replaced is told** what, and by whom.
//!
//! It converges as `rescue` does: one copy alone writes, and what it writes
//! is an ordinary change the others take in. It's no step of anybody's (its
//! commits say `kept`), and taking the step it belongs to back takes it back
//! too (`revert`). Work done before the program was last closed isn't
//! looked at: it was sent, or it's what the others deleted.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use loro::{ContainerID, ContainerTrait, ID, JsonMapOp, JsonOpContent};
use project::Replaced as Told;

use super::rescue::{At, Before, Replaced, Seen, emptied_since, made_by, owner_at};
use super::revert::words_of;
use super::*;

/// A field somebody wrote, by the record it's in.
type Field = (ContainerID, String);

/// A step: whoever wrote it, and its first change there.
type Step = (u64, i32);

/// The last a step wrote to a field: when, as the document orders writes,
/// and what (none: it took it out).
struct Write {
    step: Step,
    order: (u32, u64),
    id: ID,
    value: Option<LoroValue>,
}

/// A field another's write stands on, and what ours was there.
type Lost = (Field, Option<LoroValue>);

/// Whether the field `name` of an item is of its place, or says that it was
/// trimmed.
fn is_of_place(name: &str) -> bool {
    ["track", "position", "lane", "beats", "length", "offset"].contains(&name)
}

/// The records put somewhere else, and the last write that did: a trim's
/// new start isn't one, nor is an item's time as the tempo it follows is
/// changed.
fn placed(writes: &HashMap<Field, Write>) -> HashMap<ContainerID, &Write> {
    let has = |id: &ContainerID, name: &str| writes.contains_key(&(id.clone(), name.to_owned()));
    let mut placed: HashMap<ContainerID, &Write> = HashMap::new();
    for ((id, name), write) in writes {
        if !["track", "position", "lane", "beats"].contains(&name.as_str()) {
            continue;
        }
        let is_time = matches!(name.as_str(), "position" | "beats");
        if is_time && (has(id, "length") || has(id, "offset")) && !has(id, "track") && !has(id, "lane") {
            continue;
        }
        let last = placed.entry(id.clone()).or_insert(write);
        if last.order < write.order {
            *last = write;
        }
    }
    placed
}

/// The step a change is of, if it's one made or done again.
fn step_of(peer: u64, message: &str) -> Option<Step> {
    let mut parts = message.lines().next()?.split('/');
    matches!(parts.next()?, "step" | "redo").then_some(())?;
    Some((peer, parts.nth(1)?.parse().ok()?))
}

/// The first words of the changes that keep something.
const KEPT: &str = "kept";

/// The message of a change that puts back what `step` of this window wrote
/// over `theirs`; of no step when it puts back what was deleted.
fn kept(owner: u64, step: Option<Step>, theirs: u64) -> String {
    format!("{KEPT}/{owner}/{}/{theirs}", step.map_or(-1, |(_, first)| first))
}

/// Whether the change of `message` kept something of the step that begins
/// at `first` in the window `owner`: whose it was kept from.
pub(super) fn kept_of(message: &str, owner: u64, first: i32) -> Option<u64> {
    let rest = message.strip_prefix(KEPT)?.strip_prefix('/')?;
    let (step, theirs) = rest.rsplit_once('/')?;
    (step == format!("{owner}/{first}")).then(|| theirs.parse().ok())?
}

/// Whether the record `value` is one that was put back after a delete.
pub(super) fn is_kept(doc: &LoroDoc, value: &loro::ValueOrContainer) -> bool {
    made_by(value)
        .and_then(|id| doc.get_change(id))
        .is_some_and(|change| change.message().starts_with(KEPT))
}

/// The last write of a step to each field, in `spans`, kept to those
/// `wanted`. One undone since isn't a step's.
fn writes(doc: &LoroDoc, spans: &VersionVector, until: &VersionVector, wanted: impl Fn(&Field) -> bool) -> HashMap<Field, Write> {
    let mut writes: HashMap<Field, Write> = HashMap::new();
    for change in until.sub_iter(spans).flat_map(|span| doc.export_json_in_id_span(span)) {
        let step = step_of(change.id.peer, change.msg.as_deref().unwrap_or_default());
        for op in change.ops {
            let ContainerID::Normal { .. } = op.container else { continue };
            let (key, value) = match op.content {
                JsonOpContent::Map(JsonMapOp::Insert { key, value }) => (key, Some(value)),
                JsonOpContent::Map(JsonMapOp::Delete { key }) => (key, None),
                _ => continue,
            };
            let field = (op.container, key);
            if !wanted(&field) {
                continue;
            }
            let order = (
                change.lamport + u32::try_from(op.counter - change.id.counter).unwrap_or(0),
                change.id.peer,
            );
            if writes.get(&field).is_some_and(|last| last.order > order) {
                continue;
            }
            // A record made anew isn't a value to put anywhere.
            let is_record = matches!(&value, Some(LoroValue::Container(_)));
            match step.filter(|_| !is_record) {
                Some(step) => {
                    let id = ID::new(change.id.peer, op.counter);
                    writes.insert(field, Write { step, order, id, value });
                }
                None => {
                    writes.remove(&field);
                }
            }
        }
    }
    writes
}

impl LoroProject {
    /// See to what was done at once with the changes taken in since
    /// `before`.
    pub(super) fn settle_together(&mut self, before: &Before) {
        self.say_what_came_back(before);
        let gone = std::mem::take(&mut self.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gone);
        // What of ours the first of each person's changes hadn't seen: with
        // none of it, nobody did anything at once.
        let me = self.author();
        let Some(&end) = before.version.get(&me) else { return };
        let now = self.doc.oplog_vv();
        let unseen = now
            .sub_iter(&before.version)
            .filter(|span| span.peer != me)
            .filter_map(|span| {
                let first = self.doc.get_change(ID::new(span.peer, span.counter.start))?;
                let seen = self.doc.try_frontiers_to_vv(&first.deps).ok()??;
                Some(seen.get(&me).copied().unwrap_or(0))
            })
            .min();
        let Some(from) = unseen.filter(|from| *from < end) else { return };
        let _span = tracing::info_span!("project.settle_together", ours = end - from, gone = gone.len()).entered();
        self.keep_what_was_worked_on(&gone, before, from, end);
        self.keep_edits_whole(before, from);
    }

    /// One edit of the two stands on what they both changed.
    fn keep_edits_whole(&mut self, before: &Before, from: i32) {
        let me = self.author();
        let mut seen_by_all = before.version.clone();
        seen_by_all.insert(me, from);
        let ours = writes(&self.doc, &seen_by_all, &before.version, |_| true);
        if ours.is_empty() {
            return;
        }
        let moved: HashSet<ContainerID> = placed(&ours).into_keys().filter(|id| self.is_item(id)).collect();
        let theirs = writes(&self.doc, &before.version, &self.doc.oplog_vv(), |field| {
            ours.contains_key(field) || is_of_place(&field.1) && moved.contains(&field.0)
        });
        let mut seen = Seen::default();
        // By the two steps: the fields of ours that stand, and that don't.
        let mut overlaps: BTreeMap<(Step, Step), (usize, Vec<Lost>)> = BTreeMap::new();
        for (field, their) in &theirs {
            let Some(our) = ours.get(field) else { continue };
            let of = |writes: &'_ HashMap<Field, Write>, key: &str| {
                writes.get(&(field.0.clone(), key.to_owned())).and_then(|write| write.value.clone())
            };
            // Both wrote the whole that's kept beside the parts, or the same.
            if our.value == their.value || parts::is_said_by_parts(&field.1, |key| of(&ours, key), |key| of(&theirs, key)) {
                continue;
            }
            if seen.had(&self.doc, their.id, our.id) != Some(false) {
                continue;
            }
            let (stands, lost) = overlaps.entry((our.step, their.step)).or_default();
            if our.order > their.order {
                *stands += 1;
            } else {
                lost.push((field.clone(), our.value.clone()));
            }
        }
        self.add_places(&moved, (&ours, &theirs), before, &mut seen, &mut overlaps);
        let began = |step: Step| self.doc.get_change(ID::new(step.0, step.1)).map(|change| (change.lamport, step.0));
        let mut told: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
        for ((our_step, their_step), (stands, lost)) in overlaps {
            if lost.is_empty() {
                continue;
            }
            if stands > 0 && began(our_step) > began(their_step) {
                for (field, value) in lost {
                    let Some(map) = self.doc.try_get_map(field.0.clone()).filter(|map| !map.is_deleted()) else {
                        continue;
                    };
                    if map.get_last_editor(&field.1) != Some(their_step.0) {
                        continue;
                    }
                    match value {
                        Some(value) => map.insert(&field.1, value),
                        None => map.delete(&field.1),
                    }
                    .expect("an edit to our own document");
                }
                let message = kept(self.past.owner(), Some(our_step), their_step.0);
                self.doc.set_next_commit_origin(UNSTEPPED);
                self.doc.set_next_commit_message(&message);
                self.doc.commit();
            } else {
                // Theirs stands: on all of it once they have heard of ours.
                let shown = self.state();
                let words = lost.iter().filter_map(|((id, key), _)| words_of(&self.doc, &shown, id, key));
                told.entry(their_step.0).or_default().extend(words);
            }
        }
        for (by, what) in told.into_iter().filter(|(_, what)| !what.is_empty()) {
            self.tell(Told {
                by,
                what: what.into_iter().collect(),
                deleted: false,
            });
        }
    }

    /// Where an item is, is one thing: what only one of two who moved it
    /// wrote of its place, the other had as it was before.
    fn add_places(
        &self,
        moved: &HashSet<ContainerID>,
        (ours, theirs): (&HashMap<Field, Write>, &HashMap<Field, Write>),
        before: &Before,
        seen: &mut Seen,
        overlaps: &mut BTreeMap<(Step, Step), (usize, Vec<Lost>)>,
    ) {
        if moved.is_empty() {
            return;
        }
        let (our_places, their_places) = (placed(ours), placed(theirs));
        let mut was = None;
        for id in moved {
            let (Some(our), Some(their)) = (our_places.get(id), their_places.get(id)) else {
                continue;
            };
            if seen.had(&self.doc, their.id, our.id) != Some(false) {
                continue;
            }
            let was = was.get_or_insert_with(|| self.read_at(before));
            let Some(item) = was.as_ref().zip(self.item_at(id)).and_then(|(was, id)| was.items.get(id)) else {
                continue;
            };
            // One on beats whose time alone was written followed the tempo.
            let has = |writes: &HashMap<Field, Write>, name: &str| writes.contains_key(&(id.clone(), name.to_owned()));
            let is_moved = |writes| ["track", "lane", "beats"].iter().any(|name| has(writes, name));
            if item.beats.is_some() && !(is_moved(ours) && is_moved(theirs)) {
                continue;
            }
            let (stands, lost) = overlaps.entry((our.step, their.step)).or_default();
            for (name, had) in item_fields(item).into_iter().take(PLACE) {
                let field = (id.clone(), name.to_owned());
                match (ours.contains_key(&field), theirs.get(&field)) {
                    (true, None) => *stands += 1,
                    (false, Some(their)) if their.value.as_ref() != Some(&had) => lost.push((field, Some(had))),
                    _ => {}
                }
            }
        }
    }

    /// The item whose record is `id`.
    fn item_at(&self, id: &ContainerID) -> Option<ItemId> {
        let path = self.doc.get_path_to_container(id)?;
        let [(ContainerID::Root { name, .. }, _), (_, loro::Index::Key(key))] = path.as_slice() else {
            return None;
        };
        (name.as_str() == ITEMS).then(|| key.parse().ok().map(ItemId)).flatten()
    }

    fn is_item(&self, id: &ContainerID) -> bool {
        self.item_at(id).is_some()
    }

    /// Of `gone`, tracks and items others took out, put back those a step
    /// here changed something of (or on) that they hadn't seen.
    fn keep_what_was_worked_on(&mut self, gone: &[At], before: &Before, from: i32, end: i32) {
        let is_still_gone = |(map, key): &&At| self.doc.get_map(*map).get(key).is_none();
        let gone: HashSet<&At> = gone.iter().filter(is_still_gone).collect();
        if gone.is_empty() {
            return;
        }
        // The records our steps wrote in since.
        let me = self.author();
        let mut touched: HashSet<ContainerID> = HashSet::new();
        let mut at = from;
        while at < end
            && let Some(change) = self.doc.get_change(ID::new(me, at))
        {
            let next = change.id.counter + change.len as i32;
            if step_of(me, change.message()).is_some() {
                let records = self.doc.get_changed_containers_in(ID::new(me, at), (next.min(end) - at) as usize);
                touched.extend(records.into_iter().filter(|id| matches!(id, ContainerID::Normal { .. })));
            }
            at = next;
        }
        if touched.is_empty() {
            return;
        }
        let Ok(then) = self.doc.fork_at(&before.at) else { return };
        let Some(was) = self.read_at(before) else { return };
        let emptied = emptied_since(&self.doc, &before.version);
        let deleted_by = |at: &At| Some(emptied.get(at.0)?.get(&at.1)?.1);
        let mut seen = Seen::default();
        let mut wanted: HashSet<At> = HashSet::new();
        for id in touched {
            let Some(path) = then.get_path_to_container(&id) else { continue };
            let Some((ContainerID::Root { name, .. }, _)) = path.first() else {
                continue;
            };
            let Some((_, loro::Index::Key(key))) = path.get(1) else { continue };
            let mut on = holders(name, key, &was);
            // A track put in a folder meanwhile, or moved in it.
            if name.as_str() == TRACKS
                && let Some(folder) = self.stored_folder(key)
            {
                on.push((TRACKS, folder.0.to_string()));
            }
            for on in on {
                let Some(by) = gone.contains(&on).then(|| deleted_by(&on)).flatten() else {
                    continue;
                };
                // One made here that they hadn't heard of: `rescue` puts it back.
                let ours = then.get_map(on.0).get(&on.1).as_ref().and_then(made_by);
                if ours.is_some_and(|ours| seen.had(&self.doc, by, ours) == Some(false)) {
                    continue;
                }
                // The last of ours: a delete that has seen it all was meant.
                if seen.had(&self.doc, by, ID::new(me, end - 1)) == Some(false) {
                    wanted.insert(on);
                }
            }
        }
        if wanted.is_empty() {
            return;
        }
        // And the folders it was in, where they went too.
        let tracks = wanted
            .iter()
            .filter(|(map, _)| *map == TRACKS)
            .filter_map(|(_, key)| key.parse().ok());
        for mut track in tracks.map(TrackId).collect::<Vec<_>>() {
            while let Some(folder) = was.tracks.get(track).and_then(|track| track.parent) {
                let at = (TRACKS, folder.0.to_string());
                if !gone.contains(&at) || !wanted.insert(at) {
                    break;
                }
                track = folder;
            }
        }
        // Everything on it that went with it, in the same change.
        let mut lost = Vec::new();
        let change_of = |id: ID| self.doc.get_change(id).map(|change| change.id);
        let with: HashSet<ID> = wanted.iter().filter_map(deleted_by).filter_map(change_of).collect();
        let mut from = HashSet::new();
        for (map, keys) in &emptied {
            for (key, (_, by)) in keys {
                let at = (*map, key.clone());
                let is_on = || holders(map, key, &was).iter().any(|on| wanted.contains(on));
                if self.doc.get_map(*map).get(key).is_some() || !(wanted.contains(&at) || is_on()) {
                    continue;
                }
                if change_of(*by).is_some_and(|change| with.contains(&change)) {
                    from.insert(by.peer);
                    lost.push(Replaced {
                        map,
                        key: key.clone(),
                        ours: *by,
                        theirs: None,
                        shadowed: false,
                    });
                }
            }
        }
        let keys: Vec<At> = lost.iter().map(|one| (one.map, one.key.clone())).collect();
        let message = kept(self.past.owner(), None, from.into_iter().max().unwrap_or(0));
        self.put_these_back(lost, Vec::new(), before, Some(&message));
        // Two people who worked in it both put it back: either's will do.
        let mut made = self.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for at in keys {
            made.here.remove(&at);
        }
    }

    /// The folder the document says the track `key` is in, there or not.
    fn stored_folder(&self, key: &str) -> Option<TrackId> {
        let record = self.doc.get_map(TRACKS).get(key)?.into_container().ok()?.into_map().ok()?;
        match record.get("parent")?.into_value().ok()? {
            LoroValue::I64(id) => u64::try_from(id).ok().map(TrackId),
            _ => None,
        }
    }

    /// Say which of the tracks and items a step here took out are back,
    /// since somebody was working on them.
    fn say_what_came_back(&mut self, before: &Before) {
        let back: Vec<(At, u64)> = {
            let mut made = self.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if made.emptied.is_empty() {
                return;
            }
            let back: Vec<_> = made
                .emptied
                .iter()
                .filter_map(|(map, key)| {
                    let record = self.doc.get_map(*map).get(key)?;
                    let by = made_by(&record).filter(|by| !before.version.includes_id(*by))?;
                    is_kept(&self.doc, &record).then(|| ((*map, key.clone()), by.peer))
                })
                .collect();
            for (at, _) in &back {
                made.emptied.remove(at);
            }
            back
        };
        if back.is_empty() {
            return;
        }
        let shown = self.state();
        let tracks: HashSet<&str> = back
            .iter()
            .filter(|((map, _), _)| *map == TRACKS)
            .map(|((_, key), _)| key.as_str())
            .collect();
        let mut told: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
        for ((map, key), by) in &back {
            let Ok(id) = key.parse() else { continue };
            let what = if *map == TRACKS {
                shown.tracks.get(TrackId(id)).map(|track| track.name.clone())
            } else {
                let on = shown.items.get(ItemId(id)).map(|item| item.track);
                on.filter(|track| !tracks.contains(track.0.to_string().as_str()))
                    .and_then(|track| shown.tracks.get(track))
                    .map(|track| format!("{} item", track.name))
            };
            told.entry(*by).or_default().extend(what);
        }
        for (by, what) in told.into_iter().filter(|(_, what)| !what.is_empty()) {
            self.tell(Told {
                by,
                what: what.into_iter().collect(),
                deleted: true,
            });
        }
    }

    /// Kept until the window asks; the last few, should none.
    fn tell(&mut self, told: Told) {
        const LAST: usize = 20;
        let excess = (self.told.len() + 1).saturating_sub(LAST);
        self.told.drain(..excess);
        self.told.push(told);
    }

    /// What somebody else's work took the place of here since this was last
    /// asked, oldest first.
    pub fn take_replaced(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }
}

/// The tracks and items the record `key` of `map` is, or is on, as `was`
/// had it.
fn holders(map: &str, key: &str, was: &ProjectState) -> Vec<At> {
    let track = |id: TrackId| (TRACKS, id.0.to_string());
    let on_item = |id: ItemId| {
        let on = was.items.get(id).map(|item| track(item.track));
        std::iter::once((ITEMS, id.0.to_string())).chain(on).collect::<Vec<_>>()
    };
    let number = key.split('/').next().and_then(|id| id.parse::<u64>().ok());
    let on = |at: Option<At>| match at {
        Some((ITEMS, id)) => id.parse().map(|id| on_item(ItemId(id))).unwrap_or_default(),
        Some(at) => vec![at],
        None => Vec::new(),
    };
    let on_chain = |owner: effect_chains::Owner| {
        let key = serde_json::to_string(&owner).unwrap_or_default();
        on(owner_at(SIGNAL_CHAINS, &key))
    };
    match map {
        TRACKS => number.map(|id| vec![track(TrackId(id))]).unwrap_or_default(),
        ITEMS => number.map(|id| on_item(ItemId(id))).unwrap_or_default(),
        TRACK_REGIONS | TRACK_MARKERS => number.map(|id| vec![track(TrackId(id))]).unwrap_or_default(),
        SENDS => {
            let send = number.and_then(|id| was.routing.send(routing::SendId(id)));
            send.map(|send| std::iter::once(send.from).chain(send.to_track_id()).map(track).collect())
                .unwrap_or_default()
        }
        ENVELOPES | ENVELOPE_POINTS => {
            let Some(envelope) = number.and_then(|id| was.automation.get(automation::EnvelopeId(id))) else {
                return Vec::new();
            };
            let target = serde_json::to_value(&envelope.target).unwrap_or_default();
            let id = |at: &str| target.pointer(at).and_then(serde_json::Value::as_u64);
            if let Some(id) = id("/holder/track") {
                return vec![track(TrackId(id))];
            }
            if let Some(id) = id("/holder/item").or_else(|| id("/holder/take/item")) {
                return on_item(ItemId(id));
            }
            if let Some(send) = id("/holder/send") {
                return holders(SENDS, &send.to_string(), was);
            }
            let slot = id("/holder/slot").and_then(|slot| was.effects.block(slot));
            slot.map(|found| on_chain(found.0)).unwrap_or_default()
        }
        SIGNAL_BLOCKS => {
            let found = number.and_then(|id| was.effects.block(id));
            found.map(|found| on_chain(found.0)).unwrap_or_default()
        }
        _ => on(owner_at(map, key)),
    }
}
