//! The vocal leveler, as the song keeps it: each leveled item's four
//! stages as they were made (de-ess, de-breath, ride, gate), each leveled
//! track's dials (whether each stage is on and how far it goes), and the
//! gain they play together.
//!
//! - [`VocalLevelers`] and [`LevelerAction`]: the state and every change
//!   to it; [`VocalLevelers::apply`] says what each does and when it's
//!   refused.
//! - [`Leveler::gain_db_at`]: the sum the item plays (its volume), the
//!   rule the engine and a window both draw with.
//! - [`parameters`]: how hard a vocal is leveled ([`LevelRequest`]'s
//!   consistency and range) as parameters `parameters` describes, for a
//!   screen or an action that asks; their defaults are the request's.
//! - [`LevelRequest`] and [`Leveled`]: leveling a vocal (old
//!   `VOCAL_LEVEL`), an analysis (`vocal-leveling-dsp`, an implementation's)
//!   whose result is ordinary actions: [`LevelerAction::SetLeveledItem`] for
//!   each item and its sum written as the item's volume envelope
//!   (`automation.write_points` on its `item_volume` envelope), one step.
//!
//! From `daw-view/src/leveler.rs`, `dsp/level/stored.rs` and
//! `engine-edit/src/vocal_level.rs` at `6985ad98f`. Differences: the old
//! `VOCAL_RELEVEL` took a bypass list in one order (gate, breath,
//! sibilance, ride) and the dials in another (de-ess, de-breath, ride,
//! gate); here every per-stage value is a [`Stages`] with named fields, so
//! there's no order to get wrong. The de-ess stage is points like the
//! others (old: spans), a span being two held points.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, vec::Vec};

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// One of the leveler's four stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Each "ess" eased.
    DeEss,
    /// Breaths and soft noises tucked under.
    DeBreath,
    /// Each line brought toward the song's level, with the makeup.
    Ride,
    /// The noise between lines taken down.
    Gate,
}

impl Stage {
    /// The four, in the order their lanes stack.
    pub const ALL: [Stage; 4] = [Stage::DeEss, Stage::DeBreath, Stage::Ride, Stage::Gate];

    /// Its name, as its lane is headed.
    pub const fn name(self) -> &'static str {
        match self {
            Stage::DeEss => "De-Ess",
            Stage::DeBreath => "De-Breath",
            Stage::Ride => "Ride",
            Stage::Gate => "Gate",
        }
    }

    /// Its lane's foot and top, dB: room for twice the depth it was made
    /// at, and 0 dB in sight.
    pub const fn range(self) -> (f64, f64) {
        match self {
            Stage::DeEss => (-12.0, 3.0),
            Stage::DeBreath => (-24.0, 3.0),
            Stage::Ride => (-24.0, 24.0),
            Stage::Gate => (-36.0, 6.0),
        }
    }
}

/// One value for each stage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stages<T> {
    pub de_ess: T,
    pub de_breath: T,
    pub ride: T,
    pub gate: T,
}

impl<T> Stages<T> {
    pub fn get(&self, stage: Stage) -> &T {
        match stage {
            Stage::DeEss => &self.de_ess,
            Stage::DeBreath => &self.de_breath,
            Stage::Ride => &self.ride,
            Stage::Gate => &self.gate,
        }
    }

    pub fn get_mut(&mut self, stage: Stage) -> &mut T {
        match stage {
            Stage::DeEss => &mut self.de_ess,
            Stage::DeBreath => &mut self.de_breath,
            Stage::Ride => &mut self.ride,
            Stage::Gate => &mut self.gate,
        }
    }
}

/// The most a dial goes: twice as deep as made, percent.
pub const AMOUNT_MAX_PERCENT: f64 = 200.0;

/// One stage's dial: on or off, and how far it goes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dial {
    pub on: bool,
    /// What its curve's dB are scaled by: 100 as made, 0 flat, 200 twice
    /// as deep.
    pub amount_percent: f64,
}

impl Default for Dial {
    fn default() -> Dial {
        Dial {
            on: true,
            amount_percent: 100.0,
        }
    }
}

impl Dial {
    /// What its stage's dB are multiplied by as it plays: none when off.
    pub fn gain(self) -> f64 {
        if self.on { self.amount_percent / 100.0 } else { 0.0 }
    }
}

/// One point of a stage's curve: seconds of the recording from where the
/// item was read (its `origin`), dB, and whether it holds to the next.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StagePoint {
    pub t: f64,
    pub db: f64,
    #[serde(default)]
    pub hold: bool,
}

/// One leveled item: its four curves as made, which are bypassed on it,
/// and how far before the item's start (in its recording) they were read,
/// so a slipped or split item keeps them on the audio they were read from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LeveledItem {
    pub item: ItemId,
    #[serde(default)]
    pub origin: f64,
    pub curves: Stages<Vec<StagePoint>>,
    #[serde(default)]
    pub bypass: Stages<bool>,
}

/// A leveled track: its dials, whether its stages are shown as lanes under
/// it, and its leveled items.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Leveler {
    pub dials: Stages<Dial>,
    #[serde(default)]
    pub expanded: bool,
    #[serde(default)]
    pub items: BTreeMap<ItemId, LeveledItem>,
}

