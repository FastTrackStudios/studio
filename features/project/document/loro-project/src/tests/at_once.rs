//! What two people do at the same moment to one thing: the rows of
//! `features/session/sync/CONFLICTS.md`. Each runs with either of the two
//! first to hear of the other, and with either of them winning a tie.

use comping::{Area, CompId, CompingAction, Lane, LaneId};
use group::{GroupAction, GroupId, Role};
use item::{ItemAction, ItemId, StretchMarker};
use mixer::{MixerAction, StripId};
use project::{
    HistoryAction, ProjectAction, ProjectError, ProjectRefusal, ProjectState, Replaced,
    lanes::{LaneAction, Owner},
};
use tempo_map::{TempoAction, TempoPoint};
use track::{TrackAction, TrackId};

use super::two_people::{copies, item, meet, run, track};
use crate::LoroProject;

/// `test` with two people, each of them first once.
fn both_ways(song: &[ProjectAction], test: impl Fn(&mut [LoroProject; 2], usize, usize)) {
    for (one, other) in [(0, 1), (1, 0)] {
        let mut people = copies::<2>(song);
        test(&mut people, one, other);
    }
}

fn place(id: u64, track: u64, position: f64) -> ProjectAction {
    let (id, track) = (ItemId(id), TrackId(track));
    ItemAction::MoveItem { id, track, position }.into()
}

fn trim(id: u64, start: f64, end: f64) -> ProjectAction {
    ItemAction::TrimItem {
        id: ItemId(id),
        start,
        end,
    }
    .into()
}

fn remove(id: u64) -> ProjectAction {
    TrackAction::RemoveTrack { id: TrackId(id) }.into()
}

fn volume(id: u64, gain: f64) -> ProjectAction {
    let id = StripId::Track(TrackId(id));
    MixerAction::SetVolume { id, gain }.into()
}

fn placed(state: &ProjectState, id: u64) -> (u64, f64) {
    let item = state.items.get(ItemId(id)).expect("the item");
    (item.track.0, item.position)
}

/// A song of three tracks, an item on the first.
fn song() -> Vec<ProjectAction> {
    vec![track(1, "Kick"), track(2, "Snare"), track(3, "Bass"), item(10, 1, 4.0)]
}

#[test]
fn two_people_move_one_item_and_it_lands_whole() {
    both_ways(&song(), |people, one, other| {
        run(&mut people[one], &[place(10, 2, 4.0)]);
        run(&mut people[other], &[place(10, 1, 9.0)]);
        let state = meet(people);
        let at = placed(&state, 10);
        assert!([(2, 4.0), (1, 9.0)].contains(&at), "a mix of the two: {at:?}");

        // Whoever's place it isn't is told, and nobody else.
        let told = [people[0].take_replaced(), people[1].take_replaced()];
        let lost = if at == (2, 4.0) { other } else { one };
        assert_eq!(told[1 - lost], Vec::<Replaced>::new());
        let [Replaced { by, what, deleted: false }] = told[lost].as_slice() else {
            panic!("told {:?}", told[lost])
        };
        assert_eq!(*by, people[1 - lost].author());
        assert!(!what.is_empty());
        assert_eq!(people[lost].take_replaced(), Vec::<Replaced>::new(), "said once");
    });
}

#[test]
fn a_track_renamed_by_one_and_coloured_and_sized_by_another_is_all_three() {
    both_ways(&song(), |people, one, other| {
        let id = TrackId(1);
        let name = "Renamed".to_owned();
        run(&mut people[one], &[TrackAction::RenameTrack { id, name }.into()]);
        let color = Some(0x0012_3456);
        run(&mut people[other], &[MixerAction::SetColor { id, color }.into()]);
        let height = Some(90);
        run(&mut people[other], &[TrackAction::SetHeight { id, height }.into()]);
        let state = meet(people);
        let track = state.tracks.get(id).unwrap();
        assert_eq!((track.name.as_str(), track.height), ("Renamed", height));
        assert_eq!(state.mixer.look(id).color, color);
    });
}

