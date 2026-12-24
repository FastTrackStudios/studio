//! A group's lanes set up from what its items play: the take or comp
//! chosen in each, and which item's envelopes each new one carries on.

use std::collections::BTreeMap;

use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
use editing::{
    EditGroup, EditGroupId, EditLanes, EditOutcome, EditRequest, Editing, EditingAction, Editor, GroupTrack, Preset, RequestError, Song,
    Span,
};
use item::{Item, ItemAction, ItemId, Items, KindData, KindValue, Take};
use track::{Track, TrackId, Tracks};

use super::support::Memory;
use crate::{
    EditingEngine,
    comps::{Carried, carried, set_up_lanes},
    cut::Ids,
};

const GROUP: EditGroupId = EditGroupId(1);
const TRACK: TrackId = TrackId(1);
/// The item's own content, and its other take.
const OWN: LaneId = LaneId(7);
const OTHER: LaneId = LaneId(8);

fn data(source: &str) -> KindData {
    KindData::from([("source".to_string(), KindValue::Text(source.to_string()))])
}

/// From 2 to 12 s, `a.wav` from 1 s in, or its other take, `b.wav` from 5.
fn item() -> Item {
    Item {
        offset: 1.0,
        data: data("a.wav"),
        takes: vec![Take::new(OTHER, 5.0, data("b.wav"))],
        ..Item::new(ItemId(1), TRACK, "audio", 2.0, 10.0)
    }
}

/// One track in a group, holding `item`; its lanes set up when `lanes`.
fn song(item: Item, lanes: Option<EditLanes>) -> Song {
    let mut group = EditGroup::new(GROUP, "Drums", Preset::default());
    group.tracks = vec![GroupTrack {
        lanes,
        ..GroupTrack::new(TRACK, [])
    }];
    let had = lanes.map(|lanes| {
        let named = [Lane::new(lanes.source, "Source"), Lane::new(lanes.edit, "Edit")];
        (TRACK, Comping::from_parts(named, None, [], Some(Choice::Lane(lanes.edit))))
    });
    Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group }).unwrap(),
        tracks: Tracks::from_tracks([Track::new(TRACK, "Kick In")]),
        items: Items::from_items([item]),
        lanes: had.into_iter().collect(),
        ..Song::default()
    }
}

fn takes(chosen: Choice, comps: Vec<Comp>) -> BTreeMap<ItemId, Comping> {
    let lanes = [Lane::new(OWN, "own"), Lane::new(OTHER, "b")];
    [(ItemId(1), Comping::from_parts(lanes, None, comps, Some(chosen)))].into()
}

/// Its own content to 4 s into it (5 s on the timeline), then the other take.
fn comped() -> BTreeMap<ItemId, Comping> {
    let comp = Comp {
        areas: vec![Area::new(0.0, 4.0, OWN), Area::new(4.0, 20.0, OTHER)],
        ..Comp::new(CompId(1), "c")
    };
    takes(Choice::Comp(CompId(1)), vec![comp])
}

fn set_up(song: &Song, takes: &BTreeMap<ItemId, Comping>, reset: bool) -> (Song, EditOutcome) {
    let group = song.group(GROUP).unwrap();
    let outcome = set_up_lanes(song, takes, group, reset, &mut Ids::of(song)).unwrap();
    (song.after(&outcome).unwrap(), outcome)
}

/// (from, to, offset, recording) of each item.
fn shape(items: &[Item]) -> Vec<(f64, f64, f64, &str)> {
    items
        .iter()
        .map(|i| (i.position, i.end(), i.offset, editing::service::source_of(i).unwrap()))
        .collect()
}

