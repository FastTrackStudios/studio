//! Automation items: pieces of an envelope's curve kept in a pool, placed
//! on an envelope as items, so editing a pool's curve edits every item of
//! it (REAPER's automation items; old `AUTOMATION_ITEM`,
//! `AUTOMATION_ITEMS_EDIT`'s `item_*` edits, `engine-mix/src/automation_actions.rs`
//! at `6985ad98f`).
//!
//! An item plays its pool's curve instead of the envelope's own points
//! over its span; where none is, the envelope plays as before
//! ([`AutomationItems::value_at`]).
//!
//! Kept beside [`Automation`] rather than inside it, so the envelope's
//! action enum and fields stay as they are: [`AutomationItemAction`] and
//! [`AutomationItems::apply`] take the envelopes they check against.
//!
//! **An item plays** (automation 06): its pool's curve from `offset`, at
//! `rate` (2 plays it twice as fast), looped past the curve's end, then
//! levelled: along the parameter's range, `baseline + amplitude × position`
//! (0 and 1 leave it as it is; a negative amplitude turns it over). It
//! either replaces the envelope over its span (REAPER's default) or rides
//! on it ([`Combine::Add`]: its distance from the range's middle is added
//! to the envelope's). A muted item plays nothing: the envelope shows
//! through. Where two overlap, the later-starting one plays.
//! [`flatten`] turns an envelope and its items into the one point list the
//! engine plays and the lane draws.
//!
//! **Not an `item` kind** (the epic's recommendation): `item` stays plain
//! media; an automation item shares the item gestures through its own
//! bounds (`at`, `length`, `offset`, `rate`).

use alloc::vec::Vec;

use crate::{range, timebase, value_on};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Automation, AutomationError, Envelope, EnvelopeId, check_point};
use curve::{Point, Scaling, Shape};
use tempo_map::TempoMap;
use time::Seconds;

/// A pool: one curve, shared by every item of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PoolId(pub u64);

/// An automation item. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct AutomationItemId(pub u64);

/// A pool's curve: its points in seconds from the curve's start, and how
/// long the curve is (an item longer than it loops it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pool {
    pub id: PoolId,
    pub length: f64,
    #[serde(default)]
    pub points: Vec<Point>,
}

impl Pool {
    /// Its points as an item plays them: looping, the curve goes round,
    /// its first point again a loop later, so after its last point it
    /// moves on to its first's value with the last point's shape, as
    /// REAPER 7 plays a looping item; not looping, as they are.
    #[must_use]
    pub fn round(&self, loops: bool) -> Vec<Point> {
        let mut points = self.points.clone();
        // Only a curve that ends before its loop does goes round: one whose
        // last point is at its length already arrives there.
        if let (true, Some(first), Some(last)) = (loops && self.length > 0.0, self.points.first(), self.points.last())
            && first.at + self.length > last.at
        {
            points.push(Point {
                at: first.at + self.length,
                ..*first
            });
        }
        points
    }
}

/// An item of a pool on an envelope: from `at` for `length` seconds,
/// starting `offset` seconds into its pool's curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AutomationItem {
    pub id: AutomationItemId,
    pub envelope: EnvelopeId,
    pub pool: PoolId,
    pub at: f64,
    pub length: f64,
    #[serde(default)]
    pub offset: f64,
    /// Plays its curve again past the curve's end (REAPER's default), or
    /// holds its last value.
    #[serde(default = "yes")]
    pub loops: bool,
    /// How fast it plays its curve: 2 is twice as fast (REAPER's play rate).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub rate: f64,
    /// Where along the parameter's range its curve sits (0 to 1)…
    #[serde(default, skip_serializing_if = "is_zero")]
    pub baseline: f64,
    /// …and how much of the range it spans (−1 to 1; negative turns it over).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub amplitude: f64,
    /// Whether it replaces the envelope over its span or rides on it.
    #[serde(default, skip_serializing_if = "is_replace")]
    pub combine: Combine,
    /// Plays nothing: the envelope shows through.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub muted: bool,
    /// Seconds over which it's crossed into from the envelope at its start,
    /// and out of at its end (REAPER's automation item transition, 12 ms
    /// by default): a straight line from the envelope's value at its start
    /// to its own a transition in, and from its own a transition before its
    /// end to the envelope's there. 0: a jump at each edge.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub transition: f64,
}

