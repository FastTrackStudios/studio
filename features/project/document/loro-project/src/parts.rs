//! Values made of parts, kept part by part: a track's take lanes and comps,
//! an item's stretch markers, a group's tracks, the tempo map. Two people
//! changing different parts of one both keep what they did.
//!
//! Beside the value as it has always been, `<name>`, there are:
//!
//! - `<name>/<ground>`: the value the parts are laid over, as it was when the
//!   first of them was changed;
//! - `<name>/<ground>/<part>`: a part changed since (null: taken out);
//! - `<name>.of`: which whole value was written with them, and the ground.
//!
//! `<name>` itself is still written whole, so a Studio from before reads the
//! song as it is. When such a Studio writes it, `<name>.of` no longer says
//! which value it is: that value is then what counts, and the next change is
//! laid over it. So is an edit of very many parts, which is one whole value.
//!
//! A comp's parts are its *strokes*: what each swipe, moved seam or fade
//! changed and where, laid in the order they were made. Its areas as they
//! come out wouldn't merge: a swipe cuts the area it's in, and two people's
//! cuts of one area are the same part.

use comping::{Area, LaneId};
use loro::LoroMapValue;

use super::*;

/// The values kept by parts, by their fields' names.
const NAMES: [&str; 6] = ["lanes", "comps", "stretch_markers", "members", "tracks", TEMPO];

/// An edit of more parts than this is one whole value.
const MANY: usize = 12;
/// A comp of more strokes than this is written whole again.
const STROKES: usize = 64;

/// Every part of a value, by its name.
type Parts = BTreeMap<String, LoroValue>;

