//! Two people making something at once: neither loses theirs.
//!
//! Whoever adds a track, an item or an effect takes the next free number,
//! so two people adding one at the same moment take the same number. The
//! document keeps one record a key, and one of the two is gone from every
//! copy without a word. The copy that made the one that's gone puts it
//! back, under a fresh number, as a step of its own (which no undo takes
//! back: it's nothing the person did, and what's at the old number by then
//! is somebody else's):
//!
//! - **What was made here** is remembered as it's made ([`Made`], by a
//!   subscription, from this copy's own edits only). A copy that only
//!   reads what another holds makes nothing, so it never puts anything back.
//! - **A change taken in** that leaves somebody else's record at such a key
//!   (or none: they made one and took it back) is looked at once: made by
//!   someone who hadn't seen ours, ours is lost. Someone who had seen it
//!   replaced or removed it on purpose, and it stays so.
//! - **Putting it back** ([`put_back`]) is a pure function of the project
//!   before the change and after it: what was lost comes back beside what
//!   it was beside, and what pointed at it (a track's items, its sends, its
//!   effects, its automation) follows it to its new number.
//!
//! It converges because one copy alone does it, and what it does is an
//! ordinary edit every other copy takes in. Two people who put theirs back
//! at once may pick one number again: each round one of them keeps it, so
//! it ends.
//!
//! What there is one of on each track (its lanes, its automation mode, one
//! envelope a parameter) can come out crossed: the track of the two that's
//! kept is ours, and the lanes at its number are theirs. Theirs move when
//! they put their track back; until then ours wait ([`Waiting`]).
//!
//! An undo is told apart the same way ([`LoroProject::step`]): Loro takes
//! back "a track at 2" by emptying 2, whoever's is there by now, and brings
//! a removed one back by filling 2 again. What was somebody else's there
//! stays, and ours comes back beside it.
//!
//! With nothing lost, taking changes in costs a look at each key they
//! replaced. The project is read only when something was.
//!
//! What isn't covered: what was made is remembered in memory, so a copy
//! closed before it heard of the other's change puts nothing back; a
//! history let go of (a shallow snapshot) can't say who had seen what, and
//! is taken as seen; of two sets of lanes, modes or envelopes made at once
//! on a track both had, one stays; and what isn't in [`WATCHED`] (edit
//! groups, variant groups, a typed chart's bars, cues) is
//! still one or the other when both add one at once.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use effect_chains::{BlockId, OwnedChain};
use group::GroupId;
use loro::event::Diff;
use loro::{ContainerID, ContainerTrait, EventTriggerKind, ID, JsonMapOp, JsonOpContent, ValueOrContainer};
use marker::{MarkId, OneTrack};
use note_map::MapOwner;
use project::lanes;
use routing::{Destination, Send, SendId};

use super::*;

/// A comment's words, by their field.
const WORDS: &str = "text";

/// The maps whose records are made by number (or belong to something that
/// is), by name.
const WATCHED: [&str; 20] = [
    TRACKS,
    ITEMS,
    MARKERS,
    REGIONS,
    SENDS,
    ENVELOPES,
    ENVELOPE_POINTS,
    POOLS,
    AUTOMATION_ITEMS,
    COMPINGS,
    GROUPS,
    SNAPSHOTS,
    AUTOMATION_MODES,
    COMP_HOLDS,
    LEVELERS,
    SIGNAL_CHAINS,
    SIGNAL_BLOCKS,
    TRACK_REGIONS,
    TRACK_MARKERS,
    POINTS,
];

/// The origin Loro gives the commits of a step undone or redone.
const UNDO: &str = "undo";

/// A record's place: its map, and its key there.
pub(super) type At = (&'static str, String);

/// Whether `map` holds tracks' own marks, which share their numbers.
fn is_track_marks(map: &str) -> bool {
    matches!(map, TRACK_REGIONS | TRACK_MARKERS)
}

/// The records this copy made that are still the document's, and those a
/// change taken in has put another in the place of, not looked at yet.
#[derive(Default)]
pub(crate) struct Made {
    pub(super) here: HashMap<At, ID>,
    /// Which of them are tracks' own marks, by their numbers.
    marks: HashMap<u64, Vec<At>>,
    replaced: Vec<Replaced>,
    waiting: Vec<Waiting>,
    /// The keys whose record of ours has another number since.
    moved: HashSet<At>,
    /// The records others put since this copy first made one, still there:
    /// no step of ours has to do with them, so none takes them back.
    others: HashMap<At, ID>,
    /// The latest track fields received while local steps could still undo them.
    incoming: HashMap<(ContainerID, String), i64>,
    /// End of the newest local step when a remote field arrives.
    through: i64,
    /// Undo and redo carry the original step's start to the opposite stack.
    stepping: Option<i64>,
    /// Whether a step was made here, which could be taken back.
    ever: bool,
    /// The tracks and items a change taken in took out, not looked at yet.
    pub(super) gone: Vec<At>,
    /// Those a step made here took out.
    pub(super) emptied: HashSet<At>,
}

/// A record made here that isn't at its key any more.
pub(super) struct Replaced {
    pub(super) map: &'static str,
    pub(super) key: String,
    /// The step that made ours.
    pub(super) ours: ID,
    /// The step that made the one there now; none when the key was emptied.
    pub(super) theirs: Option<ID>,
    /// A region a marker took the number of, or a track's mark another
    /// track's has the number of: its record is still there, and no copy
    /// shows it.
    pub(super) shadowed: bool,
}

impl Replaced {
    /// A track's own mark whose number another track's took: shown, or the
    /// other is, by the order of their tracks.
    fn is_one_of_two_shown(&self) -> bool {
        self.shadowed && is_track_marks(self.map)
    }

    /// Whether `project` shows the track mark this is.
    fn is_shown(&self, project: &ProjectState) -> bool {
        let Some((track, id)) = self.key.split_once('/') else {
            return false;
        };
        let (Ok(track), Ok(id)) = (track.parse().map(TrackId), id.parse().map(MarkId)) else {
            return false;
        };
        project
            .track_marks
            .tracks()
            .filter(|(on, _)| *on == track)
            .any(|(_, marks)| match self.map {
                TRACK_REGIONS => marks.regions.iter().any(|region| region.id == id),
                _ => marks.markers.iter().any(|marker| marker.id == id),
            })
    }
}

impl Made {
    /// Whether taking changes in can leave nothing to do.
    fn is_empty(&self) -> bool {
        self.here.is_empty() && self.waiting.is_empty()
    }

    /// Forget what was replaced: a whole history taken in is no edit made
    /// at once with ours.
    pub(crate) fn forget_replaced(&mut self) {
        self.replaced.clear();
    }

    /// `key` of `map` holds a record this copy made, or something else.
    fn made(&mut self, map: &'static str, key: &str, record: Option<ID>) {
        let at = (map, key.to_owned());
        match record {
            Some(id) => self.put(at, id),
            None => {
                self.take(&at);
            }
        }
    }

    fn put(&mut self, at: At, id: ID) {
        if let Some(number) = number_in(&at.1).filter(|_| is_track_marks(at.0)) {
            let same = self.marks.entry(number).or_default();
            if !same.contains(&at) {
                same.push(at.clone());
            }
        }
        self.here.insert(at, id);
    }

    fn take(&mut self, at: &At) -> Option<ID> {
        if let Some(same) = number_in(&at.1)
            .filter(|_| is_track_marks(at.0))
            .and_then(|number| self.marks.get_mut(&number))
        {
            same.retain(|kept| kept != at);
        }
        self.here.remove(at)
    }

    /// `key` of `map` came to hold `theirs` by a change taken in.
    fn taken_in(&mut self, map: &'static str, key: &str, theirs: Option<ID>) {
        let mut replaced = |map: &'static str, shadowed: bool| {
            if let Some(ours) = self.take(&(map, key.to_owned())) {
                self.replaced.push(Replaced {
                    map,
                    key: key.to_owned(),
                    ours,
                    theirs,
                    shadowed,
                });
            }
        };
        replaced(map, false);
        // Markers and regions share their numbers, and a marker is read first.
        if map == MARKERS && theirs.is_some() {
            replaced(REGIONS, true);
        }
        // So do every track's own marks, whichever track they're on.
        if is_track_marks(map) && theirs.is_some() {
            let same = number_in(key).and_then(|number| self.marks.get(&number)).cloned();
            for at in same.unwrap_or_default() {
                if let Some(ours) = self.take(&at) {
                    self.replaced.push(Replaced {
                        map: at.0,
                        key: at.1,
                        ours,
                        theirs,
                        shadowed: true,
                    });
                }
            }
        }
    }
}

/// The step that made the record `value` is.
pub(super) fn made_by(value: &ValueOrContainer) -> Option<ID> {
    match value {
        ValueOrContainer::Container(container) => match container.id() {
            ContainerID::Normal { peer, counter, .. } => Some(ID::new(peer, counter)),
            ContainerID::Root { .. } => None,
        },
        ValueOrContainer::Value(_) => None,
    }
}

