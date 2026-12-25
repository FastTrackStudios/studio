//! The old `hit_place.rs` and `edit_revert.rs` tests (`6985ad98f`), their
//! fixtures and expected numbers unchanged. The old ones read the engine's
//! `ItemOp`s; these apply the returned item actions by `item`'s own rule
//! and read the items that result. Where an old test read stretch markers,
//! a stretched copy is now one item per marker span: the helper
//! [`rendered`] joins the items one old item became (contiguous on the
//! timeline and in the recording) back into one, with its slowest and
//! fastest span rate, so the old expectations read as they were.

mod cutting;
mod gaps;

use audio_item::AudioItem;
use comping::LaneId;
use editing::render::{Joins, Piece, TrackLanes};
use item::{Item, ItemAction, ItemId, Items, KindData, KindValue};
use track::TrackId;

use crate::render::render;
use crate::revert::{holds, restore};
use crate::takes::{SOURCE, takes_of};

const TRACK: TrackId = TrackId(1);

/// An audio item playing `file` at `at` for `length`, from `offset` into it.
fn slice_on(track: TrackId, id: u64, file: &str, (at, length, offset): (f64, f64, f64)) -> Item {
    let mut item = Item::new(ItemId(id), track, "audio", at, length);
    item.offset = offset;
    item.data = KindData::from([(SOURCE.to_owned(), KindValue::Text(file.to_owned()))]);
    item
}

fn slice(id: u64, file: &str, place: (f64, f64, f64)) -> Item {
    slice_on(TRACK, id, file, place)
}

/// New ids from 1000 up.
fn ids() -> impl FnMut() -> ItemId {
    let mut next = 1000;
    move || {
        next += 1;
        ItemId(next)
    }
}

/// The items after `actions`, applied in order by `item`'s rule.
fn applied(start: &[Item], actions: &[ItemAction]) -> Items {
    actions.iter().fold(Items::from_items(start.iter().cloned()), |items, action| {
        items.apply(action).unwrap_or_else(|e| panic!("{action:?}: {e}"))
    })
}

