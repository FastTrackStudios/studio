//! The envelope lane, reusable (automation 09, #1105): what any host (the
//! arrangement's envelope lanes, an item's envelopes, video and lighting
//! clips, MIDI CC lanes) needs to draw a curve and edit its points, as
//! pure functions. The host supplies the envelope (or points with ids and
//! an address), the items, and its view; it gets back pixels to draw and
//! actions to send (`automation::AutomationAction`, one per gesture).
//!
//! - [`Scale`]: a value's height in the lane, through the parameter's own
//!   space (a strip's gain in dB, so -6 dB sits at one height whatever the
//!   level; anything else along its range), and back.
//! - [`columns`]: per pixel column, the lowest and highest the curve plays
//!   there (items played in, `automation::flatten`): what is drawn is what
//!   is heard, at any zoom, with no point skipped.
//! - Gestures ([`gesture`]): hit a point, add one, drag one (snapped to the
//!   grid in time and to the parameter's steps in value; fine with
//!   shift), delete, a marquee, drag a selection, the pencil (thinned on
//!   release by `curve::thin`).
//!
//! Drawing it (Frame pages `envelope.lane`, `envelope.point`,
//! `envelope.header`) is the host's: this crate holds no state and draws
//! nothing.

pub mod gesture;

use automation::{AutomationItems, Envelope, edits};
use parameters::Address;

/// How a lane maps values to heights: `0.0` is the lane's bottom, `1.0`
/// its top.
#[derive(Debug, Clone, PartialEq)]
pub struct Scale {
    address: Address,
    /// The lowest and highest the lane shows, in the parameter's space.
    low: f64,
    high: f64,
}

/// The lowest a gain lane shows: -60 dB (below it, the bottom).
pub const FLOOR_DB: f64 = -60.0;

impl Scale {
    /// The lane for the parameter at `address`.
    #[must_use]
    pub fn of(address: &Address) -> Scale {
        let (low, high) = automation::range(address);
        let (low, high) = if !(low.is_finite() && high.is_finite()) || low >= high {
            (0.0, 1.0)
        } else {
            (low, high)
        };
        let space = |value: f64| edits::to_space(address, value);
        let (low, high) = (
            space(low).max(if space(high) - space(low) > 100.0 {
                FLOOR_DB
            } else {
                f64::NEG_INFINITY
            }),
            space(high),
        );
        Scale {
            address: address.clone(),
            low,
            high,
        }
    }

    /// `value`'s height, 0 to 1 (held in).
    #[must_use]
    pub fn height(&self, value: f64) -> f64 {
        let span = self.high - self.low;
        if span <= 0.0 {
            return 0.0;
        }
        ((edits::to_space(&self.address, value) - self.low) / span).clamp(0.0, 1.0)
    }

    /// The value at `height` (0 to 1), in the envelope's units.
    #[must_use]
    pub fn value(&self, height: f64) -> f64 {
        let space = self.low + (self.high - self.low) * height.clamp(0.0, 1.0);
        if height <= 0.0 && self.low <= FLOOR_DB {
            // The bottom of a gain lane is silence.
            return automation::range(&self.address).0;
        }
        edits::from_space(&self.address, space)
    }
}

/// What one pixel column of a lane draws: the lowest and highest heights
/// the curve plays there (equal on a flat stretch), or `None` where it has
/// no value.
pub type Column = Option<(f64, f64)>;

/// `width` columns of `envelope` (its items played in) from `from`
/// seconds, each `per_pixel` seconds wide: the curve's lowest and highest
/// height in each, sampled at its points and at four places a column, so a
/// jump or a peak between two samples is never lost.
#[must_use]
pub fn columns(envelope: &Envelope, items: &AutomationItems, from: f64, per_pixel: f64, width: usize) -> Vec<Column> {
    let scale = Scale::of(&envelope.target);
    let played = automation::flatten(envelope, items);
    let mut cursor = curve::Cursor::new();
    let mut point = 0;
    (0..width)
        .map(|n| {
            let (start, end) = (from + n as f64 * per_pixel, from + (n + 1) as f64 * per_pixel);
            let mut range: Option<(f64, f64)> = None;
            let mut take = |value: f64| {
                let height = scale.height(value);
                range = Some(range.map_or((height, height), |(lo, hi)| (lo.min(height), hi.max(height))));
            };
            for k in 0..4 {
                if let Some(value) = cursor.value(&played, start + per_pixel * f64::from(k) / 4.0) {
                    take(value);
                }
            }
            // Every point inside the column, both sides of a jump.
            while point < played.len() && played[point].at < end {
                if played[point].at >= start {
                    take(played[point].value);
                }
                point += 1;
            }
            if let Some(value) = cursor.value(&played, end) {
                take(value);
            }
            range
        })
        .collect()
}

#[cfg(test)]
mod tests;