/// A subscription that keeps `made` true.
pub(crate) fn watch_made(doc: &LoroDoc, undo: &mut UndoManager, made: Arc<Mutex<Made>>) -> loro::Subscription {
    let steps = made.clone();
    undo.set_on_push(Some(Box::new(move |_, span, _| {
        let mut steps = steps.lock().unwrap_or_else(PoisonError::into_inner);
        steps.through = i64::from(span.end);
        let mut meta = loro::UndoItemMeta::new();
        meta.set_value(LoroValue::I64(steps.stepping.unwrap_or(i64::from(span.start))));
        meta
    })));
    let peer = doc.peer_id();
    doc.subscribe_root(Arc::new(move |event: loro::event::DiffEvent<'_>| {
        let mut made = made.lock().unwrap_or_else(PoisonError::into_inner);
        let taken_in = match event.triggered_by {
            EventTriggerKind::Local => false,
            EventTriggerKind::Import if made.ever || !made.is_empty() => true,
            EventTriggerKind::Import | EventTriggerKind::Checkout => return,
        };
        // A step of the person's, not one taken back or a putting back.
        let is_step = !taken_in && !matches!(event.origin, UNSTEPPED | UNDO);
        made.ever |= is_step;
        for diff in &event.events {
            if taken_in
                && let [(ContainerID::Root { name, .. }, _), (_, loro::Index::Key(_))] = diff.path
                && name.as_str() == TRACKS
                && let Diff::Map(delta) = &diff.diff
            {
                let through = made.through;
                for key in delta.updated.keys() {
                    made.incoming.insert((diff.target.clone(), key.to_string()), through);
                }
            }
            let ContainerID::Root { name, .. } = diff.target else { continue };
            let Some(map) = WATCHED.into_iter().find(|map| *map == name.as_str()) else {
                continue;
            };
            let Diff::Map(delta) = &diff.diff else { continue };
            for (key, value) in &delta.updated {
                let record = value.as_ref().and_then(made_by);
                if matches!(map, TRACKS | ITEMS) && record.is_none() {
                    if taken_in {
                        made.gone.push((map, key.to_string()));
                    } else if is_step {
                        made.emptied.insert((map, key.to_string()));
                    }
                }
                let is_ours = record.is_some_and(|id| id.peer == peer);
                match record.filter(|_| taken_in && !is_ours) {
                    Some(id) => made.others.insert((map, key.to_string()), id),
                    None => made.others.remove(&(map, key.to_string())),
                };
                if is_step && is_ours {
                    made.moved.remove(&(map, key.to_string()));
                }
                if !taken_in {
                    made.made(map, key, record.filter(|_| is_ours));
                } else if !is_ours {
                    made.taken_in(map, key, record);
                }
            }
        }
    }))
}

/// Where the document was before changes were taken in.
pub(crate) struct Before {
    pub(super) at: loro::Frontiers,
    pub(super) version: VersionVector,
    /// What this copy had then, when it isn't simply the document then.
    read: Option<ProjectState>,
}

impl LoroProject {
    /// Where the document is, to put back from; none when nothing was done
    /// here, so there's nothing to lose.
    pub(crate) fn before_taking_in(&self) -> Option<Before> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        (made.ever || !made.is_empty()).then(|| Before {
            at: self.doc.state_frontiers(),
            version: self.doc.oplog_vv(),
            read: None,
        })
    }

    /// Put back what was made here and lost to the changes taken in since
    /// `before`, as one step. Nothing lost, nothing read or written.
    pub(crate) fn put_back_lost(&mut self, before: &Before) {
        let (replaced, waiting) = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            (std::mem::take(&mut made.replaced), std::mem::take(&mut made.waiting))
        };
        let mut lost = made_at_once(&self.doc, replaced, &before.version);
        if lost.iter().any(Replaced::is_one_of_two_shown) {
            let now = self.raw();
            let (shown, hidden) = lost
                .into_iter()
                .partition(|one: &Replaced| one.is_one_of_two_shown() && one.is_shown(&now));
            lost = hidden;
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            for one in shown {
                made.put((one.map, one.key), one.ours);
            }
        }
        self.put_these_back(lost, waiting, before, None);
    }

    /// `lost`, records of ours another's took the place of since `before`,
    /// and what of `waiting` can go back now, put back as one step.
    pub(super) fn put_these_back(&mut self, mut lost: Vec<Replaced>, mut waiting: Vec<Waiting>, before: &Before, message: Option<&str>) {
        if lost.is_empty() && waiting.is_empty() {
            return;
        }
        let _span = tracing::info_span!("project.put_back", records = lost.len(), waiting = waiting.len()).entered();
        let was = if lost.is_empty() { None } else { self.read_at(before) };
        if was.is_none() && !lost.is_empty() {
            tracing::warn!(
                records = lost.len(),
                "two people made something at once, and this copy's can't be read to put back"
            );
            lost.clear();
        }
        let now = self.raw();
        let keys = Lost::new(&self.doc, &lost);
        let homes = Homes::new(&self.doc, &keys);
        for one in &mut waiting {
            one.kept.follow(&homes);
        }
        let mut after = now.clone();
        if let Some(was) = &was {
            after = put_back(&self.doc, was, &now, &keys, &homes);
            waiting.extend(self.kept_from(was, &lost, &homes));
        }
        let settled = settle(&self.doc, &mut after, &mut waiting);
        {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            made.waiting = waiting;
            let gone = lost.iter().filter(|one| !keys.is_empty_now(one.map, &one.key));
            made.moved.extend(gone.map(|one| (one.map, one.key.clone())));
        }
        if lost.is_empty() && !settled {
            return;
        }
        write(&self.doc, &now, &after).expect("an edit to our own document");
        // One put back under a number of its own leaves no record hidden
        // behind the one that took its old number.
        for Replaced { map, key, ours, .. } in lost.iter().filter(|lost| lost.shadowed) {
            let records = self.doc.get_map(*map);
            if records.get(key).as_ref().and_then(made_by) == Some(*ours) {
                records.delete(key).expect("an edit to our own document");
            }
        }
        // Undone, what was on ours would go on theirs, which has its number.
        self.doc.set_next_commit_origin(UNSTEPPED);
        if let Some(message) = message {
            self.doc.set_next_commit_message(message);
        }
        self.doc.commit();
        // A track put back under its own number shows again what was hidden
        // with it (its items' lanes): read whole, not from the last read.
        if keys.any_empty() {
            *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = None;
            self.raw();
        }
    }

    /// Refuse before popping the step. Removing the last item frees the
    /// track, and the same Undo then works without changing anyone's stack.
    pub(crate) fn check_track_removal(&self) -> Result<(), ProjectError> {
        let Some(LoroValue::I64(start)) = self.undo.top_undo_value() else {
            return Ok(());
        };
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if made.others.is_empty() {
            return Ok(());
        }
        let mut project = None;
        for ((map, key), creator) in &made.others {
            if *map != ITEMS {
                continue;
            }
            let Ok(id) = key.parse() else { continue };
            let Some(item) = project.get_or_insert_with(|| self.state()).items.get(ItemId(id)) else {
                continue;
            };
            if made
                .here
                .get(&(TRACKS, item.track.0.to_string()))
                .is_some_and(|id| i64::from(id.counter) >= start)
            {
                return Err(ProjectRefusal::TrackInUse {
                    track: item.track,
                    by: creator.peer,
                }
                .into());
            }
        }
        Ok(())
    }

    /// Undo or redo a step, leaving what somebody else has made at the same
    /// numbers since: whether there was one.
    pub(crate) fn step(&mut self, history: HistoryAction) -> LoroResult<bool> {
        let top = match history {
            HistoryAction::Undo => self.undo.top_undo_value(),
            HistoryAction::Redo => self.undo.top_redo_value(),
        };
        let Some(LoroValue::I64(start)) = top else { return Ok(false) };
        let (theirs, incoming) = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            made.stepping = Some(start);
            let keys = made
                .incoming
                .iter()
                .filter(|(_, until)| start < **until)
                .map(|(field, _)| field.clone())
                .collect::<Vec<_>>();
            (made.others.clone(), keys)
        };
        // A map inverse may write over a later remote edit. Keep those
        // fields through this step, but allow steps made after the import.
        let keep: Vec<_> = incoming
            .into_iter()
            .filter_map(|(id, key)| {
                let map = self.doc.try_get_map(id)?;
                let current = map.get(&key).and_then(|v| v.into_value().ok());
                Some((map, key, current))
            })
            .collect();
        let before = self.doc.state_frontiers();
        let said = agents_comments(&self.doc);
        let done = match history {
            HistoryAction::Undo => self.undo.undo(),
            HistoryAction::Redo => self.undo.redo(),
        };
        self.made.lock().unwrap_or_else(PoisonError::into_inner).stepping = None;
        let done = done?;
        if done {
            self.preserve(keep)?;
            self.spare(theirs, &before);
            self.keep_said(&said);
        }
        Ok(done)
    }

    pub(super) fn preserve(&self, keep: Vec<(LoroMap, String, Option<LoroValue>)>) -> LoroResult<()> {
        let mut changed = false;
        for (map, key, value) in keep {
            if map.is_deleted() || map.get(&key).and_then(|v| v.into_value().ok()) == value {
                continue;
            }
            match value {
                Some(value) => map.insert(&key, value)?,
                None => map.delete(&key)?,
            }
            changed = true;
        }
        if changed {
            self.doc.set_next_commit_origin(UNSTEPPED);
            self.doc.commit();
        }
        Ok(())
    }

    /// What agents had `said` before a step was undone or redone is still
    /// there: an agent works in this copy, so what it wrote in a batch with
    /// other edits is part of a step, and it's still not this person's to
    /// take back. Its words only: where it is and which track it's about
    /// follow the song, and anyone may tick it.
    fn keep_said(&mut self, said: &BTreeMap<String, Fields>) {
        let now = agents_comments(&self.doc);
        let lost: BTreeMap<String, Fields> = said
            .iter()
            .filter_map(|(id, was)| {
                let Some(here) = now.get(id) else {
                    return Some((id.clone(), was.clone()));
                };
                let words = was.get(WORDS).filter(|words| here.get(WORDS) != Some(*words))?;
                let mut fields = here.clone();
                fields.insert(WORDS.into(), words.clone());
                Some((id.clone(), fields))
            })
            .collect();
        if lost.is_empty() {
            return;
        }
        let there: BTreeMap<String, Fields> = now.into_iter().filter(|(id, _)| lost.contains_key(id)).collect();
        write_records(&self.doc.get_map(COMMENTS), &there, &lost).expect("an edit to our own document");
        self.doc.set_next_commit_origin(UNSTEPPED);
        self.doc.commit();
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Those of `theirs` (others' records as the document was at `before`)
    /// the step just undone or redone took out or put ours over, put back;
    /// and ours beside them, under a number of its own.
    fn spare(&mut self, theirs: HashMap<At, ID>, before: &loro::Frontiers) {
        let hit: Vec<(At, Option<ID>)> = theirs
            .into_iter()
            .filter_map(|((map, key), was)| {
                let now = self.doc.get_map(map).get(&key).as_ref().and_then(made_by);
                (now != Some(was)).then_some(((map, key), now))
            })
            .collect();
        if hit.is_empty() {
            return;
        }
        let Ok(then) = self.doc.fork_at(before) else {
            tracing::warn!(
                records = hit.len(),
                "a step undone took what others made, and it can't be read to put back"
            );
            return;
        };
        let undone = Before {
            at: self.doc.state_frontiers(),
            version: self.doc.oplog_vv(),
            read: Some(view(&without_what_was_there(self.doc.fork(), &then))),
        };
        let mut ours = Vec::new();
        for ((map, key), now) in &hit {
            let Some(ValueOrContainer::Container(loro::Container::Map(record))) = then.get_map(*map).get(key) else {
                continue;
            };
            let back = self
                .doc
                .get_map(*map)
                .insert_container(key, LoroMap::new())
                .expect("an edit to our own document");
            copy_record(&record, &back);
            // One of ours that has another number already doesn't come twice;
            // and what there's one of on something both have is theirs again.
            let is_moved = {
                let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
                made.moved.contains(&(*map, key.clone()))
            };
            let is_on_both = owner_at(map, key).is_some_and(|owner| !hit.iter().any(|(at, _)| *at == owner));
            if let Some(now) = now.filter(|_| !is_moved && !is_on_both) {
                ours.push(Replaced {
                    map,
                    key: key.clone(),
                    ours: now,
                    theirs: made_by(&ValueOrContainer::Container(loro::Container::Map(back))),
                    shadowed: false,
                });
            }
        }
        for (list, map) in [(ORDER, TRACKS), (SNAPSHOT_ORDER, SNAPSHOTS), (SIGNAL_BLOCK_ORDER, SIGNAL_BLOCKS)] {
            let was = read_list(&then, list);
            let now = read_list(&self.doc, list);
            let mut ids = now.clone();
            for (at, id) in was.iter().enumerate() {
                let is_back = hit.iter().any(|((hit_map, key), _)| *hit_map == map && key == id);
                if is_back && !ids.contains(id) {
                    let above = was[..at].iter().rev().find_map(|above| ids.iter().position(|kept| kept == above));
                    ids.insert(above.map_or(0, |above| above + 1), id.clone());
                }
            }
            if ids != now {
                write_order(&self.doc.get_movable_list(list), &ids).expect("an edit to our own document");
            }
        }
        self.doc.set_next_commit_origin(UNSTEPPED);
        self.doc.commit();
        let waiting = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            // Theirs still, whoever's step brought it back.
            for (at, _) in hit {
                if let Some(id) = self.doc.get_map(at.0).get(&at.1).as_ref().and_then(made_by) {
                    made.take(&at);
                    made.others.insert(at, id);
                }
            }
            std::mem::take(&mut made.waiting)
        };
        // What hung on theirs shows again: read whole.
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.put_these_back(ours, waiting, &undone, None);
    }

    /// What `was` had one of on something, `lost`, to go back when its
    /// place is free. What's on a track with a new number has gone with it
    /// ([`follow_tracks`]), but for an envelope.
    fn kept_from(&self, was: &ProjectState, lost: &[Replaced], homes: &Homes) -> Vec<Waiting> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let mut seen = Seen::default();
        let kept = |replaced: &Replaced| {
            let mut kept = Kept::of(replaced.map, &replaced.key, was)?;
            let on = kept.on();
            if !matches!(kept, Kept::Envelope(..)) && on.is_some_and(|(map, id)| homes.is_moved(map, id)) {
                return None;
            }
            // Theirs is on something of theirs with the same number, made
            // without seeing ours: it will move. On something both had, it
            // stays, and so ours can't be there.
            let on = on.and_then(|(map, id)| made.here.get(&(map, id.to_string())));
            let waits = replaced
                .theirs
                .zip(on.copied())
                .is_some_and(|(theirs, on)| seen.had(&self.doc, theirs, on) == Some(false));
            kept.follow(homes);
            Some(Waiting { kept, waits })
        };
        lost.iter().filter_map(kept).collect()
    }

    /// The project at `before`: as last read, if that was then.
    pub(super) fn read_at(&self, before: &Before) -> Option<ProjectState> {
        if before.read.is_some() {
            return before.read.clone();
        }
        let read = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|(at, _)| *at == before.at)
            .map(|(_, project)| project.clone());
        read.or_else(|| self.state_at(&before.version.encode()))
    }
}