/// The mark that `value` is what was last written with the parts.
fn print(value: &LoroValue) -> String {
    fn mix(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn add(hash: &mut u64, value: &LoroValue) {
        match value {
            LoroValue::Null | LoroValue::Container(_) | LoroValue::Binary(_) => mix(hash, b"-"),
            LoroValue::Bool(flag) => mix(hash, &[b'b', u8::from(*flag)]),
            LoroValue::I64(whole) => {
                mix(hash, b"i");
                mix(hash, &whole.to_le_bytes());
            }
            LoroValue::Double(number) => {
                mix(hash, b"d");
                mix(hash, &number.to_bits().to_le_bytes());
            }
            LoroValue::String(text) => {
                mix(hash, b"s");
                mix(hash, text.as_bytes());
                mix(hash, &[0]);
            }
            LoroValue::List(values) => {
                mix(hash, b"[");
                values.iter().for_each(|value| add(hash, value));
                mix(hash, b"]");
            }
            LoroValue::Map(fields) => {
                mix(hash, b"{");
                let mut names: Vec<&String> = fields.keys().collect();
                names.sort();
                for name in names {
                    mix(hash, name.as_bytes());
                    mix(hash, &[0]);
                    add(hash, &fields[name]);
                }
                mix(hash, b"}");
            }
        }
    }
    let mut hash = 0xcbf2_9ce4_8422_2325;
    add(&mut hash, value);
    format!("{hash:016x}")
}

/// What the document holds of one value.
#[derive(Default)]
struct Stored {
    whole: Option<LoroValue>,
    of: Option<String>,
    /// The grounds and the parts laid on them, by what follows `<name>/`.
    laid: BTreeMap<String, LoroValue>,
}

impl Stored {
    fn take(&mut self, name: &str, key: &str, value: impl FnOnce() -> Option<LoroValue>) {
        let Some(rest) = key.strip_prefix(name) else { return };
        match rest.strip_prefix('/') {
            Some(laid) => {
                self.laid.extend(value().map(|value| (laid.to_owned(), value)));
            }
            None if rest.is_empty() => self.whole = value(),
            None if rest == ".of" => {
                if let Some(LoroValue::String(of)) = value() {
                    self.of = Some(of.to_string());
                }
            }
            None => {}
        }
    }

    fn of(map: &LoroMap, name: &str) -> Stored {
        let mut stored = Stored::default();
        map.for_each(|key, value| stored.take(name, key, || Some(value.get_deep_value())));
        stored
    }

    fn among(fields: &LoroMapValue, name: &str) -> Stored {
        let mut stored = Stored::default();
        for (key, value) in fields.iter() {
            stored.take(name, key, || Some(value.clone()));
        }
        stored
    }

    /// The ground's name and the parts as they are. None where the value is
    /// a whole one: nothing was laid on it, or a Studio from before wrote it.
    fn parts(&self, name: &str) -> Option<(String, Parts)> {
        let (print_of, ground) = self.of.as_deref()?.split_once('/')?;
        if print(self.whole.as_ref()?) != print_of {
            return None;
        }
        let mut parts = split(name, self.laid.get(ground)?)?;
        let on_it = self
            .laid
            .iter()
            .filter_map(|(key, value)| Some((key.strip_prefix(ground)?.strip_prefix('/')?, value)));
        for (part, value) in on_it {
            if matches!(value, LoroValue::Null) {
                parts.remove(part);
            } else {
                parts.insert(part.to_owned(), value.clone());
            }
        }
        Some((ground.to_owned(), parts))
    }

    fn value(self, name: &str) -> Option<LoroValue> {
        match self.parts(name) {
            Some((_, parts)) => Some(join(name, &parts)),
            None => self.whole,
        }
    }
}

/// The value `name` of `map`, its parts laid.
pub(super) fn read(map: &LoroMap, name: &str) -> Option<LoroValue> {
    if map.get(&format!("{name}.of")).is_none() {
        return map.get(name).map(|value| value.get_deep_value());
    }
    Stored::of(map, name).value(name)
}

/// The value `name` of a record, its parts laid.
pub(super) fn value_in(fields: &LoroMapValue, name: &str) -> Option<LoroValue> {
    if fields.contains_key(&format!("{name}.of")) {
        Stored::among(fields, name).value(name)
    } else {
        fields.get(name).cloned()
    }
}

/// A record with each of its values whole and nothing of how they're kept,
/// where some are kept by parts.
pub(super) fn whole(record: &LoroValue) -> Option<LoroValue> {
    let LoroValue::Map(fields) = record else { return None };
    let kept = |name: &&&str| fields.contains_key(&format!("{name}.of"));
    let names: Vec<&str> = NAMES.iter().filter(kept).copied().collect();
    if names.is_empty() {
        return None;
    }
    let is_of_parts = |key: &str| {
        names
            .iter()
            .any(|name| key.strip_prefix(name).is_some_and(|rest| rest == ".of" || rest.starts_with('/')))
    };
    let mut whole: std::collections::HashMap<String, LoroValue> = fields
        .iter()
        .filter(|(key, _)| !is_of_parts(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for name in names {
        whole.extend(value_in(fields, name).map(|value| (name.to_owned(), value)));
    }
    Some(LoroValue::from(whole))
}

/// Whether the value `name`, changed, is written by its parts.
pub(super) fn is_by_parts(name: &str) -> bool {
    NAMES.contains(&name)
}

/// Write `target` as the value `name` of `map`, which has one: the parts
/// that changed, or all of it as one value where they're very many.
pub(super) fn write(map: &LoroMap, name: &str, target: &LoroValue) -> LoroResult<()> {
    let stored = Stored::of(map, name);
    let of = format!("{name}.of");
    let parts = stored.parts(name);
    let (ground, before) = match &parts {
        Some((ground, parts)) => (ground.clone(), Some(parts.clone())),
        None => {
            // The same for everyone who lays the first part on this value.
            let print = stored.whole.as_ref().map(print).unwrap_or_default();
            let is_free = |ground: &String| !stored.laid.keys().any(|key| key.starts_with(ground.as_str()));
            let ground = (0..).map(|n| format!("{print}-{n}")).find(is_free).unwrap_or_default();
            (ground, stored.whole.as_ref().and_then(|whole| split(name, whole)))
        }
    };
    let after = before.as_ref().and_then(|before| {
        let after = aim(name, before, target, &New::of(map))?;
        (join(name, &after) == *target).then_some(after)
    });
    let changed: Option<Vec<(&String, LoroValue)>> = before.as_ref().zip(after.as_ref()).map(|(before, after)| {
        let gone = before
            .keys()
            .filter(|key| !after.contains_key(*key))
            .map(|key| (key, LoroValue::Null));
        let new = after.iter().filter(|(key, value)| before.get(*key) != Some(value));
        gone.chain(new.map(|(key, value)| (key, value.clone()))).collect()
    });
    let Some(changed) = changed.filter(|changed| changed.len() <= MANY) else {
        map.insert(name, target.clone())?;
        if stored.of.is_some() {
            map.delete(&of)?;
        }
        // What was laid is over; the last ground stays for whoever is still
        // laying parts on it without having seen this.
        for key in stored.laid.keys().filter(|key| !key.starts_with(ground.as_str())) {
            map.delete(&format!("{name}/{key}"))?;
        }
        return Ok(());
    };
    if parts.is_none()
        && let Some(whole) = stored.whole
    {
        map.insert(&format!("{name}/{ground}"), whole)?;
    }
    for (part, value) in changed {
        map.insert(&format!("{name}/{ground}/{part}"), value)?;
    }
    // One after the other: of two people's at once, both are the same one's.
    map.insert(name, target.clone())?;
    map.insert(&of, format!("{}/{ground}", print(target)))
}

/// Whether the field `key` is what parts are laid on: `<name>/<ground>`.
pub(super) fn is_ground(key: &str) -> bool {
    key.split_once('/')
        .is_some_and(|(name, ground)| is_by_parts(name) && !ground.contains('/'))
}

/// Whether anybody's parts are laid on the ground `key` of `map`.
pub(super) fn is_laid_on(map: &LoroMap, key: &str) -> bool {
    let on_it = format!("{key}/");
    map.keys().any(|key| key.starts_with(&on_it))
}

/// Whether `ours` and `theirs`, two writes of the field `key` at once, say
/// nothing that its parts don't: `value` is what each wrote to a field of
/// the same record.
pub(super) fn is_said_by_parts(key: &str, ours: impl Fn(&str) -> Option<LoroValue>, theirs: impl Fn(&str) -> Option<LoroValue>) -> bool {
    if key.strip_suffix(".of").is_some_and(is_by_parts) {
        return true;
    }
    let ground = |value: Option<LoroValue>| match value {
        Some(LoroValue::String(of)) => of.split_once('/').map(|(_, ground)| ground.to_owned()),
        _ => None,
    };
    let of = format!("{key}.of");
    is_by_parts(key) && ground(ours(&of)).is_some_and(|ours| ground(theirs(&of)) == Some(ours))
}

/// Whether the field `key` of `map` is only the whole beside its parts, or
/// what they're laid on.
pub(super) fn is_whole_of_parts(map: &LoroMap, key: &str) -> bool {
    let is_kept_by_parts = || {
        let (of, on_it) = (format!("{key}.of"), format!("{key}/"));
        map.keys().any(|key| key.as_str() == of || key.starts_with(&on_it))
    };
    is_ground(key) || key.strip_suffix(".of").is_some_and(is_by_parts) || is_by_parts(key) && is_kept_by_parts()
}

// ── the parts of each kind of value ────────────────────────────────────

/// Names for new parts: nobody else's.
struct New {
    /// Whose they are.
    by: String,
    from: i32,
    count: std::cell::Cell<usize>,
}

impl New {
    fn of(map: &LoroMap) -> New {
        let doc = map.doc();
        let peer = doc.as_ref().map_or(0, LoroDoc::peer_id);
        New {
            by: format!("{peer:x}."),
            from: doc.map_or(0, |doc| doc.oplog_vv().get(&peer).copied().unwrap_or_default()),
            count: std::cell::Cell::default(),
        }
    }

    /// One `parts` has none of, after `before` it.
    fn name(&self, before: &str, parts: &Parts) -> String {
        loop {
            let n = self.count.replace(self.count.get() + 1);
            let name = format!("{before}{}{}.{n}", self.by, self.from);
            if !parts.contains_key(&name) {
                return name;
            }
        }
    }
}

fn object(value: &LoroValue) -> Option<&LoroMapValue> {
    match value {
        LoroValue::Map(fields) => Some(fields),
        _ => None,
    }
}

fn list(value: &LoroValue) -> Option<&loro::LoroListValue> {
    match value {
        LoroValue::List(values) => Some(values),
        _ => None,
    }
}

fn number_in(value: &LoroValue, name: &str) -> f64 {
    match object(value).and_then(|fields| fields.get(name)) {
        Some(LoroValue::Double(number)) => *number,
        Some(LoroValue::I64(whole)) => *whole as f64,
        _ => 0.0,
    }
}

fn with(value: &LoroValue, name: &str, field: LoroValue) -> LoroValue {
    let mut fields: std::collections::HashMap<String, LoroValue> = object(value)
        .into_iter()
        .flat_map(|fields| fields.iter())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    fields.insert(name.to_owned(), field);
    LoroValue::from(fields)
}

fn without(value: &LoroValue, name: &str) -> LoroValue {
    let fields = object(value).into_iter().flat_map(|fields| fields.iter());
    let rest = fields
        .filter(|(key, _)| *key != name)
        .map(|(key, value)| (key.clone(), value.clone()));
    LoroValue::from(rest.collect::<std::collections::HashMap<_, _>>())
}

/// Which field of a listed thing names it.
fn named_by(name: &str) -> &'static str {
    if name == "tracks" { "track" } else { "id" }
}

fn name_of(value: &LoroValue, name: &str) -> Option<String> {
    match object(value)?.get(named_by(name))? {
        LoroValue::I64(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Where a thing in a list is among the others: a fraction, so one put
/// between two moves neither.
const AT: &str = "at";

/// The field a point of `name` is placed by.
fn placed_by(name: &str) -> &'static str {
    if name == TEMPO { "at" } else { "position" }
}

/// The parts of `value`, or none where it isn't as it should be. The same
/// parts for everyone.
fn split(name: &str, value: &LoroValue) -> Option<Parts> {
    let mut parts = Parts::new();
    match name {
        "members" => parts.extend(object(value)?.iter().map(|(key, value)| (key.clone(), value.clone()))),
        "stretch_markers" => parts.extend(points(list(value)?)),
        TEMPO => {
            let fields = object(value)?;
            let others = fields.iter().filter(|(key, _)| *key != "points");
            parts.extend(others.map(|(key, value)| (format!("={key}"), value.clone())));
            if let Some(changes) = fields.get("points") {
                parts.extend(points(list(changes)?));
            }
        }
        _ => {
            for (n, one) in list(value)?.iter().enumerate() {
                let id = name_of(one, name)?;
                let areas: Vec<Area> = match object(one)?.get("areas") {
                    Some(areas) => read_record(areas)?,
                    None => Vec::new(),
                };
                let own = with(&without(one, "areas"), AT, LoroValue::Double(n as f64));
                if parts.insert(id.clone(), own).is_some() {
                    return None;
                }
                parts.extend(
                    areas
                        .into_iter()
                        .enumerate()
                        .map(|(n, area)| (format!("{id}/{n:05}"), Stroke::of(area).stored())),
                );
            }
        }
    }
    Some(parts)
}

fn points(values: &loro::LoroListValue) -> impl Iterator<Item = (String, LoroValue)> + '_ {
    values.iter().enumerate().map(|(n, value)| (format!("p{n:05}"), value.clone()))
}

/// The value `parts` make.
fn join(name: &str, parts: &Parts) -> LoroValue {
    let points = || {
        let mut points: Vec<_> = parts.iter().filter(|(key, _)| !key.starts_with('=')).collect();
        points.sort_by(|(_, a), (_, b)| number_in(a, placed_by(name)).total_cmp(&number_in(b, placed_by(name))));
        LoroValue::from(points.into_iter().map(|(_, value)| value.clone()).collect::<Vec<_>>())
    };
    let fields =
        |fields: &mut dyn Iterator<Item = (String, LoroValue)>| LoroValue::from(fields.collect::<std::collections::HashMap<_, _>>());
    match name {
        "members" => fields(&mut parts.iter().map(|(key, value)| (key.clone(), value.clone()))),
        "stretch_markers" => points(),
        TEMPO => {
            let others = parts
                .iter()
                .filter_map(|(key, value)| Some((key.strip_prefix('=')?.to_owned(), value.clone())));
            fields(&mut others.chain([("points".to_owned(), points())]))
        }
        _ => {
            let in_order = in_order(parts).into_iter().map(|(id, own)| {
                let own = without(own, AT);
                if name == "comps" {
                    with(&own, "areas", json(&laid(strokes(parts, id).iter().map(|(_, stroke)| stroke))))
                } else {
                    own
                }
            });
            LoroValue::from(in_order.collect::<Vec<_>>())
        }
    }
}

/// The things in a list, in its order.
fn in_order(parts: &Parts) -> Vec<(&str, &LoroValue)> {
    let mut own: Vec<(&str, &LoroValue)> = parts
        .iter()
        .filter(|(key, _)| !key.contains('/'))
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    own.sort_by(|(_, a), (_, b)| number_in(a, AT).total_cmp(&number_in(b, AT)));
    own
}

/// `before` changed to be `target`, in as few parts as it takes.
fn aim(name: &str, before: &Parts, target: &LoroValue, new: &New) -> Option<Parts> {
    match name {
        "members" => split(name, target),
        "stretch_markers" => aim_points(name, before, list(target)?, new),
        TEMPO => {
            let fields = object(target)?;
            let empty = loro::LoroListValue::default();
            let mut after = aim_points(name, before, fields.get("points").map_or(Some(&empty), list)?, new)?;
            let others = fields.iter().filter(|(key, _)| *key != "points");
            after.extend(others.map(|(key, value)| (format!("={key}"), value.clone())));
            Some(after)
        }
        _ => aim_list(name, before, list(target)?, new),
    }
}

/// The points of `target`, each as the part it was: the same one, else the
/// one at its place, else the one that differs only in its place (it was
/// moved), else the only one left over.
fn aim_points(name: &str, before: &Parts, target: &loro::LoroListValue, new: &New) -> Option<Parts> {
    let place = placed_by(name);
    let mut left: Vec<(&String, &LoroValue)> = before.iter().filter(|(key, _)| !key.starts_with('=')).collect();
    let mut found: Vec<Option<String>> = vec![None; target.len()];
    let alike: [&dyn Fn(&LoroValue, &LoroValue) -> bool; 3] =
        [&|a, b| a == b, &|a, b| number_in(a, place) == number_in(b, place), &|a, b| {
            without(a, place) == without(b, place)
        }];
    for alike in alike {
        // Many of both and none the same is a value of its own.
        let missing = found.iter().filter(|found| found.is_none()).count();
        if missing > MANY && left.len() > MANY {
            let same = |value: &LoroValue| left.iter().any(|(_, was)| *was == value);
            if target.iter().take(MANY * 4).filter(|value| !same(value)).count() > MANY {
                return None;
            }
        }
        for (value, found) in target.iter().zip(&mut found).filter(|(_, found)| found.is_none()) {
            if let Some(at) = left.iter().position(|(_, was)| alike(was, value)) {
                *found = Some(left.remove(at).0.clone());
            }
        }
    }
    if let ([(only, _)], 1) = (&left[..], found.iter().filter(|found| found.is_none()).count()) {
        let only = (*only).clone();
        found
            .iter_mut()
            .filter(|found| found.is_none())
            .for_each(|found| *found = Some(only.clone()));
    }
    let mut after = Parts::new();
    for (value, found) in target.iter().zip(found) {
        after.insert(found.unwrap_or_else(|| new.name("p", before)), value.clone());
    }
    (after.len() == target.len()).then_some(after)
}

fn aim_list(name: &str, before: &Parts, target: &loro::LoroListValue, new: &New) -> Option<Parts> {
    let ids: Vec<String> = target.iter().map(|one| name_of(one, name)).collect::<Option<_>>()?;
    let places = placed(&ids, before)?;
    let mut after = Parts::new();
    for ((one, id), at) in target.iter().zip(&ids).zip(places) {
        if name == "comps" {
            let areas: Vec<Area> = read_record(object(one)?.get("areas")?)?;
            after.extend(aim_comp(id, before, &areas, new)?);
        }
        after.insert(id.clone(), with(&without(one, "areas"), AT, LoroValue::Double(at)));
    }
    Some(after)
}

/// Where each of `ids` is, in that order: those there were stay where they
/// were but for one moved, the new ones between their neighbours.
fn placed(ids: &[String], before: &Parts) -> Option<Vec<f64>> {
    let was = |id: &String| before.get(id).map(|own| number_in(own, AT));
    let mut places: Vec<Option<f64>> = ids.iter().map(was).collect();
    let rises = |places: &[Option<f64>], leaving: Option<usize>| {
        let there = places
            .iter()
            .enumerate()
            .filter(|(n, _)| Some(*n) != leaving)
            .filter_map(|(_, place)| *place);
        there.is_sorted_by(|a, b| a < b)
    };
    if !rises(&places, None) {
        let moved = (0..places.len()).find(|n| rises(&places, Some(*n)))?;
        places[moved] = None;
    }
    for n in 0..places.len() {
        if places[n].is_none() {
            let before = n.checked_sub(1).and_then(|n| places[n]);
            let after = places[n + 1..].iter().flatten().next().copied();
            let at = match (before, after) {
                (Some(before), Some(after)) => f64::midpoint(before, after),
                (Some(before), None) => before + 1.0,
                (None, Some(after)) => after - 1.0,
                (None, None) => 0.0,
            };
            places[n] = Some(at);
        }
    }
    let places: Vec<f64> = places.into_iter().flatten().collect();
    places.is_sorted_by(|a, b| a < b).then_some(places)
}

// ── strokes ────────────────────────────────────────────────────────────

/// What one edit changed of a comp: from `start` to `end`, `lane` plays, or
/// nothing does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Stroke {
    /// Its turn: laid over those with a lower one.
    #[serde(default)]
    n: i64,
    start: f64,
    end: f64,
    #[serde(default)]
    lane: Option<LaneId>,
    #[serde(default)]
    fade_in: f64,
    #[serde(default)]
    fade_out: f64,
    /// It's more of the area before it, or after it, where that one plays
    /// the same lane.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    joins_before: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    joins_after: bool,
    /// How the area before it fades out, and the one after it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<f64>,
}

impl Stroke {
    fn of(area: Area) -> Stroke {
        Stroke {
            n: 0,
            start: area.start,
            end: area.end,
            lane: Some(area.lane),
            fade_in: area.fade_in,
            fade_out: area.fade_out,
            joins_before: false,
            joins_after: false,
            before: None,
            after: None,
        }
    }

    fn silence(start: f64, end: f64) -> Stroke {
        Stroke {
            lane: None,
            ..Stroke::of(Area::new(start, end, LaneId(0)))
        }
    }

    fn stored(&self) -> LoroValue {
        json(self)
    }

    fn lay(&self, areas: &mut Vec<Area>) {
        let mut laid = Vec::with_capacity(areas.len() + 2);
        for area in areas.drain(..) {
            if area.end <= self.start || area.start >= self.end {
                laid.push(area);
                continue;
            }
            if area.start < self.start {
                laid.push(Area {
                    end: self.start,
                    fade_out: 0.0,
                    ..area
                });
            }
            if area.end > self.end {
                laid.push(Area {
                    start: self.end,
                    fade_in: 0.0,
                    ..area
                });
            }
        }
        let mut at = laid.partition_point(|area| area.start < self.start);
        let mut next = at;
        if let Some(lane) = self.lane {
            let mut own = Area {
                fade_in: self.fade_in,
                fade_out: self.fade_out,
                ..Area::new(self.start, self.end, lane)
            };
            if self.joins_after && laid.get(at).is_some_and(|after| after.start == self.end && after.lane == lane) {
                let after = laid.remove(at);
                (own.end, own.fade_out) = (after.end, after.fade_out);
            }
            if self.joins_before && at > 0 && laid[at - 1].end == self.start && laid[at - 1].lane == lane {
                at -= 1;
                let before = laid.remove(at);
                (own.start, own.fade_in) = (before.start, before.fade_in);
            }
            laid.insert(at, own);
            next = at + 1;
        }
        if let (Some(fade), Some(before)) = (self.before, at.checked_sub(1).and_then(|n| laid.get_mut(n)))
            && before.end == self.start
        {
            before.fade_out = fade;
        }
        if let (Some(fade), Some(after)) = (self.after, laid.get_mut(next))
            && after.start == self.end
        {
            after.fade_in = fade;
        }
        *areas = laid;
    }
}

fn laid<'a>(strokes: impl IntoIterator<Item = &'a Stroke>) -> Vec<Area> {
    let mut areas = Vec::new();
    strokes.into_iter().for_each(|stroke| stroke.lay(&mut areas));
    areas
}

/// The strokes of the comp `id`, in the order they're laid.
fn strokes<'a>(parts: &'a Parts, id: &str) -> Vec<(&'a str, Stroke)> {
    let on_it = parts
        .iter()
        .filter(|(key, _)| key.split_once('/').is_some_and(|(comp, _)| comp == id));
    let mut strokes: Vec<(&str, Stroke)> = on_it.filter_map(|(key, value)| Some((key.as_str(), read_record(value)?))).collect();
    strokes.sort_by_key(|(_, stroke)| stroke.n);
    strokes
}

