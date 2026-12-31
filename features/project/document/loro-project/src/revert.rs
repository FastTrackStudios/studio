//! One chosen step of the shared history taken back as a new step.
//!
//! The inverse is made on a fork: Loro's own, over exactly the span the
//! step wrote. What was written again since the step is put back there, so
//! only what is still the step's changes. The difference from now is then
//! stored as any edit is, under whoever reverts, and undo takes it back.
//! No older project is ever put in the place of this one.
//!
//! Refused, with nothing changed: a step whose track, item or effect later
//! work sits in or on, and (until told to go on) one of which something was
//! changed again since.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use loro::{ContainerID, ContainerTrait, ValueOrContainer, event::Diff};
use project::{Skipped, StepId};

use super::remade::Field;
use super::*;

/// The project without the step.
pub(super) struct Reverted {
    pub after: ProjectState,
    pub title: String,
    /// The automation passes that still stand ([`PASSES`]).
    pub passes: BTreeMap<String, LoroValue>,
    /// What of it was changed again since, and stays.
    pub skipped: Option<Skipped>,
}

/// The fields that differ between `from` and `to`.
fn fields_between(doc: &LoroDoc, from: &loro::Frontiers, to: &loro::Frontiers) -> LoroResult<Vec<Field>> {
    if from == to {
        return Ok(Vec::new());
    }
    let between = doc.diff(from, to)?;
    let mut fields = Vec::new();
    for (id, diff) in between.iter() {
        if let Diff::Map(changed) = diff {
            fields.extend(changed.updated.keys().map(|key| (id.clone(), key.to_string())));
        }
    }
    Ok(fields)
}

/// Whether `was` and `now` are the same value, or the very same record.
fn is_same(was: Option<&ValueOrContainer>, now: Option<&ValueOrContainer>) -> bool {
    match (was, now) {
        (Some(ValueOrContainer::Container(was)), Some(ValueOrContainer::Container(now))) => was.id() == now.id(),
        (Some(ValueOrContainer::Value(was)), Some(ValueOrContainer::Value(now))) => was == now,
        (None, None) => true,
        _ => false,
    }
}

fn passes_in(doc: &LoroDoc) -> BTreeMap<String, LoroValue> {
    let mut passes = BTreeMap::new();
    doc.get_map(PASSES).for_each(|key, value| {
        passes.insert(key.to_owned(), value.get_deep_value());
    });
    passes
}

/// Have `doc` hold exactly the passes in `kept`: one taken back would go on
/// hiding the points it was drawn over.
pub(super) fn same_passes(doc: &LoroDoc, kept: &BTreeMap<String, LoroValue>) -> LoroResult<()> {
    let map = doc.get_map(PASSES);
    let now = passes_in(doc);
    for key in now.keys().filter(|key| !kept.contains_key(*key)) {
        map.delete(key)?;
    }
    for (key, pass) in kept.iter().filter(|(key, pass)| now.get(*key) != Some(*pass)) {
        map.insert(key, pass.clone())?;
    }
    Ok(())
}

/// Who wrote the record at `key` of the root `map`, as `doc` has it.
fn writer(doc: &LoroDoc, map: &str, key: &str) -> u64 {
    doc.get_map(map).get_last_editor(key).unwrap_or_default()
}

/// A record of `now` that nobody took out and that has nothing to be on in
/// `after`: later work on what the step made. Whose it is.
fn left_hanging(fork: &LoroDoc, now: &ProjectState, after: &ProjectState) -> Option<u64> {
    let gone_track = |id: TrackId| now.tracks.get(id).is_some() && after.tracks.get(id).is_none();
    let gone_item = |id: ItemId| now.items.get(id).is_some() && after.items.get(id).is_none();
    let gone: Vec<TrackId> = now.tracks.all().iter().map(|track| track.id).filter(|id| gone_track(*id)).collect();
    // What the reader drops with its owner is still in the document.
    let dropped = |map: &'static str, was: Vec<String>, is: Vec<String>| {
        let records = fork.get_map(map);
        was.into_iter()
            .find(|key| !is.contains(key) && records.get(key).is_some())
            .map(|key| writer(fork, map, &key))
    };
    let sends = |project: &ProjectState| project.routing.sends().iter().map(|send| send.id.0.to_string()).collect();
    let envelopes = |project: &ProjectState| {
        project
            .automation
            .envelopes()
            .iter()
            .map(|envelope| envelope.id.0.to_string())
            .collect()
    };
    if let Some(by) = dropped(ENVELOPES, envelopes(now), envelopes(after)) {
        return Some(by);
    }
    let is_nothing_gone = gone.is_empty() && !now.items.all().iter().any(|item| gone_item(item.id));
    if is_nothing_gone {
        return None;
    }
    if let Some(item) = gone.iter().find_map(|track| after.items.on(*track).next()) {
        return Some(writer(fork, ITEMS, &item.id.0.to_string()));
    }
    let child = |track: &&Track| track.parent.is_some_and(gone_track) && !gone.contains(&track.id);
    if let Some(track) = now.tracks.all().iter().find(child) {
        return Some(writer(fork, TRACKS, &track.id.0.to_string()));
    }
    dropped(SENDS, sends(now), sends(after))
        .or_else(|| rescue::owned_by(fork, gone_track, gone_item).map(|(map, key)| writer(fork, map, &key)))
}

