//! The audio's own edits, on two mics of a kit: 10 s recorded, cut at 2 and 4.

use item::{Item, ItemAction, ItemId, Items};
use track::TrackId;

use slicing_dsp::seams::{Edge, Mic};

use crate::model::cuts::{Ids, edge, faded, left_open, on_whole, sliced, slipped, taken_out, trimmed, whole};

const MICS: [TrackId; 2] = [TrackId(1), TrackId(2)];

fn kit() -> Items {
    let piece = |id: u64, track: TrackId, from: f64, to: f64| Item {
        offset: from + 1.0,
        ..Item::new(ItemId(id), track, audio_item::KIND, from, to - from)
    };
    Items::from_items(MICS.iter().zip([10, 20]).flat_map(|(track, id)| {
        [
            piece(id, *track, 0.0, 2.0),
            piece(id + 1, *track, 2.0, 4.0),
            piece(id + 2, *track, 4.0, 10.0),
        ]
    }))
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
    let shape = |item: &Item| {
        [
            item.position,
            item.length,
            item.offset,
            item.rate,
            item.fade_in.seconds,
            item.fade_out.seconds,
        ]
        .map(|it| (it * 1e9).round())
    };
    let [a, b] = [0, 1].map(|n| on(&out)[n].iter().map(shape).collect::<Vec<_>>());
    assert_eq!(a, b, "every mic alike");
    out
}

/// `(from, to, the recording heard at from)` on the first mic.
fn heard(items: &Items) -> Vec<(f64, f64, f64)> {
    let round = |it: f64| (it * 1e6).round() / 1e6;
    on(items)[0]
        .iter()
        .map(|item| (round(item.position), round(item.end()), round(item.offset)))
        .collect()
}

#[test]
fn a_slice_cuts_every_mic_at_the_same_moments_and_never_on_an_edge() {
    let cut = after(&kit(), |mics, ids| sliced(mics, &[1.0, 5.0, 3.0, 4.001], ids));
    assert_eq!(
        heard(&cut),
        [
            (0.0, 1.0, 1.0),
            (1.0, 2.0, 2.0),
            (2.0, 3.0, 3.0),
            (3.0, 4.0, 4.0),
            (4.0, 5.0, 5.0),
            (5.0, 10.0, 6.0)
        ]
    );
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

/// A trigger track has seams of its own inside the mics' slices.
#[test]
fn a_mic_cut_finer_goes_with_the_slice_whole_and_one_that_plays_past_it_stops_it() {
    let mut items = kit();
    let split = ItemAction::SplitItem {
        id: ItemId(21),
        at: 3.2,
        new_id: ItemId(99),
    };
    items.apply_in_place(&split).expect("a seam of its own");
    let mics = on(&items);
    let mics: Vec<&[Item]> = mics.iter().map(Vec::as_slice).collect();
    let mut slid = items.clone();
    for action in slipped(&mics, 3.0, 0.25) {
        slid.apply_in_place(&action).expect("slid");
    }
    let hears = |items: &Items, id: u64, at: f64| items.get(ItemId(id)).expect("it").content_time(at);
    for (id, at) in [(11, 2.5), (21, 2.5), (99, 3.5)] {
        assert!((hears(&slid, id, at) - (at + 1.0 - 0.25)).abs() < 1e-9, "item {id}");
    }
    let gone = |mics: &[&[Item]], at: f64| {
        let items = Items::from_items(mics.iter().flat_map(|on| on.iter().cloned()));
        taken_out(mics, &items, at).len()
    };
    assert_eq!(gone(&mics, 3.0), 3, "every piece of it");
    // One nobody has cut plays on past the slice: nothing is done to it.
    let whole = [Item {
        offset: 1.0,
        ..Item::new(ItemId(50), MICS[1], audio_item::KIND, 0.0, 10.0)
    }];
    let uneven = [mics[0], &whole[..]];
    assert!(slipped(&uneven, 3.0, 0.25).is_empty());
    assert_eq!(gone(&uneven, 3.0), 0);
    // The last slice of a recording that ends later goes on to its own end.
    let mut longer = on(&items);
    longer[1].last_mut().expect("the last").length += 1.0;
    let longer: Vec<&[Item]> = longer.iter().map(Vec::as_slice).collect();
    assert_eq!((gone(&longer, 5.0), slipped(&longer, 5.0, 0.25).is_empty()), (2, false));
}

#[test]
fn a_trim_rolls_the_seam_and_stops_where_a_slice_would_end() {
    let mics = on(&kit());
    let seam = edge(&mics[0], 2.1).expect("an edge");
    assert_eq!(
        seam,
        Edge {
            ends: Some(2.0),
            starts: Some(2.0)
        }
    );
    assert_eq!(
        heard(&after(&kit(), |mics, _| trimmed(mics, seam, 1.5))),
        [(0.0, 1.5, 1.0), (1.5, 4.0, 2.5), (4.0, 10.0, 5.0)]
    );
    assert_eq!(
        heard(&after(&kit(), |mics, _| trimmed(mics, seam, 9.0)))[1],
        (3.99, 4.0, 4.99),
        "a sliver left"
    );
    // The song's end: no other side.
    let end = edge(&mics[0], 9.0).expect("an edge");
    assert_eq!(heard(&after(&kit(), |mics, _| trimmed(mics, end, 8.0)))[2], (4.0, 8.0, 5.0));
}

#[test]
fn a_fade_is_a_crossfade_on_a_seam_and_can_be_drawn_shut_again() {
    let seam = Edge {
        ends: Some(2.0),
        starts: Some(2.0),
    };
    let wide = after(&kit(), |mics, _| faded(mics, seam, 0.5));
    assert_eq!(heard(&wide)[..2], [(0.0, 2.25, 1.0), (1.75, 4.0, 2.75)]);
    assert_eq!(on(&wide)[0][1].fade_in.seconds, 0.5);
    let now = edge(&on(&wide)[0], 1.9).expect("still an edge");
    assert_eq!(heard(&after(&wide, |mics, _| faded(mics, now, 0.0))), heard(&kit()));
    let start = Edge {
        ends: None,
        starts: Some(0.0),
    };
    assert_eq!(
        on(&after(&kit(), |mics, _| faded(mics, start, 0.1)))[0][0].fade_in.seconds,
        0.1,
        "one that meets no other fades in"
    );
}

const ALL: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);

