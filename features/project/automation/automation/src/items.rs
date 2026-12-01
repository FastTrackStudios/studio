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

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Automation, AutomationError, Envelope, EnvelopeId, check_point};
use curve::{Point, value_at};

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
}

fn yes() -> bool {
    true
}

impl AutomationItem {
    /// Whether `at` is in it: from its start, up to its end.
    pub fn contains(&self, at: f64) -> bool {
        (self.at..self.at + self.length).contains(&at)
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

    /// What `envelope` plays at `at`: the latest-starting item over it
    /// plays its pool's curve; with none, the envelope's own points.
    pub fn value_at(&self, envelope: &Envelope, at: f64) -> Option<f64> {
        let over = self.on(envelope.id).filter(|item| item.contains(at)).last();
        let Some(item) = over else {
            return envelope.value_at(at);
        };
        let pool = self.pool(item.pool)?;
        let mut into = at - item.at + item.offset;
        if item.loops && pool.length > 0.0 {
            into %= pool.length;
            if into < 0.0 {
                into += pool.length;
            }
        }
        value_at(&pool.points, into)
    }

    fn pool_mut(&mut self, id: PoolId) -> Result<&mut Pool, AutomationItemError> {
        self.pools.iter_mut().find(|pool| pool.id == id).ok_or(AutomationItemError::NoSuchPool { id })
    }

    fn item_mut(&mut self, id: AutomationItemId) -> Result<&mut AutomationItem, AutomationItemError> {
        self.items.iter_mut().find(|item| item.id == id).ok_or(AutomationItemError::NoSuchItem { id })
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
        }
        next.sort();
        Ok(next)
    }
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
        return Err(AutomationItemError::Point(AutomationError::NotATime { at: if at.is_finite() { offset } else { at } }));
    }
    if !(length.is_finite() && length > 0.0) {
        return Err(AutomationItemError::NoLength { length });
    }
    Ok(())
}

fn check_fits(automation: &Automation, envelope: EnvelopeId, pool: &Pool) -> Result<(), AutomationItemError> {
    let envelope = automation.get(envelope).ok_or(AutomationItemError::Point(AutomationError::NoSuchEnvelope { id: envelope }))?;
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
    points.push(Point::new(0.0, start));
    for point in envelope.points.iter().filter(|point| point.at > from && point.at < to) {
        points.push(Point { at: point.at - from, ..*point });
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
    SetAutomationItemBounds { id: AutomationItemId, at: f64, length: f64, offset: f64 },
    /// Whether an item loops its curve.
    SetAutomationItemLoops { id: AutomationItemId, loops: bool },
    /// Remove an item; its pool stays (old `item_delete`,
    /// `AUTOMATION_ITEM`'s `delete`).
    RemoveAutomationItem { id: AutomationItemId },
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
    #[error("{0}")]
    Point(AutomationError),
}

/// The JSON Schema of [`AutomationItemAction`].
pub fn item_action_schema() -> schemars::Schema {
    schemars::schema_for!(AutomationItemAction)
}
