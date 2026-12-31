//! Automating by section: the mix move made for each part of the song (the
//! kick's top end up in the loud choruses, a vocal send up in the verses).
//! Old `AUTOMATION_BY_SECTION` (`engine-mix/src/automation_actions.rs` at
//! `6985ad98f`: `picks`, `kind_of`, `automate_by_section`, `write_ramps`,
//! `write_pooled`).
//!
//! The pure part: which section each value picks ([`plan`]) and the points
//! or pooled items that write it ([`ramps`], [`pooled`]). Measuring how
//! loud and how sung each section is (from the recordings' peaks) is an
//! implementation's; it hands the levels in as [`SectionFacts`]. The result
//! is ordinary actions, one step: `automation.write_points` on the
//! envelope's span, and, pooled, [`AutomationItemAction`](crate::AutomationItemAction)s.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Address, AutomationError, AutomationItem, AutomationItemId, EnvelopeId, Pool, PoolId};
use curve::{Point, Shape};

/// A section of the song and how loud and how sung it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionFacts {
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// How loud everything playing is together there, dB.
    pub level_db: f64,
    /// How much of it has someone singing, 0–1.
    pub sung: f64,
}

/// What picking by content reads of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SectionTraits {
    /// Louder than halfway between the song's quietest and loudest.
    pub loud: bool,
    /// Someone sings through a quarter of it or more.
    pub vocal: bool,
}

/// Each section's traits, against the others.
pub fn traits(sections: &[SectionFacts]) -> Vec<SectionTraits> {
    let low = sections.iter().map(|s| s.level_db).fold(f64::INFINITY, f64::min);
    let high = sections.iter().map(|s| s.level_db).fold(f64::NEG_INFINITY, f64::max);
    let middle = (low + high) / 2.0;
    sections
        .iter()
        .map(|s| SectionTraits {
            loud: s.level_db > middle,
            vocal: s.sung >= 0.25,
        })
        .collect()
}

/// Whether every word of `pick` is one of what a section sounds like
/// (`loud`, `quiet`, `vocal`, `sung`, `instrumental`, `inst`), which only a
/// measured song answers.
pub fn is_by_content(pick: &str) -> bool {
    let is_content = |word: &str| {
        ["loud", "quiet", "vocal", "sung", "instrumental", "inst"]
            .iter()
            .any(|content| word.eq_ignore_ascii_case(content))
    };
    pick.split_whitespace().next().is_some() && pick.split_whitespace().all(is_content)
}

/// How loud and how sung one section is, by its region: a row of
/// `sections_measured`, as it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionHeard {
    pub region: u64,
    /// dB, against the song's other sections.
    pub level_db: f64,
    /// Of the section, 0 to 1.
    pub sung: f64,
}

/// A parameter automated section by section: the values, and what picks
/// the sections each is for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BySection {
    pub address: Address,
    /// Each with the sections it picks: a section's name (`CH 2`), its kind
    /// (`CH`), or words for what it sounds like (`loud vocal`), which need
    /// `heard`. A section goes with the first that picks it.
    pub values: Vec<SectionValue>,
    /// What it plays in the rest of the song, in its envelope's units (a
    /// trim volume: 1).
    pub rest: f64,
    /// Pooled automation items, one pool per value, so one chorus changed
    /// is every chorus changed. Without: a ride with a short ramp at each
    /// edge, which goes along when a section is moved.
    #[serde(default)]
    pub as_items: bool,
    /// How loud and how sung the sections are (`sections_measured`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heard: Vec<SectionHeard>,
}

impl BySection {
    /// The value for each of `sections` (their regions beside them), or why
    /// one of `values` picks none.
    ///
    /// # Errors
    /// Nothing to set, a section that isn't there, or content asked for with
    /// a section not measured.
    pub fn plan(&self, sections: &[(u64, SectionFacts)]) -> Result<Vec<SectionSet>, AutomationError> {
        if self.values.is_empty() {
            return Err(AutomationError::NothingPicked { pick: String::new() });
        }
        let mut facts: Vec<SectionFacts> = Vec::with_capacity(sections.len());
        let mut unheard = false;
        for (region, section) in sections {
            let heard = self.heard.iter().find(|heard| heard.region == *region);
            unheard |= heard.is_none();
            facts.push(SectionFacts {
                level_db: heard.map_or(0.0, |heard| heard.level_db),
                sung: heard.map_or(0.0, |heard| heard.sung),
                ..section.clone()
            });
        }
        let traits = traits(&facts);
        for SectionValue { section: pick, .. } in &self.values {
            let named = |section: &SectionFacts| {
                let pick = pick.trim();
                pick.eq_ignore_ascii_case(section.name.trim()) || pick.eq_ignore_ascii_case(&kind_of(&section.name))
            };
            if facts.iter().any(named) {
                continue;
            }
            if !is_by_content(pick) {
                return Err(AutomationError::NoSuchSection { section: pick.clone() });
            }
            if unheard {
                return Err(AutomationError::SectionsNotMeasured { pick: pick.clone() });
            }
            if !facts
                .iter()
                .zip(&traits)
                .any(|(section, traits)| picks(pick, &section.name, *traits))
            {
                return Err(AutomationError::NothingPicked { pick: pick.clone() });
            }
        }
        Ok(plan(&facts, &self.values, self.rest))
    }
}