/// `undone`, a copy of the document after a step was undone or redone,
/// without what `then`, the document before it, had already (but for the
/// tracks, which say where each was): what the step brought back.
fn without_what_was_there(undone: LoroDoc, then: &LoroDoc) -> LoroDoc {
    for map in WATCHED.into_iter().filter(|map| *map != TRACKS) {
        let (records, had) = (undone.get_map(map), then.get_map(map));
        let mut same = Vec::new();
        records.for_each(|key, record| {
            let id = made_by(&record);
            if id.is_some() && had.get(key).as_ref().and_then(made_by) == id {
                same.push(key.to_owned());
            }
        });
        for key in same {
            records.delete(&key).expect("an edit to our own document");
        }
    }
    undone.commit();
    undone
}

/// The record that what `key` of `map` holds is on, when there's one of it
/// on each: a track's or an item's lanes, mode, holds, leveler or chain.
pub(super) fn owner_at(map: &str, key: &str) -> Option<At> {
    use effect_chains::Owner;
    match map {
        COMPINGS => match owner(key)? {
            lanes::Owner::Track(track) => Some((TRACKS, track.0.to_string())),
            lanes::Owner::Item(item) => Some((ITEMS, item.0.to_string())),
        },
        AUTOMATION_MODES | COMP_HOLDS | LEVELERS => Some((TRACKS, key.to_owned())),
        SIGNAL_CHAINS => match serde_json::from_str::<Owner>(key).ok()? {
            Owner::Track(track) | Owner::Input(track) => Some((TRACKS, track.0.to_string())),
            Owner::Item(item) => Some((ITEMS, item.0.to_string())),
            // The song's own, which both have.
            Owner::Master | Owner::Monitoring | Owner::Mastering => Some((TRACKS, String::new())),
        },
        _ => None,
    }
}

/// The first record in `doc` that is on a track or an item that's `gone`.
pub(super) fn owned_by(
    doc: &LoroDoc,
    gone_track: impl Fn(TrackId) -> bool,
    gone_item: impl Fn(ItemId) -> bool,
) -> Option<(&'static str, String)> {
    for map in [
        COMPINGS,
        AUTOMATION_MODES,
        COMP_HOLDS,
        LEVELERS,
        SIGNAL_CHAINS,
        TRACK_REGIONS,
        TRACK_MARKERS,
    ] {
        for key in doc.get_map(map).keys() {
            let on = if is_track_marks(map) {
                key.split_once('/').map(|(track, _)| (TRACKS, track.to_owned()))
            } else {
                owner_at(map, &key)
            };
            let is_gone = on
                .and_then(|(owner, id)| Some((owner, id.parse::<u64>().ok()?)))
                .is_some_and(|(owner, id)| {
                    if owner == TRACKS {
                        gone_track(TrackId(id))
                    } else {
                        gone_item(ItemId(id))
                    }
                });
            if is_gone {
                return Some((map, key.to_string()));
            }
        }
    }
    None
}

/// Every field of `from` in `to`, records in it as records.
pub(super) fn copy_record(from: &LoroMap, to: &LoroMap) {
    const OWN: &str = "an edit to our own document";
    from.for_each(|name, value| match value {
        ValueOrContainer::Container(loro::Container::Map(inner)) => {
            copy_record(&inner, &to.insert_container(name, LoroMap::new()).expect(OWN));
        }
        value => to.insert(name, value.get_deep_value()).expect(OWN),
    });
}

/// Those of `replaced` whose place was taken by somebody who hadn't seen
/// ours. A history that can't say (let go of) is taken as seen.
fn made_at_once(doc: &LoroDoc, replaced: Vec<Replaced>, before: &VersionVector) -> Vec<Replaced> {
    let emptied = if replaced.iter().any(|one| one.theirs.is_none()) {
        emptied_since(doc, before)
    } else {
        HashMap::new()
    };
    let mut seen = Seen::default();
    replaced
        .into_iter()
        .filter(|one| {
            let by = one.theirs.or_else(|| emptied.get(one.map)?.get(&one.key).map(|(_, id)| *id));
            by.is_some_and(|by| seen.had(doc, by, one.ours) == Some(false))
        })
        .collect()
}

/// What whoever made each change had seen, worked out once a change: one
/// that removes a thousand items is asked about a thousand times.
#[derive(Default)]
pub(super) struct Seen(HashMap<ID, Option<VersionVector>>);