#[test]
fn an_item_moved_by_one_and_trimmed_by_another_is_both() {
    both_ways(&song(), |people, one, other| {
        run(&mut people[one], &[place(10, 2, 4.0)]);
        run(&mut people[other], &[trim(10, 4.25, 4.75)]);
        let state = meet(people);
        assert_eq!(placed(&state, 10), (2, 4.25));
        assert_eq!(state.items.get(ItemId(10)).unwrap().length, 0.5);
    });
}

#[test]
fn a_track_deleted_under_someone_working_on_it_comes_back() {
    let work: [ProjectAction; 4] = [item(20, 1, 8.0), volume(1, 0.5), place(10, 1, 6.0), trim(10, 4.0, 4.5)];
    for work in work {
        both_ways(&song(), |people, one, other| {
            run(&mut people[one], std::slice::from_ref(&work));
            let had = people[one].state();
            run(&mut people[other], &[remove(1)]);
            let state = meet(people);
            assert_eq!(state, had, "as whoever worked on it had it: {work:?}");

            assert_eq!(people[one].take_replaced(), Vec::<Replaced>::new());
            let back = Replaced {
                by: people[one].author(),
                what: vec!["Kick".into()],
                deleted: true,
            };
            assert_eq!(people[other].take_replaced(), [back]);

            // Nothing is left of the delete to take back, and trying does
            // no harm: the undo after it is the step before.
            let refused = people[other].execute_all(&[ProjectAction::History(HistoryAction::Undo)]);
            assert!(
                matches!(refused, Err(ProjectError::Project(ProjectRefusal::Overwritten { .. }))),
                "{one} {work:?} {refused:?}"
            );
            assert_eq!(meet(people), had);
            // The work is still a step of whoever did it.
            people[one]
                .execute_all(&[ProjectAction::History(HistoryAction::Undo)])
                .unwrap_or_else(|why| panic!("their own step, {one}: {work:?}: {why:?}"));
            let undone = meet(people);
            assert_eq!(undone.tracks.all().len(), 3);
            assert_eq!(placed(&undone, 10), (1, 4.0));
        });
    }
}

#[test]
fn a_folder_somebody_puts_a_track_in_isnt_deleted() {
    both_ways(&song(), |people, one, other| {
        let into = TrackAction::MoveTrack {
            id: TrackId(2),
            to: 1,
            parent: Some(TrackId(3)),
        };
        run(&mut people[one], &[into.into()]);
        run(&mut people[other], &[remove(3)]);
        let state = meet(people);
        assert_eq!(state.tracks.get(TrackId(2)).unwrap().parent, Some(TrackId(3)));
    });
}

#[test]
fn an_item_deleted_under_someone_editing_it_comes_back() {
    both_ways(&song(), |people, one, other| {
        run(&mut people[one], &[place(10, 2, 6.0)]);
        run(&mut people[other], &[ItemAction::RemoveItem { id: ItemId(10) }.into()]);
        let state = meet(people);
        assert_eq!(placed(&state, 10), (2, 6.0));
        let told = people[other].take_replaced();
        assert!(matches!(told.as_slice(), [Replaced { deleted: true, .. }]), "{told:?}");
    });
}

#[test]
fn a_delete_that_had_seen_the_work_stays() {
    both_ways(&song(), |people, one, other| {
        run(&mut people[one], &[item(20, 1, 8.0)]);
        meet(people);
        run(&mut people[other], &[remove(1)]);
        // Work somewhere else at the same moment brings nothing back.
        run(&mut people[one], &[volume(2, 0.5)]);
        let state = meet(people);
        assert_eq!(state.tracks.all().len(), 2);
        assert!(state.items.all().is_empty());
        assert_eq!(people[other].take_replaced(), Vec::<Replaced>::new());
        // And undo has it all again.
        people[other]
            .execute_all(&[ProjectAction::History(HistoryAction::Undo)])
            .expect("the delete");
        assert_eq!(meet(people).items.all().len(), 2);
    });
}