/// What the field `key` of the record `id` is, for a person: `Kick volume`.
pub(super) fn words_of(doc: &LoroDoc, now: &ProjectState, id: &ContainerID, key: &str) -> Option<String> {
    let path = doc.get_path_to_container(id)?;
    let (ContainerID::Root { name: map, .. }, _) = path.first()? else {
        return None;
    };
    let record = path.get(1).and_then(|(_, index)| match index {
        loro::Index::Key(key) => Some(key.to_string()),
        _ => None,
    });
    let number = || record.as_deref()?.parse::<u64>().ok();
    let field = match key.split('/').next().unwrap_or(key) {
        "gain" => "volume".to_owned(),
        "position" => "place".to_owned(),
        other => other.replace(['_', '-'], " "),
    };
    Some(match map.as_str() {
        PASSES => return None,
        TRACKS => {
            let track = now.tracks.get(TrackId(number()?))?;
            format!("{} {field}", track.name)
        }
        ITEMS => {
            let item = now.items.get(ItemId(number()?))?;
            let track = now.tracks.get(item.track).map_or("", |track| &track.name);
            format!("{track} item {field}")
        }
        ENVELOPE_POINTS => "automation points".to_owned(),
        other => other.trim_end_matches('s').replace('-', " "),
    })
}

impl LoroProject {
    /// The changes of the step, oldest first, and its title.
    fn changes_of(&self, step: StepId) -> Option<(Vec<ChangeMeta>, String)> {
        let first = self.doc.get_change(ID::new(step.author, step.first))?;
        let (marker, title) = first.message().split_once('\n').unwrap_or((first.message(), ""));
        let mut parts = marker.split('/');
        let title = match parts.next()? {
            "step" if title.is_empty() => "Edit song",
            "step" => title,
            "undo" => "Undo",
            "redo" => "Redo",
            _ => return None,
        };
        let begins = parts.nth(1).and_then(|first| first.parse::<i32>().ok());
        if first.id.counter != step.first || begins != Some(step.first) {
            return None;
        }
        let title = title.to_owned();
        let mut changes = vec![first];
        loop {
            let last = changes.last()?;
            let next = last.id.counter + i32::try_from(last.len).ok()?;
            match self.doc.get_change(ID::new(step.author, next)) {
                Some(change) if change.message() == last.message() => changes.push(change),
                _ => break,
            }
        }
        Some((changes, title))
    }

    /// The project with `step` taken back and everything since kept.
    pub(super) fn reverted(&self, step: StepId, keep_later: bool) -> Result<Reverted, ProjectError> {
        let (changes, title) = self.changes_of(step).ok_or(ProjectRefusal::NoSuchStep { step })?;
        let without = self.without(step, &changes)?;
        if let Some(skipped) = without.skipped.as_ref().filter(|_| !keep_later) {
            return Err(ProjectRefusal::ChangedSince { by: skipped.by }.into());
        }
        Ok(Reverted {
            title: format!("Revert: {title}"),
            ..without
        })
    }