impl Seen {
    /// Whether whoever made the step `by` had seen the step `what`,
    /// somebody else's; none when the history can't say.
    pub(super) fn had(&mut self, doc: &LoroDoc, by: ID, what: ID) -> Option<bool> {
        let change = doc.try_get_change(by).ok()??;
        self.0
            .entry(change.id)
            .or_insert_with(|| doc.try_frontiers_to_vv(&change.deps).ok()?)
            .as_ref()
            .map(|seen| seen.includes_id(what))
    }
}

/// Each watched key emptied since `before`, by map, with the last step to,
/// as the document orders them.
pub(super) fn emptied_since(doc: &LoroDoc, before: &VersionVector) -> HashMap<&'static str, HashMap<String, (u32, ID)>> {
    let mut emptied: HashMap<&'static str, HashMap<String, (u32, ID)>> = HashMap::new();
    for change in doc.oplog_vv().sub_iter(before).flat_map(|span| doc.export_json_in_id_span(span)) {
        for op in &change.ops {
            let (ContainerID::Root { name, .. }, JsonOpContent::Map(JsonMapOp::Delete { key })) = (&op.container, &op.content) else {
                continue;
            };
            let Some(map) = WATCHED.into_iter().find(|map| *map == name.as_str()) else {
                continue;
            };
            let order = change.lamport + u32::try_from(op.counter - change.id.counter).unwrap_or(0);
            let id = ID::new(change.id.peer, op.counter);
            let last = emptied.entry(map).or_default().entry(key.to_string()).or_insert((order, id));
            if (order, id.peer) > (last.0, last.1.peer) {
                *last = (order, id);
            }
        }
    }
    emptied
}

// ── what was lost, and its new number ───────────────────────────────────