#[test]
fn folders_never_loop() {
    both_ways(&song(), |people, one, other| {
        let into = |id, parent, to| -> ProjectAction {
            TrackAction::MoveTrack {
                id: TrackId(id),
                to,
                parent: Some(TrackId(parent)),
            }
            .into()
        };
        run(&mut people[one], &[into(1, 2, 1)]);
        run(&mut people[other], &[into(2, 1, 1)]);
        let state = meet(people);
        let parent = |id| state.tracks.get(TrackId(id)).unwrap().parent;
        let inside = [parent(1), parent(2)].into_iter().flatten().count();
        assert_eq!(inside, 1, "one is in the other: {:?} {:?}", parent(1), parent(2));
    });
}

/// Twenty items, moved to a grid by one person and to another grid by the
/// other, the two overlapping in the middle.
#[test]
fn two_bulk_edits_never_mix() {
    let mut song = song();
    song.extend((100..120).map(|id| item(id, 1, id as f64)));
    // The later begun is the longer, or the shorter, or neither.
    for (first, second) in [(100..112, 105..120), (100..118, 110..120), (105..120, 100..110)] {
        both_ways(&song, |people, one, other| {
            let moved = |ids: std::ops::Range<u64>, by: f64| ids.map(|id| place(id, 1, id as f64 + by)).collect::<Vec<_>>();
            run(&mut people[one], &moved(first.clone(), 0.25));
            run(&mut people[other], &moved(second.clone(), 0.5));
            let state = meet(people);
            let by = |state: &ProjectState, id: u64| placed(state, id).1 - id as f64;
            let shared: Vec<u64> = first.clone().filter(|id| second.contains(id)).collect();
            let whose = by(&state, shared[0]);
            for id in 100..120 {
                let expected = match (first.contains(&id), second.contains(&id)) {
                    (true, true) => whose,
                    (true, false) => 0.25,
                    (false, true) => 0.5,
                    (false, false) => 0.0,
                };
                assert_eq!(by(&state, id), expected, "item {id}");
            }
            // Whoever's stands takes it back: the other's is there, whole.
            let (winner, others) = if whose == 0.25 { (one, 0.5) } else { (other, 0.25) };
            people[winner]
                .execute_all(&[ProjectAction::History(HistoryAction::Undo)])
                .expect("their own step");
            let state = meet(people);
            for id in 100..120 {
                let is_others = if winner == one { second.contains(&id) } else { first.contains(&id) };
                assert_eq!(by(&state, id), if is_others { others } else { 0.0 }, "item {id}, undone");
            }
        });
    }
}

/// Changes that arrive twice, or in pieces, settle nothing twice.
#[test]
fn settling_is_done_once() {
    let mut people = copies::<2>(&song());
    run(&mut people[0], &[item(20, 1, 8.0)]);
    run(&mut people[1], &[remove(1)]);
    let gone = people[1].updates_since(&people[0].version()).unwrap().unwrap();
    people[0].receive(std::slice::from_ref(&gone)).unwrap();
    let after = people[0].version();
    people[0].receive(&[gone.clone(), gone]).unwrap();
    assert_eq!(people[0].version(), after);
    assert_eq!(meet(&mut people).tracks.all().len(), 3);
}

// ── parts of one value ─────────────────────────────────────────────────

fn on_kick(action: CompingAction) -> ProjectAction {
    let owner = Owner::Track(TrackId(1));
    LaneAction { owner, action }.into()
}

fn swipe(start: f64, end: f64, lane: u64) -> ProjectAction {
    on_kick(CompingAction::AddCompArea {
        comp: CompId(1),
        area: Area {
            fade_in: 0.01,
            fade_out: 0.01,
            ..Area::new(start, end, LaneId(lane))
        },
    })
}

/// The song with four lanes on the kick.
fn with_lanes() -> Vec<ProjectAction> {
    let lane = |id: u64| {
        let lane = Lane::new(LaneId(id), id.to_string());
        on_kick(CompingAction::AddLane { lane, at: None })
    };
    song().into_iter().chain((1..=4).map(lane)).collect()
}