/// How an automation item meets the envelope it's on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Its curve, instead of the envelope's (REAPER's default).
    #[default]
    Replace,
    /// Its distance from the range's middle, added to the envelope's
    /// (Bitwig's additive automation; REAPER's "doesn't attach" reversed).
    Add,
}

fn yes() -> bool {
    true
}

fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

fn is_replace(combine: &Combine) -> bool {
    *combine == Combine::Replace
}

/// The highest rate an item plays its curve at; the lowest is its inverse.
pub const MOST_RATE: f64 = 100.0;

impl AutomationItem {
    /// An item of `pool` on `envelope` from `at` for `length`, playing its
    /// curve as it is (from its start, at rate 1, looped, level 0 and 1,
    /// replacing the envelope).
    #[must_use]
    pub fn new(id: AutomationItemId, envelope: EnvelopeId, pool: PoolId, at: f64, length: f64) -> AutomationItem {
        AutomationItem {
            id,
            envelope,
            pool,
            at,
            length,
            offset: 0.0,
            loops: true,
            rate: 1.0,
            baseline: 0.0,
            amplitude: 1.0,
            combine: Combine::Replace,
            muted: false,
            transition: 0.0,
        }
    }

    /// Whether `at` is in it: from its start, up to its end.
    pub fn contains(&self, at: f64) -> bool {
        (self.at..self.at + self.length).contains(&at)
    }

    /// Where in its pool's curve it is at `at`: its offset, plus time in
    /// it at its rate, wrapped round the curve's `length` when it loops.
    #[must_use]
    pub fn into_pool(&self, at: f64, length: f64) -> f64 {
        let mut into = (at - self.at) * self.rate + self.offset;
        if self.loops && length > 0.0 {
            into %= length;
            if into < 0.0 {
                into += length;
            }
        }
        into
    }

    /// As [`into_pool`](Self::into_pool), but approaching `at` from before:
    /// on a loop's wrap, the curve's end rather than its start.
    #[must_use]
    pub fn into_pool_before(&self, at: f64, length: f64) -> f64 {
        let into = (at - self.at) * self.rate + self.offset;
        if self.loops && length > 0.0 && into > 0.0 {
            let wrapped = self.into_pool(at, length);
            if wrapped == 0.0 { length } else { wrapped }
        } else {
            self.into_pool(at, length)
        }
    }

    /// `value` (the pool curve's, in the parameter's units) levelled by
    /// baseline and amplitude along `range`; an unbounded range is left alone.
    #[must_use]
    pub fn levelled(&self, value: f64, (low, high): (f64, f64)) -> f64 {
        let span = high - low;
        if !span.is_finite() || span <= 0.0 || (self.baseline == 0.0 && self.amplitude == 1.0) {
            return value;
        }
        let position = (value - low) / span;
        low + span * (self.baseline + self.amplitude * position).clamp(0.0, 1.0)
    }
}

/// Every pool and item, each by id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AutomationItems {
    #[serde(default)]
    pools: Vec<Pool>,
    #[serde(default)]
    items: Vec<AutomationItem>,
}

impl AutomationItems {
    /// What a merged document or an importer holds: a repeated id keeps its
    /// first, an item of a pool that isn't there or a span that isn't one
    /// is dropped.
    pub fn from_parts(pools: impl IntoIterator<Item = Pool>, items: impl IntoIterator<Item = AutomationItem>) -> AutomationItems {
        let mut out = AutomationItems::default();
        for pool in pools {
            if out.pool(pool.id).is_none() && check_pool(&pool).is_ok() {
                out.pools.push(pool);
            }
        }
        for item in items {
            if out.item(item.id).is_none() && out.pool(item.pool).is_some() && check_span(item.at, item.length, item.offset).is_ok() {
                out.items.push(item);
            }
        }
        out.sort();
        out
    }