/// The strokes of the comp `id` for it to be `target`.
fn aim_comp(id: &str, before: &Parts, target: &[Area], new: &New) -> Option<Parts> {
    let own = format!("{id}/");
    let mut now = strokes(before, id);
    let kept = |strokes: &[(&str, Stroke)]| -> Parts { strokes.iter().map(|(key, stroke)| ((*key).to_owned(), stroke.stored())).collect() };
    let base = format!("{id}/base");
    if now.is_empty()
        && let [first, .., last] = target
    {
        // A comp begins as one lane throughout: two people's first swipes at
        // once are then both on it.
        now.push((&base, Stroke::of(Area::new(first.start, last.end, first.lane))));
    }
    let as_it_is = laid(now.iter().map(|(_, stroke)| stroke));
    if as_it_is == target {
        return Some(kept(&now));
    }
    if now.len() > STROKES {
        return None;
    }
    // One of them taken back.
    let leaving = |out: usize| {
        now.iter()
            .enumerate()
            .filter(move |(n, _)| *n != out)
            .map(|(_, (_, stroke))| stroke)
    };
    if let Some(out) = (0..now.len()).rev().find(|out| laid(leaving(*out)) == target) {
        now.remove(out);
        return Some(kept(&now));
    }
    // The last of them taken further: a seam dragged is one stroke.
    if let Some((key, last)) = now.last().cloned()
        && key.strip_prefix(&own).is_some_and(|key| key.starts_with(&new.by))
        && let Some([stroke]) = to_get_there(&laid(leaving(now.len() - 1)), target).as_deref()
    {
        now.pop();
        let stroke = Stroke {
            n: last.n,
            ..stroke.clone()
        };
        now.push((key, stroke));
        return Some(kept(&now));
    }
    let n = now.last().map_or(0, |(_, stroke)| stroke.n) + 1;
    let mut after = kept(&now);
    for stroke in to_get_there(&as_it_is, target)? {
        let name = new.name(&own, before);
        after.insert(name, Stroke { n, ..stroke }.stored());
    }
    Some(after)
}

