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

use std::collections::{BTreeMap, HashSet};

use loro::{ContainerID, ContainerTrait, ValueOrContainer, event::Diff};
use project::StepId;

use super::*;

/// The project without the step.
pub(super) struct Reverted {
    pub after: ProjectState,
    pub title: String,
    /// The automation passes that still stand ([`PASSES`]).
    pub passes: BTreeMap<String, LoroValue>,
}

/// A field somebody wrote, by the record it's in.
type Field = (ContainerID, String);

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
    dropped(SENDS, sends(now), sends(after))
        .or_else(|| dropped(ENVELOPES, envelopes(now), envelopes(after)))
        .or_else(|| rescue::owned_by(fork, gone_track, gone_item).map(|(map, key)| writer(fork, map, &key)))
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
        let cannot = |error: LoroError| {
            tracing::error!(%error, ?step, "a step couldn't be reverted");
            ProjectError::from(ProjectRefusal::NoSuchStep { step })
        };
        let fork = self.doc.fork();
        let now = fork.state_frontiers();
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
        let kept: Vec<_> = later
            .into_iter()
            .filter_map(|(id, key)| {
                let map = fork.try_get_map(id).filter(|map| !map.is_deleted())?;
                let (value, by) = (map.get(&key), map.get_last_editor(&key).unwrap_or_default());
                Some((map, key, value, by))
            })
            .collect();

        let span = loro::IdSpan::new(step.author, step.first, end_of(changes.last().expect("the first")).counter + 1);
        drop(
            fork.inner()
                .undo_internal(span, &mut Default::default(), None, &mut |_| {})
                .map_err(cannot)?,
        );
        let mut changed_since = None;
        for (map, key, was, by) in kept {
            if map.is_deleted() {
                return Err(ProjectRefusal::StepInUse { by }.into());
            }
            if is_same(was.as_ref(), map.get(&key).as_ref()) {
                continue;
            }
            match was {
                Some(ValueOrContainer::Value(value)) => map.insert(&key, value).map_err(cannot)?,
                None => map.delete(&key).map_err(cannot)?,
                // Another record under the number of one the step took out.
                Some(ValueOrContainer::Container(_)) => return Err(ProjectRefusal::StepInUse { by }.into()),
            }
            changed_since = Some(by);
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
            return Err(match changed_since {
                Some(by) => ProjectRefusal::Overwritten { by },
                None => ProjectRefusal::NothingToRevert,
            }
            .into());
        }
        if let Some(by) = changed_since.filter(|_| !keep_later) {
            return Err(ProjectRefusal::ChangedSince { by }.into());
        }
        Ok(Reverted {
            after,
            title: format!("Revert: {title}"),
            passes: passes_in(&fork),
        })
    }
}