    fn sort(&mut self) {
        self.pools.sort_by_key(|pool| pool.id);
        self.items.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.id.cmp(&b.id)));
    }

    pub fn pools(&self) -> &[Pool] {
        &self.pools
    }

    /// Every item, by start.
    pub fn items(&self) -> &[AutomationItem] {
        &self.items
    }

    pub fn pool(&self, id: PoolId) -> Option<&Pool> {
        self.pools.iter().find(|pool| pool.id == id)
    }

    pub fn item(&self, id: AutomationItemId) -> Option<&AutomationItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The items on `envelope`, by start.
    pub fn on(&self, envelope: EnvelopeId) -> impl Iterator<Item = &AutomationItem> {
        self.items.iter().filter(move |item| item.envelope == envelope)
    }

    pub fn is_empty(&self) -> bool {
        self.pools.is_empty() && self.items.is_empty()
    }

    /// Without the items on envelopes that are gone (an envelope removed
    /// takes its items; their pools stay, as REAPER keeps them).
    pub fn retain_envelopes(&self, keep: impl Fn(EnvelopeId) -> bool) -> AutomationItems {
        let mut next = self.clone();
        next.items.retain(|item| keep(item.envelope));
        next
    }

    /// The items on the envelopes `on` takes, counted in seconds, on the
    /// beats they were on once the tempo went from `was` to `now`: as long in
    /// beats, playing all of their curve in it. Their envelopes' points move
    /// with them ([`Automation::retimed`]).
    #[must_use]
    pub fn retimed(&self, was: &TempoMap, now: &TempoMap, on: impl Fn(EnvelopeId) -> bool) -> AutomationItems {
        let to = |at: f64| now.seconds_at(was.beats_at(Seconds(at))).0;
        let mut next = self.clone();
        for item in next.items.iter_mut().filter(|item| on(item.envelope)) {
            let (at, end) = (to(item.at), to(item.at + item.length));
            if end > at {
                let faster = item.length / (end - at);
                item.rate = (item.rate * faster).clamp(1.0 / MOST_RATE, MOST_RATE);
                item.length = end - at;
            }
            item.at = at;
        }
        next
    }

    /// What `envelope` plays at `at`: the latest-starting unmuted item
    /// over it plays its pool's curve (at its rate, looped, levelled),
    /// replacing the envelope's or added to it; with none, the envelope's
    /// own points. The definition [`flatten`] is tested against.
    pub fn value_at(&self, envelope: &Envelope, at: f64) -> Option<f64> {
        let over = self.on(envelope.id).filter(|item| !item.muted && item.contains(at)).last();
        let Some(item) = over else {
            return envelope.value_at(at);
        };
        let pool = self.pool(item.pool)?;
        let range = range(&envelope.target);
        let curve = pool.round(item.loops);
        let own = |at: f64| value_on(&curve, envelope.scaling, item.into_pool(at, pool.length)).map(|value| item.levelled(value, range));
        let value = own(at)?;
        let crossed = |from: f64, to: f64, along: f64| {
            let (from, to) = (envelope.scaling.to_curve(from), envelope.scaling.to_curve(to));
            envelope.scaling.gain(from + (to - from) * along)
        };
        match item.combine {
            Combine::Replace => {
                // Crossed into and out of over its transition.
                let (start, end) = (item.at, item.at + item.length);
                let t = item.transition.min(item.length / 2.0).max(0.0);
                if t > 0.0 && at < start + t {
                    let (from, to) = (envelope.value_at(start)?, own(start + t)?);
                    return Some(crossed(from, to, (at - start) / t));
                }
                if t > 0.0 && at > end - t {
                    let to = envelope.value_at(end).unwrap_or(value);
                    let from =
                        value_on(&curve, envelope.scaling, item.into_pool_before(end - t, pool.length)).map(|v| item.levelled(v, range))?;
                    return Some(crossed(from, to, (at - (end - t)) / t));
                }
                Some(value)
            }
            Combine::Add => {
                let under = envelope.value_at(at).unwrap_or_else(|| crate::neutral(&envelope.target));
                Some(added(under, value, range))
            }
        }
    }

    fn pool_mut(&mut self, id: PoolId) -> Result<&mut Pool, AutomationItemError> {
        self.pools
            .iter_mut()
            .find(|pool| pool.id == id)
            .ok_or(AutomationItemError::NoSuchPool { id })
    }

    fn item_mut(&mut self, id: AutomationItemId) -> Result<&mut AutomationItem, AutomationItemError> {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or(AutomationItemError::NoSuchItem { id })
    }

    /// The items after `action` on `automation`'s envelopes, or why it's
    /// refused. A pool's points must fit the range of every envelope it
    /// plays on.
    pub fn apply(&self, automation: &Automation, action: &AutomationItemAction) -> Result<AutomationItems, AutomationItemError> {
        let mut next = self.clone();
        match action {
            AutomationItemAction::AddPool { pool } => {
                if self.pool(pool.id).is_some() {
                    return Err(AutomationItemError::PoolExists { id: pool.id });
                }
                check_pool(pool)?;
                next.pools.push(pool.clone());
            }
            AutomationItemAction::SetPoolPoints { pool, points } => {
                let changed = next.pool_mut(*pool)?;
                changed.points.clone_from(points);
                let changed = changed.clone();
                check_pool(&changed)?;
                for item in self.items.iter().filter(|item| item.pool == *pool) {
                    check_fits(automation, item.envelope, &changed)?;
                }
            }
            AutomationItemAction::SetPoolLength { pool, length } => {
                let changed = next.pool_mut(*pool)?;
                changed.length = *length;
                check_pool(changed)?;
            }
            AutomationItemAction::RemovePool { pool } => {
                next.pool_mut(*pool)?;
                if self.items.iter().any(|item| item.pool == *pool) {
                    return Err(AutomationItemError::PoolInUse { id: *pool });
                }
                next.pools.retain(|other| other.id != *pool);
            }
            AutomationItemAction::AddAutomationItem { item } => {
                if self.item(item.id).is_some() {
                    return Err(AutomationItemError::ItemExists { id: item.id });
                }
                let pool = self.pool(item.pool).ok_or(AutomationItemError::NoSuchPool { id: item.pool })?;
                check_span(item.at, item.length, item.offset)?;
                check_fits(automation, item.envelope, pool)?;
                next.items.push(*item);
            }
            AutomationItemAction::MoveAutomationItem { id, at } => {
                let item = next.item_mut(*id)?;
                check_span(*at, item.length, item.offset)?;
                item.at = *at;
            }
            AutomationItemAction::SetAutomationItemBounds { id, at, length, offset } => {
                check_span(*at, *length, *offset)?;
                let item = next.item_mut(*id)?;
                (item.at, item.length, item.offset) = (*at, *length, *offset);
            }
            AutomationItemAction::SetAutomationItemLoops { id, loops } => next.item_mut(*id)?.loops = *loops,
            AutomationItemAction::RemoveAutomationItem { id } => {
                next.item_mut(*id)?;
                next.items.retain(|item| item.id != *id);
            }
            AutomationItemAction::GeneratePool { pool, generator, length } => {
                let points = crate::generate::generate(generator, *length).map_err(AutomationItemError::Generator)?;
                let made = Pool {
                    id: *pool,
                    length: *length,
                    points,
                };
                check_pool(&made)?;
                match next.pool_mut(*pool) {
                    Ok(existing) => {
                        *existing = made.clone();
                        for item in self.items.iter().filter(|item| item.pool == *pool) {
                            check_fits(automation, item.envelope, &made)?;
                        }
                    }
                    Err(_) => next.pools.push(made),
                }
            }
            AutomationItemAction::SetAutomationItemRate { id, rate } => {
                if !(rate.is_finite() && (1.0 / MOST_RATE..=MOST_RATE).contains(rate)) {
                    return Err(AutomationItemError::RateOutOfRange { rate: *rate });
                }
                next.item_mut(*id)?.rate = *rate;
            }
            AutomationItemAction::SetAutomationItemLevel { id, baseline, amplitude } => {
                if !(0.0..=1.0).contains(baseline) || !(-1.0..=1.0).contains(amplitude) {
                    return Err(AutomationItemError::LevelOutOfRange {
                        baseline: *baseline,
                        amplitude: *amplitude,
                    });
                }
                let item = next.item_mut(*id)?;
                (item.baseline, item.amplitude) = (*baseline, *amplitude);
            }
            AutomationItemAction::SetAutomationItemCombine { id, combine } => next.item_mut(*id)?.combine = *combine,
            AutomationItemAction::SetAutomationItemMuted { id, muted } => next.item_mut(*id)?.muted = *muted,
            AutomationItemAction::SplitAutomationItem { id, at, new_id } => {
                if self.item(*new_id).is_some() {
                    return Err(AutomationItemError::ItemExists { id: *new_id });
                }
                let item = next.item_mut(*id)?;
                if !(*at > item.at && *at < item.at + item.length) {
                    return Err(AutomationItemError::NotInside { at: *at });
                }
                // The second part goes on where the first stops in the curve.
                let second = AutomationItem {
                    id: *new_id,
                    at: *at,
                    length: item.at + item.length - at,
                    offset: item.offset + (at - item.at) * item.rate,
                    ..*item
                };
                item.length = at - item.at;
                next.items.push(second);
            }
            AutomationItemAction::DuplicateAutomationItem { id, at, new_id, new_pool } => {
                if self.item(*new_id).is_some() {
                    return Err(AutomationItemError::ItemExists { id: *new_id });
                }
                let item = *self.item(*id).ok_or(AutomationItemError::NoSuchItem { id: *id })?;
                check_span(*at, item.length, item.offset)?;
                let pool = match new_pool {
                    // Pooled: the same curve, edited together.
                    None => item.pool,
                    // Its own copy of the curve.
                    Some(copy) => {
                        if self.pool(*copy).is_some() {
                            return Err(AutomationItemError::PoolExists { id: *copy });
                        }
                        let source = self.pool(item.pool).ok_or(AutomationItemError::NoSuchPool { id: item.pool })?;
                        next.pools.push(Pool {
                            id: *copy,
                            ..source.clone()
                        });
                        *copy
                    }
                };
                next.items.push(AutomationItem {
                    id: *new_id,
                    at: *at,
                    pool,
                    ..item
                });
            }
            AutomationItemAction::Unpool { id, new_pool } => {
                if self.pool(*new_pool).is_some() {
                    return Err(AutomationItemError::PoolExists { id: *new_pool });
                }
                let item = next.item_mut(*id)?;
                let source = self
                    .pool(item.pool)
                    .ok_or(AutomationItemError::NoSuchPool { id: item.pool })?
                    .clone();
                item.pool = *new_pool;
                next.pools.push(Pool { id: *new_pool, ..source });
            }
            AutomationItemAction::MoveAutomationItemToEnvelope { id, envelope } => {
                let item = *self.item(*id).ok_or(AutomationItemError::NoSuchItem { id: *id })?;
                let pool = self.pool(item.pool).ok_or(AutomationItemError::NoSuchPool { id: item.pool })?;
                check_fits(automation, *envelope, pool)?;
                next.item_mut(*id)?.envelope = *envelope;
            }
        }
        next.sort();
        Ok(next)
    }
}