    /// The project without what `changes`, the parts of `step`, did: what
    /// was changed again since is kept, and said.
    fn without(&self, step: StepId, changes: &[ChangeMeta]) -> Result<Reverted, ProjectError> {
        let cannot = |error: LoroError| {
            tracing::error!(%error, ?step, "a step couldn't be reverted");
            ProjectError::from(ProjectRefusal::NoSuchStep { step })
        };
        let fork = self.doc.fork();
        // What the step was given over somebody else's goes back to them.
        let kept: Vec<_> = self.kept_for(step, changes);
        for (change, _) in kept.iter().rev() {
            let span = loro::IdSpan::new(change.id.peer, change.id.counter, change.id.counter + change.len as i32);
            drop(
                fork.inner()
                    .undo_internal(span, &mut Default::default(), None, &mut |_| {})
                    .map_err(cannot)?,
            );
        }
        let now = fork.state_frontiers();
        let peer = fork.peer_id();
        let theirs = kept.last().map_or(self.author(), |(_, by)| *by);
        let end_of = |change: &ChangeMeta| ID::new(change.id.peer, change.id.counter + change.len as i32 - 1);

        // What was written since, and between the parts of a group, that the
        // step didn't write again itself.
        let mut later: HashSet<Field> = HashSet::new();
        for (at, change) in changes.iter().enumerate() {
            let end = loro::Frontiers::from_id(end_of(change));
            if !later.is_empty() {
                for field in fields_between(&fork, &change.deps, &end).map_err(cannot)? {
                    later.remove(&field);
                }
            }
            let next = changes.get(at + 1).map_or(&now, |next| &next.deps);
            later.extend(fields_between(&fork, &end, next).map_err(cannot)?);
        }
        let remade = self.remade(&fork, changes);
        let span = loro::IdSpan::new(step.author, step.first, end_of(changes.last().expect("the first")).counter + 1);
        let mut at_once = self.written_at_once(span);
        at_once.retain(|(id, key, _)| !later.contains(&(id.clone(), key.clone())));
        let kept: Vec<_> = later
            .into_iter()
            .filter_map(|(id, key)| {
                let map = fork.try_get_map(id).filter(|map| !map.is_deleted() && !remade.covers(map, &key))?;
                let (value, by) = (map.get(&key), map.get_last_editor(&key).unwrap_or_default());
                let by = if by == peer { theirs } else { by };
                Some((map, key, value, by))
            })
            .collect();

        let grounds = self.grounds_of(&fork, changes);
        // The records put back since are other ones: there's nothing for Loro.
        if !remade.is_all {
            drop(
                fork.inner()
                    .undo_internal(span, &mut Default::default(), None, &mut |_| {})
                    .map_err(cannot)?,
            );
        }
        for (id, key, value) in at_once {
            let Some(map) = fork.try_get_map(id).filter(|map| !map.is_deleted()) else {
                continue;
            };
            match value {
                Some(value) => map.insert(&key, value).map_err(cannot)?,
                None if map.get(&key).is_some() => map.delete(&key).map_err(cannot)?,
                None => {}
            }
        }
        // What a step's parts were laid on stays under the parts of others.
        for (map, key, value) in grounds {
            if !map.is_deleted() && map.get(&key).is_none() && parts::is_laid_on(&map, &key) {
                map.insert(&key, value).map_err(cannot)?;
            }
        }
        let mut changed_since = None;
        let mut whole_since = None;
        let mut what = BTreeSet::new();
        let shown = self.state();
        for (map, key, was, by) in kept {
            if map.is_deleted() {
                // One put back since, which the undo made anew over: it's
                // copied whole where it was.
                if self.is_put_back(&map.id()) {
                    continue;
                }
                // A point of a pass somebody has moved since stays theirs.
                let Some(is_new) = self.point_kept(&fork, &map.id()).map_err(cannot)? else {
                    return Err(ProjectRefusal::StepInUse { by }.into());
                };
                if is_new {
                    changed_since = Some(by);
                    what.insert("automation points".to_owned());
                }
                continue;
            }
            if is_same(was.as_ref(), map.get(&key).as_ref()) {
                continue;
            }
            match was {
                Some(ValueOrContainer::Value(value)) => map.insert(&key, value).map_err(cannot)?,
                None => map.delete(&key).map_err(cannot)?,
                // Another record under the number of one the step took out.
                Some(value @ ValueOrContainer::Container(_)) => {
                    let record = self.doc.get_map(map.id().name().as_str()).get(&key);
                    let Some(ValueOrContainer::Container(loro::Container::Map(record))) =
                        record.filter(|_| together::is_kept(&self.doc, &value))
                    else {
                        return Err(ProjectRefusal::StepInUse { by }.into());
                    };
                    // The one the step took out, put back since.
                    let back = map.insert_container(&key, LoroMap::new()).map_err(cannot)?;
                    rescue::copy_record(&record, &back);
                }
            }
            if parts::is_whole_of_parts(&map, &key) {
                whole_since = Some(by);
                continue;
            }
            changed_since = Some(by);
            what.extend(words_of(&fork, &shown, &map.id(), &key));
        }
        let mut stays = Vec::new();
        remade
            .take_back(|map, key, by| stays.push((map.id(), key.to_owned(), by)))
            .map_err(cannot)?
            .map_err(|by| ProjectRefusal::StepInUse { by })?;
        for (id, key, by) in stays {
            changed_since = Some(by);
            what.extend(words_of(&fork, &shown, &id, &key));
        }
        fork.commit();

        let before = self.raw();
        let mut after = view(&fork);
        if let Some(by) = left_hanging(&fork, &before, &after) {
            return Err(ProjectRefusal::StepInUse { by }.into());
        }
        // An item brought back to a track that has gone since.
        let homeless = |item: &&Item| before.items.get(item.id).is_none() && after.tracks.get(item.track).is_none();
        if let Some(item) = after.items.all().iter().find(homeless) {
            return Err(ProjectRefusal::NoTrackForItem { track: item.track }.into());
        }
        // What was said about the song stays, whoever's step is taken back.
        after.comments = before.comments.clone();
        project::prints::mark_changes(&before, &mut after)?;
        if after == before {
            return Err(match changed_since.or(whole_since) {
                Some(by) => ProjectRefusal::Overwritten { by },
                None => ProjectRefusal::NothingToRevert,
            }
            .into());
        }
        Ok(Reverted {
            after,
            title: String::new(),
            passes: passes_in(&fork),
            skipped: changed_since.map(|by| Skipped {
                by,
                what: what.into_iter().collect(),
            }),
        })
    }