/// A section's kind: its name up to its number (`CH 2` → `CH`, `VS 1B` →
/// `VS`).
pub fn kind_of(name: &str) -> String {
    name.split(|c: char| c.is_ascii_digit())
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase()
}

/// Whether `pick` picks the section named `name`: its name, its kind, or
/// every word of `loud` / `quiet` / `vocal` (`sung`) / `instrumental`
/// (`inst`) true of it. Any case.
pub fn picks(pick: &str, name: &str, traits: SectionTraits) -> bool {
    let pick = pick.trim();
    if pick.eq_ignore_ascii_case(name.trim()) || pick.eq_ignore_ascii_case(&kind_of(name)) {
        return true;
    }
    let mut words = pick.split_whitespace().peekable();
    words.peek().is_some()
        && words.all(|word| match word.to_ascii_lowercase().as_str() {
            "loud" => traits.loud,
            "quiet" => !traits.loud,
            "vocal" | "sung" => traits.vocal,
            "instrumental" | "inst" => !traits.vocal,
            _ => false,
        })
}

/// One value and the sections it picks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionValue {
    pub section: String,
    /// In the envelope's own units.
    pub value: f64,
}

/// What a section is set to, and what picked it (empty: none, the rest).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionSet {
    pub section: String,
    pub start: f64,
    pub end: f64,
    pub value: f64,
    pub picked_by: String,
}

/// Each section's value: the first of `values` that picks it, else `rest`.
pub fn plan(sections: &[SectionFacts], values: &[SectionValue], rest: f64) -> Vec<SectionSet> {
    sections
        .iter()
        .zip(traits(sections))
        .map(|(section, traits)| {
            let picked = values.iter().find(|value| picks(&value.section, &section.name, traits));
            SectionSet {
                section: section.name.clone(),
                start: section.start,
                end: section.end,
                value: picked.map_or(rest, |value| value.value),
                picked_by: picked.map(|value| value.section.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// A plan as the envelope's own points: each section at its value, each
/// change an S over `ramp_beats` ending as its section starts (at most
/// half the section), a beat being `beat_at(t)` seconds. A stepped target
/// (a switch: a mute, a scene) changes on the downbeat, with no ramp.
pub fn ramps(plan: &[SectionSet], ramp_beats: f64, stepped: bool, beat_at: impl Fn(f64) -> f64) -> Vec<Point> {
    let ramp_beats = if stepped { 0.0 } else { ramp_beats.max(0.0) };
    let mut points = Vec::new();
    let mut was: Option<f64> = None;
    for set in plan {
        let ramp = (ramp_beats * beat_at(set.start)).min((set.end - set.start) / 2.0);
        match was {
            Some(before) if (before - set.value).abs() > 1e-9 => {
                points.push(Point {
                    shape: Shape::SlowStartEnd,
                    ..Point::new(set.start - ramp, before)
                });
                points.push(Point::new(set.start, set.value));
            }
            Some(_) => {}
            None => points.push(Point::new(set.start, set.value)),
        }
        was = Some(set.value);
    }
    if let (Some(value), Some(last)) = (was, plan.last()) {
        points.push(Point::new(last.end, value));
    }
    points
}

/// What a pooled plan writes: the envelope flat at `rest` over the song's
/// sections, and one pool per value that picked something, each picked
/// section an item of it, so a chorus changed in one place changes in all.
#[derive(Debug, Clone, PartialEq)]
pub struct Pooled {
    pub points: Vec<Point>,
    pub pools: Vec<Pool>,
    pub items: Vec<AutomationItem>,
}

/// A plan as pooled automation items on `envelope`, new ids from `new_id`.
/// Each pool's curve is its first section's length at its value.
pub fn pooled(plan: &[SectionSet], envelope: EnvelopeId, rest: f64, mut new_id: impl FnMut() -> u64) -> Pooled {
    let first = plan.first().map_or(0.0, |set| set.start);
    let last = plan.last().map_or(0.0, |set| set.end);
    let mut out = Pooled {
        points: alloc::vec![Point::new(first, rest), Point::new(last, rest)],
        pools: Vec::new(),
        items: Vec::new(),
    };
    let mut made: Vec<(&str, PoolId)> = Vec::new();
    for set in plan.iter().filter(|set| !set.picked_by.is_empty()) {
        let length = set.end - set.start;
        let pool = match made.iter().find(|(by, _)| *by == set.picked_by) {
            Some((_, pool)) => *pool,
            None => {
                let pool = PoolId(new_id());
                out.pools.push(Pool {
                    id: pool,
                    length,
                    points: alloc::vec![Point::new(0.0, set.value), Point::new(length, set.value)],
                });
                made.push((&set.picked_by, pool));
                pool
            }
        };
        out.items
            .push(AutomationItem::new(AutomationItemId(new_id()), envelope, pool, set.start, length));
    }
    out
}