/// `item` (a value) ridden on `under`: its distance from the range's
/// middle added, held in the range.
fn added(under: f64, item: f64, (low, high): (f64, f64)) -> f64 {
    let span = high - low;
    if !span.is_finite() || span <= 0.0 {
        return under + item;
    }
    (under + item - (low + span / 2.0)).clamp(low, high)
}

/// How finely an item added to its envelope is followed where the two
/// curves' points don't fall together: a point every 5 ms.
pub const ADDED_GRAIN: f64 = 0.005;

/// The most points [`flatten`] lays down for one envelope: a loop longer
/// than this many points is cut where it reaches it (an hour of a 16-point
/// curve a second is 57,600).
pub const MOST_POINTS: usize = 1_000_000;

/// `envelope`'s curve with its items played into it, as one point list in
/// time order (its own count): what the engine plays and the lane draws.
/// Where no item plays, the envelope's own points; over a replacing item,
/// its pool's points laid down loop by loop (at its rate, levelled), with
/// a jump at each edge; over an adding item, both curves at every point of
/// either and every [`ADDED_GRAIN`] between. Exactly [`AutomationItems::value_at`]
/// at every time for linear and stepped curves of replacing items; an
/// adding item's sum is followed at its grain.
#[must_use]
pub fn flatten(envelope: &Envelope, items: &AutomationItems) -> Vec<Point> {
    let playing: Vec<&AutomationItem> = items.on(envelope.id).filter(|item| !item.muted).collect();
    if playing.is_empty() {
        return envelope.points.clone();
    }
    let range = range(&envelope.target);
    // Each item plays from its start to its end or the next item's start,
    // whichever is first (a later start wins an overlap).
    let mut spans: Vec<(f64, f64, &AutomationItem)> = Vec::new();
    for (n, item) in playing.iter().enumerate() {
        let end = playing[n + 1..].iter().map(|later| later.at).fold(item.at + item.length, f64::min);
        if end > item.at {
            spans.push((item.at, end, item));
        }
    }
    let mut out: Vec<Point> = Vec::new();
    let mut from = f64::NEG_INFINITY;
    for &(start, end, item) in &spans {
        // The envelope's own up to the item, ending on its value there.
        out.extend(envelope.points.iter().filter(|point| point.at > from && point.at < start).copied());
        if let Some(value) = envelope.value_at(start).filter(|_| from < start) {
            out.push(Point::new(start, value));
        }
        let Some(pool) = items.pool(item.pool) else { continue };
        match item.combine {
            Combine::Replace => replaced(&mut out, item, pool, (start, end), range, envelope.scaling),
            Combine::Add => sum(&mut out, envelope, item, pool, start, end, range),
        }
        // Back to the envelope at the item's end.
        if let Some(value) = envelope.value_at(end) {
            out.push(Point::new(end, value));
        }
        from = end;
        if out.len() >= MOST_POINTS {
            out.truncate(MOST_POINTS);
            return out;
        }
    }
    out.extend(envelope.points.iter().filter(|point| point.at > from).copied());
    out
}

