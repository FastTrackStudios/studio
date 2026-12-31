//! One note of a recording pulled into time by hand: the sound under the
//! pointer goes where it's let go, what's either side stretched to fit, and
//! nothing further off moves. Items that go together (the mics of one part)
//! are pinned and pulled at the same places, so they stay together. Kept as
//! stretch markers, so it can be pulled again or put back.

use alloc::vec::Vec;

use audio_item::warp::Warp;
use item::{Item, ItemAction, StretchMarker};

/// How far either side of the note the sound gives, seconds: a marker or
/// the item's end nearer than that is where it stops instead.
const REACH: f64 = 0.25;
/// The fastest the sound beside a note plays.
const FASTEST: f64 = 2.0;
/// The least left between two markers, seconds.
const LEAST: f64 = 0.001;
/// Two places nearer than this are one.
const SAME: f64 = 1e-6;

/// One of the items pulled, its places in seconds of the timeline.
struct Part<'a> {
    item: &'a Item,
    warp: Warp,
}

impl<'a> Part<'a> {
    /// None for an item played backwards, or one whose takes start at other
    /// places of their recordings: its markers are of its own alone.
    fn of(item: &'a Item) -> Option<Part<'a>> {
        let can = !item.reversed && item.takes.iter().all(|take| take.offset == item.offset);
        can.then(|| Part {
            item,
            warp: Warp::of(item),
        })
    }

    fn markers(&self) -> impl Iterator<Item = f64> + '_ {
        self.item.stretch_markers.iter().map(|marker| place(self.item, marker))
    }

    fn marker_at(&self, at: f64) -> Option<usize> {
        self.markers().position(|marker| (marker - at).abs() <= SAME)
    }

    /// The second of its recording heard at `at`.
    fn source(&self, at: f64) -> f64 {
        self.warp.at(at - self.item.position)
    }

    /// Where its sound stops giving before `note` and after: the nearest
    /// marker, or as far as it reaches. A note that has its marker goes
    /// between the ones beside it, however far: a pin between would hold
    /// sound that was stretched already. So does one where the speed changes
    /// on the way from one marker to the next.
    fn gives(&self, note: f64) -> (f64, f64) {
        let before = self.markers().filter(|at| *at < note - SAME).fold(f64::NEG_INFINITY, f64::max);
        let after = self.markers().filter(|at| *at > note + SAME).fold(f64::INFINITY, f64::min);
        let slanted = self
            .marker_at(before)
            .is_some_and(|index| self.item.stretch_markers[index].slope != 0.0);
        let whole = self.marker_at(note).is_some() || slanted;
        let low = if before.is_finite() && (whole || note - before <= 2.0 * REACH) {
            before
        } else {
            (note - REACH).max(self.item.position)
        };
        let high = if after.is_finite() && (whole || after - note <= 2.0 * REACH) {
            after
        } else {
            (note + REACH).min(self.item.end())
        };
        (low, high)
    }

    /// The least time its recording from `a` to `b` takes.
    fn least(&self, a: f64, b: f64) -> f64 {
        ((self.source(b) - self.source(a)) / (FASTEST * self.item.rate)).max(LEAST)
    }

    /// A marker that has the sound heard at `sound` played at `at`.
    fn pin(&self, at: f64, sound: f64) -> StretchMarker {
        StretchMarker::new((at - self.item.position) * self.item.rate, self.source(sound))
    }

    /// What plays the note at `to`, all outside `low` and `high` as it was.
    fn pulled(&self, note: f64, to: f64, (low, high): (f64, f64)) -> Vec<ItemAction> {
        let id = self.item.id;
        let new = |at: f64| self.marker_at(at).is_none();
        let mut out: Vec<ItemAction> = [low, high]
            .into_iter()
            .filter(|at| new(*at))
            .map(|at| ItemAction::AddStretchMarker {
                id,
                marker: self.pin(at, at),
            })
            .collect();
        let position = (to - self.item.position) * self.item.rate;
        out.push(match self.marker_at(note) {
            Some(index) => ItemAction::SetStretchMarker {
                id,
                // Its index once the pin before it is in.
                index: index as u32 + u32::from(new(low)),
                marker: StretchMarker {
                    position,
                    ..self.item.stretch_markers[index]
                },
            },
            None => ItemAction::AddStretchMarker {
                id,
                marker: self.pin(to, note),
            },
        });
        out
    }
}