impl Leveler {
    /// The gain `item` plays at `t` seconds into the item, dB: each stage
    /// not bypassed on it, through the track's dial, summed. None for an
    /// item that isn't leveled.
    pub fn gain_db_at(&self, item: ItemId, t: f64) -> Option<f64> {
        let leveled = self.items.get(&item)?;
        let at = t + leveled.origin;
        Some(
            Stage::ALL
                .iter()
                .filter(|stage| !*leveled.bypass.get(**stage))
                .map(|stage| self.dials.get(*stage).gain() * curve_at(leveled.curves.get(*stage), at))
                .sum(),
        )
    }
}

/// A curve's dB at `t`: straight between points, held after a point that
/// holds, the first point's before it and the last's after. Flat (0 dB)
/// with no points.
pub fn curve_at(points: &[StagePoint], t: f64) -> f64 {
    let Some(first) = points.first() else { return 0.0 };
    if t <= first.t {
        return first.db;
    }
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t < b.t {
            if a.hold || b.t <= a.t {
                return a.db;
            }
            return a.db + (b.db - a.db) * (t - a.t) / (b.t - a.t);
        }
    }
    points.last().map_or(0.0, |last| last.db)
}

/// Every leveled vocal of the song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct VocalLevelers {
    tracks: BTreeMap<TrackId, Leveler>,
}

impl VocalLevelers {
    pub fn leveler(&self, track: TrackId) -> Option<&Leveler> {
        self.tracks.get(&track)
    }

    pub fn tracks(&self) -> impl Iterator<Item = (TrackId, &Leveler)> {
        self.tracks.iter().map(|(track, leveler)| (*track, leveler))
    }

    fn leveler_mut(&mut self, track: TrackId) -> Result<&mut Leveler, LevelerError> {
        self.tracks.get_mut(&track).ok_or(LevelerError::NotLeveled { track })
    }

    /// The levelers after `action`, or why it's refused.
    pub fn apply(&self, action: &LevelerAction) -> Result<VocalLevelers, LevelerError> {
        let mut next = self.clone();
        match action {
            LevelerAction::SetLeveledItem { track, leveled } => {
                check_item(leveled)?;
                next.tracks.entry(*track).or_default().items.insert(leveled.item, leveled.clone());
            }
            LevelerAction::RemoveLeveledItem { track, item } => {
                let leveler = next.leveler_mut(*track)?;
                leveler.items.remove(item).ok_or(LevelerError::NoSuchLeveledItem { item: *item })?;
            }
            LevelerAction::SetLevelerStage {
                track,
                stage,
                on,
                amount_percent,
            } => {
                if let Some(amount) = amount_percent
                    && !(0.0..=AMOUNT_MAX_PERCENT).contains(amount)
                {
                    return Err(LevelerError::AmountOutOfRange { amount: *amount });
                }
                let leveler = next.leveler_mut(*track)?;
                let stages = match stage {
                    Some(stage) => core::slice::from_ref(stage),
                    None => &Stage::ALL[..],
                };
                for stage in stages {
                    let dial = leveler.dials.get_mut(*stage);
                    dial.on = on.unwrap_or(dial.on);
                    dial.amount_percent = amount_percent.unwrap_or(dial.amount_percent);
                }
            }
            LevelerAction::SetLevelerExpanded { track, expanded } => next.leveler_mut(*track)?.expanded = *expanded,
            LevelerAction::RemoveLeveler { track } => {
                next.tracks.remove(track).ok_or(LevelerError::NotLeveled { track: *track })?;
            }
        }
        Ok(next)
    }
}

/// A leveled item's curves must be numbers, each in time order.
fn check_item(leveled: &LeveledItem) -> Result<(), LevelerError> {
    if !leveled.origin.is_finite() {
        return Err(LevelerError::BadCurve { stage: None });
    }
    for stage in Stage::ALL {
        let points = leveled.curves.get(stage);
        let numbers = points.iter().all(|point| point.t.is_finite() && point.db.is_finite());
        let ordered = points.windows(2).all(|pair| pair[0].t <= pair[1].t);
        if !numbers || !ordered {
            return Err(LevelerError::BadCurve { stage: Some(stage) });
        }
    }
    Ok(())
}

/// Everything anyone can do to the vocal levelers. As JSON
/// `{"action": "set_leveler_stage", "track": 3, "stage": "ride", "amount_percent": 150}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LevelerAction {
    /// An item's four curves, as leveling made them (old `VOCAL_LEVEL`) or
    /// a hand on its lanes left them (old `VOCAL_RELEVEL`); the track is
    /// leveled from then on, its dials as they were or as made.
    SetLeveledItem { track: TrackId, leveled: LeveledItem },
    /// An item no longer leveled.
    RemoveLeveledItem { track: TrackId, item: ItemId },
    /// A stage (every one when none) switched on or off and/or set to
    /// `amount_percent` (0–200). Old `VOCAL_LEVELER_SET`.
    SetLevelerStage {
        track: TrackId,
        #[serde(default)]
        stage: Option<Stage>,
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        amount_percent: Option<f64>,
    },
    /// Show (or hide) the four stages as lanes under the track. Old
    /// `VOCAL_LEVELER_SET`'s `expanded`.
    SetLevelerExpanded { track: TrackId, expanded: bool },
    /// The track no longer leveled, its items' curves gone.
    RemoveLeveler { track: TrackId },
}