#[test]
fn the_take_chosen_in_an_item_is_what_its_lanes_hold() {
    for (takes, expected) in [
        (takes(Choice::Lane(OTHER), Vec::new()), vec![(2.0, 12.0, 5.0, "b.wav")]),
        (comped(), vec![(2.0, 5.0, 1.0, "a.wav"), (5.0, 12.0, 8.0, "b.wav")]),
    ] {
        let (after, _) = set_up(&song(item(), None), &takes, false);
        let track = &after.group(GROUP).unwrap().tracks[0];
        assert_eq!(shape(&after.edit_items(track)), expected);
        // Every cut is made from this lane again.
        assert_eq!(shape(&after.source_items(track)), expected);
        assert_eq!(after.lanes[&TRACK].active(), Some(Choice::Lane(track.lanes.unwrap().edit)));
        // The item is kept, takes and all, where it doesn't sound.
        let kept = after.items.get(ItemId(1)).unwrap();
        assert_eq!(kept.takes, item().takes);
        let lane = after.lanes[&TRACK].lane(kept.lane.expect("on a lane")).unwrap();
        assert_eq!(lane.name, "Takes");
    }
}

#[test]
fn an_item_playing_its_own_content_is_set_up_as_before() {
    let plain = song(item(), None);
    let own = set_up(&plain, &takes(Choice::Lane(OWN), Vec::new()), false);
    assert_eq!(own, set_up(&plain, &BTreeMap::new(), false));
    assert_eq!(own.0.lanes[&TRACK].lanes().len(), 2);
}

#[test]
fn lanes_set_up_before_are_put_right_by_a_reset() {
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let laned = Item {
        lane: Some(lanes.source),
        ..item()
    };
    let (after, _) = set_up(&song(laned, Some(lanes)), &takes(Choice::Lane(OTHER), Vec::new()), true);
    let track = &after.group(GROUP).unwrap().tracks[0];
    assert_eq!(shape(&after.edit_items(track)), [(2.0, 12.0, 5.0, "b.wav")]);
}

#[test]
fn what_plays_backwards_gets_no_lanes() {
    let song = song(Item { reversed: true, ..item() }, None);
    let refused = set_up_lanes(&song, &BTreeMap::new(), song.group(GROUP).unwrap(), false, &mut Ids::of(&song));
    assert!(matches!(refused, Err(RequestError::Refused { .. })), "{refused:?}");
}

/// Every item added, by where it starts, and what it carries on.
fn carries(song: &Song, outcome: &EditOutcome) -> Vec<(ItemId, f64, f64, f64)> {
    let after = song.after(outcome).unwrap();
    let mut found: Vec<Carried> = carried(song, outcome).unwrap();
    let edit = after.group(GROUP).unwrap().tracks[0].lanes.unwrap().edit;
    found.retain(|one| after.items.get(one.to).unwrap().lane == Some(edit));
    found.iter().map(|one| (one.from, one.starts, one.lasts, one.rate)).collect()
}

#[test]
fn each_new_item_is_said_to_carry_on_the_one_it_is_cut_from() {
    let plain = song(item(), None);
    let (laned, outcome) = set_up(&plain, &BTreeMap::new(), false);
    assert_eq!(carries(&plain, &outcome), [(ItemId(1), 0.0, 10.0, 1.0)]);
    // Through the take laid out in between.
    let (_, outcome) = set_up(&plain, &comped(), false);
    assert_eq!(carries(&plain, &outcome), [(ItemId(1), 0.0, 3.0, 1.0), (ItemId(1), 3.0, 7.0, 1.0)]);
    // And at every cut after: what is left past 7 s starts 5 s into it.
    let out = EditRequest::RemoveSpan {
        group: GROUP,
        span: Span { from: 6.0, to: 7.0 },
        tracks: Vec::new(),
    };
    let outcome = EditingEngine::new(Memory::with([])).edit(laned.clone(), out).unwrap();
    let added = outcome.items.iter().filter(|action| matches!(action, ItemAction::AddItem { .. }));
    assert_eq!(added.count(), 1);
    assert_eq!(carries(&laned, &outcome), [(ItemId(1), 5.0, 5.0, 1.0)]);
}
