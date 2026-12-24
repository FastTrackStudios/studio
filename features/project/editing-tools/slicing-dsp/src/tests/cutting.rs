//! What an item holds besides its content, where a cut leaves it: its
//! stretch markers, its takes' content and where it snaps.

use comping::LaneId;
use item::{Item, ItemAction, ItemId, Items, StretchMarker, Take};

use super::{ids, slice};
use crate::items::{Placed, copies, part, plays_backwards};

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
