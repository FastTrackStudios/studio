//! A group's lanes set up from what its items play: the take or comp
//! chosen in each, and which item's envelopes each new one carries on.

use std::collections::BTreeMap;

use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
use editing::{
    ClassLabel, DetectPatch, EditGroup, EditGroupId, EditLanes, EditOutcome, EditRequest, Editing, EditingAction, Editor, GroupTrack,
    Preset, RequestError, Song, Span, Where,
};
use item::{Item, ItemAction, ItemId, Items, KindData, KindValue, Take};
use track::{Track, TrackId, Tracks};

use super::support::{Memory, silence, strike};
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
    let previous = crate::comps::played_before(song, outcome).unwrap();
    let together = crate::comps::carried_and_previous(song, outcome).unwrap();
    assert_eq!(together.0, found);
    assert_eq!(together.1, previous);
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

/// Hits found before the lanes are set up are the ones that are there after:
/// in the take or comp chosen, not in the item's own recording under it.
#[test]
fn hits_are_found_in_the_take_that_plays_before_there_are_lanes_and_after() {
    let struck = |at: &[f64]| {
        let mut samples = silence(20.0, 7);
        for (n, at) in at.iter().enumerate() {
            strike(&mut samples, *at, 60.0, 0.7, 0.2, n as u64 + 1);
        }
        samples
    };
    // The item is at 2 s; its own recording from 1 s in, the other from 5.
    let media = Memory::with([("a.wav", struck(&[2.0, 3.0, 5.0, 8.0])), ("b.wav", struck(&[6.5, 10.25, 12.5]))]);
    let kick = ClassLabel::new("Kick");
    let found = |song: &Song| -> Vec<f64> {
        let ask = EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: vec![kick.clone()],
            settings: DetectPatch::default(),
            all_takes: false,
        };
        let outcome = EditingEngine::new(media.clone()).edit(song.clone(), ask).unwrap();
        let after = song.after(&outcome).unwrap();
        let events = &after.group(GROUP).unwrap().events;
        events.iter().map(|event| (event.at * 100.0).round() / 100.0).collect()
    };
    for (takes, expected) in [
        (BTreeMap::new(), vec![3.0, 4.0, 6.0, 9.0]),
        (takes(Choice::Lane(OTHER), Vec::new()), vec![3.5, 7.25, 9.5]),
        // The first 3 s its own, then the other.
        (comped(), vec![3.0, 4.0, 7.25, 9.5]),
    ] {
        let mut song = song(item(), None);
        song.takes = takes;
        let mut group = song.group(GROUP).unwrap().clone();
        group.preset = edit_classes_dsp::presets::drums();
        group.tracks[0].classes = [kick.clone()].into();
        song.editing = Editing::default().apply(&EditingAction::AddEditGroup { group }).unwrap();
        assert_eq!(found(&song), expected, "before");
        let (laned, _) = set_up(&song, &song.takes, false);
        assert_eq!(found(&laned), expected, "after");
    }
}

#[test]
fn a_stretch_of_a_backwards_recording_is_not_put_back() {
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let laned = Item {
        lane: Some(lanes.source),
        reversed: true,
        ..item()
    };
    let song = song(laned, Some(lanes));
    let revert = EditRequest::Revert {
        group: GROUP,
        place: Where {
            spans: vec![Span { from: 3.0, to: 5.0 }],
            ..Where::everywhere()
        },
        hold: false,
        keep_manual: false,
    };
    let refused = EditingEngine::new(Memory::with([])).edit(song, revert);
    assert!(matches!(refused, Err(RequestError::Refused { .. })), "{refused:?}");
}