/// The fewest and shortest strokes that make `now` be `target`.
fn to_get_there(now: &[Area], target: &[Area]) -> Option<Vec<Stroke>> {
    let changed = target.iter().enumerate().filter(|(_, area)| !now.contains(area));
    let mut strokes: Vec<Stroke> = changed
        .map(|(n, area)| {
            let before = n.checked_sub(1).map(|n| target[n]).filter(|before| before.end == area.start);
            let after = target.get(n + 1).filter(|after| after.start == area.end);
            Stroke {
                before: before.map(|before| before.fade_out),
                after: after.map(|after| after.fade_in),
                ..Stroke::of(*area)
            }
        })
        .collect();
    for area in now {
        let mut from = area.start;
        for there in target.iter().filter(|there| there.end > area.start && there.start < area.end) {
            if there.start > from {
                strokes.push(Stroke::silence(from, there.start));
            }
            from = from.max(there.end);
        }
        if from < area.end {
            strokes.push(Stroke::silence(from, area.end));
        }
    }
    let gets_there = |strokes: &[Stroke]| {
        let mut areas = now.to_vec();
        strokes.iter().for_each(|stroke| stroke.lay(&mut areas));
        areas == target
    };
    if strokes.len() > MANY || !gets_there(&strokes) {
        return None;
    }
    let mut n = 0;
    while n < strokes.len() {
        let one = strokes.remove(n);
        if !gets_there(&strokes) {
            strokes.insert(n, one);
            n += 1;
        }
    }
    // Only where it plays another lane than before.
    for n in 0..strokes.len() {
        let same = |stroke: &Stroke, at: f64, from_start: bool| {
            let there = |area: &&Area| {
                let is_at = if from_start {
                    area.start <= at && at < area.end
                } else {
                    area.start < at && at <= area.end
                };
                is_at && Some(area.lane) == stroke.lane
            };
            now.iter().find(there).copied()
        };
        let mut shorter = Vec::new();
        let long = strokes[n].clone();
        if let Some(area) = same(&long, long.start, true).filter(|area| area.end < long.end) {
            shorter.push(Stroke {
                start: area.end,
                joins_before: true,
                before: None,
                ..long.clone()
            });
        }
        if let Some(area) = same(&long, long.end, false).filter(|area| area.start > long.start) {
            let from = shorter
                .first()
                .filter(|shorter: &&Stroke| shorter.start < area.start)
                .unwrap_or(&long)
                .clone();
            let both = Stroke {
                end: area.start,
                joins_after: true,
                after: None,
                ..from
            };
            shorter.insert(0, both);
        }
        for shorter in shorter {
            strokes[n] = shorter;
            if gets_there(&strokes) {
                break;
            }
            strokes[n] = long.clone();
        }
    }
    Some(strokes)
}

#[cfg(test)]
#[path = "tests/parts.rs"]
mod tests;