/// Where one of `item`'s markers is on the timeline.
fn place(item: &Item, marker: &StretchMarker) -> f64 {
    item.position + marker.position / item.rate
}

/// The marker of `items` nearest `at`, no further off than `near` seconds:
/// where it is on the timeline. One at an end of any of them can't be pulled.
pub fn marker_near(items: &[&Item], at: f64, near: f64) -> Option<f64> {
    let is = |a: f64, b: f64| (a - b).abs() <= SAME;
    items
        .iter()
        .filter(|item| !item.reversed)
        .flat_map(|item| {
            let inside = move |place: &f64| (item.position..item.end()).contains(place);
            item.stretch_markers.iter().map(move |marker| place(item, marker)).filter(inside)
        })
        .filter(|place| (place - at).abs() <= near)
        .filter(|place| !items.iter().any(|item| is(*place, item.position) || is(*place, item.end())))
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

/// What pulls the sound of `items` at `note` to `to` (both on the timeline),
/// as far as all of them give, each with what's done to it. Nothing for no
/// pull, nor where one that has the note can't be: they'd come apart.
#[must_use]
pub fn pulled<'a>(items: &[&'a Item], note: f64, to: f64) -> Vec<(&'a Item, Vec<ItemAction>)> {
    let recordings: Vec<&'a Item> = items.iter().copied().filter(|item| item.kind == audio_item::KIND).collect();
    let has = |item: &&'a Item| (item.position..item.end()).contains(&note);
    let Some(parts) = recordings
        .iter()
        .copied()
        .filter(has)
        .map(Part::of)
        .collect::<Option<Vec<Part<'a>>>>()
    else {
        return Vec::new();
    };
    // One that starts later or has ended isn't pulled, so the rest stay
    // with it while it plays.
    let ended = recordings.iter().map(|item| item.end()).filter(|end| *end <= note);
    let starts = recordings.iter().map(|item| item.position).filter(|start| *start > note);
    let beside = (ended.fold(f64::NEG_INFINITY, f64::max), starts.fold(f64::INFINITY, f64::min));
    let (low, high) = parts
        .iter()
        .map(|part| part.gives(note))
        .fold(beside, |a, b| (a.0.max(b.0), a.1.min(b.1)));
    // Right at an end, or on a marker, there's nothing to pull it from.
    if parts.is_empty() || note - low <= SAME || high - note <= SAME {
        return Vec::new();
    }
    let first = parts.iter().map(|part| low + part.least(low, note)).fold(low, f64::max);
    let last = parts.iter().map(|part| high - part.least(note, high)).fold(high, f64::min);
    // Past those already (an imported marker), it stays, or goes back.
    let to = to.clamp(first.min(note), last.max(note));
    if (to - note).abs() <= SAME {
        return Vec::new();
    }
    parts.iter().map(|part| (part.item, part.pulled(note, to, (low, high)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_item::AudioItem;
    use item::{ItemId, Items};
    use track::TrackId;

    fn all_after(were: &[Item], note: f64, to: f64) -> Vec<Item> {
        let mut items = Items::default();
        for item in were {
            items.apply_in_place(&ItemAction::AddItem { item: item.clone() }).unwrap();
        }
        let refs: Vec<&Item> = were.iter().collect();
        for (_, actions) in pulled(&refs, note, to) {
            for action in actions {
                items.apply_in_place(&action).unwrap();
            }
        }
        were.iter().map(|item| items.get(item.id).unwrap().clone()).collect()
    }

    fn after(item: &Item, note: f64, to: f64) -> Item {
        all_after(core::slice::from_ref(item), note, to).remove(0)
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

    /// Where `item`'s markers are on the timeline.
    fn places(item: &Item) -> Vec<f64> {
        item.stretch_markers.iter().map(|marker| place(item, marker)).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_note_goes_where_its_pulled_and_the_rest_stays() {
        for rate in [1.0, 0.8] {
            let was = take(rate);
            let now = after(&was, 12.0, 12.05);
            assert!(close(heard(&now, 12.05), heard(&was, 12.0)), "at rate {rate}");
            for far in [10.0, 11.7, 12.3, 13.9] {
                assert!(close(heard(&now, far), heard(&was, far)), "at {far}, rate {rate}");
            }
        }
    }

    #[test]
    fn pulled_again_its_the_same_marker_and_goes_back_all_the_way() {
        let once = after(&take(1.0), 12.0, 12.05);
        let twice = after(&once, 12.05, 11.98);
        assert_eq!(twice.stretch_markers.len(), 3);
        assert!(close(heard(&twice, 11.98), 7.0));
    }

    #[test]
    fn however_often_its_pulled_it_plays_at_double_speed_at_most() {
        for (to, furthest) in [(13.0, 12.125), (11.0, 11.875)] {
            let mut now = take(1.0);
            let mut note = 12.0;
            for _ in 0..4 {
                now = after(&now, note, to);
                note = places(&now)[1];
                assert!(close(note, furthest), "{note}");
            }
            let back = after(&now, note, 12.0);
            assert!(close(places(&back)[1], 12.0), "it isn't stuck there");
        }
    }

    #[test]
    fn mics_that_start_apart_are_pulled_to_the_same_place() {
        let (a, b) = (
            take(1.0),
            Item {
                id: ItemId(2),
                position: 9.5,
                offset: 4.5,
                ..take(1.0)
            },
        );
        let now = all_after(&[a.clone(), b.clone()], 10.1, 9.9);
        assert_eq!(places(&now[0]).len(), 3);
        for (one, other) in places(&now[0]).into_iter().zip(places(&now[1])) {
            assert!(close(one, other), "{one} and {other}");
        }
        assert!(close(places(&now[0])[1], 10.05), "as far as the shorter one gives");
        for at in [10.0, 10.02, 10.05, 10.2, 11.0] {
            assert!(close(heard(&now[0], at), heard(&now[1], at)), "together at {at}");
        }
    }

    #[test]
    fn a_mic_that_starts_after_the_note_isnt_left_behind() {
        let later = take(1.0);
        let sooner = Item {
            id: ItemId(2),
            position: 9.5,
            offset: 4.5,
            ..take(1.0)
        };
        let now = all_after(&[later, sooner], 9.9, 9.95);
        assert!(now[0].stretch_markers.is_empty());
        assert!(close(heard(&now[1], 9.95), 4.9));
        for at in [10.0, 10.05, 11.0] {
            assert!(close(heard(&now[0], at), heard(&now[1], at)), "together at {at}");
        }
    }

    #[test]
    fn a_marker_far_from_the_ones_beside_it_goes_back_all_the_way() {
        let marked = Item {
            stretch_markers: [1.5, 2.0, 2.5].map(|at| StretchMarker::new(at, 5.0 + at)).to_vec(),
            ..take(1.0)
        };
        let there = after(&marked, 12.0, 12.2);
        assert_eq!(places(&there), [11.5, places(&there)[1], 12.5]);
        let back = after(&there, places(&there)[1], 12.0);
        assert_eq!(back.stretch_markers.len(), 3);
        for at in [11.6, 11.95, 12.0, 12.3] {
            assert!(close(heard(&back, at), heard(&marked, at)), "at {at}");
        }
    }

    #[test]
    fn takes_that_start_elsewhere_in_their_recordings_arent_pulled() {
        let other = item::Take::new(comping::LaneId(2), 9.0, AudioItem::new("second.wav").to_data());
        let comped = Item {
            takes: alloc::vec![other],
            ..take(1.0)
        };
        assert!(pulled(&[&comped], 12.0, 12.1).is_empty());
    }

    #[test]
    fn a_marker_is_taken_by_how_near_it_is_and_one_out_of_the_item_never() {
        let mut now = after(&take(1.0), 12.0, 12.05);
        let near = |item: &Item, at, near| marker_near(&[item], at, near);
        assert!(near(&now, 12.07, 0.03).is_some_and(|at| close(at, 12.05)));
        assert_eq!(near(&now, 12.07, 0.01), None);
        now.length = 2.0;
        assert_eq!(near(&now, 12.04, 0.03), None, "cut off");
    }

    #[test]
    fn near_an_edge_the_sound_gives_only_up_to_it() {
        let now = after(&take(1.0), 10.1, 10.14);
        assert_eq!(now.stretch_markers[0], StretchMarker::new(0.0, 5.0));
        let backwards = Item {
            reversed: true,
            ..take(1.0)
        };
        assert!(pulled(&[&backwards], 12.0, 12.1).is_empty());
    }
}