#[test]
fn a_mic_that_joins_an_edited_kit_is_cut_as_the_kit_is() {
    let (kit, room) = (TrackId(1), TrackId(2));
    let laned = |lanes: Option<EditLanes>, track| GroupTrack {
        lanes,
        ..GroupTrack::new(track, [])
    };
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let mut before = song(
        Item {
            lane: Some(lanes.source),
            takes: Vec::new(),
            ..item()
        },
        Some(lanes),
    );
    let group = before.group(GROUP).unwrap().clone();
    // Cut at 5 s and 8 s: the middle piece 50 ms early and drawn out to
    // what follows it, that left out of the end.
    let slice = |id, position, length, offset, rate| Item {
        lane: Some(lanes.edit),
        takes: Vec::new(),
        offset,
        rate,
        ..Item::new(ItemId(id), kit, "audio", position, length)
    };
    let slices = [
        slice(10, 2.0, 2.95, 1.0, 1.0),
        slice(11, 4.95, 3.75, 4.0, 0.8),
        slice(12, 8.7, 1.0, 7.0, 1.0),
    ]
    .map(|slice| Item {
        data: data("a.wav"),
        ..slice
    });
    // The room starts 1 s later than the kit and its file is another.
    let late = Item {
        offset: 0.5,
        data: data("room.wav"),
        ..Item::new(ItemId(2), room, "audio", 3.0, 9.0)
    };
    let held = before.items.all().to_vec();
    before.items = Items::from_items(held.into_iter().chain(slices).chain([late]));
    before.tracks = Tracks::from_tracks([Track::new(kit, "Kick In"), Track::new(room, "Room")]);
    let tracks = vec![laned(Some(lanes), kit), laned(None, room)];
    before.editing = before
        .editing
        .apply(&EditingAction::SetGroupTracks { id: group.id, tracks })
        .unwrap();
    let (after, _) = set_up(&before, &BTreeMap::new(), false);
    let joined = &after.group(GROUP).unwrap().tracks[1];
    let cut: Vec<_> = after
        .edit_items(joined)
        .iter()
        .map(|i| (i.position, i.length, i.offset, i.rate))
        .collect();
    // 1 s into the kit's first piece the room starts; the rest is the same
    // moments of the room's own file: 5 s into the song is 2.5 s into it.
    let expected = [(3.0, 1.95, 0.5, 1.0), (4.95, 3.75, 2.5, 0.8), (8.7, 1.0, 5.5, 1.0)];
    assert_eq!(cut.len(), expected.len(), "{cut:?}");
    for (is, should) in cut.iter().zip(expected) {
        for (a, b) in [(is.0, should.0), (is.1, should.1), (is.2, should.2), (is.3, should.3)] {
            assert!((a - b).abs() < 1e-9, "{is:?}, not {should:?}");
        }
    }
    // The kit's own slices are as they were, and a reset lays both whole.
    assert_eq!(after.edit_items(&after.group(GROUP).unwrap().tracks[0]).len(), 3);
    let (whole, _) = set_up(&before, &BTreeMap::new(), true);
    let lengths: Vec<f64> = whole
        .group(GROUP)
        .unwrap()
        .tracks
        .iter()
        .map(|t| whole.edit_items(t)[0].length)
        .collect();
    assert_eq!(lengths, [10.0, 9.0]);
}

#[test]
fn a_mic_that_joins_a_kit_not_cut_yet_is_whole_though_it_rings_on() {
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let (laned, _) = set_up(&song(item(), None), &BTreeMap::new(), false);
    let kit = laned.group(GROUP).unwrap().tracks[0].clone();
    assert_eq!(kit.lanes, Some(lanes));
    // From 1 s before the kit to 3 s after it.
    let room = Item {
        offset: 4.0,
        data: data("room.wav"),
        ..Item::new(ItemId(50), TrackId(2), "audio", 1.0, 14.0)
    };
    let mut joined = laned.clone();
    joined.items = Items::from_items(laned.items.all().iter().cloned().chain([room]));
    joined.tracks = Tracks::from_tracks([Track::new(TRACK, "Kick In"), Track::new(TrackId(2), "Room")]);
    let tracks = vec![kit, GroupTrack::new(TrackId(2), [])];
    joined.editing = laned.editing.apply(&EditingAction::SetGroupTracks { id: GROUP, tracks }).unwrap();
    let (after, _) = set_up(&joined, &BTreeMap::new(), false);
    let mic = &after.group(GROUP).unwrap().tracks[1];
    assert_eq!(shape(&after.edit_items(mic)), [(1.0, 15.0, 4.0, "room.wav")]);
}

