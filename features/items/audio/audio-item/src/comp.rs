//! How audio is cut by comping's segments: the audio kind's side of the
//! contract `comping` states. Pure, so the player and the arrangement view
//! draw and hear the same pieces.
//!
//! - [`take_pieces`]: one item through its own takes' comping (in its
//!   content seconds): each piece plays the chosen take's content.
//! - [`pieces`]: a track's items through the track's lanes' comping, after
//!   each item's takes: the audible pieces, as ordinary items the player
//!   already plays (position, length, offset, fades, the take's fields).
//! - [`flatten`]: a comp's pieces as new items on one lane.
//! - [`played`]: an item as the take heard in it, and [`with_data`]: that
//!   take's fields changed.
//!
//! **What a fade means for audio:** a crossfade centred on the area's
//! edge. A segment's piece reaches half its fade-in before the segment's
//! start and half its fade-out past its end, fading linearly across that
//! stretch, so two areas meeting with equal fades sum to unity across the
//! join. (The old engine played the items REAPER wrote onto the comp lane
//! under its lane play mask, `render/node.rs:350` at `6985ad98f`; REAPER
//! made their crossfades. There was no rule of its own to port, so this
//! one is chosen and stated here.) Where a piece's end is the item's own
//! end, the item's own fade is kept.

use alloc::vec::Vec;

use comping::{Comping, LaneId, Segment};
use item::{Fade, Item, ItemAction, ItemId, Items, KindData, Take};

/// `item` kept from `start` to `end` on the timeline, fading in and out
/// over `fade_in` and `fade_out` where those ends cut it (its own fades
/// where they don't), or nothing if it isn't there. Cut as a trim cuts it
/// ([`Item::cut_to`]).
fn cut(item: &Item, start: f64, end: f64, fade_in: f64, fade_out: f64) -> Option<Item> {
    let from = start.max(item.position);
    let to = end.min(item.end());
    if to <= from {
        return None;
    }
    let mut piece = item.clone();
    piece.cut_to(from, to);
    piece.fade_in = if start > item.position {
        Fade::linear(fade_in)
    } else {
        item.fade_in
    };
    piece.fade_out = if end < item.end() { Fade::linear(fade_out) } else { item.fade_out };
    // Both shortened alike when they don't fit what's left.
    let total = piece.fade_in.seconds + piece.fade_out.seconds;
    if total > piece.length {
        let scale = piece.length / total;
        // An item's fades must fit it, to the last bit: the first no longer
        // than the piece by a rounding, the second what's left. Their sum can
        // still round up when what's left is itself rounded up, and then by
        // no more than its own last place: one step down is enough.
        piece.fade_in.seconds = (piece.fade_in.seconds * scale).min(piece.length);
        piece.fade_out.seconds = piece.length - piece.fade_in.seconds;
        if piece.fade_in.seconds + piece.fade_out.seconds > piece.length {
            piece.fade_out.seconds = piece.fade_out.seconds.next_down().max(0.0);
        }
    }
    Some(piece)
}

/// The stretch a segment's piece covers: its range, reaching half of
/// each fade past it.
fn reach(segment: &Segment) -> (f64, f64) {
    (segment.start - segment.fade_in / 2.0, segment.end + segment.fade_out / 2.0)
}

/// `item` through its takes' comping: one piece per segment, each playing
/// the chosen take's content (its offset and fields) where the segment
/// says, in the item's content seconds. With no comping, the item as it
/// is; with a comping that chooses nothing, silence.
pub fn take_pieces(item: &Item, takes: Option<&Comping>) -> Vec<Item> {
    match takes {
        None => alloc::vec![item.clone()],
        Some(takes) => pieces_by_take(item, takes).into_iter().map(|(_, piece)| piece).collect(),
    }
}

