//! An audio item's own gain by hand: the line across it, higher for louder
//! (REAPER's volume handle), and its decibels.

use audio_item::{AudioItem, AudioItemAction};
use item::Item;
use project::{ProjectAction, ProjectState};

/// The quietest the line shows, and what's silence below it, dB.
pub const QUIETEST_DB: f64 = -60.0;
/// The loudest a drag takes an item, dB.
pub const LOUDEST_DB: f64 = 24.0;
/// How much slower the line follows with Shift held.
pub const FINE: f64 = 0.1;
/// Where on an item's height the line is at 0 dB, and at each end.
const UNITY: f64 = 0.3;
const TOP: f64 = 0.06;
const FOOT: f64 = 0.94;
/// The smallest box, pixels across and down, with a line to take hold of.
pub const LEAST_PX: (f64, f64) = (40.0, 32.0);

/// `item`'s own gain in dB, if it's audio.
#[must_use]
pub fn of(item: &Item) -> Option<f64> {
    (item.kind == audio_item::KIND)
        .then(|| AudioItem::from_data(&item.data))
        .flatten()
        .map(|audio| to_db(audio.gain))
}

#[must_use]
pub fn to_db(gain: f64) -> f64 {
    if gain > 0.0 { 20.0 * gain.log10() } else { f64::NEG_INFINITY }
}

/// The gain of `db`: silence at [`QUIETEST_DB`] and below.
#[must_use]
pub fn from_db(db: f64) -> f64 {
    if db <= QUIETEST_DB { 0.0 } else { 10f64.powf(db / 20.0) }
}

/// How far down an item the line is at `db`: finest about 0 dB.
#[must_use]
pub fn line(db: f64) -> f64 {
    if db >= 0.0 {
        UNITY - (UNITY - TOP) * (db / LOUDEST_DB).min(1.0).sqrt()
    } else {
        UNITY + (FOOT - UNITY) * (db / QUIETEST_DB).min(1.0).sqrt()
    }
}

/// The dB of a line `down` an item ([`line`]'s inverse).
#[must_use]
pub fn at_line(down: f64) -> f64 {
    let squared = |x: f64| x * x;
    if down <= UNITY {
        LOUDEST_DB * squared(((UNITY - down) / (UNITY - TOP)).min(1.0))
    } else {
        QUIETEST_DB * squared(((down - UNITY) / (FOOT - UNITY)).min(1.0))
    }
}

/// `db` taken `by` dB: silence counted as [`QUIETEST_DB`], never past
/// [`LOUDEST_DB`] unless it was already.
#[must_use]
pub fn moved(db: f64, by: f64) -> f64 {
    (db.max(QUIETEST_DB) + by).clamp(QUIETEST_DB, LOUDEST_DB.max(db))
}

/// `item` set to `db`, when that changes it.
#[must_use]
pub fn set(project: &ProjectState, item: &Item, db: f64) -> Option<ProjectAction> {
    let gain = from_db(db);
    let was = AudioItem::from_data(&item.data)?.gain;
    if (gain - was).abs() < 1e-9 {
        return None;
    }
    AudioItemAction::SetItemGain { id: item.id, gain }
        .to_item_action(&project.items)
        .ok()
        .map(ProjectAction::from)
}

/// `db` in words.
#[must_use]
pub fn said(db: f64) -> String {
    if db <= QUIETEST_DB {
        "-inf dB".into()
    } else {
        format!("{:+.1} dB", if db.abs() < 0.05 { 0.0 } else { db })
    }
}