#[test]
fn only_what_the_edit_left_silent_is_a_gap_and_never_a_stop_in_the_recording() {
    let [kick, tom] = MICS;
    // `late` seconds after it was recorded.
    let piece = |id: u64, track: TrackId, from: f64, to: f64, late: f64| Item {
        data: audio_item::AudioItem::new("take.wav").to_data(),
        offset: from,
        ..Item::new(ItemId(id), track, audio_item::KIND, from + late, to - from)
    };
    let edit = [
        vec![piece(1, kick, 0.0, 4.0, 0.0), piece(2, kick, 4.0, 10.0, 0.02)],
        // Its second stretch goes later with the hits.
        vec![piece(3, tom, 0.0, 2.0, 0.0), piece(4, tom, 6.0, 10.0, 0.02)],
    ];
    let recorded = [
        vec![piece(5, kick, 0.0, 10.0, 0.0)],
        vec![piece(6, tom, 0.0, 2.0, 0.0), piece(7, tom, 6.0, 10.0, 0.0)],
    ];
    let items = Items::from_items(edit.iter().chain(&recorded).flatten().cloned());
    let open = |edit: &[Vec<Item>; 2]| {
        let mics = [0, 1].map(|n| Mic {
            edit: &edit[n],
            source: &recorded[n],
        });
        left_open(&mics, &items, ALL)
    };
    assert_eq!(open(&edit), [(4.0, 4.02)]);
    // Seen through a comp, the slice before is a stretch of a longer take.
    let mut comped = edit.clone();
    comped[0][0] = piece(5, kick, 0.0, 4.0, 0.0);
    assert!(open(&comped).is_empty());
}

#[test]
fn an_edit_about_a_stretch_of_a_longer_take_is_no_edit_on_any_mic() {
    let items = kit();
    let mut mics = on(&items);
    let slid = |mics: &[Vec<Item>]| {
        let mics: Vec<&[Item]> = mics.iter().map(Vec::as_slice).collect();
        on_whole(&mics, &items, slipped(&mics, 3.0, 0.25))
    };
    assert!(!slid(&mics).is_empty());
    // The slice after the one slid, on one mic, ends before its item does.
    mics[1][2].length = 1.0;
    assert!(whole(&items, &mics[1][1]) && !whole(&items, &mics[1][2]));
    assert!(slid(&mics).is_empty());
}