    /// Put the automation point whose record was `id` back in `fork`, as it
    /// is here: whether it wasn't there yet. None when it's no point, or its
    /// envelope has gone.
    fn point_kept(&self, fork: &LoroDoc, id: &ContainerID) -> LoroResult<Option<bool>> {
        let path = self.doc.get_path_to_container(id).unwrap_or_default();
        let (Some((ContainerID::Root { name, .. }, _)), Some((_, loro::Index::Key(key)))) = (path.first(), path.get(1)) else {
            return Ok(None);
        };
        let envelope = key.split('/').next().unwrap_or_default();
        if name.as_str() != ENVELOPE_POINTS || fork.get_map(ENVELOPES).get(envelope).is_none() {
            return Ok(None);
        }
        let points = fork.get_map(ENVELOPE_POINTS);
        if points.get(key).is_some() {
            return Ok(Some(false));
        }
        let here = self.doc.get_map(ENVELOPE_POINTS).get(key);
        let Some(ValueOrContainer::Container(loro::Container::Map(here))) = here else {
            return Ok(None);
        };
        rescue::copy_record(&here, &points.insert_container(key, LoroMap::new())?);
        Ok(Some(true))
    }

    /// Whether `id` is, or is in, a record put back after a delete.
    fn is_put_back(&self, id: &ContainerID) -> bool {
        let path = self.doc.get_path_to_container(id).unwrap_or_default();
        let (Some((ContainerID::Root { name, .. }, _)), Some((_, loro::Index::Key(key)))) = (path.first(), path.get(1)) else {
            return false;
        };
        let record = self.doc.get_map(name.as_str()).get(key);
        record.is_some_and(|record| together::is_kept(&self.doc, &record))
    }

    /// Whether somebody else has written since in a record that `span`, a
    /// step of this person's, wrote in.
    fn is_crossed(&self, span: loro::IdSpan) -> bool {
        let written = |peer, first: i32, end: i32| self.doc.get_changed_containers_in(ID::new(peer, first), (end - first) as usize);
        let is_record = |id: &ContainerID| !matches!(id, ContainerID::Root { .. });
        let mine: HashSet<_> = written(span.peer, span.counter.start, span.counter.end)
            .into_iter()
            .filter(is_record)
            .collect();
        if self.is_kept_from(span) {
            return true;
        }
        !mine.is_empty()
            && self.others_since(span).any(|change| {
                written(change.id.peer, change.id.counter, change.id.counter + change.len as i32)
                    .iter()
                    .any(|id| mine.contains(id))
            })
    }

