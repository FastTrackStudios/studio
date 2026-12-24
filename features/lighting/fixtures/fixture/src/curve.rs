//! How an attribute's normalised value becomes a DMX byte. Moved from
//! `lighting-vocabulary`; `core` has no `round`, `floor` or `mul_add`, so
//! the three are written out here for the non-negative, clamped values a
//! curve sees (exact for those; the old code's fused `mul_add` and this
//! `a * b + c` can differ in the last bit, which changes a byte only when a
//! value lands within an ulp of a half step).

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How an attribute's normalised value (`0..=1`) becomes the wire byte.
///
/// A venue's fixture type may carry one per attribute, so a dimmer that
/// isn't linear, or a channel whose physical range is part of the byte's,
/// is corrected at output, and HTP between two types compares like with
/// like. `Linear` is the default everywhere.
// r[impl files.venue.dmx-curves] - the lookup from attribute value to wire value
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    /// `byte = round(value * 255)`.
    #[default]
    Linear,
    /// A table sampled evenly over `0..=1`, interpolated between entries.
    /// An empty table is linear; a one-entry table is a constant.
    Lut(Vec<u8>),
    /// The value spans a sub-range of the byte: `lo` at 0, `hi` at 1.
    /// `lo > hi` inverts the channel.
    Range { lo: u8, hi: u8 },
}

/// The one place a float becomes a DMX byte: NaN and anything at or below
/// 0 is 0, anything at or above 255 is 255, the rest rounds half away from
/// zero (as `f32::round`).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 first"
)]
fn byte(value: f32) -> u8 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    if value >= 255.0 {
        return 255;
    }
    let whole = value as u8;
    if value - f32::from(whole) >= 0.5 { whole + 1 } else { whole }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "curve tables are far shorter than 2^24"
)]
const fn float_of(n: usize) -> f32 {
    n as f32
}

/// A clamped, non-negative float's whole part as an index (`floor`).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn index_of(value: f32) -> usize {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    value.min(float_of(usize::from(u16::MAX))) as usize
}

impl Curve {
    /// The wire byte for a value, clamped to `0..=1` first.
    #[must_use]
    pub fn apply(&self, value: f32) -> u8 {
        let v = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        match self {
            Self::Linear => byte(v * 255.0),
            Self::Lut(table) => match table.split_first() {
                None => byte(v * 255.0),
                Some((only, [])) => *only,
                Some(_) => Self::sample(table, v),
            },
            Self::Range { lo, hi } => {
                let (lo, hi) = (f32::from(*lo), f32::from(*hi));
                byte((hi - lo) * v + lo)
            }
        }
    }

    /// A table of two or more entries, interpolated between the two entries
    /// `value` falls between. Reads go through `get`: a table is data off a
    /// venue file, not a place to panic.
    fn sample(table: &[u8], value: f32) -> u8 {
        let last = table.len().saturating_sub(1);
        let position = value * float_of(last);
        let index = index_of(position).min(table.len().saturating_sub(2));
        let (Some(&low), Some(&high)) = (table.get(index), table.get(index.saturating_add(1))) else {
            return table.last().copied().unwrap_or(0);
        };
        let between = position - float_of(index);
        byte((f32::from(high) - f32::from(low)) * between + f32::from(low))
    }
}

/// `curves` as a list of `[attribute, curve]` pairs, in the order the old
/// writer used (by the attribute's debug text), so files don't churn.
pub(crate) mod pairs {
    use alloc::{collections::BTreeMap, format, vec::Vec};

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::Curve;
    use crate::Attribute;

    pub fn serialize<S: Serializer>(curves: &BTreeMap<Attribute, Curve>, serializer: S) -> Result<S::Ok, S::Error> {
        let mut pairs: Vec<(&Attribute, &Curve)> = curves.iter().collect();
        pairs.sort_by_key(|(a, _)| format!("{a:?}"));
        pairs.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<Attribute, Curve>, D::Error> {
        let pairs: Vec<(Attribute, Curve)> = Vec::deserialize(deserializer)?;
        Ok(pairs.into_iter().collect())
    }
}
