//! Storing edited values into a cue and what that does to the cues after
//! it: the old `CueList::store` rule (`light-show/src/cue.rs`), moved here
//! so the contract's `Record` and the library's `store` are one rule.
//! `light-show` calls [`restatements`] from its own `store`.

use alloc::{collections::BTreeMap, vec::Vec};

use fixture::{Attribute, ChanId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::CueValue;

/// How a stored change reaches the cues after it (grandMA's store modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
// r[impl cues.shield]
pub enum StoreMode {
    /// The change tracks forward until a later cue sets the value.
    Track,
    /// The change is this cue's only: the cue after it gets the old value
    /// back.
    CueOnly,
    /// Track, but stop at the first later cue that brings the fixture up
    /// from zero.
    ShieldFromZero,
    /// Track, but stop at the first later cue where the fixture is on.
    ShieldAboveZero,
}

/// What [`restatements`] needs of one cue: whether it blocks, whether it is
/// cue-only, and its direct values.
#[derive(Debug, Clone, Copy)]
pub struct Direct<'a> {
    pub block: bool,
    pub cue_only: bool,
    pub values: &'a [CueValue],
}

type Key = (ChanId, Attribute);

/// The direct values a run of cues carries to its end, by the list's own
/// rules: a block starts over, a cue-only cue is skipped.
fn state_through<'a>(cues: impl IntoIterator<Item = Direct<'a>>) -> BTreeMap<Key, f32> {
    let mut state = BTreeMap::new();
    for cue in cues {
        if !cue.cue_only {
            apply(&mut state, cue);
        }
    }
    state
}

fn apply(state: &mut BTreeMap<Key, f32>, cue: Direct<'_>) {
    if cue.block {
        state.clear();
    }
    for v in cue.values {
        state.insert((v.chan, v.attr.clone()), v.value);
    }
}

/// After the cue at `index` was stored over a cue holding `old` (`cues`
/// already holds the stored one), the values to write into later cues so
/// the change stops where `mode` says: `(cue index, value)`, in cue order.
/// [`StoreMode::Track`] restates nothing; a value a later cue sets itself
/// is never restated there.
#[must_use]
pub fn restatements(cues: &[Direct<'_>], index: usize, old: &[CueValue], mode: StoreMode) -> Vec<(usize, CueValue)> {
    if mode == StoreMode::Track {
        return Vec::new();
    }
    let Some(edited) = cues.get(index) else { return Vec::new() };
    let mut carried = state_through(cues.get(..index).unwrap_or(&[]).iter().copied());
    for v in old {
        carried.insert((v.chan, v.attr.clone()), v.value);
    }
    let mut pending: Vec<(Key, f32)> = edited
        .values
        .iter()
        .filter_map(|v| {
            let key = (v.chan, v.attr.clone());
            let was = carried.get(&key).copied()?;
            ((was - v.value).abs() > 1e-6).then_some((key, was))
        })
        .collect();
    let mut level = state_through(cues.get(..=index).unwrap_or(&[]).iter().copied());
    let mut out: Vec<(usize, CueValue)> = Vec::new();
    for (j, cue) in cues.iter().enumerate().skip(index + 1) {
        if pending.is_empty() {
            break;
        }
        let dimmer = |level: &BTreeMap<Key, f32>, chan: ChanId| level.get(&(chan, Attribute::Dimmer)).copied().unwrap_or(0.0);
        let before: Vec<f32> = pending.iter().map(|(key, _)| dimmer(&level, key.0)).collect();
        apply(&mut level, *cue);
        let mut kept = Vec::new();
        for ((key, value), was) in pending.into_iter().zip(before) {
            let now = dimmer(&level, key.0);
            let stops = match mode {
                StoreMode::CueOnly => true,
                StoreMode::ShieldFromZero => was <= 0.0 && now > 0.0,
                StoreMode::ShieldAboveZero => now > 0.0,
                StoreMode::Track => false,
            };
            if !stops {
                kept.push((key, value));
            } else if !cue.values.iter().any(|v| (v.chan, &v.attr) == (key.0, &key.1)) {
                out.push((
                    j,
                    CueValue {
                        chan: key.0,
                        attr: key.1,
                        value,
                    },
                ));
            }
        }
        pending = kept;
    }
    out
}
