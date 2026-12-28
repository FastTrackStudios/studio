//! The service's rules: where an event plays now, and the reads the
//! document answers.

extern crate std;

use alloc::{format, string::ToString, vec, vec::Vec};

use comping::{Area, CompId, Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId, Items, KindData, KindValue};
use track::TrackId;

use crate::{
    ClassLabel, EditAnswer, EditGroup, EditGroupId, EditLanes, EditQuery, Editing, EditingAction, Event, EventId, GroupTrack, Preset, Song,
    service::read_document,
};

fn audio(id: u64, lane: u64, position: f64, length: f64, offset: f64) -> Item {
    let mut item = Item::new(ItemId(id), TrackId(1), "audio", position, length);
    item.offset = offset;
    item.lane = Some(LaneId(lane));
    item.data = KindData::from([("source".to_string(), KindValue::Text("take.wav".to_string()))]);
    item
}

/// One track, its source lane (1) the whole take, its edit lane (2) cut at
/// 1 s, the part after playing 10 ms later than recorded.
fn song() -> (Song, EditGroup) {
    let mut group = EditGroup::new(EditGroupId(1), "One", Preset::plain());
    let mut track = GroupTrack::new(TrackId(1), [ClassLabel::new("Hit")]);
    track.lanes = Some(EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    });
    group.tracks = vec![track];
    let editing = Editing::default()
        .apply(&EditingAction::AddEditGroup { group: group.clone() })
        .unwrap();
    let items = Items::from_items([audio(1, 1, 0.0, 4.0, 0.0), audio(2, 2, 0.0, 1.0, 0.0), audio(3, 2, 1.0, 3.0, 0.99)]);
    (
        Song {
            editing,
            items,
            ..Song::default()
        },
        group,
    )
}

fn hit(at: f64) -> Event {
    Event::new(EventId(format!("h{at}")), ClassLabel::new("Hit"), at)
}

#[test]
fn an_event_plays_where_the_edit_lane_plays_its_recorded_moment() {
    let (song, group) = song();
    assert_eq!(song.plays(&group, &hit(0.5)), Some(0.5));
    let later = song.plays(&group, &hit(1.5)).unwrap();
    assert!((later - 1.51).abs() < 1e-9, "{later}");
    // The moment the cut skipped (0.99..1.0 of the take) plays twice.
    assert_eq!(song.plays_all(&group, 0.995, &ClassLabel::new("Hit")).len(), 2);
}

#[test]
fn an_event_is_heard_at_every_copy_of_its_slice_and_not_where_it_is_muted() {
    let (mut song, group) = song();
    let copy = ItemAction::AddItem {
        item: audio(4, 2, 5.0, 1.0, 1.0),
    };
    song.items = song.items.apply(&copy).unwrap();
    let heard = |song: &Song, at: f64| song.playing(&group).heard(&hit(at));
    let places = heard(&song, 1.5);
    assert!(
        places.len() == 2 && (places[0] - 1.51).abs() < 1e-9 && (places[1] - 5.5).abs() < 1e-9,
        "{places:?}"
    );
    // Under a cut that plays it twice, a few ms apart, it is one stroke.
    assert_eq!(heard(&song, 0.995).len(), 1);
    let mute = ItemAction::SetItemMute {
        id: ItemId(3),
        muted: true,
    };
    song.items = song.items.apply(&mute).unwrap();
    assert_eq!(heard(&song, 1.5).len(), 1);
    assert!(heard(&song, 2.5).is_empty());
}

#[test]
fn an_event_whose_sound_has_gone_plays_nowhere() {
    let (mut song, group) = song();
    song.items = song.items.apply(&item::ItemAction::RemoveItem { id: ItemId(3) }).unwrap();
    assert_eq!(song.plays(&group, &hit(2.0)), None);
    assert!(song.plays_all(&group, 2.0, &ClassLabel::new("Hit")).is_empty());
}

#[test]
fn before_any_lanes_an_event_plays_where_it_was_recorded() {
    let group = EditGroup::new(EditGroupId(1), "One", Preset::plain());
    assert_eq!(Song::default().plays(&group, &hit(2.0)), Some(2.0));
}