#[test]
fn every_take_keeps_corrections_through_a_comp_and_reopen() {
    let struck = |at: f64| {
        let mut samples = silence(20., 7);
        strike(&mut samples, at, 60., 0.7, 0.2, 2);
        samples
    };
    // Different recordings, identical attack time on the timeline.
    let media = Memory::with([("a.wav", struck(2.)), ("b.wav", struck(6.))]);
    let mut song = song(item(), None);
    song.takes = takes(Choice::Lane(OWN), vec![]);
    let mut group = song.group(GROUP).unwrap().clone();
    group.preset = edit_classes_dsp::presets::drums();
    group.tracks[0].classes = vec![ClassLabel::new("Kick")];
    song.editing = Editing::from_groups([group]);
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: vec![],
        settings: DetectPatch::default(),
        all_takes: true,
    };
    let engine = EditingEngine::new(media);
    let mut song = song.after(&engine.edit(song.clone(), detect.clone()).unwrap()).unwrap();
    let first = &song.group(GROUP).unwrap().events[0];
    assert_eq!(first.take.0, "a.wav");
    let id = first.id.clone();
    song.editing = song
        .editing
        .apply(&EditingAction::MoveEvent {
            id: GROUP,
            event: id.clone(),
            to: editing::Shift::To { seconds: 3.03 },
        })
        .unwrap();
    let select = |song: &mut Song, stack| {
        song.takes = stack;
        song.editing.select_pass(TRACK, &song.items, None, |id| song.takes.get(&id));
    };
    select(&mut song, takes(Choice::Lane(OTHER), vec![]));
    let other = &song.group(GROUP).unwrap().events;
    assert_eq!(other.len(), 1);
    assert_ne!(other[0].id, id);
    assert_eq!(other[0].take.0, "b.wav");
    let mut only_other = detect.clone();
    if let EditRequest::Detect { all_takes, .. } = &mut only_other {
        *all_takes = false;
    }
    song = song.after(&engine.edit(song.clone(), only_other).unwrap()).unwrap();
    song = song.after(&engine.edit(song.clone(), detect).unwrap()).unwrap();
    song.editing = serde_json::from_slice(&serde_json::to_vec(&song.editing).unwrap()).unwrap();
    select(&mut song, comped());
    assert_eq!(song.group(GROUP).unwrap().events.len(), 1);
    assert_eq!(song.group(GROUP).unwrap().event(&id).unwrap().at, 3.03);
}

#[test]
fn a_trigger_only_recording_uses_its_own_attacks() {
    let mut samples = silence(20., 7);
    strike(&mut samples, 2., 60., 0.7, 0.2, 2);
    let media = Memory::with([("57-T1 Trig-260906_1700.wav", samples)]);
    let mut trigger = item();
    trigger.takes.clear();
    trigger.data = data("57-T1 Trig-260906_1700.wav");
    let mut song = song(trigger, None);
    let mut group = song.group(GROUP).unwrap().clone();
    group.preset = edit_classes_dsp::presets::drums();
    let class = ClassLabel::new("Tom 1");
    group.tracks[0].classes = vec![class.clone()];
    group.tracks[0].key = true;
    group.tracks.push(GroupTrack::new(TrackId(92), [class]));
    song.editing = Editing::from_groups([group]);
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: vec![],
        settings: DetectPatch::default(),
        all_takes: true,
    };
    let outcome = EditingEngine::new(media).edit(song.clone(), detect).unwrap();
    let after = song.after(&outcome).unwrap();
    assert_eq!(after.group(GROUP).unwrap().events[0].take.0, "57-T1 Trig-260906_1700.wav");
}
