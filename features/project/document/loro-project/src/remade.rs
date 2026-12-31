//! What a step to be taken back shares with changes made at the same
//! moment, which Loro's own inverse doesn't know of:
//!
//! - a record it wrote in that somebody took out, and that was put back
//!   (`together`): it's another container now, with the same values;
//! - a value of somebody else's that the step's own won over: without the
//!   step, theirs is the one that stands.

use std::collections::{HashMap, HashSet};

use loro::{ChangeMeta, ContainerID, ContainerTrait, ID, Index, JsonMapOp, JsonOpContent, ValueOrContainer};

use super::rescue::Seen;
use super::*;

/// A field somebody wrote, by the record it's in.
pub(super) type Field = (ContainerID, String);

/// What a step did to records that have been put back since, to be taken
/// back on the ones there now.
#[derive(Default)]
pub(super) struct Remade {
    /// The records there now.
    records: HashSet<ContainerID>,
    /// Where they are.
    places: HashSet<Field>,
    /// Records the step made: there and by whose change since, if any.
    made: Vec<(LoroMap, String, Option<u64>)>,
    /// Fields it changed, and what they were.
    fields: Vec<(LoroMap, String, Option<LoroValue>)>,
    /// Fields it changed that aren't as it left them, and whose they are.
    changed: Vec<(LoroMap, String, u64)>,
    /// Nothing else is of the step.
    pub is_all: bool,
}

fn plain(map: &LoroMap, key: &str) -> Option<LoroValue> {
    match map.get(key)? {
        ValueOrContainer::Value(value) => Some(value),
        ValueOrContainer::Container(_) => None,
    }
}

fn keys(map: &LoroMap) -> Vec<String> {
    let mut keys = Vec::new();
    map.for_each(|key, value| {
        if matches!(value, ValueOrContainer::Value(_)) {
            keys.push(key.to_owned());
        }
    });
    keys
}

/// The map `rest` leads to from `record`.
fn inner(record: LoroMap, rest: &[(ContainerID, Index)]) -> Option<LoroMap> {
    rest.iter().try_fold(record, |map, (_, index)| {
        let Index::Key(key) = index else { return None };
        map.get(key)?.into_container().ok()?.into_map().ok()
    })
}

impl Remade {
    /// Whether what's at `key` of `map` is seen to here.
    pub(super) fn covers(&self, map: &LoroMap, key: &str) -> bool {
        self.records.contains(&map.id()) || self.places.contains(&(map.id(), key.to_owned()))
    }

    /// Take it back in `fork`. What stays as it was changed since is told
    /// to `stays`.
    ///
    /// # Errors
    /// Whoever has worked since in a record the step made.
    pub(super) fn take_back(self, mut stays: impl FnMut(&LoroMap, &str, u64)) -> LoroResult<Result<(), u64>> {
        if let Some(by) = self.made.iter().find_map(|(_, _, by)| *by) {
            return Ok(Err(by));
        }
        for (map, key, was) in self.fields.into_iter().filter(|(map, ..)| !map.is_deleted()) {
            match was {
                Some(was) => map.insert(&key, was)?,
                None => map.delete(&key)?,
            }
        }
        for (map, key, by) in self.changed.iter().filter(|(map, ..)| !map.is_deleted()) {
            stays(map, key, *by);
        }
        for (root, key, _) in self.made {
            if root.get(&key).is_some() {
                root.delete(&key)?;
            }
        }
        Ok(Ok(()))
    }
}

impl LoroProject {
    /// The maps `changes` wrote in; and whether all of them are records.
    fn maps_of(&self, changes: &[ChangeMeta]) -> (HashSet<ContainerID>, bool) {
        let written: HashSet<ContainerID> = changes
            .iter()
            .flat_map(|change| self.doc.get_changed_containers_in(change.id, change.len))
            .collect();
        let all = written.len();
        let is_map =
            |id: &ContainerID| matches!(id, ContainerID::Normal { container_type, .. } if *container_type == loro::ContainerType::Map);
        let maps: HashSet<ContainerID> = written.into_iter().filter(is_map).collect();
        let is_only_maps = maps.len() == all;
        (maps, is_only_maps)
    }

    /// Whether a record `changes` wrote in was taken out since.
    pub(super) fn has_lost_a_record(&self, changes: &[ChangeMeta]) -> bool {
        let is_gone = |id: &ContainerID| self.doc.try_get_map(id.clone()).is_none_or(|map| map.is_deleted());
        self.maps_of(changes).0.iter().any(is_gone)
    }

