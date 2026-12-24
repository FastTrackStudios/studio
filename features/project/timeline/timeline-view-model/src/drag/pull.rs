//! One note of a recording pulled into time by hand: the sound under the
//! pointer goes where it's let go, what's either side stretched to fit, and
//! nothing further off moves. Kept as stretch markers, so it can be pulled
//! again or put back.

use audio_item::warp::Warp;
use item::{Item, ItemAction, StretchMarker};

/// How far either side of the note the sound gives, seconds: a marker or
/// the item's end nearer than that is where it stops instead.
const REACH: f64 = 0.25;
/// This near a marker, it's the marker that's pulled.
const ON_MARKER: f64 = 0.015;
/// The most of a side that may be taken up: it plays at twice the speed at most.
const MOST: f64 = 0.5;

/// Where a pin is: in the item's own time (its length times its rate), and
/// in its recording.
#[derive(Clone, Copy)]
struct Pin {
    position: f64,
    source: f64,
}

impl Pin {
    fn marker(self) -> StretchMarker {
        StretchMarker::new(self.position, self.source)
    }
}

/// What pulls the sound of `item` at `from` to `to` (both on the timeline).
/// Nothing for an item played backwards, one too short there, or no pull.
#[must_use]
pub fn pulled(item: &Item, from: f64, to: f64) -> Vec<ItemAction> {
    if item.reversed || item.kind != audio_item::KIND || from == to || !(item.position..item.end()).contains(&from) {
        return Vec::new();
    }
    let (rate, warp) = (item.rate, Warp::of(item));
    let whole = item.length * rate;
    let near = |position: f64| (position - (from - item.position) * rate).abs();
    let held = item
        .stretch_markers
        .iter()
        .enumerate()
        .filter(|(_, marker)| near(marker.position) <= ON_MARKER * rate)
        .min_by(|a, b| near(a.1.position).total_cmp(&near(b.1.position)));
    let pin = |position: f64| Pin {
        position,
        source: warp.at(position / rate),
    };
    let note = held.map_or_else(
        || pin((from - item.position) * rate),
        |(_, marker)| Pin {
            position: marker.position,
            source: marker.source,
        },
    );
    // Where the sound stops giving: the marker before and after, or as far
    // as it reaches, pinned there.
    let clear = |marker: &&StretchMarker| (marker.position - note.position).abs() > 1e-9;
    let markers = || item.stretch_markers.iter().filter(clear).map(|marker| marker.position);
    let before = markers().filter(|at| *at < note.position).fold(f64::NEG_INFINITY, f64::max);
    let after = markers().filter(|at| *at > note.position).fold(f64::INFINITY, f64::min);
    // A marker a little past the reach (this note's own, once pulled) will do.
    let reach = REACH * rate;
    let low = if note.position - before <= 2.0 * reach {
        before
    } else {
        (note.position - reach).max(0.0)
    };
    let high = if after - note.position <= 2.0 * reach {
        after
    } else {
        (note.position + reach).min(whole)
    };
    if note.position - low < 1e-3 || high - note.position < 1e-3 {
        return Vec::new();
    }
    let to = (note.position + (to - from) * rate).clamp(
        note.position - (note.position - low) * MOST,
        note.position + (high - note.position) * MOST,
    );
    let id = item.id;
    let add = |pin: Pin| ItemAction::AddStretchMarker { id, marker: pin.marker() };
    let mut out = Vec::new();
    // Its index once the pin before it is in.
    let shifted = u32::from(low > before);
    if low > before {
        out.push(add(pin(low)));
    }
    if high < after {
        out.push(add(pin(high)));
    }
    let moved = Pin { position: to, ..note };
    out.push(match held {
        Some((index, marker)) => ItemAction::SetStretchMarker {
            id,
            index: index as u32 + shifted,
            marker: StretchMarker { position: to, ..*marker },
        },
        None => add(moved),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_item::AudioItem;
    use item::{ItemId, Items};
    use track::TrackId;

    fn after(item: &Item, from: f64, to: f64) -> Item {
        let mut items = Items::default();
        items.apply_in_place(&ItemAction::AddItem { item: item.clone() }).unwrap();
        for action in pulled(item, from, to) {
            items.apply_in_place(&action).unwrap();
        }
        items.get(item.id).unwrap().clone()
    }

    fn take(rate: f64) -> Item {
        Item {
            offset: 5.0,
            rate,
            ..AudioItem::new("take.wav").item(ItemId(1), TrackId(1), 10.0, 4.0)
        }
    }

    fn heard(item: &Item, at: f64) -> f64 {
        Warp::of(item).at(at - item.position)
    }

    #[test]
    fn a_note_goes_where_its_pulled_and_the_rest_stays() {
        for rate in [1.0, 0.8] {
            let was = take(rate);
            let now = after(&was, 12.0, 12.05);
            assert!((heard(&now, 12.05) - heard(&was, 12.0)).abs() < 1e-9, "at rate {rate}");
            for far in [10.0, 11.7, 12.3, 13.9] {
                assert!((heard(&now, far) - heard(&was, far)).abs() < 1e-9, "at {far}, rate {rate}");
            }
        }
    }

    #[test]
    fn pulled_again_its_the_same_marker_and_never_past_double_speed() {
        let once = after(&take(1.0), 12.0, 12.05);
        let twice = after(&once, 12.05, 11.98);
        assert_eq!(twice.stretch_markers.len(), 3);
        assert!((heard(&twice, 11.98) - 7.0).abs() < 1e-9);
        let far = after(&take(1.0), 12.0, 13.0);
        assert!((far.stretch_markers[1].position - 2.125).abs() < 1e-9);
    }

    #[test]
    fn near_an_edge_the_sound_gives_only_up_to_it() {
        let now = after(&take(1.0), 10.1, 10.14);
        assert_eq!(now.stretch_markers[0], StretchMarker::new(0.0, 5.0));
        let backwards = Item {
            reversed: true,
            ..take(1.0)
        };
        assert!(pulled(&backwards, 12.0, 12.1).is_empty());
    }
}