    /// The changes that put values of `step`, which is `changes`, back over
    /// somebody else's, oldest first, and whose.
    fn kept_for(&self, step: StepId, changes: &[ChangeMeta]) -> Vec<(ChangeMeta, u64)> {
        let mut parts = changes
            .first()
            .map_or("", |change| change.message())
            .lines()
            .next()
            .unwrap_or("")
            .split('/');
        let owner = parts.nth(1).and_then(|owner| owner.parse().ok()).unwrap_or(self.past.owner());
        let mut at = changes.last().map_or(0, |last| last.id.counter + last.len as i32);
        std::iter::from_fn(|| {
            let change = self.doc.get_change(ID::new(step.author, at))?;
            at = change.id.counter + change.len as i32;
            Some(change)
        })
        .filter_map(|change| together::kept_of(change.message(), owner, step.first).map(|by| (change, by)))
        .collect()
    }

    /// Whether something `span` took out was put back for somebody who was
    /// working on it, or it was given values over somebody else's.
    fn is_kept_from(&self, span: loro::IdSpan) -> bool {
        let first = ID::new(span.peer, span.counter.start);
        let step = StepId {
            author: span.peer,
            first: span.counter.start,
        };
        let changes: Vec<_> = self.doc.get_change(ID::new(span.peer, span.counter.end - 1)).into_iter().collect();
        if !self.kept_for(step, &changes).is_empty() {
            return true;
        }
        if self.others_since(span).next().is_some() && self.has_lost_a_record(&self.changes_in(span)) {
            return true;
        }
        let length = (span.counter.end - span.counter.start) as usize;
        let written = self.doc.get_changed_containers_in(first, length);
        let is_making = |id: &ContainerID| matches!(id, ContainerID::Root { name, .. } if [TRACKS, ITEMS].contains(&name.as_str()));
        if !written.iter().any(is_making) || self.others_since(span).next().is_none() {
            return false;
        }
        self.doc
            .export_json_in_id_span(span)
            .iter()
            .flat_map(|change| &change.ops)
            .any(|op| {
                let (ContainerID::Root { name, .. }, loro::JsonOpContent::Map(loro::JsonMapOp::Delete { key })) =
                    (&op.container, &op.content)
                else {
                    return false;
                };
                is_making(&op.container)
                    && self
                        .doc
                        .get_map(name.as_str())
                        .get(key)
                        .is_some_and(|record| together::is_kept(&self.doc, &record))
            })
    }

    /// What `changes` laid parts on, as `fork` has it.
    fn grounds_of(&self, fork: &LoroDoc, changes: &[ChangeMeta]) -> Vec<(LoroMap, String, LoroValue)> {
        let written = changes
            .iter()
            .flat_map(|change| self.doc.get_changed_containers_in(change.id, change.len));
        let records: HashSet<ContainerID> = written.filter(|id| matches!(id, ContainerID::Normal { .. })).collect();
        let mut grounds = Vec::new();
        for map in records
            .into_iter()
            .filter_map(|id| fork.try_get_map(id))
            .filter(|map| !map.is_deleted())
        {
            let keys: Vec<String> = map.keys().map(|key| key.to_string()).filter(|key| parts::is_ground(key)).collect();
            for key in keys {
                if let Some(ValueOrContainer::Value(value)) = map.get(&key) {
                    grounds.push((map.clone(), key, value));
                }
            }
        }
        grounds
    }

    /// The changes in `span`, oldest first.
    fn changes_in(&self, span: loro::IdSpan) -> Vec<ChangeMeta> {
        let mut changes = Vec::new();
        let mut at = span.counter.start;
        while at < span.counter.end
            && let Some(change) = self.doc.get_change(ID::new(span.peer, at))
        {
            at = change.id.counter + change.len as i32;
            changes.push(change);
        }
        changes
    }

