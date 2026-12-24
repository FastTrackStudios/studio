//! A source lane read as takes (`takes_of`, `Slice::source_at`,
//! `engine-edit/src/hit_place.rs:69` and `:414` at `6985ad98f`).

use editing::placement::Take;
use item::{Item, KindValue};

/// The kind-data field that names an item's recording (`audio-item`'s
/// `source`). An item without one is a take of its own.
pub const SOURCE: &str = "source";

/// The recording an item plays, when its kind names one.
#[must_use]
pub fn source_of(item: &Item) -> Option<&str> {
    match item.data.get(SOURCE)? {
        KindValue::Text(source) if !source.is_empty() => Some(source),
        KindValue::Text(_) | KindValue::Flag(_) | KindValue::Number(_) => None,
    }
}

/// Where in its recording `item` plays at timeline time `t`, seconds of
/// content (`Slice::source_at`; an item has one rate, no stretch markers).
#[must_use]
pub fn source_at(item: &Item, t: f64) -> f64 {
    item.content_time(t)
}

/// The takes a source lane is made of, timeline seconds, in order: its
/// items, those of one recording played on at one alignment joined into
/// one (`takes_of`).
#[must_use]
pub fn takes_of(lane: &[Item]) -> Vec<Take> {
    let mut out: Vec<(Take, Option<&str>, f64)> = Vec::new();
    for c in lane {
        // Where its recording's time 0 is on the timeline: one alignment.
        let origin = c.timeline_time(0.0);
        let file = source_of(c);
        match out.last_mut() {
            Some((take, f, o)) if *f == file && file.is_some() && (*o - origin).abs() < 1e-6 && c.position <= take.to + 1e-3 => {
                take.to = take.to.max(c.end());
            }
            _ => out.push((
                Take {
                    from: c.position,
                    to: c.end(),
                },
                file,
                origin,
            )),
        }
    }
    out.into_iter().map(|(take, _, _)| take).collect()
}