/// Why a leveler action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LevelerError {
    #[error("track {} isn't leveled", track.0)]
    NotLeveled { track: TrackId },
    #[error("item {} isn't leveled", item.0)]
    NoSuchLeveledItem { item: ItemId },
    #[error("{amount} % isn't an amount: 0 to 200")]
    AmountOutOfRange { amount: f64 },
    #[error("a stage's curve must be numbers in time order")]
    BadCurve { stage: Option<Stage> },
}

/// Leveling vocals: which, and how hard (old `VOCAL_LEVEL`'s arguments).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LevelRequest {
    /// The tracks; none: every vocal under Vocals.
    #[serde(default)]
    pub tracks: Vec<TrackId>,
    /// How far each line is brought, percent: 100 every line one level.
    #[serde(default = "consistency")]
    pub consistency_percent: f64,
    /// The most a line moves, dB.
    #[serde(default = "range")]
    pub range_db: f64,
    /// A level of one's own to ride to and finish at, dBFS; none: where
    /// its louder lines were sung.
    #[serde(default)]
    pub target_db: Option<f64>,
    /// Only say.
    #[serde(default)]
    pub dry_run: bool,
}

fn consistency() -> f64 {
    90.0
}

fn range() -> f64 {
    12.0
}

impl Default for LevelRequest {
    fn default() -> LevelRequest {
        LevelRequest {
            tracks: Vec::new(),
            consistency_percent: consistency(),
            range_db: range(),
            target_db: None,
            dry_run: false,
        }
    }
}

/// Why a level request was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LevelRequestError {
    #[error("{consistency} % isn't a consistency: 0 to 100")]
    Consistency { consistency: f64 },
    #[error("{range} dB isn't a range: more than 0")]
    Range { range: f64 },
    #[error("{target} dBFS isn't a level")]
    Target { target: f64 },
}

impl LevelRequest {
    /// Whether it can be done.
    pub fn check(&self) -> Result<(), LevelRequestError> {
        if !(0.0..=100.0).contains(&self.consistency_percent) {
            return Err(LevelRequestError::Consistency {
                consistency: self.consistency_percent,
            });
        }
        if !(self.range_db > 0.0 && self.range_db.is_finite()) {
            return Err(LevelRequestError::Range { range: self.range_db });
        }
        if let Some(target) = self.target_db
            && !(target.is_finite() && target <= 0.0)
        {
            return Err(LevelRequestError::Target { target });
        }
        Ok(())
    }
}

/// One section's sung level, before and after, dBFS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionLevel {
    pub section: alloc::string::String,
    pub before_db: f64,
    pub after_db: f64,
}

/// What leveling one vocal did, or would (old `VOCAL_LEVEL`'s answer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Leveled {
    pub track: TrackId,
    pub items: u32,
    /// Each stage's points, summed over its items.
    pub points: Stages<u32>,
    /// Where the makeup put the leveled track's sung level (its louder
    /// lines' level as sung), dBFS, and the gain that brought it there.
    pub level_db: f64,
    pub makeup_db: f64,
    pub sections: Vec<SectionLevel>,
}

/// The parameters' ids: `VOCAL_LEVEL`'s argument names.
pub mod id {
    pub const CONSISTENCY: &str = "consistency";
    pub const RANGE: &str = "range_db";
}

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 2;

/// The most a line may be moved, dB, as a parameter's top: as far as the
/// ride's lane reaches either way in the apply stage (±48 dB).
pub const RANGE_MAX_DB: f64 = 48.0;

/// Where parameter `id` is in [`parameters`].
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// How hard leveling goes, as parameters: the consistency (a fraction, as
/// `parameters` has a percent: the request's percent over 100) and the
/// range. Their defaults are [`LevelRequest::default`]'s. A target level
/// of one's own is no parameter: its absence means something (where the
/// louder lines were sung).
///
/// Leveling is an analysis (`vocal-leveling-dsp`), run once; what is
/// heard is the item's volume as the curves make it, and the Signal
/// `level` block's apply stage (`signal-dsp`'s `offline::level`), which
/// plays the curves in a signal chain on the engine: that stage is this
/// family's engine, and it has its own parameter table there.
pub fn parameters() -> Vec<parameters::Parameter> {
    use parameters::{Parameter, Unit};
    let request = LevelRequest::default();
    alloc::vec![
        Parameter::new(
            id::CONSISTENCY,
            "Consistency",
            Unit::Percent,
            0.0,
            1.0,
            request.consistency_percent / 100.0
        ),
        Parameter::new(id::RANGE, "Range", Unit::Decibels, 0.5, RANGE_MAX_DB, request.range_db),
    ]
}

/// The JSON Schema of [`LevelerAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(LevelerAction)
}

#[cfg(test)]
mod tests;