    /// What `changes`, the parts of one step, did to records put back since,
    /// for the ones in `fork`, this document's copy.
    pub(super) fn remade(&self, fork: &LoroDoc, changes: &[ChangeMeta]) -> Remade {
        let mut remade = Remade::default();
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return remade;
        };
        let (maps, is_only_maps) = self.maps_of(changes);
        let written = maps.len();
        let is_gone = |id: &ContainerID| self.doc.try_get_map(id.clone()).is_none_or(|map| map.is_deleted());
        let gone: Vec<ContainerID> = maps.into_iter().filter(is_gone).collect();
        if gone.is_empty() {
            return remade;
        }
        let end = ID::new(last.id.peer, last.id.counter + last.len as i32 - 1);
        let (Ok(then), Ok(was)) = (self.doc.fork_at(&loro::Frontiers::from_id(end)), self.doc.fork_at(&first.deps)) else {
            return remade;
        };
        let mut found = 0;
        for id in &gone {
            let Some(path) = then.get_path_to_container(id) else { continue };
            let (Some((ContainerID::Root { name, .. }, _)), Some((_, Index::Key(key)))) = (path.first(), path.get(1)) else {
                continue;
            };
            let root = fork.get_map(name.as_str());
            let Some(value) = root.get(key).filter(|value| together::is_kept(&self.doc, value)) else {
                continue;
            };
            let ValueOrContainer::Container(loro::Container::Map(record)) = value else {
                continue;
            };
            let Some((now, then)) = inner(record, &path[2..]).zip(then.try_get_map(id.clone())) else {
                continue;
            };
            found += 1;
            let before = was.try_get_map(id.clone()).filter(|map| !map.is_deleted());
            remade.records.insert(now.id());
            remade.places.insert((root.id(), key.to_string()));
            if before.is_none() && path.len() == 2 {
                let later = keys(&now).into_iter().find_map(|key| {
                    let by = now.get_last_editor(&key)?;
                    (by != self.author() && plain(&now, &key) != plain(&then, &key)).then_some(by)
                });
                remade.made.push((root, key.to_string(), later));
                continue;
            }
            let mut fields: HashSet<String> = keys(&then).into_iter().collect();
            fields.extend(before.iter().flat_map(keys));
            for field in fields {
                let had = before.as_ref().and_then(|before| plain(before, &field));
                let (left, is) = (plain(&then, &field), plain(&now, &field));
                if had == left || is == had {
                    continue;
                }
                if is == left {
                    remade.fields.push((now.clone(), field, had));
                } else {
                    let by = now.get_last_editor(&field).unwrap_or_default();
                    remade.changed.push((now.clone(), field, by));
                }
            }
        }
        remade.is_all = is_only_maps && found == written;
        remade
    }

    /// The values others wrote, without having seen the step in `span`, to
    /// fields it wrote, that come before the step's own and after whatever
    /// else was there: what stands without the step.
    pub(super) fn written_at_once(&self, span: loro::IdSpan) -> Vec<(ContainerID, String, Option<LoroValue>)> {
        let first = ID::new(span.peer, span.counter.start);
        let mut seen = Seen::default();
        let at_once: Vec<ChangeMeta> = self
            .others_since(span)
            .filter(|change| seen.had(&self.doc, change.id, first) == Some(false))
            .collect();
        if at_once.is_empty() {
            return Vec::new();
        }
        let ours: HashSet<Field> = self.last_writes(span, |_| true).into_keys().collect();
        let mut theirs: HashMap<Field, Last> = HashMap::new();
        let mut unseen = span.counter.start;
        for change in &at_once {
            let heard = self.doc.try_frontiers_to_vv(&change.deps).ok().flatten();
            unseen = unseen.min(heard.and_then(|heard| heard.get(&span.peer).copied()).unwrap_or(0));
            let end = change.id.counter + change.len as i32;
            for (field, last) in self.last_writes(loro::IdSpan::new(change.id.peer, change.id.counter, end), |field| {
                ours.contains(field)
            }) {
                if theirs.get(&field).is_none_or(|before| before.order < last.order) {
                    theirs.insert(field, last);
                }
            }
        }
        if theirs.is_empty() {
            return Vec::new();
        }
        // What this copy wrote there before the step, that they hadn't seen.
        let before = self.last_writes(loro::IdSpan::new(span.peer, unseen, span.counter.start), |field| {
            theirs.contains_key(field)
        });
        let stands = |(field, last): (Field, Last)| {
            let is_last = before.get(&field).is_none_or(|before| before.order < last.order);
            let value = last.value.filter(|_| is_last)?;
            Some((field.0, field.1, value))
        };
        theirs.into_iter().filter_map(stands).collect()
    }

    /// The last write to each field `wanted` in `span`.
    fn last_writes(&self, span: loro::IdSpan, wanted: impl Fn(&Field) -> bool) -> HashMap<Field, Last> {
        let mut last: HashMap<Field, Last> = HashMap::new();
        if span.counter.start >= span.counter.end {
            return last;
        }
        for change in self.doc.export_json_in_id_span(span) {
            for op in change.ops {
                let ContainerID::Normal { .. } = op.container else { continue };
                let (key, value) = match op.content {
                    // A record isn't a value to put anywhere.
                    JsonOpContent::Map(JsonMapOp::Insert { key, value }) => {
                        let is_value = !matches!(value, LoroValue::Container(_));
                        (key, is_value.then_some(Some(value)))
                    }
                    JsonOpContent::Map(JsonMapOp::Delete { key }) => (key, Some(None)),
                    _ => continue,
                };
                let field = (op.container, key);
                if wanted(&field) {
                    let order = (
                        change.lamport + u32::try_from(op.counter - change.id.counter).unwrap_or(0),
                        change.id.peer,
                    );
                    // One peer's changes come in order.
                    last.insert(field, Last { order, value });
                }
            }
        }
        last
    }
}

/// The last write of somebody's to a field: when, as the document orders
/// writes, and what (`Some(None)`: taken out; `None`: a record).
struct Last {
    order: (u32, u64),
    value: Option<Option<LoroValue>>,
}