/// [`take_pieces`], each with the take it plays.
pub fn pieces_by_take(item: &Item, takes: &Comping) -> Vec<(LaneId, Item)> {
    let mut pieces = Vec::new();
    for segment in takes.segments() {
        let (offset, data) = item.content(segment.lane);
        let as_take = Item {
            offset,
            data: data.clone(),
            takes: Vec::new(),
            ..item.clone()
        };
        let (start, end) = reach(&segment);
        let (start, end) = item.timeline_span(start, end);
        // Backwards, the segment's end is heard first.
        let (first, last) = if item.backwards() {
            (segment.fade_out, segment.fade_in)
        } else {
            (segment.fade_in, segment.fade_out)
        };
        let scale = 1.0 / item.rate;
        let piece = cut(&as_take, start, end, first * scale, last * scale);
        pieces.extend(piece.map(|piece| (segment.lane, piece)));
    }
    pieces
}

/// The take heard in `item`, when it has content of its own: of several
/// comped within it, the one heard longest (the first of two as long).
fn heard_take<'i>(item: &'i Item, takes: Option<&Comping>) -> Option<&'i Take> {
    let (from, to) = (item.offset, item.content_time(item.end()));
    let mut heard: Vec<(LaneId, f64)> = Vec::new();
    for segment in takes?.segments() {
        let seconds = segment.end.min(to) - segment.start.max(from);
        if seconds <= 0.0 {
            continue;
        }
        match heard.iter_mut().find(|(lane, _)| *lane == segment.lane) {
            Some((_, so_far)) => *so_far += seconds,
            None => heard.push((segment.lane, seconds)),
        }
    }
    let most = heard.into_iter().reduce(|most, next| if next.1 > most.1 { next } else { most })?;
    item.take(most.0)
}

/// The fields of the take heard in `item`: what's read of it, and what
/// [`with_data`] changes.
pub fn played_data<'i>(item: &'i Item, takes: Option<&Comping>) -> &'i KindData {
    heard_take(item, takes).map_or(&item.data, |take| &take.data)
}

/// `item` as the take heard in it, with no others.
pub fn played(item: &Item, takes: Option<&Comping>) -> Item {
    let mut played = item.clone();
    if let Some(take) = heard_take(item, takes) {
        played.offset = take.offset;
        played.data.clone_from(&take.data);
    }
    played.takes = Vec::new();
    played
}

/// `items`, each as the take heard in it ([`played`]).
pub fn played_items<'c>(items: &Items, takes: impl Fn(ItemId) -> Option<&'c Comping>) -> Items {
    if items.all().iter().all(|item| item.takes.is_empty()) {
        return items.clone();
    }
    Items::from_items(items.all().iter().map(|item| played(item, takes(item.id))))
}

/// What gives the take heard in `item` the fields `data`, and no other.
pub fn with_data(item: &Item, takes: Option<&Comping>, data: KindData) -> ItemAction {
    match heard_take(item, takes) {
        Some(take) => ItemAction::SetTake {
            id: item.id,
            take: Take { data, ..take.clone() },
        },
        None => ItemAction::SetItemData { id: item.id, data },
    }
}

/// What sounds of a track's `items`: each through its takes
/// (`takes(item)`, its own comping if it has one), then through the
/// track's `lanes`. An item on no lane always sounds; one on a lane sounds
/// where a segment of the track's choice takes that lane. With no lanes'
/// comping every item sounds, lane or not.
pub fn pieces<'i, 'c>(
    items: impl IntoIterator<Item = &'i Item>,
    lanes: Option<&Comping>,
    takes: impl Fn(ItemId) -> Option<&'c Comping>,
) -> Vec<Item> {
    let segments = lanes.map(Comping::segments);
    let mut pieces = Vec::new();
    for item in items {
        for piece in take_pieces(item, takes(item.id)) {
            match (&segments, piece.lane) {
                (Some(segments), Some(lane)) => {
                    for segment in segments.iter().filter(|segment| segment.lane == lane) {
                        let (start, end) = reach(segment);
                        pieces.extend(cut(&piece, start, end, segment.fade_in, segment.fade_out));
                    }
                }
                _ => pieces.push(piece),
            }
        }
    }
    pieces
}

