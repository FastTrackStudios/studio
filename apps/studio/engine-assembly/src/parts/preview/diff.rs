//! Two states of a document compared: which things were added, changed and
//! removed ([`touched`]), and the same as a sentence ([`summary`]).
//!
//! It reads the document's JSON alone and knows no contract. A **thing** is
//! an object in a list (or a map by number) whose every member has an
//! identity: its `id`, else its `owner`, its `chan` or its `name`. What
//! differs in a thing outside the things it holds makes it changed; what
//! differs outside every thing is its part of the document's (`tempo`).
//! A thing put elsewhere in its list is changed. A thing added or removed
//! brings what it holds with it (a chain its blocks), but for what's inside
//! an item: its notes go without saying.

use std::collections::{BTreeMap, BTreeSet};

use changes::{How, ThingId, Touched};
use serde_json::{Map, Value};

/// What `after` has that `before` doesn't, what's gone, and what differs,
/// in the document's own order.
#[must_use]
pub(crate) fn touched(before: &Value, after: &Value) -> Vec<Touched> {
    let mut found = Vec::new();
    let empty = Map::new();
    let (before, after) = (before.as_object().unwrap_or(&empty), after.as_object().unwrap_or(&empty));
    for key in keys(before, after) {
        let (was, is) = (before.get(key).unwrap_or(&Value::Null), after.get(key).unwrap_or(&Value::Null));
        if compare(key, None, was, is, &mut found) {
            found.push(Touched {
                kind: key.replace('_', " "),
                id: None,
                name: None,
                inside: None,
                how: How::Changed,
            });
        }
    }
    found
}

/// Every key of either, `after`'s order first.
fn keys<'v>(before: &'v Map<String, Value>, after: &'v Map<String, Value>) -> Vec<&'v String> {
    after.keys().chain(before.keys().filter(|key| !after.contains_key(*key))).collect()
}

/// Compare `was` and `is`, the values at `key` of the thing `inside`:
/// what's a thing goes into `found`; whether anything that isn't differs.
fn compare(key: &str, inside: Option<&str>, was: &Value, is: &Value, found: &mut Vec<Touched>) -> bool {
    if was == is {
        return false;
    }
    if let (Some(before), Some(after)) = (things(was), things(is))
        && !(before.is_empty() && after.is_empty())
    {
        compare_things(&kind_of(key, inside), inside, &before, &after, found);
        return false;
    }
    match (was, is) {
        (Value::Object(before), Value::Object(after)) => {
            let mut own = false;
            for key in keys(before, after) {
                own |= compare(
                    key,
                    inside,
                    before.get(key).unwrap_or(&Value::Null),
                    after.get(key).unwrap_or(&Value::Null),
                    found,
                );
            }
            own
        }
        _ => true,
    }
}

/// Where each thing is among `things`, the first of an id said twice.
fn places<'v>(things: &'v [(ThingId, &Value)]) -> BTreeMap<&'v ThingId, usize> {
    let mut places = BTreeMap::new();
    for (at, (id, _)) in things.iter().enumerate() {
        places.entry(id).or_insert(at);
    }
    places
}

fn compare_things(kind: &str, inside: Option<&str>, before: &[(ThingId, &Value)], after: &[(ThingId, &Value)], found: &mut Vec<Touched>) {
    let (was, is) = (places(before), places(after));
    let moved = moved(&after.iter().filter_map(|(id, _)| was.get(id).copied()).collect::<Vec<_>>());
    let thing = |id: &ThingId, value: &Value, how: How| {
        let mut thing = Touched {
            kind: kind.to_owned(),
            id: Some(id.clone()),
            name: name_of(value),
            inside: inside.map(str::to_owned),
            how,
        };
        // Named by its name: said once.
        if thing.id == thing.name.clone().map(ThingId::Text) {
            thing.name = None;
        }
        thing
    };
    for (id, value) in before.iter().filter(|(id, _)| !is.contains_key(id)) {
        found.push(thing(id, value, How::Removed));
        held(kind, inside, id, value, How::Removed, found);
    }
    for (id, value) in after {
        let Some(at) = was.get(id).copied() else {
            found.push(thing(id, value, How::Added));
            held(kind, inside, id, value, How::Added, found);
            continue;
        };
        let place = place(kind, inside, id);
        let here = found.len();
        let own = match (before[at].1.as_object(), value.as_object()) {
            (Some(was), Some(is)) => {
                let mut own = false;
                for key in keys(was, is) {
                    own |= compare(
                        key,
                        Some(&place),
                        was.get(key).unwrap_or(&Value::Null),
                        is.get(key).unwrap_or(&Value::Null),
                        found,
                    );
                }
                own
            }
            _ => before[at].1 != *value,
        };
        if own || moved.contains(&at) {
            found.insert(here, thing(id, value, How::Changed));
        }
    }
}

/// The things a thing added or removed brings with it.
fn held(kind: &str, inside: Option<&str>, id: &ThingId, value: &Value, how: How, found: &mut Vec<Touched>) {
    if kind == "item" {
        return;
    }
    let place = place(kind, inside, id);
    for (key, value) in value.as_object().into_iter().flatten() {
        let (was, is) = match how {
            How::Removed => (value, &Value::Null),
            How::Added | How::Changed => (&Value::Null, value),
        };
        if things(value).is_some_and(|things| !things.is_empty()) {
            compare(key, Some(&place), was, is, found);
        } else if let Value::Object(fields) = value {
            // An object of its own (a chain's `chain`): what's in it is in the thing.
            held_in(&place, fields, how, found);
        }
    }
}