/// A comp of the first lane, 16 s, begun.
fn a_comp() -> [ProjectAction; 2] {
    [
        on_kick(CompingAction::CreateComp {
            id: CompId(1),
            name: "Comp".into(),
        }),
        on_kick(CompingAction::CompWholeLane {
            comp: CompId(1),
            lane: LaneId(1),
            start: 0.0,
            end: 16.0,
        }),
    ]
}

/// `(start, end, lane)` of what the kick is comped from.
fn comped(state: &ProjectState) -> Vec<(f64, f64, u64)> {
    let kick = state.comping(Owner::Track(TrackId(1)));
    let areas = kick.comp(CompId(1)).map(|comp| comp.areas.clone()).unwrap_or_default();
    areas.iter().map(|area| (area.start, area.end, area.lane.0)).collect()
}

fn nothing_said(people: &mut [LoroProject; 2]) {
    for one in people {
        assert_eq!(one.take_replaced(), Vec::<Replaced>::new(), "both kept: nothing to say");
    }
}

#[test]
fn two_people_comp_different_regions_and_each_undoes_their_own() {
    let begun: Vec<ProjectAction> = with_lanes().into_iter().chain(a_comp()).collect();
    let both = [(0.0, 2.0, 1), (2.0, 4.0, 2), (4.0, 8.0, 1), (8.0, 9.0, 3), (9.0, 16.0, 1)];
    both_ways(&begun, |people, one, other| {
        run(&mut people[one], &[swipe(2.0, 4.0, 2)]);
        run(&mut people[other], &[swipe(8.0, 9.0, 3)]);
        assert_eq!(comped(&meet(people)), both);
        nothing_said(people);
        let state = meet(people);
        let kick = state.comping(Owner::Track(TrackId(1)));
        assert!(
            kick.comps()[0].areas[1..4].iter().all(|area| area.fade_in == 0.01),
            "the seams cross as they did"
        );
        run(&mut people[one], &[ProjectAction::History(HistoryAction::Undo)]);
        assert_eq!(comped(&meet(people)), [(0.0, 8.0, 1), (8.0, 9.0, 3), (9.0, 16.0, 1)]);
        assert_eq!(people[one].skipped(), None);
        run(&mut people[one], &[ProjectAction::History(HistoryAction::Redo)]);
        assert_eq!(comped(&meet(people)), both);
    });
}

/// The first swipe on a track makes its comp: two people's at once are one
/// comp with both swipes.
#[test]
fn two_first_swipes_at_once_are_both_there() {
    both_ways(&with_lanes(), |people, one, other| {
        let first = |swiped: ProjectAction| a_comp().into_iter().chain([swiped]).collect::<Vec<_>>();
        run(&mut people[one], &first(swipe(2.0, 4.0, 2)));
        run(&mut people[other], &first(swipe(8.0, 9.0, 3)));
        assert_eq!(comped(&meet(people)).iter().map(|area| area.2).collect::<Vec<_>>(), [1, 2, 1, 3, 1]);
    });
}

#[test]
fn swipes_over_each_other_leave_one_of_them_there_and_nothing_mixed() {
    let begun: Vec<ProjectAction> = with_lanes().into_iter().chain(a_comp()).collect();
    both_ways(&begun, |people, one, other| {
        run(&mut people[one], &[swipe(2.0, 6.0, 2)]);
        run(&mut people[other], &[swipe(4.0, 8.0, 3)]);
        let at = comped(&meet(people));
        let over = [(0.0, 2.0, 1), (2.0, 6.0, 2), (6.0, 8.0, 3), (8.0, 16.0, 1)];
        let under = [(0.0, 2.0, 1), (2.0, 4.0, 2), (4.0, 8.0, 3), (8.0, 16.0, 1)];
        assert!(at == over || at == under, "{at:?}");
    });
}