/// [`pieces`] for a kind with nothing to cross over (notes): cut at each
/// area's own edge, so none is heard from both sides of one.
pub fn pieces_uncrossed<'i, 'c>(
    items: impl IntoIterator<Item = &'i Item>,
    lanes: Option<&Comping>,
    takes: impl Fn(ItemId) -> Option<&'c Comping>,
) -> Vec<Item> {
    let lanes = lanes.map(Comping::uncrossed);
    let mut pieces = Vec::new();
    for item in items {
        let takes = takes(item.id).map(Comping::uncrossed);
        pieces.extend(self::pieces([item], lanes.as_ref(), |_| takes.as_ref()));
    }
    pieces
}

/// The track's active comp made into ordinary items on `onto`: what
/// [`pieces`] gives for the items on lanes, each with a new id from `ids`,
/// on the new lane, with no takes. (The caller adds the lane and these
/// items as one step: flattening is one undo.)
pub fn flatten<'i, 'c>(
    items: impl IntoIterator<Item = &'i Item>,
    lanes: &Comping,
    takes: impl Fn(ItemId) -> Option<&'c Comping>,
    onto: LaneId,
    mut ids: impl FnMut() -> ItemId,
) -> Vec<Item> {
    let laned = items.into_iter().filter(|item| item.lane.is_some());
    pieces(laned, Some(lanes), takes)
        .into_iter()
        .map(|piece| Item {
            id: ids(),
            lane: Some(onto),
            takes: Vec::new(),
            ..piece
        })
        .collect()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec;

    use comping::{Area, Choice, Comp, CompId, Lane};
    use item::KindValue;
    use track::TrackId;

    use super::*;

    fn l(n: u64) -> LaneId {
        LaneId(n)
    }

    fn source(name: &str) -> KindData {
        [("source".into(), KindValue::Text(name.into()))].into_iter().collect()
    }

    /// An item on lane `lane` from 0 to 10 s playing `name` from its start.
    fn take(id: u64, lane: u64, name: &str) -> Item {
        Item {
            lane: Some(l(lane)),
            data: source(name),
            ..Item::new(ItemId(id), TrackId(1), "audio", 0.0, 10.0)
        }
    }

    /// Lanes 1 and 2; comp 1 takes lane 1 to 4 s and lane 2 after, with a
    /// 0.2 s crossfade at the join.
    fn comp() -> Comping {
        Comping::from_parts(
            [Lane::new(l(1), "1"), Lane::new(l(2), "2")],
            None,
            [Comp {
                areas: vec![
                    Area {
                        fade_out: 0.2,
                        ..Area::new(0.0, 4.0, l(1))
                    },
                    Area {
                        fade_in: 0.2,
                        ..Area::new(4.0, 10.0, l(2))
                    },
                ],
                ..Comp::new(CompId(1), "C1")
            }],
            Some(Choice::Comp(CompId(1))),
        )
    }

    fn none(_: ItemId) -> Option<&'static Comping> {
        None
    }

    /// (position, end, offset, fade in, fade out, source) for each piece.
    fn shape(pieces: &[Item]) -> Vec<(f64, f64, f64, f64, f64, KindValue)> {
        pieces
            .iter()
            .map(|piece| {
                (
                    piece.position,
                    piece.end(),
                    piece.offset,
                    piece.fade_in.seconds,
                    piece.fade_out.seconds,
                    piece.data["source"].clone(),
                )
            })
            .collect()
    }

    #[test]
    fn a_two_lane_comp_crossfades_across_the_join() {
        let items = [take(1, 1, "a"), take(2, 2, "b")];
        let comping = comp();
        let pieces = pieces(&items, Some(&comping), none);
        let a = KindValue::Text("a".into());
        let b = KindValue::Text("b".into());
        assert_eq!(shape(&pieces), [(0.0, 4.1, 0.0, 0.0, 0.2, a), (3.9, 10.0, 3.9, 0.2, 0.0, b)]);
    }

    #[test]
    fn a_lane_chosen_throughout_plays_its_items_whole_and_others_not_at_all() {
        let items = [take(1, 1, "a"), take(2, 2, "b")];
        let comping = comp().apply(&comping::CompingAction::PlayLane { lane: l(2) }).unwrap();
        let pieces = pieces(&items, Some(&comping), none);
        assert_eq!(pieces, [items[1].clone()]);
    }

    #[test]
    fn items_on_no_lane_or_on_a_track_without_lanes_always_sound() {
        let loose = Item {
            lane: None,
            ..take(3, 1, "c")
        };
        let comping = comp();
        assert_eq!(pieces([&loose], Some(&comping), none), std::slice::from_ref(&loose));
        let laned = take(1, 1, "a");
        assert_eq!(pieces([&laned], None, none), std::slice::from_ref(&laned));
        let nothing = comp().apply(&comping::CompingAction::SetActiveComp { id: None }).unwrap();
        assert!(pieces([&laned], Some(&nothing), none).is_empty(), "a choice of nothing is silence");
    }

    /// An item's takes are a comping of its own, in its content seconds: a
    /// take chosen throughout plays that take's content; a comp of takes
    /// cuts between them.
    #[test]
    fn an_item_plays_its_chosen_take() {
        let item = Item {
            offset: 1.0,
            position: 2.0,
            takes: vec![Take::new(l(8), 5.0, source("b"))],
            ..take(1, 1, "a")
        };
        let takes = Comping::from_parts([Lane::new(l(7), "own"), Lane::new(l(8), "b")], None, [], Some(Choice::Lane(l(8))));
        let played = take_pieces(&item, Some(&takes));
        assert_eq!(shape(&played), [(2.0, 12.0, 5.0, 0.0, 0.0, KindValue::Text("b".into()))]);
        let own = takes.apply(&comping::CompingAction::PlayLane { lane: l(7) }).unwrap();
        assert_eq!(
            shape(&take_pieces(&item, Some(&own))),
            [(2.0, 12.0, 1.0, 0.0, 0.0, KindValue::Text("a".into()))]
        );
        // A comp inside the item: its own content to 4 s into the content
        // (3 s on the timeline), then take b.
        let comped = Comping::from_parts(
            [Lane::new(l(7), "own"), Lane::new(l(8), "b")],
            None,
            [Comp {
                areas: vec![Area::new(0.0, 4.0, l(7)), Area::new(4.0, 20.0, l(8))],
                ..Comp::new(CompId(1), "c")
            }],
            Some(Choice::Comp(CompId(1))),
        );
        let cut = take_pieces(&item, Some(&comped));
        assert_eq!(
            shape(&cut),
            [
                (2.0, 5.0, 1.0, 0.0, 0.0, KindValue::Text("a".into())),
                (5.0, 12.0, 8.0, 0.0, 0.0, KindValue::Text("b".into()))
            ]
        );
    }

    /// What's done to an item's recording is done to the take that's heard.
    #[test]
    fn the_take_heard_is_the_one_read_and_changed() {
        let item = Item {
            offset: 1.0,
            takes: vec![Take::new(l(8), 5.0, source("b"))],
            ..take(1, 1, "a")
        };
        let lanes = || [Lane::new(l(7), "own"), Lane::new(l(8), "b")];
        let whole = |lane| Comping::from_parts(lanes(), None, [], Some(Choice::Lane(l(lane))));
        let heard = |takes: Option<&Comping>| {
            let played = played(&item, takes);
            assert_eq!(&played.data, played_data(&item, takes));
            (played.offset, played.data)
        };
        assert_eq!(heard(None), (1.0, source("a")));
        assert_eq!(heard(Some(&whole(7))), (1.0, source("a")), "its lane has no content of its own");
        assert_eq!(heard(Some(&whole(8))), (5.0, source("b")));

        let done = |takes: Option<&Comping>| {
            let items = Items::from_items([item.clone()]);
            let after = items.apply(&with_data(&item, takes, source("new"))).unwrap();
            let after = after.get(item.id).unwrap().clone();
            (after.data, after.takes[0].clone())
        };
        assert_eq!(done(None), (source("new"), item.takes[0].clone()));
        assert_eq!(done(Some(&whole(8))), (source("a"), Take::new(l(8), 5.0, source("new"))));

        // Comped within: 1 s to 4 s of its own content, then 7 s of b.
        let comped = Comping::from_parts(
            lanes(),
            None,
            [Comp {
                areas: vec![Area::new(0.0, 4.0, l(7)), Area::new(4.0, 20.0, l(8))],
                ..Comp::new(CompId(1), "c")
            }],
            Some(Choice::Comp(CompId(1))),
        );
        assert_eq!(heard(Some(&comped)).1, source("b"), "the one heard longest");
        let all = played_items(&Items::from_items([item.clone()]), |_| Some(&comped));
        assert_eq!(all.get(item.id).unwrap().data, source("b"));
    }

    #[test]
    fn an_item_s_own_fades_stay_where_its_ends_are_and_cut_fades_fit() {
        let item = Item {
            fade_in: Fade::linear(1.0),
            fade_out: Fade::linear(1.0),
            ..take(1, 1, "a")
        };
        let comping = comp();
        let first = pieces([&item], Some(&comping), none);
        assert_eq!((first[0].fade_in.seconds, first[0].fade_out.seconds), (1.0, 0.2));
        let tiny = Comping::from_parts(
            [Lane::new(l(1), "1")],
            None,
            [Comp {
                areas: vec![Area {
                    fade_in: 0.1,
                    fade_out: 0.1,
                    ..Area::new(5.0, 5.1, l(1))
                }],
                ..Comp::new(CompId(1), "c")
            }],
            Some(Choice::Comp(CompId(1))),
        );
        let piece = &pieces([&item], Some(&tiny), none)[0];
        assert!(
            piece.fade_in.seconds + piece.fade_out.seconds <= piece.length && piece.is_valid(),
            "they fit, as an item's must"
        );
        // The item's own second-long fade on a piece shorter than it.
        for end in [0.3, 0.7, 0.9] {
            let start = Comping::from_parts(
                [Lane::new(l(1), "1")],
                None,
                [Comp {
                    areas: vec![Area {
                        fade_out: 0.1,
                        ..Area::new(0.0, end, l(1))
                    }],
                    ..Comp::new(CompId(1), "c")
                }],
                Some(Choice::Comp(CompId(1))),
            );
            let piece = &pieces([&item], Some(&start), none)[0];
            assert!(piece.is_valid(), "to {end}: {piece:?}");
            assert!(
                (piece.fade_in.seconds / piece.fade_out.seconds - 10.0).abs() < 1e-6,
                "each shortened alike"
            );
        }
    }

    /// A fade shortened to the whole of a piece, nothing at the other end:
    /// `0.14 * (0.11 / 0.14)` is a rounding more than 0.11. And many more
    /// lengths and fades, none left longer than its piece.
    #[test]
    fn a_fade_as_long_as_its_piece_fits_it_whatever_the_rounding() {
        let cut_to = |length: f64, fade_in: f64, fade_out: f64| {
            let item = Item {
                fade_in: Fade::linear(fade_in),
                ..take(1, 1, "a")
            };
            cut(&item, 0.0, length, 0.0, fade_out).expect("a piece")
        };
        let piece = cut_to(0.11, 0.14, 0.0);
        assert_eq!((piece.fade_in.seconds, piece.fade_out.seconds), (0.11, 0.0));
        for n in 1..=2_000 {
            let n = f64::from(n);
            let (length, fade_in, fade_out) = (n * 0.001_3, n * 0.001_7, (n * 0.37) % 0.9);
            let piece = cut_to(length, fade_in, fade_out);
            assert!(piece.is_valid(), "{length} {fade_in} {fade_out}: {piece:?}");
        }
    }

    /// A piece is the item trimmed to it: its content, its stretch markers
    /// and its snap offset where the trim leaves them, so a stretched take
    /// sounds in a comp as it does alone, and a piece can be kept as an item.
    #[test]
    fn a_piece_holds_what_the_item_trimmed_to_it_holds() {
        use item::{ItemAction, Items, StretchMarker};
        for snap_offset in [0.0, 1.0, 4.5, 9.0] {
            let item = Item {
                position: 2.0,
                offset: 1.0,
                rate: 1.5,
                snap_offset,
                stretch_markers: vec![StretchMarker::new(0.0, 1.0), StretchMarker::new(6.0, 8.0)],
                ..take(1, 1, "a")
            };
            let comping = Comping::from_parts(
                [Lane::new(l(1), "1")],
                None,
                [Comp {
                    areas: vec![Area::new(5.0, 8.0, l(1))],
                    ..Comp::new(CompId(1), "c")
                }],
                Some(Choice::Comp(CompId(1))),
            );
            let piece = &pieces([&item], Some(&comping), none)[0];
            let trim = ItemAction::TrimItem {
                id: item.id,
                start: 5.0,
                end: 8.0,
            };
            let items = Items::from_items([item]);
            let trimmed = items.apply(&trim).expect("trims").get(ItemId(1)).cloned();
            assert_eq!(Some(piece), trimmed.as_ref(), "snapping at {snap_offset}");
        }
    }

    #[test]
    fn flatten_makes_the_comp_ordinary_items_on_one_lane() {
        let items = [
            take(1, 1, "a"),
            take(2, 2, "b"),
            Item {
                lane: None,
                ..take(3, 1, "c")
            },
        ];
        let mut next = 100;
        let flat = flatten(&items, &comp(), none, l(9), || {
            next += 1;
            ItemId(next)
        });
        assert_eq!(
            flat.iter().map(|item| (item.id.0, item.lane)).collect::<Vec<_>>(),
            [(101, Some(l(9))), (102, Some(l(9)))]
        );
        assert_eq!(flat[1].data["source"], KindValue::Text("b".into()));
        let comping = comp();
        let heard = pieces(&items[..2], Some(&comping), none);
        assert_eq!(shape(&flat), shape(&heard), "the same pieces the comp plays");
    }

    /// A take's piece plays what the whole take would there, backwards too,
    /// and the takes are the ones chosen for that content.
    #[test]
    fn the_takes_of_an_item_that_plays_backwards_are_heard_where_their_content_is() {
        use crate::warp::Warp;
        let whole = Item {
            position: 2.0,
            offset: 1.0,
            rate: 2.0,
            reversed: true,
            takes: vec![item::Take::new(l(2), 30.0, Default::default())],
            ..take(1, 1, "a")
        };
        // To 9 s of its content its own, then the other take: played last first.
        let comping = Comping::from_parts(
            [Lane::new(l(1), "own"), Lane::new(l(2), "other")],
            None,
            [Comp {
                areas: vec![
                    Area {
                        fade_out: 0.4,
                        ..Area::new(0.0, 9.0, l(1))
                    },
                    Area {
                        fade_in: 0.4,
                        ..Area::new(9.0, 40.0, l(2))
                    },
                ],
                ..Comp::new(CompId(1), "c")
            }],
            Some(Choice::Comp(CompId(1))),
        );
        let heard = take_pieces(&whole, Some(&comping));
        assert_eq!(heard.len(), 2);
        // 10 s of timeline, 4 of them before the change: 21 s down to 9.
        let join = whole.end() - (9.0 - whole.offset) / whole.rate;
        for piece in &heard {
            let other = piece.position < join - 1.0;
            let as_whole = Item {
                offset: if other { 30.0 } else { 1.0 },
                ..whole.clone()
            };
            for t in [piece.position, piece.end()] {
                let (is, was) = (Warp::of(piece).at(t - piece.position), Warp::of(&as_whole).at(t - whole.position));
                assert!((is - was).abs() < 1e-9, "at {t}: {is}, was {was}");
            }
            // The crossfade is at the join, whichever way it's played.
            let fades = (piece.fade_in.seconds, piece.fade_out.seconds);
            assert_eq!(fades, if other { (0.0, 0.2) } else { (0.2, 0.0) });
        }
    }
}