    /// The changes others made that `span`'s last hadn't seen.
    pub(super) fn others_since(&self, span: loro::IdSpan) -> impl Iterator<Item = ChangeMeta> {
        let last = loro::Frontiers::from_id(ID::new(span.peer, span.counter.end - 1));
        let seen = self.doc.frontiers_to_vv(&last).unwrap_or_default();
        let own = format!("/{}/", self.past.owner());
        let ends: Vec<_> = self.doc.oplog_vv().iter().map(|(peer, end)| (*peer, *end)).collect();
        ends.into_iter()
            .filter(move |(peer, _)| *peer != span.peer)
            .flat_map(move |(peer, end)| {
                let mut at = seen.get(&peer).copied().unwrap_or_default();
                std::iter::from_fn(move || {
                    let change = (at < end).then(|| self.doc.get_change(ID::new(peer, at))).flatten()?;
                    at = change.id.counter + change.len as i32;
                    Some(change)
                })
            })
            .filter(move |change| {
                let marker = change.message().lines().next().unwrap_or_default();
                !["step", "undo", "redo"]
                    .iter()
                    .any(|kind| marker.strip_prefix(kind).is_some_and(|rest| rest.starts_with(&own)))
            })
    }

    /// Whose work since is on a track, an item or an effect that taking
    /// `span` back would take out.
    fn in_use_by(&self, span: loro::IdSpan) -> Option<u64> {
        self.others_since(span).next()?;
        let made = |map: &str, key: &str| {
            self.doc
                .get_map(map)
                .get(key)
                .as_ref()
                .and_then(rescue::made_by)
                .is_some_and(|id| span.contains(id))
        };
        let length = (span.counter.end - span.counter.start) as usize;
        let written = self.doc.get_changed_containers_in(ID::new(span.peer, span.counter.start), length);
        let is_making =
            |id: &ContainerID| matches!(id, ContainerID::Root { name, .. } if [TRACKS, ITEMS, SIGNAL_BLOCKS].contains(&name.as_str()));
        if !written.iter().any(is_making) {
            return None;
        }
        let fork = self.doc.fork();
        drop(fork.inner().undo_internal(span, &mut Default::default(), None, &mut |_| {}).ok()?);
        let (before, after) = (self.raw(), view(&fork));
        // Another's record under the number of ours: put aside, not taken out.
        let is_ours = |id: TrackId| after.tracks.get(id).is_some() || made(TRACKS, &id.0.to_string());
        if !before.tracks.all().iter().all(|track| is_ours(track.id)) {
            return None;
        }
        left_hanging(&fork, &before, &after).filter(|by| *by != self.author())
    }

    /// Undo or redo the step next in line where others have worked on what
    /// it changed: what they did stays, and is said ([`Self::skipped`]).
    /// False where nobody has, for the ordinary way.
    ///
    /// # Errors
    /// All of it was changed again since: it's passed over, and the next
    /// undo is the step before it. Or what it made is in use.
    pub(super) fn step_past_others(&mut self, direction: HistoryAction) -> Result<bool, ProjectError> {
        self.skipped = None;
        let Some(span) = self.previous(direction) else { return Ok(false) };
        if direction == HistoryAction::Undo
            && let Some(by) = self.in_use_by(span)
        {
            return Err(ProjectRefusal::StepInUse { by }.into());
        }
        if self.past.is_at_the_limit(direction) || !self.is_crossed(span) {
            return Ok(false);
        }
        let step = StepId {
            author: span.peer,
            first: span.counter.start,
        };
        let changes = self.changes_in(span);
        let without = match self.without(step, &changes) {
            Err(why @ ProjectError::Project(ProjectRefusal::Overwritten { .. } | ProjectRefusal::NothingToRevert)) => {
                self.undo.clear();
                self.past.pass(step);
                return Err(why);
            }
            without => without?,
        };
        // Loro's own stack doesn't know of what's written here: from now
        // until the next edit the log is the stack, as after a restart.
        self.undo.clear();
        let before = self.raw();
        self.start_from_read();
        let start = self.doc.oplog_vv().get(&self.author()).copied().unwrap_or_default();
        let changed = without.after.items.changed_since(&before.items);
        write_changed(&self.doc, &before, &without.after, &changed).expect("an edit to our own document");
        drop(changed);
        same_passes(&self.doc, &without.passes).expect("a span in our own document");
        self.doc.set_next_commit_origin(UNSTEPPED);
        self.doc.set_next_commit_message(&self.past.reversal(direction, start));
        self.doc.commit();
        *self.laid.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.skipped = without.skipped;
        Ok(true)
    }

    /// What the last undo or redo left as somebody else had made it since.
    #[must_use]
    pub fn skipped(&self) -> Option<Skipped> {
        self.skipped.clone()
    }
}