/// A replacing item's points from `start` to `end`: its pool laid down loop
/// by loop at its rate, levelled, starting and ending on its value there.
fn replaced(out: &mut Vec<Point>, item: &AutomationItem, pool: &Pool, (start, end): (f64, f64), range: (f64, f64), scaling: Scaling) {
    // A looping item's curve goes round: after its last point it moves on
    // to its first point's value a loop later, with the last point's shape,
    // as REAPER 7 plays it (a pool ending at 0.8 with a bezier rises to its
    // first point's +6 dB by the loop's end, not held at 0.8).
    let round = pool.round(item.loops);
    let value = |at: f64| value_on(&round, scaling, item.into_pool(at, pool.length)).map(|value| item.levelled(value, range));
    let before = |at: f64| value_on(&round, scaling, item.into_pool_before(at, pool.length)).map(|value| item.levelled(value, range));
    let Some(first) = value(start) else { return };
    let shape_at = |at: f64| {
        let into = item.into_pool(at, pool.length);
        pool.points
            .iter()
            .rev()
            .find(|point| point.at <= into)
            .map_or((curve::Shape::Linear, 0.0), |point| (point.shape, point.tension))
    };
    // Its transition: in from the envelope's value at the start (already
    // laid down) to its own `t` later; out from its own `t` before the end.
    let t = item.transition.min((end - start) / 2.0).max(0.0);
    let (lo, hi) = (start + t, end - t);
    if t > 0.0 {
        if let Some(at_lo) = value(lo) {
            let (shape, tension) = shape_at(lo);
            out.push(Point {
                shape,
                tension,
                ..Point::new(lo, at_lo)
            });
        }
    } else {
        let (shape, tension) = shape_at(start);
        out.push(Point {
            shape,
            tension,
            ..Point::new(start, first)
        });
    }
    if item.rate <= 0.0 || pool.length <= 0.0 {
        return;
    }
    // The pool's points, each repetition shifted to where it plays.
    let loop_seconds = pool.length / item.rate;
    let mut base = start - (item.into_pool(start, pool.length) / item.rate);
    // Counted too: a curve next to nothing long lays down no point where
    // the item's transition plays, and may not even move `base`.
    for _ in 0..=MOST_POINTS / pool.points.len().max(1) {
        if base >= end || out.len() >= MOST_POINTS {
            break;
        }
        for point in &pool.points {
            let at = base + point.at / item.rate;
            if at > lo && at < hi {
                out.push(Point {
                    at,
                    value: item.levelled(point.value, range),
                    ..*point
                });
            }
        }
        // The loop's wrap: the curve's end (which a looping curve's round
        // trip makes its start's value), then its start again.
        let wrap = base + loop_seconds;
        if item.loops
            && wrap > lo
            && wrap < hi
            && let Some(again) = value(wrap)
        {
            if let Some(ending) = before(wrap).filter(|ending| *ending != again) {
                out.push(Point::new(wrap, ending));
            }
            let (shape, tension) = shape_at(wrap);
            out.push(Point {
                shape,
                tension,
                ..Point::new(wrap, again)
            });
        }
        if !item.loops {
            break;
        }
        base = wrap;
    }
    // Up to the end (or the transition out): the curve as it arrives there.
    if let Some(last) = before(hi) {
        out.push(Point::new(hi, last));
    }
}