#[test]
fn slices_are_the_edit_lanes_items_and_the_change_list_says_where_each_plays() {
    let (mut song, group) = song();
    song.editing = song
        .editing
        .apply(&EditingAction::AddEvent {
            id: group.id,
            event: hit(1.5),
        })
        .unwrap();
    let Some(Ok(EditAnswer::Slices(slices))) = read_document(
        &song,
        &EditQuery::Slices {
            group: group.id,
            span: None,
            track: None,
            flagged: false,
        },
    ) else {
        panic!("slices")
    };
    assert_eq!(slices.iter().map(|s| s.item.0).collect::<Vec<_>>(), [2, 3]);
    let Some(Ok(EditAnswer::ChangeList(list))) = read_document(&song, &EditQuery::ChangeList { group: group.id }) else {
        panic!("change list")
    };
    assert!((list.events[0].to - 1.51).abs() < 1e-9 && list.events[0].recorded == 1.5);
    let heard = EditQuery::Fundamental {
        group: group.id,
        class: ClassLabel::new("Hit"),
        key: TrackId(1),
        sources: vec![TrackId(1)],
        band_hz: Some((40.0, 100.0)),
    };
    assert!(read_document(&song, &heard).is_none(), "a fundamental is heard, not read");
}

/// Nothing cut yet: the lane that plays is what hits are looked for on, or
/// each part of a comp of them once.
#[test]
fn a_kit_not_cut_yet_is_heard_on_the_lanes_that_play() {
    let (mut song, mut group) = song();
    group.tracks[0].lanes = None;
    let lanes = [1, 2].map(|n| CompingAction::AddLane {
        lane: Lane::new(LaneId(n), format!("Take {n}")),
        at: None,
    });
    let play = |then: &[CompingAction]| {
        let all = lanes.iter().chain(then);
        all.fold(Comping::default(), |comping, action| comping.apply(action).unwrap())
    };
    let heard = |song: &Song| -> Vec<(u64, f64, f64, f64)> {
        let items = song.source_items(&group.tracks[0]);
        items
            .iter()
            .map(|i| (i.id.0, i.position, i.end(), (i.offset * 1e6).round() / 1e6))
            .collect()
    };
    song.lanes.insert(TrackId(1), play(&[CompingAction::PlayLane { lane: LaneId(2) }]));
    assert_eq!(heard(&song), [(2, 0.0, 1.0, 0.0), (3, 1.0, 4.0, 0.99)]);
    let area = |start, end, lane| CompingAction::AddCompArea {
        comp: CompId(1),
        area: Area::new(start, end, LaneId(lane)),
    };
    let comp = [
        CompingAction::CreateComp {
            id: CompId(1),
            name: "Comp".to_string(),
        },
        area(0.0, 2.0, 1),
        area(2.0, 4.0, 2),
    ];
    song.lanes.insert(TrackId(1), play(&comp));
    assert_eq!(heard(&song), [(1, 0.0, 2.0, 0.0), (3, 2.0, 4.0, 1.99)]);
}

#[test]
fn a_repeated_take_keeps_its_own_hits_until_a_copy_is_moved() {
    let (mut song, group) = song();
    song.items = Items::from_items((0..1000).flat_map(|n| {
        let position = 2.0 + n as f64 * 0.875;
        [audio(n + 1, 1, position, 1., 0.25), audio(n + 1001, 2, position, 1., 0.25)]
    }));
    let playing = song.playing(&group);
    for n in 0..1000 {
        let at = 2.5 + f64::from(n) * 0.875;
        assert_eq!(playing.heard(&hit(at)), [at]);
    }
    song.items = song
        .items
        .apply(&ItemAction::MoveItem {
            id: ItemId(1001),
            track: TrackId(1),
            position: 2.25,
        })
        .unwrap();
    assert_eq!(song.playing(&group).heard(&hit(2.5)), [2.75]);
}

#[test]
fn aligned_overlaps_keep_each_placement_including_crossfade_ties() {
    let (mut song, group) = song();
    let copies = [0., 0.025, 0.050, 0.051, 1.];
    song.items = Items::from_items(
        copies
            .into_iter()
            .enumerate()
            .flat_map(|(n, position)| [audio(n as u64 + 1, 1, position, 1., 0.), audio(n as u64 + 101, 2, position, 1., 0.)]),
    );
    assert_eq!(song.plays_all(&group, 0., &ClassLabel::new("Hit")), [0., 0.025, 0.050]);
}
