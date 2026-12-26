//! What an item holds besides its content, where a cut leaves it: its
//! stretch markers, its takes' content and where it snaps.

use comping::LaneId;
use editing::render::{Joins, Piece};
use item::{Fade, FadeShape, Item, ItemAction, ItemId, Items, StretchMarker, Take};

use super::{ids, lanes, places, slice};
use crate::items::{Placed, alike, copies, part, plays_backwards};
use crate::render::render;

/// From 2 to 12 s, a second into its content, with everything a cut has
/// to bring along.
fn marked() -> Item {
    let own = slice(1, "a.wav", (2.0, 10.0, 1.0));
    Item {
        stretch_markers: vec![StretchMarker::new(0.0, 1.0), StretchMarker::new(6.0, 8.0)],
        takes: vec![Take::new(LaneId(8), 3.0, own.data.clone())],
        snap_offset: 4.5,
        ..own
    }
}

/// `item` trimmed to `start..end` by the item's own rule.
fn trimmed(item: &Item, start: f64, end: f64) -> Item {
    let trim = ItemAction::TrimItem { id: item.id, start, end };
    let items = Items::from_items([item.clone()]).apply(&trim).expect("trims");
    items.get(item.id).expect("there").clone()
}

fn held(item: &Item) -> (f64, f64, f64, Vec<StretchMarker>, Vec<Take>) {
    (
        item.offset,
        item.length,
        item.snap_offset,
        item.stretch_markers.clone(),
        item.takes.clone(),
    )
}

#[test]
fn a_piece_holds_what_the_item_trimmed_to_it_holds() {
    let item = marked();
    // Before, over and after where it snaps, at 6.5 s.
    for (start, end) in [(2.0, 4.0), (5.0, 8.0), (7.0, 12.0)] {
        let expected = held(&trimmed(&item, start, end));
        let ItemAction::AddItem { item: rest } = part(&item, start, end, 0.0, 0.0, &mut ids()) else {
            panic!("a new item")
        };
        assert_eq!(held(&rest), expected, "{start} to {end}");
        let placed = Placed {
            at: start + 20.0,
            length: end - start,
            offset: item.content_time(start),
            fade_in: 0.0,
            fade_out: 0.0,
            markers: None,
        };
        let made = copies(&item, LaneId(3), &placed, &[], &mut ids());
        let [ItemAction::AddItem { item: copy }] = made.as_slice() else {
            panic!("one item: {made:?}")
        };
        assert_eq!(held(copy), expected, "{start} to {end}");
        // An item snapping past its end is refused by the document.
        assert!(Items::default().apply(&made[0]).is_ok(), "{copy:?}");
    }
}

#[test]
fn a_piece_of_an_item_that_snaps_at_its_start_does_too() {
    let item = slice(1, "a.wav", (2.0, 10.0, 1.0));
    let ItemAction::AddItem { item: rest } = part(&item, 5.0, 8.0, 0.0, 0.0, &mut ids()) else {
        panic!("a new item")
    };
    assert_eq!((rest.snap_offset, rest.offset, rest.id), (0.0, 4.0, ItemId(1001)));
}

#[test]
fn an_item_that_plays_backwards_is_found() {
    let forwards = slice(1, "a.wav", (0.0, 1.0, 0.0));
    let backwards = Item {
        reversed: true,
        ..slice(2, "b.wav", (1.0, 1.0, 0.0))
    };
    assert_eq!(plays_backwards(std::slice::from_ref(&forwards)), None);
    assert_eq!(plays_backwards(&[forwards, backwards]).map(|item| item.id), Some(ItemId(2)));
}

/// `source` with its first two seconds a piece drawn out from 1 s to meet
/// the next at 3 s.
fn drawn(source: Item) -> Vec<Item> {
    let piece = |start, end, shift, drawn| Piece {
        start,
        end,
        shift,
        drawn_to: drawn,
        drawn_from: drawn.map(|_| 1.0),
        crossfade: Some(0.0),
    };
    let lanes = lanes(vec![source]);
    let pieces = [piece(0.0, 2.0, 0.0, Some(3.0)), piece(2.0, 4.0, 1.0, None)];
    let actions = render(&lanes, &pieces, (0.0, 4.0), Joins { crossfade: 0.0 }, &mut ids());
    places(&lanes.source, &actions)
}

#[test]
fn a_piece_of_an_item_played_faster_is_drawn_out_from_its_own_rate() {
    let source = Item {
        rate: 1.2,
        ..slice(1, "a.wav", (0.0, 4.0, 0.0))
    };
    let items = drawn(source);
    let rates: Vec<f64> = items.iter().map(|item| item.rate).collect();
    assert_eq!(rates.len(), 3, "{items:?}");
    assert!(rates.iter().zip([1.2, 0.6, 1.2]).all(|(a, b)| (a - b).abs() < 1e-9), "{rates:?}");
    let ends = items[1].content_time(items[1].position + 2.0);
    assert!((ends - 2.4).abs() < 1e-9, "up to the next stroke: {ends}");
}