/// An adding item's sum with the envelope from `start` to `end`: at every
/// point of either curve and every [`ADDED_GRAIN`], linear between.
fn sum(out: &mut Vec<Point>, envelope: &Envelope, item: &AutomationItem, pool: &Pool, start: f64, end: f64, range: (f64, f64)) {
    let mut times: Vec<f64> = envelope
        .points
        .iter()
        .map(|point| point.at)
        .filter(|at| *at > start && *at < end)
        .collect();
    let mut at = start;
    while at < end && times.len() < MOST_POINTS {
        times.push(at);
        at += ADDED_GRAIN;
    }
    let loop_seconds = if item.rate > 0.0 { pool.length / item.rate } else { 0.0 };
    if loop_seconds > 0.0 {
        let mut base = start - (item.into_pool(start, pool.length) / item.rate);
        for _ in 0..=MOST_POINTS / pool.points.len().max(1) {
            if base >= end || times.len() >= MOST_POINTS {
                break;
            }
            times.extend(
                pool.points
                    .iter()
                    .map(|point| base + point.at / item.rate)
                    .filter(|at| *at > start && *at < end),
            );
            if !item.loops {
                break;
            }
            base += loop_seconds;
        }
    }
    times.sort_by(f64::total_cmp);
    times.dedup();
    for at in times {
        let under = envelope.value_at(at).unwrap_or_else(|| crate::neutral(&envelope.target));
        if let Some(value) = value_on(&pool.points, envelope.scaling, item.into_pool(at, pool.length)) {
            out.push(Point::new(at, added(under, item.levelled(value, range), range)));
        }
    }
}