fn held_in(place: &str, fields: &Map<String, Value>, how: How, found: &mut Vec<Touched>) {
    for (key, value) in fields {
        if things(value).is_some_and(|things| !things.is_empty()) {
            match how {
                How::Removed => compare(key, Some(place), value, &Value::Null, found),
                How::Added | How::Changed => compare(key, Some(place), &Value::Null, value, found),
            };
        }
    }
}

fn place(kind: &str, inside: Option<&str>, id: &ThingId) -> String {
    match inside {
        Some(inside) => format!("{inside}, {kind} {id}"),
        None => format!("{kind} {id}"),
    }
}

/// `value`'s members by identity, when each has one of its own: a list of
/// objects, or a map by number. None there (`null`) is an empty one.
fn things(value: &Value) -> Option<Vec<(ThingId, &Value)>> {
    let named: Vec<(ThingId, &Value)> = match value {
        Value::Null => Vec::new(),
        Value::Array(values) => values.iter().map(|value| Some((identity(value)?, value))).collect::<Option<_>>()?,
        Value::Object(fields) => {
            let numbered = |(key, value): (&String, _)| {
                Some((
                    ThingId::Number(key.parse().ok()?),
                    Some(value).filter(|value: &&Value| value.is_object())?,
                ))
            };
            fields.iter().map(numbered).collect::<Option<_>>()?
        }
        _ => return None,
    };
    let ids: BTreeSet<&ThingId> = named.iter().map(|(id, _)| id).collect();
    (ids.len() == named.len()).then_some(named)
}

fn identity(value: &Value) -> Option<ThingId> {
    let fields = value.as_object()?;
    ["id", "owner", "chan", "name"].iter().find_map(|key| match fields.get(*key)? {
        Value::Number(number) => number.as_u64().map(ThingId::Number),
        Value::String(text) => Some(ThingId::Text(text.clone())),
        // An owner: `{"track": 1}`.
        Value::Object(owner) if owner.len() == 1 => owner.iter().next().map(|(kind, id)| ThingId::Text(format!("{kind} {id}"))),
        _ => None,
    })
}

fn name_of(value: &Value) -> Option<String> {
    let said = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
    };
    said("name").or_else(|| said("title"))
}

/// What a member of the list `key` is called: `tracks` holds tracks.
fn kind_of(key: &str, inside: Option<&str>) -> String {
    let in_a_chain = inside.is_some_and(|inside| inside.starts_with("chain "));
    match key {
        "effects" => "chain".into(),
        // A signal chain's layers, `lanes` in its text.
        "lanes" if in_a_chain => "layer".into(),
        _ => match key.strip_suffix("ies") {
            Some(stem) => format!("{stem}y"),
            None => key.strip_suffix('s').unwrap_or(key).to_owned(),
        }
        .replace('_', " "),
    }
}

/// Which of `places` (where each thing kept was, in the order they are in
/// now) were put elsewhere: the fewest whose moving explains the order (all
/// but the longest run still in order).
fn moved(places: &[usize]) -> BTreeSet<usize> {
    // The longest increasing run: for each length, the place it can end lowest on.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(places.len());
    for (n, place) in places.iter().enumerate() {
        let at = ends.partition_point(|end| places[*end] < *place);
        before.push(at.checked_sub(1).map(|at| ends[at]));
        if at == ends.len() { ends.push(n) } else { ends[at] = n }
    }
    let mut kept = BTreeSet::new();
    let mut last = ends.last().copied();
    while let Some(n) = last {
        kept.insert(places[n]);
        last = before[n];
    }
    places.iter().copied().filter(|place| !kept.contains(place)).collect()
}

/// `touched` as a sentence: `removes track 2 “Snare Top” and 14 items;
/// changes send 3`. A thing that only holds others said beside it (a chain,
/// of its blocks) goes without saying.
#[must_use]
pub(crate) fn summary(touched: &[Touched]) -> String {
    let mut parts = Vec::new();
    for (how, verb) in [(How::Removed, "removes"), (How::Added, "adds"), (How::Changed, "changes")] {
        let these: Vec<&Touched> = touched.iter().filter(|thing| thing.how == how).collect();
        let mut kinds: Vec<(&str, Vec<&Touched>)> = Vec::new();
        for thing in these.iter().filter(|thing| !holds_one_of(thing, &these)) {
            match kinds.iter_mut().find(|(kind, _)| *kind == thing.kind) {
                Some((_, all)) => all.push(thing),
                None => kinds.push((&thing.kind, vec![thing])),
            }
        }
        // What a person would say first, first.
        kinds.sort_by_key(|(kind, _)| ["track", "item"].iter().position(|first| first == kind).unwrap_or(2));
        let words: Vec<String> = kinds
            .iter()
            .map(|(kind, all)| match all.as_slice() {
                [one] => one.to_string(),
                all => format!("{} {}", all.len(), plural(kind)),
            })
            .collect();
        if let Some((last, first)) = words.split_last() {
            parts.push(if first.is_empty() {
                format!("{verb} {last}")
            } else {
                format!("{verb} {} and {last}", first.join(", "))
            });
        }
    }
    if parts.is_empty() {
        "changes nothing".to_owned()
    } else {
        parts.join("; ")
    }
}

/// Whether another of `these` is in `thing`.
fn holds_one_of(thing: &Touched, these: &[&Touched]) -> bool {
    let Some(id) = &thing.id else { return false };
    let place = place(&thing.kind, thing.inside.as_deref(), id);
    these.iter().filter_map(|other| other.inside.as_deref()).any(|inside| {
        inside
            .strip_prefix(&place)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(','))
    })
}

fn plural(kind: &str) -> String {
    match kind.strip_suffix('y') {
        Some(stem) => format!("{stem}ies"),
        None => format!("{kind}s"),
    }
}

#[cfg(test)]
mod tests;