#[test]
fn what_is_drawn_out_sounds_as_high_as_it_did() {
    for (rate, pitch) in [(1.0, 0.0), (1.2, 12.0 * 1.2_f64.log2())] {
        let source = Item {
            rate,
            preserve_pitch: false,
            ..slice(1, "a.wav", (0.0, 4.0, 0.0))
        };
        let items = drawn(source);
        assert!(!items[0].preserve_pitch && items[1].preserve_pitch && !items[2].preserve_pitch);
        assert!((items[1].pitch - pitch).abs() < 1e-9, "{}", items[1].pitch);
    }
}

/// A muted scrap laid over the recording doesn't end it, and its own fade
/// out is only where it ends.
#[test]
fn a_piece_under_a_muted_item_fades_at_its_own_ends() {
    let long = Item {
        fade_out: Fade::linear(3.0),
        ..slice(1, "a.wav", (0.0, 60.0, 0.0))
    };
    let scrap = Item {
        muted: true,
        ..slice(2, "b.wav", (10.0, 2.0, 0.0))
    };
    let lanes = lanes(vec![long, scrap]);
    let piece = |start, end| Piece {
        start,
        end,
        shift: 0.0,
        drawn_to: None,
        drawn_from: None,
        crossfade: None,
    };
    let pieces = [piece(9.0, 10.2), piece(10.2, 10.7), piece(10.7, 13.0)];
    let actions = render(&lanes, &pieces, (9.0, 13.0), Joins { crossfade: 0.005 }, &mut ids());
    let made = places(&lanes.source, &actions);
    let heard: Vec<(f64, f64)> = made
        .iter()
        .filter(|item| !item.muted)
        .map(|item| (item.fade_in.seconds, item.fade_out.seconds))
        .collect();
    assert_eq!(heard, [(0.0, 0.005), (0.005, 0.005), (0.005, 0.0)], "{made:?}");
}

#[test]
fn a_mics_muted_take_stays_muted_when_its_cut_as_the_kit_is() {
    let whole = slice(1, "kick.wav", (0.0, 4.0, 0.0));
    let room = Item {
        muted: true,
        ..slice(2, "room.wav", (0.0, 4.0, 0.0))
    };
    let made = alike(&[whole.clone()], &[whole], &[room], LaneId(3), &[], &mut ids());
    assert!(matches!(made.as_slice(), [ItemAction::AddItem { item }] if item.muted), "{made:?}");
}

#[test]
fn a_fade_keeps_its_shape_where_it_isnt_cut() {
    let round = Fade {
        seconds: 0.5,
        shape: FadeShape::EqualPower,
        curve: 0.3,
    };
    let item = Item {
        fade_in: round,
        fade_out: round,
        ..slice(1, "a.wav", (0.0, 4.0, 0.0))
    };
    let of = |start, end| {
        let made = part(&item, start, end, 0.5, 0.5, &mut ids());
        let ItemAction::AddItem { item } = made else { panic!("a new item") };
        (item.fade_in, item.fade_out)
    };
    assert_eq!(of(0.0, 2.0), (round, Fade::linear(0.5)));
    assert_eq!(of(2.0, 4.0), (Fade::linear(0.5), round));
}

#[test]
fn putting_a_drawn_hit_back_leaves_no_cut_for_pitch_compensation() {
    let source = Item {
        rate: 1.2,
        preserve_pitch: false,
        ..slice(1, "a.wav", (0.0, 4.0, 0.0))
    };
    let mut track = lanes(vec![source.clone()]);
    track.edit = drawn(source);
    let mut new_id = ids();
    for _ in &track.edit {
        new_id();
    }
    let piece = |start, end, shift, drawn: Option<f64>| Piece {
        start,
        end,
        shift,
        drawn_to: drawn,
        drawn_from: drawn.map(|_| 1.0),
        crossfade: Some(0.0),
    };
    let was = [piece(0.0, 2.0, 0.0, Some(3.0)), piece(2.0, 4.0, 1.0, None)];
    let now = [piece(0.0, 2.0, 0.0, None), piece(2.0, 4.0, 0.0, None)];
    let actions = crate::render::render_changed(&track, &was, &now, (0.0, 4.0), Joins { crossfade: 0.0 }, &[], &mut new_id);
    let restored = super::applied(&track.edit, &actions);
    assert_eq!(restored.all().len(), 2, "{:?}", restored.all());
    assert!(restored.all().iter().all(|item| !item.preserve_pitch && item.pitch.abs() < 1e-9));
}

#[test]
fn a_partial_fade_gets_a_new_item_but_a_whole_one_keeps_its_handle() {
    let start = 76.5011322001468;
    let fade = Fade {
        seconds: 1.51957281643092,
        shape: FadeShape::FastStart,
        curve: 0.0,
    };
    let source = Item {
        fade_in: fade,
        ..slice(1, "a.wav", (start, 5.0, 0.0))
    };
    let mut track = lanes(vec![source.clone()]);
    track.edit = vec![Item {
        id: ItemId(2),
        lane: Some(track.edit_lane),
        ..source
    }];
    let after = |at| {
        let actions = render(&track, &[], (start + at, start + 5.0), Joins::default(), &mut ids());
        let items = super::applied(&track.edit, &actions);
        assert_eq!(items.all().len(), 1);
        items.all()[0].clone()
    };
    let partial = after(0.65);
    assert_ne!(partial.id, ItemId(2));
    assert_eq!(partial.fade_in.seconds, 0.0);
    let whole = after(2.0);
    assert_eq!(whole.id, ItemId(2));
    assert_eq!(whole.fade_in, fade);
}