/// [`flatten`] in seconds (what the engine plays): the envelope's own count
/// converted through `tempo`.
#[must_use]
pub fn flatten_in_seconds(envelope: &Envelope, items: &AutomationItems, tempo: &tempo_map::TempoMap) -> Vec<Point> {
    timebase::convert(&flatten(envelope, items), envelope.time, crate::EnvelopeTime::Seconds, tempo)
}

fn check_pool(pool: &Pool) -> Result<(), AutomationItemError> {
    if !(pool.length.is_finite() && pool.length > 0.0) {
        return Err(AutomationItemError::NoLength { length: pool.length });
    }
    if pool.points.iter().any(|point| !point.at.is_finite() || !point.value.is_finite()) {
        return Err(AutomationItemError::Point(AutomationError::NotATime { at: f64::NAN }));
    }
    if pool.points.windows(2).any(|pair| pair[1].at < pair[0].at) {
        return Err(AutomationItemError::Point(AutomationError::OutOfOrder));
    }
    Ok(())
}

fn check_span(at: f64, length: f64, offset: f64) -> Result<(), AutomationItemError> {
    if !at.is_finite() || !offset.is_finite() || offset < 0.0 {
        return Err(AutomationItemError::Point(AutomationError::NotATime {
            at: if at.is_finite() { offset } else { at },
        }));
    }
    if !(length.is_finite() && length > 0.0) {
        return Err(AutomationItemError::NoLength { length });
    }
    Ok(())
}

fn check_fits(automation: &Automation, envelope: EnvelopeId, pool: &Pool) -> Result<(), AutomationItemError> {
    let envelope = automation
        .get(envelope)
        .ok_or(AutomationItemError::Point(AutomationError::NoSuchEnvelope { id: envelope }))?;
    for point in &pool.points {
        check_point(&envelope.target, point).map_err(AutomationItemError::Point)?;
    }
    Ok(())
}

/// What `envelope` plays from `from` to `to` seconds, as a pool's curve
/// from 0: its points between, and its values at both ends. What a fresh
/// automation item starts as (old `AUTOMATION_ITEM`: "its curve what the
/// envelope plays there now"). Empty when the envelope has no points.
pub fn curve_between(envelope: &Envelope, from: f64, to: f64) -> Vec<Point> {
    let mut points = Vec::new();
    let (Some(start), Some(end)) = (envelope.value_at(from), envelope.value_at(to)) else {
        return points;
    };
    // Begun inside a step, it steps on; a bent segment goes on straight.
    let stepping = envelope.points.iter().rev().find(|point| point.at <= from);
    let shape = match stepping {
        Some(point) if point.shape == Shape::Square => Shape::Square,
        _ => Shape::Linear,
    };
    points.push(Point {
        shape,
        ..Point::new(0.0, start)
    });
    for point in envelope.points.iter().filter(|point| point.at > from && point.at < to) {
        points.push(Point {
            at: point.at - from,
            ..*point
        });
    }
    points.push(Point::new(to - from, end));
    points
}

