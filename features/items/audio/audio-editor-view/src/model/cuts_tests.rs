//! The audio's own edits, on two mics of a kit: 10 s recorded, cut at 2 and 4.

use item::{Item, ItemAction, ItemId, Items};
use track::TrackId;

use crate::model::cuts::{Edge, Ids, edge, faded, filled, removed, sliced, slipped, trimmed};

const MICS: [TrackId; 2] = [TrackId(1), TrackId(2)];

fn kit() -> Items {
    let piece = |id: u64, track: TrackId, from: f64, to: f64| Item { offset: from + 1.0, ..Item::new(ItemId(id), track, audio_item::KIND, from, to - from) };
    Items::from_items(MICS.iter().zip([10, 20]).flat_map(|(track, id)| [piece(id, *track, 0.0, 2.0), piece(id + 1, *track, 2.0, 4.0), piece(id + 2, *track, 4.0, 10.0)]))
}

fn on(items: &Items) -> Vec<Vec<Item>> {
    MICS.iter()
        .map(|track| {
            let mut on: Vec<Item> = items.on(*track).cloned().collect();
            on.sort_by(|a, b| a.position.total_cmp(&b.position));
            on
        })
        .collect()
}

/// `items` after what `edit` makes of them, each step allowed; and the two
/// mics still cut alike: the same edges, fades, and moments of the recording.
fn after(items: &Items, edit: impl Fn(&[&[Item]], &mut Ids) -> Vec<ItemAction>) -> Items {
    let mics = on(items);
    let actions = edit(&mics.iter().map(Vec::as_slice).collect::<Vec<_>>(), &mut Ids::after(items));
    let mut out = items.clone();
    for action in &actions {
        out.apply_in_place(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    let shape = |item: &Item| [item.position, item.length, item.offset, item.rate, item.fade_in.seconds, item.fade_out.seconds].map(|it| (it * 1e9).round());
    let [a, b] = [0, 1].map(|n| on(&out)[n].iter().map(shape).collect::<Vec<_>>());
    assert_eq!(a, b, "every mic alike");
    out
}

/// `(from, to, the recording heard at from)` on the first mic.
fn heard(items: &Items) -> Vec<(f64, f64, f64)> {
    let round = |it: f64| (it * 1e6).round() / 1e6;
    on(items)[0].iter().map(|item| (round(item.position), round(item.end()), round(item.offset))).collect()
}

#[test]
fn a_slice_cuts_every_mic_at_the_same_moments_and_never_on_an_edge() {
    let cut = after(&kit(), |mics, ids| sliced(mics, &[1.0, 5.0, 3.0, 4.001], ids));
    assert_eq!(heard(&cut), [(0.0, 1.0, 1.0), (1.0, 2.0, 2.0), (2.0, 3.0, 3.0), (3.0, 4.0, 4.0), (4.0, 5.0, 5.0), (5.0, 10.0, 6.0)]);
    let many = after(&kit(), |mics, ids| sliced(mics, &[6.0, 7.0, 8.0], ids));
    assert_eq!(heard(&many).len(), 6, "three cuts in one slice");
}

#[test]
fn a_slip_moves_the_sound_between_its_cuts_and_crossfades_both() {
    let slid = after(&kit(), |mics, _| slipped(mics, 3.0, 0.25));
    assert_eq!(heard(&slid), [(0.0, 2.004, 1.0), (2.0, 4.004, 2.75), (4.0, 10.0, 5.0)]);
    let mid = &on(&slid)[0][1];
    assert_eq!((mid.fade_in.seconds, mid.fade_out.seconds), (0.004, 0.004));
    // The first has a second before it, and no more.
    assert_eq!(heard(&after(&kit(), |mics, _| slipped(mics, 1.0, 5.0)))[0], (0.0, 2.004, 0.0));
}

#[test]
fn a_trim_rolls_the_seam_and_stops_where_a_slice_would_end() {
    let mics = on(&kit());
    let seam = edge(&mics[0], 2.1).expect("an edge");
    assert_eq!(seam, Edge { ends: Some(2.0), starts: Some(2.0) });
    assert_eq!(heard(&after(&kit(), |mics, _| trimmed(mics, seam, 1.5))), [(0.0, 1.5, 1.0), (1.5, 4.0, 2.5), (4.0, 10.0, 5.0)]);
    assert_eq!(heard(&after(&kit(), |mics, _| trimmed(mics, seam, 9.0)))[1], (3.99, 4.0, 4.99), "a sliver left");
    // The song's end: no other side.
    let end = edge(&mics[0], 9.0).expect("an edge");
    assert_eq!(heard(&after(&kit(), |mics, _| trimmed(mics, end, 8.0)))[2], (4.0, 8.0, 5.0));
}

#[test]
fn a_fade_is_a_crossfade_on_a_seam_and_can_be_drawn_shut_again() {
    let seam = Edge { ends: Some(2.0), starts: Some(2.0) };
    let wide = after(&kit(), |mics, _| faded(mics, seam, 0.5));
    assert_eq!(heard(&wide)[..2], [(0.0, 2.25, 1.0), (1.75, 4.0, 2.75)]);
    assert_eq!(on(&wide)[0][1].fade_in.seconds, 0.5);
    let now = edge(&on(&wide)[0], 1.9).expect("still an edge");
    assert_eq!(heard(&after(&wide, |mics, _| faded(mics, now, 0.0))), heard(&kit()));
    let start = Edge { ends: None, starts: Some(0.0) };
    assert_eq!(on(&after(&kit(), |mics, _| faded(mics, start, 0.1)))[0][0].fade_in.seconds, 0.1, "one that meets no other fades in");
}

#[test]
fn a_gap_is_reached_back_over_or_rung_over_or_played_on_and_no_hit_moves() {
    let mut short = kit();
    for id in [11, 21] {
        short.apply_in_place(&ItemAction::TrimItem { id: ItemId(id), start: 2.05, end: 4.0 }).expect("a gap");
    }
    let fill = |items: &Items| after(items, |mics, ids| filled(mics, &[0.5, 1.4, 4.2], (0.0, 10.0), ids));
    assert_eq!(heard(&fill(&short))[..2], [(0.0, 2.004, 1.0), (2.0, 4.0, 3.0)]);

    // Only what rings after the last hit is drawn out: none before it moves.
    let mut less = kit();
    for id in [11, 21] {
        less.apply_in_place(&ItemAction::TrimItem { id: ItemId(id), start: 2.4, end: 4.0 }).expect("a gap");
    }
    let drawn = on(&fill(&less))[0].clone();
    assert_eq!(drawn.len(), 4);
    let (kept, tail) = (&drawn[0], &drawn[1]);
    assert!(kept.rate == 1.0 && (kept.end() - 1.434).abs() < 1e-6, "{kept:?}");
    assert!((tail.position - 1.43).abs() < 1e-6 && (tail.end() - 2.404).abs() < 1e-6 && tail.rate > 0.5 && tail.rate < 1.0 && tail.preserve_pitch, "{tail:?}");

    // The middle one gone: too long to draw a ring over, so the first plays
    // on as it was recorded.
    let gone = after(&kit(), |mics, _| removed(&mics.iter().map(|items| items[1].id).collect::<Vec<_>>()));
    assert_eq!(heard(&fill(&gone)), [(0.0, 4.004, 1.0), (4.0, 10.0, 5.0)]);
}