/// The items the actions place (add or trim), in the order they first
/// place them — the old `ItemOp::Place`s' order — as they end up.
fn places(start: &[Item], actions: &[ItemAction]) -> Vec<Item> {
    let items = applied(start, actions);
    let mut order: Vec<ItemId> = Vec::new();
    for action in actions {
        let id = match action {
            ItemAction::AddItem { item } => item.id,
            ItemAction::TrimItem { id, .. } => *id,
            _ => continue,
        };
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order.into_iter().filter_map(|id| items.get(id).cloned()).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

// ── hit_place.rs ────────────────────────────────────────────────────────

#[test]
fn a_comps_takes_are_its_items_one_file_at_one_alignment_joined() {
    let comp = [
        slice(1, "t1.wav", (0.0, 2.0, 10.0)),
        // The same take split, played on at the same alignment.
        slice(2, "t1.wav", (2.0, 1.0, 12.0)),
        // Another take.
        slice(3, "t2.wav", (2.99, 2.0, 3.0)),
        // The first take again, elsewhere in it.
        slice(4, "t1.wav", (4.99, 1.0, 40.0)),
    ];
    let takes = takes_of(&comp);
    let spans: Vec<(f64, f64)> = takes.iter().map(|t| (t.from, t.to)).collect();
    assert_eq!(spans, vec![(0.0, 3.0), (2.99, 4.99), (4.99, 5.99)]);
}

fn lanes(source: Vec<Item>) -> TrackLanes {
    TrackLanes {
        track: TRACK,
        edit_lane: LaneId(1),
        edit: Vec::new(),
        source,
        guide: Vec::new(),
        ridden: Default::default(),
    }
}

#[test]
fn a_fill_is_rendered_as_the_algorithm_says_on_every_mic() {
    // The kick's piece stretched over its last 216 ms only; the snare's
    // crossfading over it for 4 ms, starting where it says.
    let lanes = lanes(vec![slice(1, "t1.wav", (0.0, 3.0, 0.0))]);
    let pieces = [
        Piece {
            start: 0.995,
            end: 1.295,
            shift: 0.0,
            drawn_to: Some(1.349),
            drawn_from: Some(1.079),
            crossfade: None,
        },
        Piece {
            start: 1.345,
            end: 2.0,
            shift: 0.33,
            drawn_to: None,
            drawn_from: None,
            crossfade: Some(0.004),
        },
    ];
    let joins = Joins { crossfade: 0.004 };
    let actions = render(&lanes, &pieces, (0.995, 2.0), joins, &mut ids());
    let items = places(&lanes.source, &actions);
    // The kick, as the old single item with 3 markers: [0, 0.995],
    // [0.084, 1.079], [0.354, 1.295] — now an item as recorded up to the
    // stretch and one drawn after it.
    let [kick, drawn, snare] = items.as_slice() else {
        panic!("{items:?}")
    };
    // Placed from its start, as long as it now sounds.
    assert!(near(kick.position, 0.995) && near(drawn.end() - kick.position, 1.349 - 0.995));
    // The snare: from where it says, not a crossfade earlier.
    assert!(near(snare.position, 1.345) && near(snare.offset, 1.345 - 0.33));
    // As recorded up to the stretch, then its last span drawn at 0.8.
    assert!(near(kick.rate, 1.0));
    assert!(near(drawn.position - kick.position, 1.079 - 0.995));
    assert!(near(drawn.offset, 0.995 + (1.079 - 0.995)));
    assert!(near(drawn.rate, (1.295 - 1.079) / (1.349 - 1.079)));
    // The recording plays on 5 ms into the stretch, the two crossfaded: a
    // stretch starting bare is a click.
    assert!(near(kick.end() - drawn.position, 0.005), "{kick:?}");
    assert!(near(kick.fade_out.seconds, 0.005) && near(drawn.fade_in.seconds, 0.005));
    // The old fades: the kick's out and the snare's in, each 4 ms.
    assert!(near(drawn.fade_out.seconds, 0.004) && near(snare.fade_in.seconds, 0.004));
}

#[test]
fn a_drawn_copy_keeps_in_phase_with_the_guide_playing_beside_it() {
    // The mic's file starts 1 s into the song's, the overheads' at 1.5 s.
    let mut lanes = lanes(vec![slice(1, "tom.wav", (0.0, 3.0, 1.0))]);
    lanes.guide = vec![slice_on(TrackId(9), 2, "over.wav", (0.0, 3.0, 1.5))];
    let piece = Piece {
        start: 1.0,
        end: 1.3,
        shift: 0.0,
        drawn_to: Some(1.35),
        drawn_from: Some(1.08),
        crossfade: None,
    };
    let items = places(&lanes.source, &render(&lanes, &[piece], (1.0, 1.35), Joins::default(), &mut ids()));
    let guides: Vec<Option<audio_item::Guide>> = items.iter().map(|i| AudioItem::from_data(&i.data).expect("audio").guide).collect();
    let [None, Some(guide)] = guides.as_slice() else {
        panic!("only the drawn part: {guides:?}")
    };
    assert_eq!(guide.source.0, "over.wav");
    assert!(near(guide.later, 0.5), "{guide:?}");
}

/// One item a render placed, as the old engine wrote it: where, how long,
/// from where in its file, how much of the recording it plays, and the
/// slowest and fastest of its stretch (1 unstretched). The items one old
/// item became follow one another on the timeline and in the recording.
#[derive(Debug)]
struct Rendered {
    at: f64,
    length: f64,
    offset: f64,
    natural: f64,
    slowest: f64,
    fastest: f64,
}

fn rendered(items: &[Item]) -> Vec<Rendered> {
    let mut out: Vec<Rendered> = Vec::new();
    let mut last: Option<&Item> = None;
    for item in items {
        // One copy's spans sound together for the crossfade between them.
        let over = last.map_or(0.0, |l| (l.end() - item.position).max(0.0));
        let content = item.length * item.rate;
        let joins_last = last.is_some_and(|l| {
            near(over, if over > 0.0 { item.fade_in.seconds } else { 0.0 })
                && item.position <= l.end() + 1e-9
                && near(l.offset + (item.position - l.position) * l.rate, item.offset)
                && l.data == item.data
        });
        match out.last_mut() {
            Some(r) if joins_last => {
                r.length += item.length - over;
                r.natural += content - over * last.map_or(1.0, |l| l.rate);
                r.slowest = r.slowest.min(item.rate);
                r.fastest = r.fastest.max(item.rate);
            }
            _ => out.push(Rendered {
                at: item.position,
                length: item.length,
                offset: item.offset,
                natural: content,
                slowest: item.rate.min(1.0),
                fastest: item.rate.max(0.0),
            }),
        }
        last = Some(item);
    }
    out
}

#[test]
fn a_stretch_across_a_take_switch_is_drawn_at_its_one_rate() {
    // Unbreakable, 253.59 (DRUMS_APPLY with daw.edit 0.3.2): the kick
    // before the gap is from take 420134, the snare after from 078d8b;
    // the comp switches at 253.500. The piece before is drawn from
    // 253.510 (timeline) at 0.615 to 253.5619 — across the switch, at
    // 253.5415 as it plays. Only the last COMP item, 0.4 ms of it, was
    // stretched: drawn over 20.4 ms, it played at 0.019. Each item
    // under the drawn span now plays at the piece's rate, one after
    // the other, the last reaching where the piece is drawn to.
    let lanes = lanes(vec![
        slice(1, "420134.wav", (250.0, 3.5, 10.0)),
        slice(2, "078d8b.wav", (253.5, 6.0, 20.0)),
    ]);
    let drawn = Piece {
        start: 253.4763,
        end: 253.5419,
        shift: 0.0415,
        drawn_to: Some(253.5619),
        drawn_from: Some(253.51),
        crossfade: Some(0.01),
    };
    let pieces = [
        drawn,
        Piece {
            start: 253.5569,
            end: 253.6825,
            shift: 0.0884,
            drawn_to: None,
            drawn_from: None,
            crossfade: Some(0.005),
        },
    ];
    let joins = Joins { crossfade: 0.005 };
    let actions = render(&lanes, &pieces, (253.4763, 253.6825), joins, &mut ids());
    let planned = (drawn.end - 253.51) / (253.5619 - 253.51);
    let rendered = rendered(&places(&lanes.source, &actions));
    // The drawn piece is two items, one each side of the switch (and
    // the snare's, reaching back through the comp's switch, two).
    assert_eq!(rendered.len(), 4, "{rendered:?}");
    let (first, second) = (&rendered[0], &rendered[1]);
    // As recorded up to the stretch, then at the piece's rate, on both.
    assert!(near(first.slowest, planned), "{first:?}");
    assert!(near(second.slowest, planned), "{second:?}");
    assert!(second.fastest <= planned + 1e-9, "{second:?}");
    // One after the other, the second ending at the piece's reach.
    assert!(near(first.at + first.length, second.at), "{rendered:?}");
    assert!(near(second.at + second.length, 253.5619), "{rendered:?}");
    // From the take it was recorded in: the first from 420134 up to the
    // switch, the second from 078d8b.
    assert!(near(first.offset + first.natural, 10.0 + 3.5), "{first:?}");
    assert!(near(second.offset, 20.0), "{second:?}");
}

#[test]
fn every_piece_renders_at_the_rate_its_fill_planned_on_every_mic() {
    // Pieces drawn inside one COMP item, across a take switch, and
    // across two: each item's rendered rate is its piece's planned one,
    // on every mic (each mic its own COMP lane, the same takes).
    let joins = Joins { crossfade: 0.005 };
    for switches in [vec![], vec![1.03], vec![1.02, 1.04]] {
        for mic in 0..3_u8 {
            let mut cuts = vec![0.0];
            cuts.extend(&switches);
            cuts.push(3.0);
            let comp: Vec<Item> = cuts
                .windows(2)
                .enumerate()
                .map(|(k, w)| {
                    let file = format!("mic{mic}-take{k}.wav");
                    slice(u64::from(mic) * 10 + k as u64 + 1, &file, (w[0], w[1] - w[0], w[0]))
                })
                .collect();
            let lanes = lanes(comp);
            let drawn = Piece {
                start: 0.995,
                end: 1.055,
                shift: 0.0,
                drawn_to: Some(1.105),
                drawn_from: Some(1.01),
                crossfade: None,
            };
            let next = Piece {
                start: 1.1,
                end: 2.0,
                shift: 0.05,
                drawn_to: None,
                drawn_from: None,
                crossfade: Some(0.005),
            };
            let actions = render(&lanes, &[drawn, next], (0.995, 2.0), joins, &mut ids());
            let planned = (1.055 - 1.01) / (1.105 - 1.01);
            let items = rendered(&places(&lanes.source, &actions));
            let drawn_items = &items[..=switches.len()];
            for r in drawn_items {
                if r.at + r.length > 1.01 + 1e-9 {
                    assert!((r.slowest - planned).abs() < 1e-9, "{switches:?}: {r:?}");
                }
            }
            let last = drawn_items.last().expect("an item");
            assert!((last.at + last.length - 1.105).abs() < 1e-9, "{items:?}");
            for w in drawn_items.windows(2) {
                assert!((w[0].at + w[0].length - w[1].at).abs() < 1e-9, "{items:?}");
            }
        }
    }
}

// ── edit_revert.rs ──────────────────────────────────────────────────────

fn kick(id: u64, at: f64, length: f64, offset: f64) -> Item {
    slice(id, "kick.wav", (at, length, offset))
}

#[test]
fn one_edit_slice_over_the_stretch_is_trimmed_either_side_and_the_comp_copied_in() {
    // The EDIT lane: one slice 0..10 slipped 20 ms (its offset says so).
    let edit = [kick(1, 0.0, 10.0, 0.02)];
    let comp = [kick(2, 0.0, 10.0, 0.0)];
    let made = restore(&edit, &comp, LaneId(3), (4.0, 6.0), 0.01, &mut ids());
    assert_eq!(made.cleared, 1);
    assert_eq!(made.copied, 1);
    assert_eq!(made.crossfades, 2);
    let start: Vec<Item> = edit.iter().chain(&comp).cloned().collect();
    let p: Vec<(f64, f64, f64)> = places(&start, &made.actions)
        .iter()
        .map(|i| (i.position, i.length, i.offset))
        .collect();
    // The rest after, from 6 − 10 ms; the head before, to 4 + 10 ms;
    // the comp's copy over 4..6, as recorded.
    assert!((p[0].0 - 5.99).abs() < 1e-9 && (p[0].2 - (0.02 + 5.99)).abs() < 1e-9, "{p:?}");
    assert!((p[1].0 - 0.0).abs() < 1e-9 && (p[1].1 - 4.01).abs() < 1e-9, "{p:?}");
    assert!((p[2].0 - 4.0).abs() < 1e-9 && (p[2].1 - 2.0).abs() < 1e-9 && (p[2].2 - 4.0).abs() < 1e-9);
    assert!(
        made.actions
            .iter()
            .any(|a| matches!(a, ItemAction::AddItem { item } if item.lane == Some(LaneId(3))))
    );
}

#[test]
fn slices_inside_the_stretch_are_taken_out_and_those_outside_left() {
    let before = ItemId(1);
    let edit = [
        kick(1, 0.0, 3.0, 0.0),
        kick(2, 4.2, 0.5, 4.2),
        kick(3, 4.7, 1.0, 4.71),
        kick(4, 7.0, 2.0, 7.0),
    ];
    let comp = [kick(5, 0.0, 10.0, 0.0)];
    let made = restore(&edit, &comp, LaneId(1), (4.0, 6.0), 0.01, &mut ids());
    let deleted = made.actions.iter().filter(|a| matches!(a, ItemAction::RemoveItem { .. })).count();
    assert_eq!(deleted, 2);
    assert_eq!(made.cleared, 2);
    // Nothing outside met: the copy keeps the comp's joins, no crossfade.
    assert_eq!(made.crossfades, 0);
    let touches = |a: &ItemAction| match a {
        ItemAction::AddItem { item } => item.id == before,
        ItemAction::RemoveItem { id } | ItemAction::TrimItem { id, .. } | ItemAction::SetFades { id, .. } => *id == before,
        _ => false,
    };
    assert!(!made.actions.iter().any(touches));
}

#[test]
fn a_revert_lays_no_zone_unless_asked() {
    assert!(!holds(None), "no zone by default");
    assert!(!holds(Some(false)));
    assert!(holds(Some(true)));
}

#[test]
fn nothing_on_the_comp_there_copies_nothing() {
    let made = restore(&[], &[kick(1, 20.0, 1.0, 0.0)], LaneId(1), (4.0, 6.0), 0.01, &mut ids());
    assert!(made.actions.is_empty());
}

// ── new: nothing here knows a drum ──────────────────────────────────────

/// Two tracks of a plain click, named for nothing in particular, cut by the
/// same pieces (one moved later, one drawn to meet it): both come out cut
/// identically, the same positions, lengths, offsets and rates.
#[test]
fn two_click_tracks_of_a_group_are_cut_alike_with_no_class_or_name_in_sight() {
    let pieces = [
        Piece {
            start: 0.0,
            end: 0.6,
            shift: 0.0,
            drawn_to: Some(0.62),
            drawn_from: Some(0.3),
            crossfade: None,
        },
        Piece {
            start: 0.615,
            end: 2.0,
            shift: 0.02,
            drawn_to: None,
            drawn_from: None,
            crossfade: Some(0.004),
        },
    ];
    let cut = |track: TrackId, file: &str| {
        let source = vec![slice_on(track, u64::from(track.0 as u8) * 100, file, (0.0, 4.0, 1.5))];
        let edit = vec![{
            let mut copy = slice_on(track, u64::from(track.0 as u8) * 100 + 1, file, (0.0, 4.0, 1.5));
            copy.lane = Some(LaneId(2));
            copy
        }];
        let lanes = TrackLanes {
            track,
            edit_lane: LaneId(2),
            edit: edit.clone(),
            source: source.clone(),
            guide: Vec::new(),
            ridden: Default::default(),
        };
        let actions = render(&lanes, &pieces, (0.0, 2.0), Joins::default(), &mut ids());
        let start: Vec<Item> = source.into_iter().chain(edit).collect();
        let mut on_lane: Vec<(f64, f64, f64, f64)> = applied(&start, &actions)
            .on(track)
            .filter(|i| i.lane == Some(LaneId(2)))
            .map(|i| (i.position, i.length, i.offset, i.rate))
            .collect();
        on_lane.sort_by(|a, b| a.0.total_cmp(&b.0));
        on_lane
    };
    let a = cut(TrackId(7), "click a.wav");
    let b = cut(TrackId(8), "room left.wav");
    assert_eq!(a, b);
    // The moved piece plays 20 ms later, from where it was recorded, and
    // what is after the span is still there.
    assert!(a.iter().any(|(at, _, offset, _)| near(*at, 0.615) && near(*offset, 1.5 + 0.595)));
    assert!(a.iter().any(|(at, _, _, _)| near(*at, 2.0)));
    assert!(a.iter().any(|(_, _, _, rate)| *rate < 1.0));
}

#[test]
fn a_mic_already_in_many_items_is_cut_into_items_its_rule_takes() {
    // Items end to end, some shorter than two crossfades, as a sampler's
    // trigger track is left; the pieces' edges fall on, and just beside,
    // their joins.
    let (mut at, mut source) = (0.0, Vec::new());
    for k in 0..40_u32 {
        let length = 0.007 + 0.013 * f64::from(k % 7) + 0.000_1 * f64::from(k * k % 11) / 3.0;
        source.push(slice(u64::from(k) + 1, "t1.wav", (at, length, at)));
        at += length;
    }
    let lanes = lanes(source.clone());
    let edges: Vec<f64> = (0..20)
        .map(|k| source[2 * k].position + if k % 3 == 0 { 1e-13 } else { 0.0 })
        .chain([at])
        .collect();
    let pieces: Vec<Piece> = edges
        .windows(2)
        .map(|w| Piece {
            start: w[0],
            end: w[1],
            shift: 0.0,
            drawn_to: None,
            drawn_from: None,
            crossfade: None,
        })
        .collect();
    for crossfade in [0.003, 0.004, 0.010, 0.017] {
        for action in render(&lanes, &pieces, (0.0, at), Joins { crossfade }, &mut ids()) {
            let ItemAction::AddItem { item } = action else { continue };
            assert!(item.is_valid(), "{item:?}");
            assert!(item.length > 1e-6, "a sliver: {item:?}");
        }
    }
}

/// Two mics cut at 2 and 4 s, the first the overheads.
fn cut_kit() -> Vec<Vec<Item>> {
    [(1, 10, "oh.wav"), (2, 20, "kick.wav")]
        .iter()
        .map(|(track, id, file)| {
            [(0.0, 2.0), (2.0, 2.0), (4.0, 6.0)]
                .iter()
                .zip(0..)
                .map(|((at, length), n)| slice_on(TrackId(*track), id + n, file, (*at, *length, at + 1.0)))
                .collect()
        })
        .collect()
}

/// Both mics' gaps filled: `(from, to, the recording heard at from, rate)`
/// of each slice, the same on both.
fn filled_kit(kit: &[Vec<Item>]) -> (Vec<(f64, f64, f64, f64)>, Vec<Vec<Item>>) {
    use crate::seams::{filled, gaps};
    let mics: Vec<&[Item]> = kit.iter().map(Vec::as_slice).collect();
    let mut next = 100;
    let mut new_id = || {
        next += 1;
        ItemId(next)
    };
    let actions = filled(&mics, &[0.5, 1.4, 4.2], &gaps(&mics, (0.0, 10.0)), 0, &mut new_id);
    let all = applied(&kit.concat(), &actions);
    let on: Vec<Vec<Item>> = [1, 2]
        .iter()
        .map(|track| {
            let mut on: Vec<Item> = all.on(TrackId(*track)).cloned().collect();
            on.sort_by(|a, b| a.position.total_cmp(&b.position));
            on
        })
        .collect();
    let round = |it: f64| (it * 1e6).round() / 1e6;
    let shape = |items: &[Item]| {
        items
            .iter()
            .map(|i| (round(i.position), round(i.end()), round(i.offset), round(i.rate)))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&on[0]), shape(&on[1]), "every mic alike");
    (shape(&on[0]), on)
}

#[test]
fn a_gap_is_reached_back_over_or_rung_over_or_played_on_and_no_hit_moves() {
    let from = |start: f64| {
        let mut kit = cut_kit();
        for items in &mut kit {
            let late = start - items[1].position;
            items[1].position += late;
            items[1].offset += late;
            items[1].length -= late;
        }
        kit
    };
    assert_eq!(filled_kit(&from(2.05)).0[..2], [(0.0, 2.004, 1.0, 1.0), (2.0, 4.0, 3.0, 1.0)]);

    // Only what rings after the last hit is drawn out: none before it moves.
    let (shape, on) = filled_kit(&from(2.4));
    assert_eq!(shape.len(), 4);
    assert_eq!((shape[0].1, shape[0].3), (1.434, 1.0), "{shape:?}");
    assert!(
        (shape[1].0, shape[1].1) == (1.43, 2.404) && shape[1].3 > 0.5 && shape[1].3 < 1.0,
        "{shape:?}"
    );
    // And drawn out on every mic by the phases of the first.
    for mic in &on {
        let drawn = audio_item::AudioItem::from_data(&mic[1].data).expect("audio");
        let guide = drawn.guide.expect("kept in phase");
        assert_eq!((guide.source.0.as_str(), guide.later), ("oh.wav", 0.0));
        assert!(mic[1].preserve_pitch);
    }

    // The middle one gone: too long to draw a ring over, so the first plays
    // on as it was recorded.
    let mut gone = cut_kit();
    gone.iter_mut().for_each(|items| drop(items.remove(1)));
    assert_eq!(filled_kit(&gone).0, [(0.0, 4.004, 1.0, 1.0), (4.0, 10.0, 5.0, 1.0)]);
}