/// Everything anyone can do to automation items and their pools. As JSON
/// `{"action": "move_automation_item", "id": 4, "at": 12.0}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AutomationItemAction {
    /// A pool, with its curve. Its id mustn't be taken.
    AddPool { pool: Pool },
    /// A pool's curve: every item of it plays the new one (old
    /// `item_curve`).
    SetPoolPoints { pool: PoolId, points: Vec<Point> },
    /// How long a pool's curve is before it loops.
    SetPoolLength { pool: PoolId, length: f64 },
    /// Remove a pool no item plays.
    RemovePool { pool: PoolId },
    /// An item of a pool on an envelope (old `item_add`, and
    /// `AUTOMATION_ITEM`, a fresh pool or another instance of one).
    AddAutomationItem { item: AutomationItem },
    /// An item to start at `at` (old `item_move`).
    MoveAutomationItem { id: AutomationItemId, at: f64 },
    /// Where an item starts, how long it is and how far into its pool's
    /// curve it starts (old `item_bounds`).
    SetAutomationItemBounds {
        id: AutomationItemId,
        at: f64,
        length: f64,
        offset: f64,
    },
    /// Whether an item loops its curve.
    SetAutomationItemLoops { id: AutomationItemId, loops: bool },
    /// Remove an item; its pool stays (old `item_delete`,
    /// `AUTOMATION_ITEM`'s `delete`).
    RemoveAutomationItem { id: AutomationItemId },
    /// A pool's curve made from a shape (an LFO, a ramp, random steps):
    /// the pool is made, or its curve replaced (every item of it follows).
    GeneratePool {
        pool: PoolId,
        generator: crate::generate::Generator,
        length: f64,
    },
    /// How fast an item plays its curve (a stretch).
    SetAutomationItemRate { id: AutomationItemId, rate: f64 },
    /// Where along the range an item's curve sits and how much it spans.
    SetAutomationItemLevel {
        id: AutomationItemId,
        baseline: f64,
        amplitude: f64,
    },
    /// Whether an item replaces its envelope or rides on it.
    SetAutomationItemCombine { id: AutomationItemId, combine: Combine },
    /// Mute an item (the envelope shows through), or unmute it.
    SetAutomationItemMuted { id: AutomationItemId, muted: bool },
    /// Cut an item in two at `at`: the second part, `new_id`, goes on
    /// where the first stops in the curve.
    SplitAutomationItem {
        id: AutomationItemId,
        at: f64,
        new_id: AutomationItemId,
    },
    /// Another of an item at `at`: of the same pool (edited together), or,
    /// with `new_pool`, of its own copy of the curve.
    DuplicateAutomationItem {
        id: AutomationItemId,
        at: f64,
        new_id: AutomationItemId,
        #[serde(default)]
        new_pool: Option<PoolId>,
    },
    /// Give an item its own copy of its pool's curve, as `new_pool`.
    Unpool { id: AutomationItemId, new_pool: PoolId },
    /// Move an item onto another envelope (its curve must fit that range).
    MoveAutomationItemToEnvelope { id: AutomationItemId, envelope: EnvelopeId },
}

/// Why an automation item action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AutomationItemError {
    #[error("there's no pool {}", id.0)]
    NoSuchPool { id: PoolId },
    #[error("pool {} already exists", id.0)]
    PoolExists { id: PoolId },
    #[error("pool {} still has items", id.0)]
    PoolInUse { id: PoolId },
    #[error("there's no automation item {}", id.0)]
    NoSuchItem { id: AutomationItemId },
    #[error("automation item {} already exists", id.0)]
    ItemExists { id: AutomationItemId },
    #[error("{length} s isn't a length")]
    NoLength { length: f64 },
    #[error("a rate of {rate} is outside 1/100 to 100")]
    RateOutOfRange { rate: f64 },
    #[error("a baseline of {baseline} (0 to 1) or an amplitude of {amplitude} (-1 to 1) is out of range")]
    LevelOutOfRange { baseline: f64, amplitude: f64 },
    #[error("{at} s isn't inside the item")]
    NotInside { at: f64 },
    /// A point's or a generator's own refusal, written as it is (a tag
    /// around it would be a second `error` beside its own).
    #[error("{0}")]
    #[serde(untagged)]
    Point(AutomationError),
    #[error("{0}")]
    #[serde(untagged)]
    Generator(crate::generate::GeneratorError),
}

/// The JSON Schema of [`AutomationItemAction`].
pub fn item_action_schema() -> schemars::Schema {
    schemars::schema_for!(AutomationItemAction)
}