#[test]
fn a_lane_added_and_another_renamed_are_both_there() {
    both_ways(&with_lanes(), |people, one, other| {
        let lane = Lane::new(LaneId(9), "New");
        run(&mut people[one], &[on_kick(CompingAction::AddLane { lane, at: Some(1) })]);
        let name = "Keeper".into();
        run(&mut people[other], &[on_kick(CompingAction::RenameLane { id: LaneId(3), name })]);
        let state = meet(people);
        let kick = state.comping(Owner::Track(TrackId(1)));
        let names: Vec<&str> = kick.lanes().iter().map(|lane| lane.name.as_str()).collect();
        assert_eq!(names, ["1", "New", "2", "Keeper", "4"]);
        nothing_said(people);
    });
}

#[test]
fn a_tempo_added_and_another_changed_are_both_there() {
    let song: Vec<ProjectAction> = song()
        .into_iter()
        .chain([8.0, 16.0].map(|at| {
            TempoAction::AddTempoPoint {
                point: TempoPoint::new(at, 100.0),
            }
            .into()
        }))
        .collect();
    both_ways(&song, |people, one, other| {
        run(&mut people[one], &[TempoAction::SetPointTempo { index: 1, bpm: 90.0 }.into()]);
        let point = TempoPoint::new(4.0, 140.0);
        run(
            &mut people[other],
            &[
                TempoAction::AddTempoPoint { point }.into(),
                TempoAction::SetSongTempo { bpm: 80.0 }.into(),
            ],
        );
        let state = meet(people);
        let points: Vec<(f64, f64)> = state.tempo.points().iter().map(|point| (point.at, point.bpm)).collect();
        assert_eq!((state.tempo.bpm, points), (80.0, vec![(4.0, 140.0), (8.0, 100.0), (16.0, 90.0)]));
        nothing_said(people);
    });
}

#[test]
fn stretch_markers_added_and_moved_at_once_are_all_there() {
    let marker = |position: f64, source: f64| StretchMarker::new(position, source);
    let id = ItemId(10);
    let song: Vec<ProjectAction> = song()
        .into_iter()
        .chain([0.1, 0.2].map(|at| {
            ItemAction::AddStretchMarker {
                id,
                marker: marker(at, at),
            }
            .into()
        }))
        .collect();
    both_ways(&song, |people, one, other| {
        let moved = marker(0.25, 0.2);
        run(
            &mut people[one],
            &[ItemAction::SetStretchMarker {
                id,
                index: 1,
                marker: moved,
            }
            .into()],
        );
        run(
            &mut people[other],
            &[ItemAction::AddStretchMarker {
                id,
                marker: marker(0.05, 0.05),
            }
            .into()],
        );
        let state = meet(people);
        assert_eq!(
            state.items.get(id).unwrap().stretch_markers,
            [marker(0.05, 0.05), marker(0.1, 0.1), moved]
        );
        nothing_said(people);
    });
}

#[test]
fn a_track_put_in_a_group_and_one_taken_out_at_once_both_hold() {
    let id = GroupId(1);
    let add = |track: u64| {
        let track = TrackId(track);
        ProjectAction::from(GroupAction::AddMember {
            id,
            track,
            role: Role::Both,
        })
    };
    let group = GroupAction::CreateGroup {
        id,
        name: "Kit".into(),
        linked: None,
    };
    let song: Vec<ProjectAction> = song().into_iter().chain([group.into(), add(1), add(2)]).collect();
    both_ways(&song, |people, one, other| {
        run(&mut people[one], &[add(3)]);
        run(&mut people[other], &[GroupAction::RemoveMember { id, track: TrackId(1) }.into()]);
        let state = meet(people);
        let members: Vec<u64> = state.groups.get(id).unwrap().members.keys().map(|track| track.0).collect();
        assert_eq!(members, [2, 3]);
        nothing_said(people);
    });
}

/// A window opened on what these wrote, before any of them had parts.
#[test]
fn a_song_kept_by_parts_opens_the_same_after_every_edit() {
    let begun: Vec<ProjectAction> = with_lanes().into_iter().chain(a_comp()).collect();
    let mut people = copies::<2>(&begun);
    for n in 0..30_u32 {
        let at = f64::from(n % 15);
        run(&mut people[(n % 2) as usize], &[swipe(at, at + 0.5, u64::from(n % 4) + 1)]);
        meet(&mut people);
    }
}
