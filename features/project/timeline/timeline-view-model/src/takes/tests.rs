use comping::{Choice, Lane};
use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
use item::ItemId;
use timeline::TimelineAction;
use track::{Track, TrackAction};

use super::*;
use crate::editing_ui;

const KIT: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const ROOM: TrackId = TrackId(4);

fn on(track: TrackId, action: CompingAction) -> ProjectAction {
    LaneAction {
        owner: Owner::Track(track),
        action,
    }
    .into()
}

fn take(id: u64, track: TrackId, lane: u64, (start, end): (f64, f64), pass: Option<u64>) -> ProjectAction {
    let mut item = Item::new(ItemId(id), track, audio_item::KIND, start, end - start);
    item.lane = Some(LaneId(lane));
    if let Some(pass) = pass {
        recording::PassId(ItemId(pass)).stamp(&mut item);
    }
    ItemAction::AddItem { item }.into()
}

/// A kit of three mics, two lanes each (1 and 2 with the track's own number
/// before), playing the first; grouped.
fn kit(items: &[ProjectAction]) -> ProjectState {
    let tracks = [
        (KIT, "Kit", None),
        (KICK, "Kick", Some(KIT)),
        (SNARE, "Snare", Some(KIT)),
        (ROOM, "Room", Some(KIT)),
    ];
    let mut actions: Vec<ProjectAction> = Vec::new();
    for (id, name, parent) in tracks {
        let track = Track {
            parent,
            ..Track::new(id, name)
        };
        actions.push(TrackAction::AddTrack { track }.into());
    }
    for mic in [KICK, SNARE, ROOM] {
        for lane in [1, 2] {
            let lane = Lane::new(LaneId(mic.0 * 10 + lane), lane.to_string());
            actions.push(on(mic, CompingAction::AddLane { lane, at: None }));
        }
        actions.push(on(
            mic,
            CompingAction::PlayLane {
                lane: LaneId(mic.0 * 10 + 1),
            },
        ));
    }
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = [KICK, SNARE, ROOM].map(|mic| GroupTrack::new(mic, [])).into();
    actions.push(EditingAction::AddEditGroup { group }.into());
    actions.extend_from_slice(items);
    ProjectState::default().apply_all(&actions).expect("builds")
}

/// Two passes on every mic, 0 to 8 s; the room's lanes the other way round.
fn full() -> ProjectState {
    let whole = (0.0, 8.0);
    kit(&[
        take(21, KICK, 21, whole, Some(21)),
        take(22, KICK, 22, whole, Some(22)),
        take(31, SNARE, 31, whole, Some(21)),
        take(32, SNARE, 32, whole, Some(22)),
        take(41, ROOM, 42, whole, Some(21)),
        take(42, ROOM, 41, whole, Some(22)),
    ])
}

fn made(project: &ProjectState, edit: Option<Edit>) -> ProjectState {
    match edit.expect("something to do") {
        Edit::Together(actions) => project.apply_all(&actions).expect("fits"),
        Edit::Project(action) => project.apply(&action).expect("fits"),
        other => panic!("{other:?}"),
    }
}

fn stars(project: &ProjectState, id: u64) -> Option<Rating> {
    crate::rating_of(project.items.get(ItemId(id)).expect("there"))
}

fn after(timeline: &Timeline, action: TimelineAction) -> Timeline {
    timeline.apply(&action).expect("applies")
}