/// The keys lost, by map, and whether nothing is there now (so the record
/// goes back where it was, and all that points at it is right again).
struct Lost(BTreeMap<&'static str, BTreeMap<String, bool>>);

impl Lost {
    fn new(doc: &LoroDoc, replaced: &[Replaced]) -> Lost {
        let mut lost = Lost(BTreeMap::new());
        for Replaced { map, key, .. } in replaced {
            let empty = doc.get_map(*map).get(key).is_none();
            lost.0.entry(*map).or_default().insert(key.clone(), empty);
        }
        lost
    }

    fn is_empty_now(&self, map: &str, key: &str) -> bool {
        self.0.get(map).and_then(|keys| keys.get(key)) == Some(&true)
    }

    fn any_empty(&self) -> bool {
        self.0.values().flat_map(BTreeMap::values).any(|empty| *empty)
    }

    fn has(&self, map: &str, key: &str) -> bool {
        self.0.get(map).is_some_and(|keys| keys.contains_key(key))
    }

    fn has_id(&self, map: &str, id: u64) -> bool {
        self.0.contains_key(map) && self.has(map, &id.to_string())
    }
}

/// Old number → new.
type Ids = BTreeMap<u64, u64>;

/// Where each lost thing goes: its new number, by its old one.
#[derive(Default)]
struct Homes {
    tracks: Ids,
    items: Ids,
    markers: Ids,
    regions: Ids,
    sends: Ids,
    envelopes: Ids,
    pools: Ids,
    automation_items: Ids,
    blocks: Ids,
    groups: Ids,
    snapshots: Ids,
    points_of_interest: Ids,
    /// By their whole key (`track/id`).
    track_regions: BTreeMap<String, u64>,
    track_markers: BTreeMap<String, u64>,
    /// The envelopes the document has a record of, read or not: of two on
    /// one parameter, one is hidden.
    stored_envelopes: BTreeSet<u64>,
}

/// The number in a key: all of it, or what follows its track.
fn number_in(key: &str) -> Option<u64> {
    key.rsplit('/').next()?.parse().ok()
}

/// A number for each key lost from `maps`, which share their numbers: one
/// no record of theirs has, or its own when its place is empty.
fn fresh<const N: usize>(doc: &LoroDoc, maps: [&'static str; N], lost: &Lost) -> [BTreeMap<String, u64>; N] {
    let mut taken: BTreeSet<u64> = BTreeSet::new();
    let any = maps.iter().any(|map| lost.0.contains_key(map));
    for map in maps.into_iter().filter(|_| any) {
        taken.extend(doc.get_map(map).keys().filter_map(|key| number_in(key.as_str())));
        taken.extend(
            lost.0
                .get(map)
                .into_iter()
                .flat_map(|keys| keys.keys())
                .filter_map(|key| number_in(key)),
        );
    }
    let mut last = taken.last().copied().unwrap_or(0);
    maps.map(|map| {
        let mut keys: Vec<(u64, &String, bool)> = lost
            .0
            .get(map)
            .into_iter()
            .flatten()
            .filter_map(|(key, empty)| Some((number_in(key)?, key, *empty)))
            .collect();
        keys.sort_unstable();
        keys.into_iter()
            .map(|(id, key, empty)| {
                if empty {
                    return (key.clone(), id);
                }
                loop {
                    last = last.wrapping_add(1);
                    if last != 0 && taken.insert(last) {
                        return (key.clone(), last);
                    }
                }
            })
            .collect()
    })
}

fn by_number(keys: BTreeMap<String, u64>) -> Ids {
    keys.into_iter().filter_map(|(key, new)| Some((key.parse().ok()?, new))).collect()
}

fn home(ids: &Ids, id: u64) -> u64 {
    ids.get(&id).copied().unwrap_or(id)
}

impl Homes {
    fn new(doc: &LoroDoc, lost: &Lost) -> Homes {
        let one = |map: &'static str| {
            let [keys] = fresh(doc, [map], lost);
            by_number(keys)
        };
        let [markers, regions] = fresh(doc, [MARKERS, REGIONS], lost);
        let [track_regions, track_markers] = fresh(doc, [TRACK_REGIONS, TRACK_MARKERS], lost);
        Homes {
            tracks: one(TRACKS),
            items: one(ITEMS),
            markers: by_number(markers),
            regions: by_number(regions),
            sends: one(SENDS),
            envelopes: one(ENVELOPES),
            pools: one(POOLS),
            automation_items: one(AUTOMATION_ITEMS),
            blocks: one(SIGNAL_BLOCKS),
            groups: free_slots(doc, lost),
            snapshots: one(SNAPSHOTS),
            points_of_interest: one(POINTS),
            track_regions,
            track_markers,
            stored_envelopes: if lost.0.is_empty() {
                BTreeSet::new()
            } else {
                doc.get_map(ENVELOPES).keys().filter_map(|key| number_in(key.as_str())).collect()
            },
        }
    }

    /// Whether the track or item `id` of `map` has a new number.
    fn is_moved(&self, map: &str, id: u64) -> bool {
        let ids = match map {
            TRACKS => &self.tracks,
            ITEMS => &self.items,
            _ => return false,
        };
        home(ids, id) != id
    }

    fn track(&self, id: TrackId) -> TrackId {
        TrackId(home(&self.tracks, id.0))
    }

    fn item(&self, id: ItemId) -> ItemId {
        ItemId(home(&self.items, id.0))
    }

    fn chain_owner(&self, owner: effect_chains::Owner) -> effect_chains::Owner {
        use effect_chains::Owner;
        match owner {
            Owner::Track(track) => Owner::Track(self.track(track)),
            Owner::Input(track) => Owner::Input(self.track(track)),
            Owner::Item(item) => Owner::Item(self.item(item)),
            Owner::Master | Owner::Monitoring | Owner::Mastering => owner,
        }
    }

    fn lanes_owner(&self, owner: lanes::Owner) -> lanes::Owner {
        match owner {
            lanes::Owner::Track(track) => lanes::Owner::Track(self.track(track)),
            lanes::Owner::Item(item) => lanes::Owner::Item(self.item(item)),
        }
    }

    fn destination(&self, to: &Destination) -> Destination {
        match to {
            Destination::Track { track, channels } => Destination::Track {
                track: self.track(*track),
                channels: *channels,
            },
            Destination::Hardware { .. } => *to,
        }
    }

    /// A parameter's address (`parameters::Address`) with its holder's new
    /// number, through its JSON form: `{"holder": {"track": 5}, …}`.
    fn address<A: Serialize + DeserializeOwned + Clone>(&self, address: &A) -> A {
        let mut json = serde_json::to_value(address).expect("our own values serialize");
        let Some(holder) = json.get_mut("holder") else {
            return address.clone();
        };
        for (at, ids) in [
            ("/track", &self.tracks),
            ("/send", &self.sends),
            ("/item", &self.items),
            ("/take/item", &self.items),
            ("/slot", &self.blocks),
        ] {
            if let Some(id) = holder.pointer_mut(at)
                && let Some(new) = id.as_u64().and_then(|id| ids.get(&id))
            {
                *id = serde_json::Value::from(*new);
            }
        }
        serde_json::from_value(json).unwrap_or_else(|_| address.clone())
    }
}

/// A slot for each group lost: its own when it's empty, or the first free
/// one; a project with every slot taken has none, and the group stays lost.
fn free_slots(doc: &LoroDoc, lost: &Lost) -> Ids {
    let Some(keys) = lost.0.get(GROUPS) else { return Ids::new() };
    let mut taken: BTreeSet<u64> = doc.get_map(GROUPS).keys().filter_map(|key| number_in(key.as_str())).collect();
    let mut slots = Ids::new();
    for (key, empty) in keys {
        let Some(id) = number_in(key) else { continue };
        let slot = if *empty {
            Some(id)
        } else {
            (1..=u64::from(group::SLOTS)).find(|slot| !taken.contains(slot))
        };
        if let Some(slot) = slot {
            taken.insert(slot);
            slots.insert(id, slot);
        }
    }
    slots
}

// ── putting it back ─────────────────────────────────────────────────────

/// The project without its items: the rest is copied, 25,000 items aren't.
fn without_items(project: &ProjectState) -> Parts {
    let mut project = project.clone();
    project.items = item::Items::default();
    project.into()
}

/// `now` with what `was` there before and is `lost` put back at its
/// `homes`, and what pointed at it then, and still does, pointing there.
fn put_back(doc: &LoroDoc, was: &ProjectState, now: &ProjectState, lost: &Lost, homes: &Homes) -> ProjectState {
    let mut after = without_items(now);
    put_tracks_back(was, lost, homes, &mut after);
    put_sends_back(was, lost, homes, &mut after);
    put_marks_back(was, now, homes, &mut after);
    let blocks = doc.get_map(SIGNAL_BLOCKS);
    after.effects = chains_with_lost(was, now, lost, homes, |block| blocks.get(&block.id).is_some());
    put_envelopes_back(was, lost, homes, &mut after);
    put_mix_back(was, now, lost, homes, &mut after);
    follow_tracks(was, now, lost, homes, &mut after);
    ProjectState::from_parts_with_items(after, items_with_lost(was, now, homes))
}

/// The lost tracks after the track each was after, and in the folder it
/// was in; the tracks that were in a lost folder in it again.
fn put_tracks_back(was: &ProjectState, lost: &Lost, homes: &Homes, after: &mut Parts) {
    if homes.tracks.is_empty() {
        return;
    }
    for entry in &mut after.tracks {
        let then = was.tracks.get(entry.track.id).filter(|_| !lost.has_id(TRACKS, entry.track.id.0));
        if then.is_some_and(|then| then.parent == entry.track.parent) {
            entry.track.parent = entry.track.parent.map(|parent| homes.track(parent));
        }
    }
    let then = without_items(was).tracks;
    for at in 0..then.len() {
        let id = then[at].track.id;
        if !homes.tracks.contains_key(&id.0) {
            continue;
        }
        let mut entry = then[at].clone();
        entry.track.id = homes.track(id);
        entry.track.parent = entry.track.parent.map(|parent| homes.track(parent));
        let place = then[..at]
            .iter()
            .rev()
            .find_map(|above| after.tracks.iter().position(|kept| kept.track.id == homes.track(above.track.id)))
            .map_or(0, |above| above + 1);
        after.tracks.insert(place, entry);
        if !was.routing.parent_send(id) {
            after.parent_send_off.push(homes.track(id));
        }
        if was.routing.ears().tracks.contains(&id) {
            after.ears.tracks.push(homes.track(id));
        }
    }
}

/// The items on a lost track on it again (on their lanes), and the lost
/// items back.
fn items_with_lost(was: &ProjectState, now: &ProjectState, homes: &Homes) -> item::Items {
    let mut items = now.items.clone();
    if !homes.tracks.is_empty() {
        items.update(|item| {
            let track = homes.track(item.track);
            if track == item.track || homes.items.contains_key(&item.id.0) {
                return None;
            }
            let then = was.items.get(item.id).filter(|then| then.track == item.track)?;
            let mut item = item.clone();
            item.track = track;
            item.lane = item.lane.or(then.lane);
            Some(item)
        });
    }
    for (old, new) in &homes.items {
        if let Some(then) = was.items.get(ItemId(*old)) {
            let mut item = then.clone();
            item.id = ItemId(*new);
            item.track = homes.track(item.track);
            items.restore(item.id, Some(item));
        }
    }
    items
}

fn put_sends_back(was: &ProjectState, lost: &Lost, homes: &Homes, after: &mut Parts) {
    for send in &mut after.sends {
        let Some(then) = was.routing.send(send.id).filter(|_| !lost.has_id(SENDS, send.id.0)) else {
            continue;
        };
        if send.from == then.from {
            send.from = homes.track(send.from);
        }
        if send.to_track_id() == then.to_track_id() {
            send.to = homes.destination(&send.to);
        }
    }
    for (old, new) in &homes.sends {
        if let Some(then) = was.routing.send(SendId(*old)) {
            after.sends.push(Send {
                id: SendId(*new),
                from: homes.track(then.from),
                to: homes.destination(&then.to),
                ..then.clone()
            });
        }
    }
}

/// The markers and regions, the chart's sections on a region that has a
/// new number, the points of interest, and each track's own marks.
fn put_marks_back(was: &ProjectState, now: &ProjectState, homes: &Homes, after: &mut Parts) {
    if !homes.markers.is_empty() || !homes.regions.is_empty() {
        let mut markers = now.marks.markers().to_vec();
        markers.extend(was.marks.markers().iter().filter_map(|marker| {
            Some(Marker {
                id: MarkId(*homes.markers.get(&marker.id.0)?),
                ..marker.clone()
            })
        }));
        let mut regions = now.marks.regions().to_vec();
        regions.extend(was.marks.regions().iter().filter_map(|region| {
            Some(Region {
                id: MarkId(*homes.regions.get(&region.id.0)?),
                ..region.clone()
            })
        }));
        after.marks = Marks::from_parts(markers, regions, now.marks.lanes().to_vec());
    }
    if let (Some(chart), Some(then)) = (&mut after.chart.document, &was.chart.document) {
        for section in &mut chart.sections {
            if then.section(section.id).is_some_and(|then| then.region == section.region) {
                section.region = MarkId(home(&homes.regions, section.region.0));
            }
        }
    }
    if !homes.points_of_interest.is_empty() {
        let mut points = now.points_of_interest.points().to_vec();
        points.extend(was.points_of_interest.points().iter().filter_map(|point| {
            Some(marker::PointOfInterest {
                id: MarkId(*homes.points_of_interest.get(&point.id.0)?),
                ..point.clone()
            })
        }));
        after.points_of_interest = marker::PointsOfInterest::from_parts(points);
    }
    if !homes.tracks.is_empty() || !homes.track_regions.is_empty() || !homes.track_markers.is_empty() {
        after.track_marks = track_marks_with_lost(was, now, homes);
    }
}

fn track_marks_with_lost(was: &ProjectState, now: &ProjectState, homes: &Homes) -> marker::TrackMarks {
    let mut tracks: BTreeMap<TrackId, OneTrack> = now.track_marks.tracks().map(|(track, marks)| (track, marks.clone())).collect();
    for (track, then) in was.track_marks.tracks() {
        let to = homes.track(track);
        let key = |id: MarkId| format!("{}/{}", track.0, id.0);
        let here = tracks.entry(track).or_default();
        let mut regions = Vec::new();
        for region in &then.regions {
            if let Some(new) = homes.track_regions.get(&key(region.id)) {
                regions.push(marker::TrackRegion {
                    id: MarkId(*new),
                    ..region.clone()
                });
            } else if to != track
                && let Some(at) = here.regions.iter().position(|kept| kept.id == region.id)
            {
                regions.push(here.regions.remove(at));
            }
        }
        let mut markers = Vec::new();
        for marker in &then.markers {
            if let Some(new) = homes.track_markers.get(&key(marker.id)) {
                markers.push(marker::TrackMarker {
                    id: MarkId(*new),
                    ..marker.clone()
                });
            } else if to != track
                && let Some(at) = here.markers.iter().position(|kept| kept.id == marker.id)
            {
                markers.push(here.markers.remove(at));
            }
        }
        let there = tracks.entry(to).or_default();
        there.regions.extend(regions);
        there.markers.extend(markers);
    }
    tracks.retain(|_, marks| !marks.is_empty());
    marker::TrackMarks::from_parts(tracks)
}

// ── effects ─────────────────────────────────────────────────────────────

fn block_number(block: &signal::Block) -> Option<u64> {
    block.id.parse().ok()
}

/// A lost block under its new number.
fn block_home(block: &signal::Block, homes: &Homes) -> Option<signal::Block> {
    let new = homes.blocks.get(&block_number(block)?)?;
    let mut block = block.clone();
    block.id = new.to_string();
    Some(block)
}

/// The chains with the lost blocks back in them, and the chains of what
/// has a new number on it, without what somebody else has on the old one.
fn chains_with_lost(
    was: &ProjectState,
    now: &ProjectState,
    lost: &Lost,
    homes: &Homes,
    is_kept: impl Fn(&signal::Block) -> bool,
) -> Vec<OwnedChain> {
    let mut chains = now.effects.chains().to_vec();
    if homes.tracks.is_empty() && homes.items.is_empty() && homes.blocks.is_empty() && !lost.0.contains_key(SIGNAL_CHAINS) {
        return chains;
    }
    for OwnedChain { owner, chain: then } in was.effects.chains() {
        let to = homes.chain_owner(*owner);
        let here = chains.iter().position(|kept| kept.owner == *owner);
        if to != *owner {
            if let Some(here) = here {
                let kept = &mut chains[here].chain;
                for layer in &mut kept.lanes {
                    layer.blocks.retain(|block| !is_still_ours(block, then, homes));
                }
                let empty = kept.lanes.iter().all(|layer| layer.blocks.is_empty());
                if empty && !lost.has(SIGNAL_CHAINS, &chain_key(*owner)) {
                    chains.remove(here);
                }
            }
            // One in a chain theirs hasn't is in no chain now, but it's kept.
            let theirs = lost.has(SIGNAL_CHAINS, &chain_key(*owner));
            let mut chain = whole_chain(then, homes, |block| match now.effects.block(block_number(block)?) {
                Some(found) => Some(found.2.clone()),
                None => (theirs && is_kept(block)).then(|| block.clone()),
            });
            if chain.name == effect_chains::owner_name(*owner) {
                chain.name = effect_chains::owner_name(to);
            }
            chains.push(OwnedChain { owner: to, chain });
        } else if let Some(here) = here.filter(|_| lost.has(SIGNAL_CHAINS, &chain_key(*owner))) {
            // Both made one here, and theirs is the one there is.
            let ours = whole_chain(then, homes, |block| Some(block.clone()));
            let kept = &mut chains[here].chain;
            let shared: Vec<String> = kept.lanes.iter().map(|layer| layer.name.clone()).collect();
            blocks_back_into(kept, then, homes, |layer| shared.contains(&layer.name));
            let own = |layer: &str| !shared.iter().any(|name| name == layer);
            // What's on them is in the first layer while they aren't there.
            let on_own: BTreeSet<&str> = ours
                .lanes
                .iter()
                .filter(|layer| own(&layer.name))
                .flat_map(|layer| layer.blocks.iter().map(|block| block.id.as_str()))
                .collect();
            for layer in &mut kept.lanes {
                layer.blocks.retain(|block| !on_own.contains(block.id.as_str()));
            }
            kept.lanes.extend(ours.lanes.into_iter().filter(|layer| own(&layer.name)));
            for knob in ours.macros {
                match kept.macros.iter_mut().find(|theirs| theirs.name == knob.name) {
                    // Those of blocks put back are there already.
                    Some(theirs) => {
                        for target in knob.targets {
                            if !theirs.targets.contains(&target) {
                                theirs.targets.push(target);
                            }
                        }
                    }
                    None => kept.macros.push(knob),
                }
            }
        } else if then
            .lanes
            .iter()
            .flat_map(|layer| &layer.blocks)
            .any(|block| block_home(block, homes).is_some())
        {
            match here {
                Some(here) => blocks_back_into(&mut chains[here].chain, then, homes, |_| true),
                // Its owner is back under its own number: so is its chain, whole.
                None => chains.push(OwnedChain {
                    owner: *owner,
                    chain: whole_chain(then, homes, |block| Some(block.clone())),
                }),
            }
        }
    }
    for OwnedChain { owner, chain } in &mut chains {
        if let Some(then) = was.effects.chain(*owner) {
            macros_follow(chain, then, homes);
        }
    }
    chains
}

/// A macro of `chain` goes on moving what it did on other tracks, under the
/// new numbers. (Those of a chain put back have them already.)
fn macros_follow(chain: &mut signal::Chain, then: &signal::Chain, homes: &Homes) {
    let is_ours = |name: &str, target: &signal::MacroTarget| {
        let knob = then.macros.iter().find(|knob| knob.name == name);
        knob.is_some_and(|knob| knob.targets.iter().any(|was| was.moves_the_same(target)))
    };
    for knob in &mut chain.macros {
        for target in knob.targets.iter_mut().filter(|target| target.on.is_some()) {
            if !is_ours(&knob.name, target) {
                continue;
            }
            target.block = block_id_home(&target.block, homes);
            target.on = target.on.map(|on| homes.chain_owner(on.into()).into());
        }
    }
}

/// Whether `block` was in the chain `then`, and wasn't lost since.
fn is_still_ours(block: &signal::Block, then: &signal::Chain, homes: &Homes) -> bool {
    then.lanes.iter().any(|layer| layer.block(&block.id).is_some()) && block_number(block).is_some_and(|id| !homes.blocks.contains_key(&id))
}

/// `then` with its lost blocks under their new numbers and the rest as
/// `kept` has them (none: taken out since).
fn whole_chain(then: &signal::Chain, homes: &Homes, kept: impl Fn(&signal::Block) -> Option<signal::Block>) -> signal::Chain {
    let mut chain = then.clone();
    for layer in &mut chain.lanes {
        layer.blocks = layer
            .blocks
            .iter()
            .filter_map(|block| block_home(block, homes).or_else(|| kept(block)))
            .collect();
    }
    chain.follow_copies(
        |id| Some(block_id_home(id, homes)),
        |owner| Some(homes.chain_owner(owner.into()).into()),
    );
    chain
}

fn block_id_home(id: &str, homes: &Homes) -> String {
    let new = id.parse::<u64>().ok().and_then(|id| homes.blocks.get(&id));
    new.map_or_else(|| id.to_owned(), u64::to_string)
}

/// The blocks `then` had that were lost, put into `chain` after the block
/// each was after, in the layer of the same name (or the first), and the
/// macros that moved them moving them again. Only those of the layers `of`
/// says.
fn blocks_back_into(chain: &mut signal::Chain, then: &signal::Chain, homes: &Homes, of: impl Fn(&signal::Layer) -> bool) {
    for layer in then.lanes.iter().filter(|layer| of(layer)) {
        for (at, block) in layer.blocks.iter().enumerate() {
            let Some(mut block) = block_home(block, homes) else { continue };
            let named = chain.lanes.iter().position(|kept| kept.name == layer.name);
            let Some(into) = chain.lanes.get_mut(named.unwrap_or(0)) else {
                continue;
            };
            block.module = block.module.filter(|module| into.module(module).is_some());
            let place = layer.blocks[..at]
                .iter()
                .rev()
                .find_map(|above| {
                    let above = block_id_home(&above.id, homes);
                    into.blocks.iter().position(|kept| kept.id == above)
                })
                .map_or(0, |above| above + 1);
            let (name, id) = (into.name.clone(), block.id.clone());
            into.blocks.insert(place, block);
            macros_back_onto(chain, then, (&layer.name, &layer.blocks[at].id), (&name, &id));
        }
    }
}

/// The macros of `then` that moved the block `from` (its layer and its id)
/// moving it at `to` in `chain`.
fn macros_back_onto(chain: &mut signal::Chain, then: &signal::Chain, from: (&str, &str), to: (&str, &str)) {
    for knob in &then.macros {
        let moved: Vec<signal::MacroTarget> = knob
            .targets
            .iter()
            .filter(|target| (target.lane.as_str(), target.block.as_str()) == from)
            .map(|target| signal::MacroTarget {
                lane: to.0.to_owned(),
                block: to.1.to_owned(),
                ..target.clone()
            })
            .collect();
        if moved.is_empty() {
            continue;
        }
        match chain.macros.iter_mut().find(|kept| kept.name == knob.name) {
            Some(kept) => kept.targets.extend(moved),
            None => chain.macros.push(signal::Macro {
                targets: moved,
                ..knob.clone()
            }),
        }
    }
}

// ── automation ──────────────────────────────────────────────────────────

/// The envelopes on something with a new number on it again, and lost points
/// back on the envelope they were on. A lost envelope goes back apart, when
/// nothing else moves its parameter ([`settle`]); its points leave the one
/// that has its number.
fn put_envelopes_back(was: &ProjectState, lost: &Lost, homes: &Homes, after: &mut Parts) {
    let is_lost = |envelope: &Envelope, point: automation::PointId| lost.has(ENVELOPE_POINTS, &format!("{}/{}", envelope.id.0, point.0));
    for envelope in &mut after.envelopes {
        let Some(then) = was.automation.get(envelope.id) else { continue };
        if homes.envelopes.contains_key(&envelope.id.0) {
            // Somebody else's now: our points don't stay on it.
            let ours: BTreeSet<automation::PointId> = then.identified().map(|(id, _)| id).filter(|id| !is_lost(then, *id)).collect();
            let kept: Vec<_> = envelope
                .identified()
                .filter(|(id, _)| !ours.contains(id))
                .map(|(id, point)| (id, *point))
                .collect();
            set_points(envelope, kept);
            continue;
        }
        if envelope.target == then.target {
            envelope.target = homes.address(&envelope.target);
        }
        let mut points: Vec<_> = envelope.identified().map(|(id, point)| (id, *point)).collect();
        let had = points.len();
        for (id, point) in then.identified().filter(|(id, _)| is_lost(then, *id)) {
            let id = if points.iter().any(|(kept, _)| *kept == id) {
                automation::PointId(points.iter().map(|(kept, _)| kept.0).max().unwrap_or(0).saturating_add(1))
            } else {
                id
            };
            points.push((id, *point));
        }
        if points.len() != had {
            set_points(envelope, points);
        }
    }
    // One of ours that somebody else's hid (on the same parameter of a
    // track of the same number) goes with its track too.
    for then in was.automation.envelopes() {
        let target = homes.address(&then.target);
        let is_there = after.envelopes.iter().any(|envelope| envelope.id == then.id);
        let is_hidden = !is_there && homes.stored_envelopes.contains(&then.id.0) && !homes.envelopes.contains_key(&then.id.0);
        if is_hidden && target != then.target {
            after.envelopes.push(Envelope { target, ..then.clone() });
        }
    }
    put_automation_items_back(was, homes, after);
}

/// A lost envelope brings its items back when its target is free
/// (`Kept::Envelope`). A pool may also serve another envelope.
fn put_automation_items_back(was: &ProjectState, homes: &Homes, after: &mut Parts) {
    if homes.pools.is_empty() && homes.automation_items.is_empty() && homes.envelopes.is_empty() {
        return;
    }
    let mut pools = after.automation_items.pools().to_vec();
    for pool in was.automation_items.pools() {
        if let Some(id) = homes.pools.get(&pool.id.0) {
            pools.push(automation::Pool {
                id: automation::PoolId(*id),
                ..pool.clone()
            });
        }
    }
    let mut items = after.automation_items.items().to_vec();
    // A winning item stays on the winning pool and envelope, even
    // when all three previously had the same numbers on both copies.
    items.retain_mut(|item| {
        if homes.automation_items.contains_key(&item.id.0) {
            return true;
        }
        if let Some(then) = was.automation_items.item(item.id) {
            if then.envelope == item.envelope && homes.envelopes.contains_key(&item.envelope.0) {
                return false;
            }
            if then.pool == item.pool {
                item.pool = automation::PoolId(home(&homes.pools, item.pool.0));
            }
        }
        true
    });
    for item in was.automation_items.items() {
        if homes.automation_items.contains_key(&item.id.0) && !homes.envelopes.contains_key(&item.envelope.0) {
            items.push(homes.automation_item(*item));
        }
    }
    after.automation_items = automation::AutomationItems::from_parts(pools, items);
}

impl Homes {
    fn automation_item(&self, mut item: automation::AutomationItem) -> automation::AutomationItem {
        item.id = automation::AutomationItemId(home(&self.automation_items, item.id.0));
        item.pool = automation::PoolId(home(&self.pools, item.pool.0));
        item
    }
}

fn set_points(envelope: &mut Envelope, mut points: Vec<(automation::PointId, curve::Point)>) {
    points.sort_by(|a, b| a.1.at.total_cmp(&b.1.at).then(a.0.cmp(&b.0)));
    envelope.point_ids = points.iter().map(|(id, _)| *id).collect();
    envelope.points = points.into_iter().map(|(_, point)| point).collect();
}

// ── groups, snapshots, and what a track or an item has ──────────────────

/// The lost groups and snapshots back, and those there now with the new
/// numbers of what's in them.
fn put_mix_back(was: &ProjectState, now: &ProjectState, lost: &Lost, homes: &Homes, after: &mut Parts) {
    if !homes.tracks.is_empty() || !homes.groups.is_empty() {
        let mut groups: BTreeMap<GroupId, Group> = now.groups.all().map(|(id, group)| (id, group.clone())).collect();
        for (id, group) in &mut groups {
            if let Some(then) = was.groups.get(*id).filter(|_| !lost.has_id(GROUPS, u64::from(id.0))) {
                members_home(group, then, homes);
            }
        }
        for (old, new) in &homes.groups {
            let (Ok(old), Ok(new)) = (u32::try_from(*old), u32::try_from(*new)) else {
                continue;
            };
            if let Some(then) = was.groups.get(GroupId(old)) {
                let mut group = then.clone();
                members_home(&mut group, then, homes);
                groups.insert(GroupId(new), group);
            }
        }
        let tracks = track::Tracks::from_tracks(after.tracks.iter().map(|entry| entry.track.clone()));
        after.groups = Groups::from_parts(groups, now.groups.ganging, &tracks);
    }
    let renumbered = [&homes.tracks, &homes.sends, &homes.items, &homes.blocks, &homes.snapshots];
    if renumbered.iter().any(|ids| !ids.is_empty()) {
        let then = |id: SnapshotId| was.snapshots.all().find(|(had, _)| *had == id).map(|(_, snapshot)| snapshot);
        let mut snapshots: Vec<(SnapshotId, Snapshot)> = now
            .snapshots
            .all()
            .map(|(id, snapshot)| {
                let ours = !lost.has_id(SNAPSHOTS, id.0) && then(id) == Some(snapshot);
                (id, if ours { snapshot_home(snapshot, homes) } else { snapshot.clone() })
            })
            .collect();
        for (old, new) in &homes.snapshots {
            let Some(then) = then(SnapshotId(*old)) else { continue };
            let mut snapshot = snapshot_home(then, homes);
            // Two of one name are one: ours takes the next.
            let mut count = 1;
            while snapshots.iter().any(|(_, kept)| kept.name == snapshot.name) {
                count += 1;
                snapshot.name = format!("{} {count}", then.name);
            }
            snapshots.push((SnapshotId(*new), snapshot));
        }
        after.snapshots = MixSnapshots::from_parts(snapshots, now.snapshots.head).with_safes(now.snapshots.safes().iter().cloned());
    }
}

/// `group`'s members that `then` had, by their new numbers.
fn members_home(group: &mut Group, then: &Group, homes: &Homes) {
    for track in then.members.keys().filter(|track| homes.track(**track) != **track) {
        if let Some(member) = group.members.remove(track) {
            group.members.insert(homes.track(*track), member);
        }
    }
}

/// A snapshot with the new numbers of what it keeps.
fn snapshot_home(snapshot: &Snapshot, homes: &Homes) -> Snapshot {
    let mut snapshot = snapshot.clone();
    snapshot.scope = snapshot
        .scope
        .map(|scope| scope.into_iter().map(|track| homes.track(track)).collect());
    snapshot.strips = snapshot
        .strips
        .into_iter()
        .map(|(track, strip)| (homes.track(track), strip))
        .collect();
    for send in &mut snapshot.sends {
        send.id = SendId(home(&homes.sends, send.id.0));
        send.from = homes.track(send.from);
        send.to = homes.destination(&send.to);
    }
    snapshot.fx = snapshot
        .fx
        .into_iter()
        .map(|(block, mut fx)| {
            fx.chain = homes.chain_owner(fx.chain);
            (BlockId(home(&homes.blocks, block.0)), fx)
        })
        .collect();
    snapshot.parent = snapshot.parent.map(|parent| SnapshotId(home(&homes.snapshots, parent.0)));
    snapshot
}

/// What a track or an item with a new number has, moved to it: its lanes,
/// its automation mode, its comp's holds, its leveler, its place in an edit
/// group, and whether it stays live.
fn follow_tracks(was: &ProjectState, now: &ProjectState, lost: &Lost, homes: &Homes, after: &mut Parts) {
    if homes.tracks.is_empty() && homes.items.is_empty() && homes.groups.is_empty() {
        return;
    }
    let track_home = |track: TrackId| homes.track(track);

    let compings = moved(
        was.compings.all().iter().map(|owned| (owned.owner, owned.comping.clone())),
        now.compings.all().iter().map(|owned| (owned.owner, owned.comping.clone())),
        |owner| homes.lanes_owner(owner),
        |owner| lost.has(COMPINGS, &owner_key(owner)),
    );
    after.compings = compings
        .into_iter()
        .map(|(owner, comping)| lanes::OwnedComping { owner, comping })
        .collect();

    let modes = moved(
        was.automation.modes().iter().map(|owned| (owned.owner, owned.mode)),
        now.automation.modes().iter().map(|owned| (owned.owner, owned.mode)),
        |owner| match owner {
            automation::ModeOwner::Track(track) => automation::ModeOwner::Track(homes.track(track)),
            automation::ModeOwner::Master => owner,
        },
        |owner| match owner {
            automation::ModeOwner::Track(track) => lost.has_id(AUTOMATION_MODES, track.0),
            automation::ModeOwner::Master => false,
        },
    );
    after.automation_modes = modes
        .into_iter()
        .map(|(owner, mode)| automation::OwnedMode { owner, mode })
        .collect();

    let holds = |project: &ProjectState| project.comp_holds.clone().into_iter();
    after.comp_holds = moved(holds(was), holds(now), track_home, |track| lost.has_id(COMP_HOLDS, track.0))
        .into_iter()
        .collect();

    // By their JSON forms: a map by track, and a list of tracks.
    let levelers = moved(
        was.levelers.tracks().map(|(track, leveler)| (track, leveler.clone())),
        now.levelers.tracks().map(|(track, leveler)| (track, leveler.clone())),
        track_home,
        |track| lost.has_id(LEVELERS, track.0),
    );
    let levelers: serde_json::Map<String, serde_json::Value> = levelers
        .iter()
        .map(|(track, leveler)| {
            let mut leveler = serde_json::to_value(leveler).expect("our own values serialize");
            let then = was.levelers.tracks().find(|(had, _)| homes.track(*had) == *track);
            if let Some((_, then)) = then {
                let then = serde_json::to_value(then).expect("our own values serialize");
                leveled_items_home(&mut leveler, &then, homes);
            }
            (track.0.to_string(), leveler)
        })
        .collect();
    after.levelers = serde_json::from_value(serde_json::Value::Object(levelers)).unwrap_or_else(|_| now.levelers.clone());

    let unchanged = was.live_tracks == now.live_tracks;
    let mut live: BTreeSet<u64> = now.live_tracks.tracks().map(|track| track.0).collect();
    for track in was.live_tracks.tracks().filter(|track| homes.track(*track) != *track) {
        if unchanged {
            live.remove(&track.0);
        }
        live.insert(homes.track(track).0);
    }
    after.live_tracks = serde_json::from_value(serde_json::json!(live)).unwrap_or_else(|_| now.live_tracks.clone());

    // Note names go where their track or item went, when nobody else has
    // named that one's since.
    let homed = |owner: MapOwner| match owner {
        MapOwner::Track(track) => MapOwner::Track(homes.track(track)),
        MapOwner::Item(item) => MapOwner::Item(homes.item(item)),
    };
    let ours = was
        .note_maps
        .all()
        .filter(|(owner, map)| homed(*owner) != *owner && now.note_maps.get(*owner) == Some(*map));
    let ours: Vec<(MapOwner, MapOwner)> = ours.map(|(owner, _)| (owner, homed(owner))).collect();
    after.note_maps = note_map::NoteMaps::from_maps(now.note_maps.all().map(|(owner, map)| {
        let home = ours.iter().find(|(from, _)| *from == owner).map_or(owner, |(_, to)| *to);
        (home, map.clone())
    }));

    // What was said about a track of ours follows it, when it's the same
    // comment still about that number.
    let about = |comment: &comment::Comment| {
        let then = was.comments.get(&comment.id)?.track?;
        (comment.track == Some(then)).then(|| homes.track(then))
    };
    after.comments = comment::Comments::from_parts(now.comments.all().iter().map(|comment| comment::Comment {
        track: about(comment).or(comment.track),
        ..comment.clone()
    }));

    let mut groups = now.editing.groups().to_vec();
    for group in &mut groups {
        let Some(then) = was.editing.group(group.id) else { continue };
        if group.linked == then.linked {
            let slot = group.linked.map(|slot| home(&homes.groups, u64::from(slot)));
            group.linked = slot.and_then(|slot| u32::try_from(slot).ok());
        }
        for member in &mut group.tracks {
            if then.tracks.iter().any(|then| then.track == member.track) {
                member.track = homes.track(member.track);
            }
        }
    }
    after.editing = editing::Editing::from_groups(groups);
}

/// The items leveled in `leveler` that are as `then` had them, and have a
/// new number, under it.
fn leveled_items_home(leveler: &mut serde_json::Value, then: &serde_json::Value, homes: &Homes) {
    let Some(items) = leveler.get_mut("items").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let is_ours = |id: &String, leveled: &serde_json::Value| then["items"].get(id) == Some(leveled);
    let (moving, mut kept): (Vec<_>, Vec<_>) = std::mem::take(items).into_iter().partition(|(id, leveled)| {
        let id_now = id.parse().ok().map(|id| (id, home(&homes.items, id)));
        id_now.is_some_and(|(id, new)| id != new) && is_ours(id, leveled)
    });
    kept.extend(moving.into_iter().map(|(id, mut leveled)| {
        let new = home(&homes.items, id.parse().unwrap_or_default());
        leveled["item"] = new.into();
        (new.to_string(), leveled)
    }));
    items.extend(kept);
}

/// The records of `now`, each that `was` has for an owner with a new number
/// moved to it: the one there now, or, when somebody else's took its place
/// (`lost`), the one there was, theirs left where it is.
fn moved<K: Copy + PartialEq, V>(
    was: impl IntoIterator<Item = (K, V)>,
    now: impl IntoIterator<Item = (K, V)>,
    home: impl Fn(K) -> K,
    lost: impl Fn(K) -> bool,
) -> Vec<(K, V)> {
    let mut now: Vec<(K, V)> = now.into_iter().collect();
    for (owner, then) in was {
        let to = home(owner);
        if to == owner {
            continue;
        }
        if lost(owner) {
            now.push((to, then));
        } else if let Some(at) = now.iter().position(|(kept, _)| *kept == owner) {
            now[at].0 = to;
        }
    }
    now
}

// ── what there is one of, and waits for its place ───────────────────────

/// Something of ours that somebody else's took the place of, where there is
/// one of it: put back when its place is free.
pub(super) struct Waiting {
    kept: Kept,
    /// Whether theirs will leave the place; otherwise it's theirs for good.
    waits: bool,
}

enum Kept {
    Lanes(lanes::Owner, comping::Comping),
    Mode(TrackId, automation::Mode),
    Holds(TrackId, comping::CompHolds),
    /// By its JSON form.
    Leveler(TrackId, serde_json::Value),
    Envelope(Box<Envelope>, Vec<automation::AutomationItem>),
}

enum Place {
    Free,
    Taken,
    /// What it was on isn't there.
    Gone,
}

impl Kept {
    /// What `was` had at `key` of `map`, if it's one of these.
    fn of(map: &str, key: &str, was: &ProjectState) -> Option<Kept> {
        let track = || Some(TrackId(key.parse().ok()?));
        Some(match map {
            COMPINGS => {
                let owner = owner(key)?;
                Kept::Lanes(owner, was.compings.get(owner)?.clone())
            }
            AUTOMATION_MODES => {
                let track = track()?;
                let is_its = |owned: &automation::OwnedMode| owned.owner == automation::ModeOwner::Track(track);
                Kept::Mode(track, was.automation.modes().iter().find(is_its)?.mode)
            }
            COMP_HOLDS => {
                let track = track()?;
                Kept::Holds(track, was.comp_holds.get(&track)?.clone())
            }
            LEVELERS => {
                let track = track()?;
                Kept::Leveler(track, serde_json::to_value(was.levelers.leveler(track)?).ok()?)
            }
            ENVELOPES => {
                let id = automation::EnvelopeId(key.parse().ok()?);
                Kept::Envelope(
                    Box::new(was.automation.get(id)?.clone()),
                    was.automation_items.on(id).copied().collect(),
                )
            }
            _ => return None,
        })
    }

    /// The record it's on: its map and number.
    fn on(&self) -> Option<(&'static str, u64)> {
        match self {
            Kept::Lanes(lanes::Owner::Item(item), _) => Some((ITEMS, item.0)),
            Kept::Lanes(lanes::Owner::Track(track), _) | Kept::Mode(track, _) | Kept::Holds(track, _) | Kept::Leveler(track, _) => {
                Some((TRACKS, track.0))
            }
            Kept::Envelope(envelope, _) => {
                let target = serde_json::to_value(&envelope.target).ok()?;
                [
                    ("/holder/track", TRACKS),
                    ("/holder/send", SENDS),
                    ("/holder/item", ITEMS),
                    ("/holder/take/item", ITEMS),
                    ("/holder/slot", SIGNAL_BLOCKS),
                ]
                .into_iter()
                .find_map(|(at, map)| Some((map, target.pointer(at)?.as_u64()?)))
            }
        }
    }

    /// Follow what it's on to its new number.
    fn follow(&mut self, homes: &Homes) {
        match self {
            Kept::Lanes(owner, _) => *owner = homes.lanes_owner(*owner),
            Kept::Mode(track, _) | Kept::Holds(track, _) => *track = homes.track(*track),
            Kept::Leveler(track, leveler) => {
                *track = homes.track(*track);
                let then = leveler.clone();
                leveled_items_home(leveler, &then, homes);
            }
            Kept::Envelope(envelope, items) => {
                for item in items {
                    *item = homes.automation_item(*item);
                }
                envelope.id = automation::EnvelopeId(home(&homes.envelopes, envelope.id.0));
                envelope.target = homes.address(&envelope.target);
            }
        }
    }

    fn place(&self, project: &ProjectState) -> Place {
        let has_track = |track: TrackId| project.tracks.get(track).is_some();
        let (is_there, is_taken) = match self {
            Kept::Lanes(owner, _) => (project.has_owner(*owner), project.compings.get(*owner).is_some()),
            Kept::Mode(track, _) => (
                has_track(*track),
                project
                    .automation
                    .modes()
                    .iter()
                    .any(|owned| owned.owner == automation::ModeOwner::Track(*track)),
            ),
            Kept::Holds(track, _) => (has_track(*track), project.comp_holds.contains_key(track)),
            Kept::Leveler(track, _) => (has_track(*track), project.levelers.leveler(*track).is_some()),
            Kept::Envelope(envelope, _) => (
                project.has_target(&envelope.target),
                project.automation.on(&envelope.target).is_some(),
            ),
        };
        match (is_there, is_taken) {
            (false, _) => Place::Gone,
            (true, true) => Place::Taken,
            (true, false) => Place::Free,
        }
    }

    fn put(self, doc: &LoroDoc, parts: &mut Parts) {
        match self {
            Kept::Lanes(owner, comping) => parts.compings.push(lanes::OwnedComping { owner, comping }),
            Kept::Mode(track, mode) => parts.automation_modes.push(automation::OwnedMode {
                owner: automation::ModeOwner::Track(track),
                mode,
            }),
            Kept::Holds(track, holds) => {
                parts.comp_holds.insert(track, holds);
            }
            Kept::Leveler(track, leveler) => {
                let mut levelers = serde_json::to_value(&parts.levelers).expect("our own values serialize");
                levelers[track.0.to_string()] = leveler;
                if let Ok(levelers) = serde_json::from_value(levelers) {
                    parts.levelers = levelers;
                }
            }
            Kept::Envelope(mut envelope, items) => {
                // The number it was to have may have been taken since.
                let mut taken: BTreeSet<u64> = doc.get_map(ENVELOPES).keys().filter_map(|key| number_in(key.as_str())).collect();
                taken.extend(parts.envelopes.iter().map(|envelope| envelope.id.0));
                if taken.contains(&envelope.id.0) {
                    envelope.id = automation::EnvelopeId(taken.last().copied().unwrap_or(0).saturating_add(1));
                }
                if !items.is_empty() {
                    let mut all = parts.automation_items.items().to_vec();
                    let mut taken: BTreeSet<u64> = all.iter().map(|item| item.id.0).collect();
                    for mut item in items {
                        item.envelope = envelope.id;
                        if taken.contains(&item.id.0) {
                            item.id = automation::AutomationItemId(taken.last().copied().unwrap_or(0).saturating_add(1));
                        }
                        taken.insert(item.id.0);
                        all.push(item);
                    }
                    parts.automation_items = automation::AutomationItems::from_parts(parts.automation_items.pools().to_vec(), all);
                }
                parts.envelopes.push(*envelope);
            }
        }
    }
}

/// Put each of `waiting` whose place is free in `after`, and leave those
/// still waiting. Whether any was put back.
fn settle(doc: &LoroDoc, after: &mut ProjectState, waiting: &mut Vec<Waiting>) -> bool {
    let mut free = Vec::new();
    let mut still = Vec::new();
    for one in std::mem::take(waiting) {
        match one.kept.place(after) {
            Place::Free => free.push(one.kept),
            Place::Taken if one.waits => still.push(one),
            Place::Taken | Place::Gone => {}
        }
    }
    *waiting = still;
    if free.is_empty() {
        return false;
    }
    let mut parts = without_items(after);
    for kept in free {
        kept.put(doc, &mut parts);
    }
    *after = ProjectState::from_parts_with_items(parts, after.items.clone());
    true
}