#[test]
fn a_lane_is_rated_on_every_mic_of_the_pass_and_cleared() {
    let (project, timeline) = (full(), Timeline::default());
    let rename = on(
        SNARE,
        CompingAction::RenameLane {
            id: LaneId(32),
            name: "Keeper".into(),
        },
    );
    let project = project.apply(&rename).unwrap();
    let rated = made(&project, rate(&project, &timeline, KICK, LaneId(22), 4));
    for id in [22, 32, 42] {
        assert_eq!(stars(&rated, id), Some(Rating::Up(4)));
    }
    for id in [21, 31, 41] {
        assert_eq!(stars(&rated, id), None);
    }
    assert_eq!(rating(&rated, &timeline.view, KICK, LaneId(22), None), Some(Rating::Up(4)));
    assert!(rate(&rated, &timeline, KICK, LaneId(22), 4).is_none(), "as it is");
    let cleared = made(&rated, rate(&rated, &timeline, KICK, LaneId(22), 0));
    assert!([22, 32, 42].iter().all(|id| stars(&cleared, *id).is_none()));

    // The shut kit's own row rates them the same.
    let shut = after(&timeline, TimelineAction::FoldTrack { track: KIT, folded: true });
    // Its lanes are the room's: the second pass is on the first of them.
    let lane = folds::stack(&project, &shut.view.folded, KIT).lanes()[0].id;
    let rated = made(&project, rate(&project, &shut, KIT, lane, 5));
    assert_eq!([22, 32, 42].map(|id| stars(&rated, id)), [Some(Rating::Up(5)); 3]);

    // One mic alone.
    let alone = after(&timeline, TimelineAction::SetGroupFollow { on: false });
    let rated = made(&project, rate(&project, &alone, KICK, LaneId(22), 1));
    assert_eq!((stars(&rated, 22), stars(&rated, 32)), (Some(Rating::Up(1)), None));
}

#[test]
fn a_lane_is_rated_over_the_time_selection() {
    let project = kit(&[
        take(21, KICK, 21, (0.0, 4.0), None),
        take(22, KICK, 21, (4.0, 8.0), None),
        take(31, SNARE, 31, (0.0, 4.0), None),
        take(32, SNARE, 31, (4.0, 8.0), None),
    ]);
    let range = Some(Range { start: 5.0, end: 6.0 });
    let timeline = after(&Timeline::default(), TimelineAction::SetTimeSelection { range });
    let rated = made(&project, rate(&project, &timeline, KICK, LaneId(21), 3));
    assert_eq!([21, 22, 31, 32].map(|id| stars(&rated, id).is_some()), [false, true, false, true]);
    let of = |within| rating(&rated, &timeline.view, KICK, LaneId(21), within);
    assert_eq!((of(range), of(Some(Range { start: 0.0, end: 4.0 }))), (Some(Rating::Up(3)), None));
    let nowhere = Some(Range { start: 9.0, end: 10.0 });
    let timeline = after(&timeline, TimelineAction::SetTimeSelection { range: nowhere });
    assert!(rate(&project, &timeline, KICK, LaneId(21), 3).is_none());
}

#[test]
fn takes_below_so_many_stars_arent_shown_and_what_plays_is_as_it_was() {
    let project = full();
    let timeline = Timeline::default();
    let project = made(&project, rate(&project, &timeline, KICK, LaneId(22), 4));
    let shown = |timeline: &Timeline| {
        let mut lanes = vec![LaneId(21), LaneId(22)];
        that_show(&project, &timeline.view, KICK, &mut lanes);
        lanes
    };
    assert_eq!(shown(&timeline).len(), 2);
    let from = |stars| after(&timeline, TimelineAction::ShowTakesFrom { stars });
    assert_eq!(shown(&from(4)), [LaneId(22)]);
    assert!(shown(&from(5)).is_empty());
    assert_eq!(shown(&after(&from(5), TimelineAction::ShowTakesFrom { stars: 0 })).len(), 2);
    assert_eq!(
        project.comping(Owner::Track(KICK)).active(),
        Some(Choice::Lane(LaneId(21))),
        "the take put away still plays"
    );
}

fn swiped(project: &ProjectState, timeline: &Timeline, track: TrackId, lane: LaneId) -> Option<Edit> {
    let (source, _) = shown_lane(project, &timeline.view, track, lane);
    let comp = crate::drag::swipe_comp(project, source);
    crate::drag::swipe_edit(project, timeline, track, comp, lane, 2.0, 4.0)
}

#[test]
fn a_mic_without_the_take_keeps_its_own_and_is_named() {
    let whole = (0.0, 8.0);
    let project = kit(&[
        take(21, KICK, 21, whole, Some(21)),
        take(22, KICK, 22, whole, Some(22)),
        take(31, SNARE, 31, whole, Some(21)),
        take(32, SNARE, 32, whole, Some(22)),
        // The room was put up for the first pass alone.
        take(41, ROOM, 41, whole, Some(21)),
    ]);
    let open = Timeline::default();
    let shut = after(&open, TimelineAction::FoldTrack { track: KIT, folded: true });
    // The shut kit's lanes are the room's, which has nothing on the second.
    let rated = made(&project, rate(&project, &shut, KIT, LaneId(42), 2));
    assert_eq!([22, 32, 41].map(|id| stars(&rated, id).is_some()), [true, true, false]);
    assert_eq!(rating(&rated, &shut.view, KIT, LaneId(42), None), Some(Rating::Up(2)));
    for (timeline, track, lane) in [(&open, KICK, 22), (&shut, KIT, 42)] {
        let edit = swiped(&project, timeline, track, LaneId(lane));
        let said = left_out(&project, timeline, edit.as_ref().unwrap());
        assert_eq!(said.as_deref(), Some("Missing on Room: kept as it was"));
        let now = made(&project, edit);
        let areas = |mic| now.comping(Owner::Track(mic)).active_comp().map(|comp| comp.areas.len());
        assert!(areas(KICK).is_some() && areas(SNARE).is_some());
        assert_eq!(now.comping(Owner::Track(ROOM)), project.comping(Owner::Track(ROOM)));
        assert_eq!(
            now.items.on(ROOM).collect::<Vec<_>>(),
            project.items.on(ROOM).collect::<Vec<_>>(),
            "its audio too"
        );
    }
}

#[test]
fn a_whole_kit_follows_whatever_its_lanes_are_numbered_and_nothing_is_said() {
    let (project, timeline) = (full(), Timeline::default());
    let edit = swiped(&project, &timeline, KICK, LaneId(22));
    assert_eq!(left_out(&project, &timeline, edit.as_ref().unwrap()), None);
    let now = made(&project, edit);
    let at_3 = |mic| {
        let comping = now.comping(Owner::Track(mic));
        let comp = comping.active_comp().unwrap();
        comp.areas[comp.area_at(3.0).unwrap()].lane
    };
    assert_eq!(
        [KICK, SNARE, ROOM].map(at_3),
        [22, 32, 41].map(LaneId),
        "the room's pass is on its first lane"
    );

    // Swapped back the quick way: the same three, the other pass.
    let mut timeline = after(&timeline, TimelineAction::SetEditCursor { at: 3.0 });
    timeline.presence.tracks = vec![KICK];
    let asked = crate::commands::resolve(
        key_bindings::Command::SwapCompArea { back: false },
        &crate::commands::Now {
            project: &now,
            timeline: &timeline,
            held: &[],
            held_from: None,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        },
    );
    let [crate::commands::Asked::Edit(edit)] = &asked[..] else {
        panic!("one edit: {asked:?}")
    };
    assert_eq!(left_out(&now, &timeline, edit), None);
    let now = made(&now, Some(edit.clone()));
    let at_3 = |mic| {
        let comping = now.comping(Owner::Track(mic));
        let comp = comping.active_comp().unwrap();
        comp.areas[comp.area_at(3.0).unwrap()].lane
    };
    assert_eq!([KICK, SNARE, ROOM].map(at_3), [21, 31, 42].map(LaneId));
}

#[test]
fn a_pass_is_promoted_by_its_id_and_the_menu_names_who_lacks_it() {
    let rename = on(
        ROOM,
        CompingAction::RenameLane {
            id: LaneId(41),
            name: "Close, loud".into(),
        },
    );
    let project = full().apply(&rename).unwrap();
    let missing: Vec<String> = editing_ui::promotions(&project, KICK, None)
        .into_iter()
        .map(|(_, _, m)| m)
        .collect();
    assert_eq!(missing, ["", ""]);
    let now = made(&project, editing_ui::promote(&project, KICK, LaneId(22), None));
    let room = now.comping(Owner::Track(ROOM));
    assert!(room.active_comp().unwrap().areas.iter().all(|area| area.lane == LaneId(41)));
    let gone = project.apply(&ItemAction::RemoveItem { id: ItemId(42) }.into()).unwrap();
    assert_eq!(editing_ui::promotions(&gone, KICK, None)[1].2, "Room");
}
