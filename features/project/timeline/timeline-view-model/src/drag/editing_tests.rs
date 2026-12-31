//! Editing recorded parts by mouse: several items at once, take lanes,
//! gain, fades, crossfades, stretching and snapping to neighbours.

use audio_item::AudioItem;
use comping::{Choice, Lane};
use item::{Fade, FadeShape, Item, ItemAction, StretchMarker};
use project::ProjectAction;
use timeline::Reshape;
use track::{Track, TrackAction};

use super::*;

const VOX: TrackId = TrackId(1);
const GTR: TrackId = TrackId(2);
const BASS: TrackId = TrackId(3);
const A: ItemId = ItemId(10);
const B: ItemId = ItemId(11);
const C: ItemId = ItemId(12);
/// 100 pixels a second: an edge is grabbed within 0.06 s.
const PPS: f64 = 100.0;

fn audio(id: ItemId, track: TrackId, position: f64, length: f64) -> Item {
    Item {
        offset: 5.0,
        ..AudioItem::new("take.wav").item(id, track, position, length)
    }
}

fn song(items: impl IntoIterator<Item = Item>) -> ProjectState {
    let tracks = [(VOX, "Vox"), (GTR, "Gtr"), (BASS, "Bass")].map(|(id, name)| {
        ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(id, name),
        })
    });
    let actions: Vec<ProjectAction> = tracks
        .into_iter()
        .chain(items.into_iter().map(|item| ItemAction::AddItem { item }.into()))
        .collect();
    ProjectState::default().apply_all(&actions).expect("builds")
}

fn selecting(items: &[ItemId]) -> Timeline {
    let mut timeline = Timeline::default();
    timeline.presence.items = items.to_vec();
    timeline
}

fn at(seconds: f64, track: TrackId) -> PointerAt {
    PointerAt {
        seconds,
        track: Some(track),
        across: 0.6,
    }
}

fn down(across: f64, at: PointerAt) -> PointerAt {
    PointerAt { across, ..at }
}

/// The song after a drag let go, which is one step or nothing.
fn after(song: &ProjectState, timeline: &Timeline, (from, to): (PointerAt, PointerAt), held: Held) -> ProjectState {
    let bindings = Bindings::default();
    let grab = press(song, timeline, from, None, PPS, held, &bindings).expect("grabs");
    let edits = release(song, timeline, grab, to, held, &bindings);
    let going = land::Motion::default().preview(song, timeline, grab, to, held, &bindings);
    let done = match &edits[..] {
        [] => song.clone(),
        [Edit::Project(action)] => song.apply(action).expect("the contracts take it"),
        [Edit::Together(actions)] => song.apply_all(actions).expect("the contracts take it"),
        more => panic!("one step: {more:?}"),
    };
    // What's drawn on the way is what letting go does.
    for landing in going.iter().filter(|landing| landing.how != Reshape::Copy) {
        let item = done.items.get(landing.item).expect("still there");
        assert!(
            (item.position - landing.start).abs() < 1e-9 && (item.end() - landing.end).abs() < 1e-9 && item.track == landing.track,
            "{landing:?} {item:?}"
        );
    }
    done
}

fn span(song: &ProjectState, id: ItemId) -> (f64, f64) {
    let item = song.items.get(id).expect("there");
    let round = |x: f64| (x * 1e6).round() / 1e6;
    (round(item.position), round(item.end()))
}

fn fades(song: &ProjectState, id: ItemId) -> (f64, f64) {
    let item = song.items.get(id).expect("there");
    let round = |x: f64| (x * 1e6).round() / 1e6;
    (round(item.fade_in.seconds), round(item.fade_out.seconds))
}

// ── several at once ──────────────────────────────────────────────────

#[test]
fn selected_items_move_together_keeping_time_and_tracks_apart() {
    let song = song([audio(A, VOX, 2.0, 1.0), audio(B, VOX, 3.0, 1.0), audio(C, GTR, 4.0, 1.0)]);
    let done = after(&song, &selecting(&[A, B, C]), (at(2.5, VOX), at(3.0, GTR)), Held::NONE);
    assert_eq!(
        [A, B, C].map(|id| (span(&done, id).0, done.items.get(id).unwrap().track)),
        [(2.5, GTR), (3.5, GTR), (4.5, BASS)]
    );
    assert_eq!(
        [A, B].map(|id| fades(&done, id)),
        [(0.0, 0.0); 2],
        "no crossfade with one another on the way"
    );
    let kept = after(&song, &selecting(&[A, B, C]), (at(3.5, VOX), at(0.0, BASS)), Held::NONE);
    assert_eq!(
        [A, C].map(|id| (span(&kept, id).0, kept.items.get(id).unwrap().track)),
        [(0.0, GTR), (2.0, BASS)],
        "as far as they all can go"
    );
}

#[test]
fn an_unselected_item_moves_alone_and_a_group_moves_whole() {
    let grouped = |item: Item| Item { group: Some(7), ..item };
    let song = song([
        grouped(audio(A, VOX, 2.0, 1.0)),
        grouped(audio(B, GTR, 2.0, 1.0)),
        audio(C, BASS, 2.0, 1.0),
    ]);
    let done = after(&song, &selecting(&[C]), (at(2.5, VOX), at(3.5, VOX)), Held::NONE);
    assert_eq!([A, B, C].map(|id| span(&done, id).0), [3.0, 3.0, 2.0]);
    let copied = after(&song, &selecting(&[]), (at(2.5, VOX), at(6.5, VOX)), Held::ALT);
    let copies: Vec<&Item> = copied.items.all().iter().filter(|item| item.position == 6.0).collect();
    assert_eq!(
        copies.iter().map(|item| (item.track, item.group)).collect::<Vec<_>>(),
        [(VOX, Some(8)), (GTR, Some(8))],
        "a group of their own"
    );
}

/// Two mics of a kit, the second ringing on longer, and a bass: the same
/// moment of the kit stays the same moment.
#[test]
fn a_kits_slice_takes_the_other_mics_along() {
    use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
    const D: ItemId = ItemId(13);
    const E: ItemId = ItemId(14);
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = vec![GroupTrack::new(VOX, []), GroupTrack::new(GTR, [])];
    let song = song([
        audio(A, VOX, 2.0, 1.0),
        audio(B, VOX, 4.0, 1.0),
        audio(C, GTR, 2.0, 1.0),
        audio(D, GTR, 4.0, 1.5),
        audio(E, BASS, 2.0, 1.0),
    ])
    .apply(&EditingAction::AddEditGroup { group }.into())
    .expect("builds");
    let starts = |song: &ProjectState| [A, B, C, D, E].map(|id| span(song, id).0);
    let none = selecting(&[]);
    let moved = after(&song, &none, (at(2.5, VOX), at(2.6, VOX)), Held::NONE);
    assert_eq!(starts(&moved), [2.1, 4.0, 2.1, 4.0, 2.0]);
    let last = after(&song, &none, (at(4.5, VOX), at(4.6, VOX)), Held::NONE);
    assert_eq!(starts(&last), [2.0, 4.1, 2.0, 4.1, 2.0], "it only rings longer");
    let cut = after(&song, &none, (at(4.01, GTR), at(4.21, GTR)), Held::NONE);
    assert_eq!(starts(&cut), [2.0, 4.21, 2.0, 4.21, 2.0], "trimmed on both, to the pointer");
    // Off to another track it goes by itself.
    let off = after(&song, &none, (at(2.5, GTR), at(8.5, BASS)), Held::NONE);
    assert_eq!(starts(&off), [2.0, 4.0, 8.0, 4.0, 2.0]);
    // A click selects the moment, a razor cuts it on every mic.
    assert_eq!(along::with_groups(&song, &[A]), [A, C]);
    let mut razored = selecting(&[]);
    razored.presence.razor = vec![RazorArea {
        track: VOX,
        range: Range { start: 2.0, end: 3.0 },
    }];
    let edits = move_razor(&song, &razored, 0.5, false);
    let [Edit::Together(actions), ..] = &edits[..] else {
        panic!("one step: {edits:?}")
    };
    let razored = song.apply_all(actions).expect("the contracts take it");
    assert_eq!(starts(&razored), [2.5, 4.0, 2.5, 4.0, 2.0]);
    // Slipped into the next mic's row, each stays on its own.
    let slipped = after(&song, &none, (at(2.5, VOX), at(2.6, GTR)), Held::NONE);
    assert_eq!(starts(&slipped), [2.1, 4.0, 2.1, 4.0, 2.0]);
    assert_eq!([A, C].map(|id| slipped.items.get(id).unwrap().track), [VOX, GTR]);
    // Areas that differ from mic to mic: all of them on both.
    let area = |track, start, end| RazorArea {
        track,
        range: Range { start, end },
    };
    let mut over = over_groups(
        &song,
        &Timeline::default(),
        &[area(VOX, 1.0, 2.0), area(GTR, 1.5, 2.5), area(BASS, 0.0, 9.0)],
    );
    over.sort_by_key(|one| one.track);
    let mut expected = [area(VOX, 1.0, 2.5), area(GTR, 1.0, 2.5), area(BASS, 0.0, 9.0)];
    expected.sort_by_key(|one| one.track);
    assert_eq!(over, expected);
}

/// Two mics with two takes each, all of one length: a take goes with the
/// same pass on the other mic, never with every take.
#[test]
fn a_take_goes_with_its_own_pass_on_the_other_mics() {
    use comping::{CompingAction, Lane, LaneId};
    use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
    const D: ItemId = ItemId(13);
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = vec![GroupTrack::new(VOX, []), GroupTrack::new(GTR, [])];
    let lane = |track, id, name: &str| {
        project::ProjectAction::from(project::lanes::LaneAction {
            owner: project::lanes::Owner::Track(track),
            action: CompingAction::AddLane {
                lane: Lane::new(LaneId(id), name),
                at: None,
            },
        })
    };
    // The second mic's lanes are the other way up.
    let lanes = [
        lane(VOX, 1, "Take 1"),
        lane(VOX, 2, "Take 2"),
        lane(GTR, 1, "Take 2"),
        lane(GTR, 2, "Take 1"),
    ];
    let on = |item: Item, lane| Item {
        lane: Some(LaneId(lane)),
        ..item
    };
    let mut actions = lanes.to_vec();
    actions.push(EditingAction::AddEditGroup { group }.into());
    for item in [
        on(audio(A, VOX, 2.0, 1.0), 1),
        on(audio(B, VOX, 2.0, 1.0), 2),
        on(audio(C, GTR, 2.0, 1.0), 1),
        on(audio(D, GTR, 2.0, 1.0), 2),
    ] {
        actions.push(ItemAction::AddItem { item }.into());
    }
    let song = song([]).apply_all(&actions).expect("builds");
    let playing = |id: ItemId| item_editing::plays(&song, song.items.get(id).unwrap());
    if playing(A) == playing(D) {
        assert_eq!(along::with_groups(&song, &[A]), [A, D]);
    }
    if playing(B) == playing(C) {
        assert_eq!(along::with_groups(&song, &[B]), [B, C]);
    }
}

#[test]
fn automatic_crossfades_obey_the_view_when_moving() {
    let song = song([audio(A, VOX, 2., 2.), audio(B, VOX, 6., 2.)]);
    let mut selected = selecting(&[A]);
    selected.view.fades.automatic = false;
    let done = after(&song, &selected, (at(2.5, VOX), at(5., VOX)), Held::NONE);
    assert_eq!(fades(&done, A), (0., 0.));
    assert_eq!(fades(&done, B), (0., 0.));
    selected.view.fades.automatic = true;
    selected.view.fades.shape = Some(item::FadeShape::SlowStartEnd);
    let done = after(&song, &selected, (at(2.5, VOX), at(5., VOX)), Held::NONE);
    assert_eq!(fades(&done, A), (0., 0.5));
    assert_eq!(done.items.get(B).unwrap().fade_in.shape, item::FadeShape::SlowStartEnd);
}

#[test]
fn dragging_a_group_draws_every_destination_but_builds_the_crossfade_only_on_release() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, VOX, 4.0, 2.0), audio(C, VOX, 8.0, 2.0)]);
    let timeline = selecting(&[A, B]);
    let bindings = Bindings::default();
    let grab = press(&song, &timeline, at(2.5, VOX), None, PPS, Held::NONE, &bindings).unwrap();
    let to = at(5.0, VOX);
    let mut motion = land::Motion::default();
    let drawn = motion.preview(&song, &timeline, grab, to, Held::NONE, &bindings);
    let committed = land::land(&song, &timeline, grab, to, Held::NONE, &bindings);
    assert_eq!(drawn.len(), 2);
    assert_eq!(motion.preview(&song, &timeline, grab, to, Held::NONE, &bindings), drawn);
    let alone = selecting(&[A]);
    let changed = motion.preview(&song, &alone, grab, to, Held::NONE, &bindings);
    assert_eq!(
        changed,
        land::Motion::default().preview(&song, &alone, grab, to, Held::NONE, &bindings)
    );
    assert_eq!(changed.len(), 1);
    assert!(
        drawn
            .iter()
            .map(land::Landing::gesture)
            .eq(committed.iter().map(land::Landing::gesture))
    );
    assert_eq!(drawn.iter().map(|part| part.actions.len()).sum::<usize>(), 2);
    assert!(committed.iter().map(|part| part.actions.len()).sum::<usize>() > 2);
}

#[test]
fn several_moved_onto_another_crossfade_with_it() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, VOX, 4.0, 2.0), audio(C, VOX, 8.0, 2.0)]);
    let done = after(&song, &selecting(&[A, B]), (at(2.5, VOX), at(5.0, VOX)), Held::NONE);
    assert_eq!(
        (fades(&done, A), fades(&done, B), fades(&done, C)),
        ((0.0, 0.0), (0.0, 0.5), (0.5, 0.0))
    );
}

#[test]
fn clips_moved_into_a_longer_one_or_to_its_start_keep_their_fades() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, GTR, 2.0, 2.0), audio(C, VOX, 8.0, 20.0)]);
    for to in [8.5, 10.5] {
        let done = after(&song, &selecting(&[A, B]), (at(2.5, VOX), at(to, VOX)), Held::NONE);
        assert_eq!(span(&done, A), (to - 0.5, to + 1.5));
        assert_eq!((fades(&done, A), fades(&done, C)), ((0.0, 0.0), (0.0, 0.0)), "to {to}");
    }
}

#[test]
fn a_trim_a_fade_and_a_slip_do_the_same_to_all() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, GTR, 2.0, 3.0)]);
    let both = selecting(&[A, B]);
    let trimmed = after(&song, &both, (at(4.0, VOX), at(3.5, VOX)), Held::NONE);
    assert_eq!((span(&trimmed, A), span(&trimmed, B)), ((2.0, 3.5), (2.0, 4.5)));
    let faded = after(&song, &both, (down(0.1, at(2.0, VOX)), at(2.5, VOX)), Held::NONE);
    assert_eq!((fades(&faded, A), fades(&faded, B)), ((0.5, 0.0), (0.5, 0.0)));
    let slipped = after(&song, &both, (at(3.0, VOX), at(3.25, VOX)), Held::CTRL_ALT);
    assert_eq!([A, B].map(|id| slipped.items.get(id).unwrap().offset), [5.25, 5.25]);
}

#[test]
fn a_trim_stops_where_the_content_starts_and_takes_the_fades_with_it() {
    let song = song([Item {
        offset: 0.5,
        fade_out: Fade::linear(1.5),
        ..audio(A, VOX, 2.0, 2.0)
    }]);
    let none = selecting(&[]);
    assert_eq!(span(&after(&song, &none, (at(2.0, VOX), at(0.0, VOX)), Held::NONE), A), (1.5, 4.0));
    let short = after(&song, &none, (at(4.0, VOX), at(3.0, VOX)), Held::NONE);
    assert_eq!((span(&short, A), fades(&short, A)), ((2.0, 3.0), (0.0, 1.0)));
}

#[test]
fn a_marquee_takes_whole_groups() {
    let song = song([
        Item {
            group: Some(1),
            ..audio(A, VOX, 2.0, 1.0)
        },
        Item {
            group: Some(1),
            ..audio(B, BASS, 2.0, 1.0)
        },
        audio(C, GTR, 2.0, 1.0),
    ]);
    let bindings = Bindings::default();
    let grab = press(&song, &Timeline::default(), at(5.0, VOX), None, PPS, Held::NONE, &bindings).expect("grabs");
    let edits = release(&song, &Timeline::default(), grab, at(2.5, VOX), Held::NONE, &bindings);
    assert_eq!(
        edits,
        [Edit::Timeline(TimelineAction::SelectItems {
            items: vec![A, B],
            how: Pick::Only
        })]
    );
}

// ── take lanes ───────────────────────────────────────────────────────

/// Two takes on one track, the first playing.
fn takes() -> ProjectState {
    let on = |action| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(VOX),
            action,
        })
    };
    let lanes = [LaneId(1), LaneId(2)].map(|id| {
        on(CompingAction::AddLane {
            lane: Lane::new(id, "Take"),
            at: None,
        })
    });
    let items = [(A, 1), (B, 2)].map(|(id, lane)| {
        ItemAction::AddItem {
            item: Item {
                lane: Some(LaneId(lane)),
                ..audio(id, VOX, 2.0, 2.0)
            },
        }
        .into()
    });
    let actions: Vec<ProjectAction> = lanes
        .into_iter()
        .chain(items)
        .chain([on(CompingAction::PlayLane { lane: LaneId(1) })])
        .collect();
    song([]).apply_all(&actions).expect("builds")
}

fn held_item(song: &ProjectState, timeline: &Timeline, lane: Option<LaneId>) -> Option<ItemId> {
    match press(song, timeline, at(3.0, VOX), lane, PPS, Held::CTRL_ALT, &Bindings::default()) {
        Some(Grab::Slip { item, .. }) => Some(item),
        _ => None,
    }
}

#[test]
fn a_press_takes_the_lane_under_it_or_what_plays_never_a_hidden_take() {
    let song = takes();
    assert_eq!(song.comping(Owner::Track(VOX)).active(), Some(Choice::Lane(LaneId(1))));
    let mut shown = Timeline::default();
    shown.view.lanes_shown = vec![VOX];
    assert_eq!(held_item(&song, &Timeline::default(), None), Some(A), "put away: what plays");
    assert_eq!(held_item(&song, &shown, Some(LaneId(2))), Some(B));
    assert_eq!(held_item(&song, &shown, None), Some(A), "over the head: what plays");
}

#[test]
fn a_marquee_and_a_razor_leave_a_hidden_take_alone() {
    let song = takes();
    let bindings = Bindings::default();
    let picked = |timeline: &Timeline, (from, to): (f64, f64)| {
        let grab = Grab::Marquee {
            from: down(from, at(1.0, VOX)),
            add: false,
        };
        match &release(&song, timeline, grab, down(to, at(5.0, VOX)), Held::NONE, &bindings)[..] {
            [Edit::Timeline(TimelineAction::SelectItems { items, .. })] => items.clone(),
            other => panic!("a selection: {other:?}"),
        }
    };
    assert_eq!(picked(&Timeline::default(), (0.0, 1.0)), [A]);
    let mut shown = Timeline::default();
    shown.view.lanes_shown = vec![VOX];
    assert_eq!(picked(&shown, (0.9, 1.0)), [B], "its lane alone");
    assert_eq!(picked(&shown, (0.0, 1.0)), [A, B]);
    let mut razored = Timeline::default();
    razored.presence.razor = vec![RazorArea {
        track: VOX,
        range: Range { start: 2.5, end: 3.0 },
    }];
    let edits = move_razor(&song, &razored, 4.0, false);
    let Some(Edit::Together(actions)) = edits.first() else {
        panic!("one step: {edits:?}")
    };
    let done = song.apply_all(actions).expect("the contracts take it");
    assert_eq!(span(&done, B), (2.0, 4.0), "whole, where it was");
    assert_eq!(span(&done, A), (2.0, 2.5));
}

/// `areas`' insides taken `by` seconds on, and where the areas are then.
fn razor_moved(song: &ProjectState, areas: &[(TrackId, f64, f64)], by: f64, copy: bool) -> (ProjectState, Vec<RazorArea>) {
    let mut timeline = Timeline::default();
    timeline.presence.razor = areas
        .iter()
        .map(|(track, start, end)| RazorArea {
            track: *track,
            range: Range { start: *start, end: *end },
        })
        .collect();
    match &move_razor(song, &timeline, by, copy)[..] {
        [Edit::Together(actions), Edit::Timeline(TimelineAction::SetRazor { areas, .. })] => {
            (song.apply_all(actions).expect("the contracts take it"), areas.clone())
        }
        other => panic!("one step, then the areas: {other:?}"),
    }
}

/// The item on `track` that starts at `start`.
fn starting(song: &ProjectState, track: TrackId, start: f64) -> &Item {
    let there = |item: &&Item| (item.position - start).abs() < 1e-9;
    song.items.on(track).find(there).expect("an item there")
}

#[test]
fn a_razor_area_whose_edges_are_in_fades_moves_whats_in_it() {
    let song = song([Item {
        fade_in: Fade::linear(1.0),
        fade_out: Fade::linear(1.0),
        ..audio(A, VOX, 2.0, 4.0)
    }]);
    let (moved, _) = razor_moved(&song, &[(VOX, 2.5, 5.5)], 10.0, false);
    assert_eq!(span(&moved, A), (2.0, 2.5));
    assert_eq!(starting(&moved, VOX, 5.5).length, 0.5);
    let inside = starting(&moved, VOX, 12.5);
    assert_eq!((inside.length, inside.offset), (3.0, 5.5));
}

#[test]
fn a_razor_copy_plays_what_was_there_its_stretch_markers_in_step_and_leaves_the_original() {
    let song = song([Item {
        stretch_markers: vec![StretchMarker::new(1.5, 6.6)],
        ..audio(A, VOX, 2.0, 4.0)
    }]);
    let (copied, _) = razor_moved(&song, &[(VOX, 2.5, 5.0)], 10.0, true);
    assert_eq!(copied.items.get(A), song.items.get(A), "whole, where it was");
    let copy = starting(&copied, VOX, 12.5);
    assert_eq!((copy.length, copy.offset), (2.5, 5.5));
    assert_eq!(copy.stretch_markers, [StretchMarker::new(1.0, 6.6)]);
}

#[test]
fn razor_areas_dragged_past_the_start_stop_there_as_far_apart_as_they_were() {
    let song = song([audio(A, VOX, 1.0, 1.0), audio(B, GTR, 3.0, 1.0)]);
    let (moved, areas) = razor_moved(&song, &[(VOX, 1.0, 2.0), (GTR, 3.0, 4.0)], -5.0, false);
    assert_eq!((span(&moved, A), span(&moved, B)), ((0.0, 1.0), (2.0, 3.0)));
    assert_eq!(
        areas.iter().map(|area| (area.range.start, area.range.end)).collect::<Vec<_>>(),
        [(0.0, 1.0), (2.0, 3.0)]
    );
}

#[test]
fn a_take_dragged_to_another_track_lands_where_its_heard() {
    let takes = takes();
    let drag = (at(3.0, VOX), at(3.0, GTR));
    let landed = |song: &ProjectState| {
        let done = after(song, &selecting(&[A]), drag, Held::NONE);
        let take = done.items.get(A).expect("there");
        (take.track, take.position, take.lane)
    };
    assert_eq!(landed(&takes), (GTR, 2.0, None), "a track without lanes");
    let on = |action| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(GTR),
            action,
        })
    };
    let laned = takes
        .apply_all(&[
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(7), "Take"),
                at: None,
            }),
            on(CompingAction::PlayLane { lane: LaneId(7) }),
        ])
        .expect("builds");
    assert_eq!(landed(&laned), (GTR, 2.0, Some(LaneId(7))), "the lane that plays there");
}

// ── gain ─────────────────────────────────────────────────────────────

fn db(song: &ProjectState, id: ItemId) -> f64 {
    (gain::of(song.items.get(id).expect("there")).expect("audio") * 1000.0).round() / 1000.0
}

#[test]
fn the_gain_line_is_where_its_decibels_are_both_ways() {
    for db in [24.0, 6.0, 0.0, -3.5, -20.0, -60.0] {
        assert!((gain::at_line(gain::line(db)) - db).abs() < 1e-9, "{db}");
    }
    assert!(
        gain::line(6.0) < gain::line(0.0) && gain::line(0.0) < gain::line(-6.0),
        "up is louder"
    );
    assert_eq!(
        (gain::said(-3.52), gain::said(0.01), gain::said(-60.0)),
        ("-3.5 dB".into(), "+0.0 dB".into(), "-inf dB".into())
    );
}

#[test]
fn the_gain_line_dragged_changes_every_selected_item_by_the_same_decibels() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, GTR, 2.0, 2.0)]);
    let song = song.apply(&gain::set(&song, song.items.get(B).unwrap(), -6.0).unwrap()).unwrap();
    let both = selecting(&[A, B]);
    let (from, to) = (down(gain::line(0.0), at(3.0, VOX)), down(gain::line(-4.0), at(3.0, VOX)));
    let done = after(&song, &both, (from, to), Held::NONE);
    assert_eq!((db(&done, A), db(&done, B)), (-4.0, -10.0));
    let fine = after(&song, &both, (from, to), Held::SHIFT);
    assert!(db(&fine, A) < 0.0 && db(&fine, A) > -0.1, "a tenth as far: {}", db(&fine, A));
    assert!(
        matches!(
            press(&song, &selecting(&[]), from, None, PPS, Held::NONE, &Bindings::default()),
            Some(Grab::Move { .. })
        ),
        "no line on an item not selected"
    );
    let [Edit::Project(reset)] = &land::unity(&song, &selecting(&[]), B)[..] else {
        panic!("one action")
    };
    assert_eq!(db(&song.apply(reset).unwrap(), B), 0.0);
}

#[test]
fn shift_pressed_on_the_way_goes_on_from_where_the_gain_is() {
    let grab = Grab::Gain {
        item: A,
        from: 0.3,
        line: 0.3,
    };
    let Grab::Gain { from, line, .. } = grab.held_again(0.5, Held::NONE) else {
        panic!("still the gain")
    };
    assert!((from - 0.5).abs() < 1e-9 && (line - 0.5).abs() < 1e-9);
    assert!((land::gain_line((from, line), 0.6, Held::SHIFT) - 0.51).abs() < 1e-9);
}

// ── fades ────────────────────────────────────────────────────────────

#[test]
fn alt_bends_a_fade_and_shift_steps_its_shape() {
    let song = song([Item {
        fade_in: Fade::linear(1.0),
        fade_out: Fade::linear(1.0),
        ..audio(A, VOX, 2.0, 4.0)
    }]);
    let none = selecting(&[]);
    let sounding = |song: &ProjectState| {
        let item = song.items.get(A).unwrap();
        let level = crate::level::Level::of(item, None);
        (level.at(0.5, 4.0), level.at(3.5, 4.0))
    };
    let up = |seconds: f64| (down(0.6, at(seconds, VOX)), down(0.3, at(seconds, VOX)));
    assert!(sounding(&after(&song, &none, up(2.5), Held::ALT)).0 > 0.5, "up is louder, going in");
    assert!(sounding(&after(&song, &none, up(5.5), Held::ALT)).1 > 0.5, "and going out");
    let stepped = after(&song, &none, (at(2.5, VOX), at(2.5, VOX)), Held::SHIFT);
    assert_eq!(stepped.items.get(A).unwrap().fade_in.shape, FadeShape::FastStart);
    let mut shape = FadeShape::Linear;
    for _ in 0..8 {
        shape = fades::next(shape).0;
    }
    assert_eq!(shape, FadeShape::Linear, "round to the first");
}

// ── crossfades and edit points ───────────────────────────────────────

/// A and B overlapping from 4 to 5 s.
fn crossfaded() -> ProjectState {
    song([
        Item {
            fade_out: Fade::linear(1.0),
            ..audio(A, VOX, 2.0, 3.0)
        },
        Item {
            fade_in: Fade::linear(1.0),
            ..audio(B, VOX, 4.0, 3.0)
        },
    ])
}

#[test]
fn a_crossfades_middle_moves_both_edges_and_its_edge_widens_it() {
    let (song, none) = (crossfaded(), selecting(&[]));
    let rolled = after(&song, &none, (at(4.5, VOX), at(5.0, VOX)), Held::NONE);
    assert_eq!((span(&rolled, A), span(&rolled, B)), ((2.0, 5.5), (4.5, 7.0)));
    assert_eq!((fades(&rolled, A), fades(&rolled, B)), ((0.0, 1.0), (1.0, 0.0)));
    assert_eq!(
        rolled.items.get(B).unwrap().content_time(6.0),
        song.items.get(B).unwrap().content_time(6.0),
        "content stays in place"
    );
    let wider = after(&song, &none, (at(4.0, VOX), at(3.5, VOX)), Held::NONE);
    assert_eq!(
        (span(&wider, A), span(&wider, B), fades(&wider, A), fades(&wider, B)),
        ((2.0, 5.0), (3.5, 7.0), (0.0, 1.5), (1.5, 0.0))
    );
    let narrower = after(&song, &none, (at(5.0, VOX), at(4.25, VOX)), Held::NONE);
    assert_eq!(
        (span(&narrower, A), fades(&narrower, A), fades(&narrower, B)),
        ((2.0, 4.25), (0.0, 0.25), (0.25, 0.0))
    );
}

#[test]
fn a_crossfade_dragged_far_stops_where_its_items_do() {
    let (song, none) = (crossfaded(), selecting(&[]));
    for (from, to) in [(4.5, 60.0), (4.5, 0.0), (4.0, 0.0), (4.0, 60.0), (5.0, 60.0), (5.0, 0.0)] {
        let done = after(&song, &none, (at(from, VOX), at(to, VOX)), Held::NONE);
        assert!(
            done.items.get(A).unwrap().is_valid() && done.items.get(B).unwrap().is_valid(),
            "{from} to {to}"
        );
    }
}

#[test]
fn ctrl_rolls_the_edit_point_of_two_items_that_touch_and_their_groups() {
    let grouped = |group, item: Item| Item {
        group: Some(group),
        ..item
    };
    let song = song([
        grouped(1, audio(A, VOX, 2.0, 2.0)),
        grouped(2, audio(B, VOX, 4.0, 2.0)),
        grouped(1, audio(C, GTR, 2.0, 2.0)),
        grouped(2, audio(ItemId(13), GTR, 4.0, 2.0)),
    ]);
    let done = after(&song, &selecting(&[]), (at(4.0, VOX), at(4.5, VOX)), Held::CTRL);
    assert_eq!(
        [A, B, C, ItemId(13)].map(|id| span(&done, id)),
        [(2.0, 4.5), (4.5, 6.0), (2.0, 4.5), (4.5, 6.0)]
    );
    assert!(
        matches!(
            press(&song, &selecting(&[]), at(4.0, VOX), None, PPS, Held::NONE, &Bindings::default()),
            Some(Grab::Trim { .. })
        ),
        "without Ctrl it trims"
    );
}

// ── stretch ──────────────────────────────────────────────────────────

#[test]
fn alt_on_an_edge_stretches_the_same_content_about_the_other() {
    let song = song([Item {
        preserve_pitch: false,
        fade_in: Fade::linear(0.5),
        snap_offset: 1.9,
        ..audio(A, VOX, 2.0, 2.0)
    }]);
    let none = selecting(&[]);
    let longer = after(&song, &none, (at(4.0, VOX), at(6.0, VOX)), Held::ALT);
    let item = longer.items.get(A).unwrap();
    assert_eq!(
        (span(&longer, A), item.rate, item.preserve_pitch, item.offset),
        ((2.0, 6.0), 0.5, true, 5.0)
    );
    assert_eq!(fades(&longer, A), (1.0, 0.0));
    let shorter = after(&song, &none, (at(2.0, VOX), at(3.0, VOX)), Held::ALT);
    assert_eq!((span(&shorter, A), shorter.items.get(A).unwrap().rate), ((3.0, 4.0), 2.0));
    let snaps = [&longer, &shorter].map(|song| song.items.get(A).unwrap().snap_offset);
    assert_eq!(snaps, [3.8, 0.95], "still on its place in the content");
}

// ── snapping to neighbours ───────────────────────────────────────────

#[test]
fn an_edge_near_a_neighbours_or_the_edit_cursor_goes_to_it_before_the_grid() {
    use marker::{MarkId, Marker, MarkerAction};
    let song = song([audio(A, VOX, 2.0, 1.0), audio(B, VOX, 5.03, 1.0)])
        .apply_all(&[MarkerAction::AddMarker {
            marker: Marker::new(MarkId(1), 3.18, ""),
        }
        .into()])
        .unwrap();
    let mut timeline = selecting(&[]);
    let grab = press(&song, &timeline, at(2.5, VOX), None, PPS, Held::NONE, &Bindings::default()).expect("grabs");
    let start = |timeline: &Timeline, seconds: f64, grid: f64| {
        let landed = neighbours::pointer(&song, timeline, grab, (at(seconds, VOX), at(grid, VOX)), &[3.19], PPS, false);
        ((landed.seconds - 0.5) * 1e6).round() / 1e6
    };
    assert_eq!(
        start(&timeline, 4.55, 4.75),
        4.03,
        "its end on the neighbour's start (4.05 is 2 px off)"
    );
    assert_eq!(start(&timeline, 3.7, 3.75), 3.25, "nothing near: the grid");
    assert_eq!(start(&timeline, 2.48, 2.75), 2.25, "never back to where it was itself");
    timeline.presence.edit_cursor = 3.17;
    assert_eq!(start(&timeline, 3.7, 3.75), 3.17, "the edit cursor, nearer than the grid");
    timeline.view.targets.cursor = false;
    timeline.view.targets.edges = false;
    assert_eq!(start(&timeline, 3.7, 3.75), 3.25);
    assert_eq!(start(&timeline, 4.55, 4.75), 4.25);
    timeline.view.targets.marks = true;
    assert_eq!(start(&timeline, 3.7, 3.75), 3.18);
    timeline.view.targets.marks = false;
    timeline.presence.razor.push(RazorArea {
        track: VOX,
        range: Range { start: 3.16, end: 3.6 },
    });
    timeline.view.targets.razor = true;
    assert_eq!(start(&timeline, 3.7, 3.75), 3.16);
    timeline.view.targets.hits = true;
    assert_eq!(start(&timeline, 3.7, 3.75), 3.19);
}

#[test]
fn a_reversed_item_is_pulled_out_at_its_end_as_far_as_its_content_goes() {
    let song = song([Item {
        offset: 0.5,
        reversed: true,
        ..audio(A, VOX, 2.0, 2.0)
    }]);
    let none = selecting(&[]);
    assert_eq!(span(&after(&song, &none, (at(4.0, VOX), at(9.0, VOX)), Held::NONE), A), (2.0, 4.5));
    assert_eq!(span(&after(&song, &none, (at(2.0, VOX), at(0.5, VOX)), Held::NONE), A), (0.5, 4.0));
}

#[test]
fn a_press_beside_a_marker_pulls_its_note_on_every_mic() {
    let mic = |id, track, position: f64| Item {
        offset: position - 5.0,
        group: Some(1),
        ..audio(id, track, position, 8.0)
    };
    let project = song([mic(A, VOX, 10.0), mic(B, GTR, 9.5)]);
    let pull = |project: &ProjectState, from: f64, to: f64| {
        let held = Grab::Pull { item: A, from, note: from };
        let grab = on_seam(project, held, EDGE_PX / PPS);
        let landings = land::land(project, &Timeline::default(), grab, at(to, VOX), Held::NONE, &Bindings::default());
        let actions: Vec<ProjectAction> = landings.into_iter().flat_map(|landing| landing.actions).collect();
        project.apply_all(&actions).expect("one step")
    };
    let places = |project: &ProjectState, id: ItemId| -> Vec<f64> {
        let item = project.items.get(id).unwrap();
        item.stretch_markers.iter().map(|marker| item.position + marker.position).collect()
    };
    let once = pull(&project, 12.0, 12.05);
    // Three pixels beside it.
    let twice = pull(&once, 12.08, 12.10);
    for id in [A, B] {
        let places = places(&twice, id);
        assert_eq!(places.len(), 3, "no second marker: {places:?}");
        assert!((places[1] - 12.07).abs() < 1e-9, "by as much as the pointer: {places:?}");
    }
}

/// The vocal: take A from 0 to 10, and punch B over it from 4 to 6, comped.
fn punched() -> ProjectState {
    let owner = Owner::Track(VOX);
    let lane = |n| CompingAction::AddLane {
        lane: Lane::new(LaneId(n), "take"),
        at: None,
    };
    let comp = CompId(1);
    let area = |start, end, n| CompingAction::AddCompArea {
        comp,
        area: Area::new(start, end, LaneId(n)),
    };
    let name = String::from("Comp");
    let lanes = [
        lane(1),
        lane(2),
        CompingAction::CreateComp { id: comp, name },
        area(0.0, 4.0, 1),
        area(4.0, 6.0, 2),
        area(6.0, 10.0, 1),
        CompingAction::SetActiveComp { id: Some(comp) },
    ];
    let lanes: Vec<ProjectAction> = lanes.into_iter().map(|action| LaneAction { owner, action }.into()).collect();
    let on = |n, item: Item| Item {
        lane: Some(LaneId(n)),
        ..item
    };
    let items = [on(1, audio(A, VOX, 0.0, 10.0)), on(2, audio(B, VOX, 4.0, 2.0))];
    let items: Vec<ProjectAction> = items.into_iter().map(|item| ItemAction::AddItem { item }.into()).collect();
    song([]).apply_all(&lanes).unwrap().apply_all(&items).unwrap()
}

fn heard_areas(song: &ProjectState) -> Vec<(f64, f64, u64)> {
    let comping = song.comping(Owner::Track(VOX));
    comping.comps()[0]
        .areas
        .iter()
        .map(|area| (area.start, area.end, area.lane.0))
        .collect()
}

#[test]
fn a_take_dragged_along_is_still_heard_and_dragged_to_another_track_plays_there() {
    let song = punched();
    let b = song.items.get(B).unwrap();
    let landed = |to| {
        let actions: Vec<ProjectAction> = land::moved(&song, &[b], to, false, Default::default(), land::Phase::Release)
            .into_iter()
            .flat_map(|landing| landing.actions)
            .collect();
        song.apply_all(&actions).expect("the contracts take it")
    };
    let along = landed((7.0, VOX));
    assert_eq!(heard_areas(&along), [(0.0, 7.0, 1), (7.0, 9.0, 2), (9.0, 10.0, 1)]);
    let over = landed((4.0, GTR));
    let there = over.items.get(B).unwrap();
    assert_eq!((there.track, there.lane, there.position), (GTR, None, 4.0));
    assert_eq!(heard_areas(&over), [(0.0, 10.0, 1)], "the take under it plays again");
}

#[test]
fn a_razored_piece_of_a_punch_is_heard_where_it_is_put() {
    let song = punched();
    let mut razored = Timeline::default();
    razored.presence.razor = vec![RazorArea {
        track: VOX,
        range: Range { start: 1.0, end: 2.0 },
    }];
    let edits = move_razor(&song, &razored, 20.0, false);
    let Some(Edit::Together(actions)) = edits.first() else {
        panic!("one step: {edits:?}")
    };
    let after = song.apply_all(actions).unwrap();
    let expected = [(0.0, 1.0, 1), (2.0, 4.0, 1), (4.0, 6.0, 2), (6.0, 10.0, 1), (21.0, 22.0, 1)];
    assert_eq!(heard_areas(&after), expected, "the rest of the take plays on");
    let mut razored = Timeline::default();
    razored.presence.razor = vec![RazorArea {
        track: VOX,
        range: Range { start: 4.5, end: 5.5 },
    }];
    let edits = move_razor(&song, &razored, 10.0, true);
    let Some(Edit::Together(actions)) = edits.first() else {
        panic!("one step: {edits:?}")
    };
    let after = song.apply_all(actions).unwrap();
    assert!(heard_areas(&after).contains(&(14.5, 15.5, 2)), "{:?}", heard_areas(&after));
}

#[test]
fn an_item_dragged_along_as_a_copy_keeps_its_volume_ride() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let ridden = |song: &ProjectState| {
        let mut ride = Envelope::new(EnvelopeId(5), Target::ItemVolume(A));
        ride.points = vec![curve::Point::new(0.0, 0.25), curve::Point::new(2.0, 0.75)];
        song.apply(&AutomationAction::AddEnvelope { envelope: ride }.into()).unwrap()
    };
    let copied = |song: &ProjectState, picked: &[ItemId]| {
        let song = ridden(song);
        let after = after(&song, &selecting(picked), (at(1.0, VOX), at(11.0, VOX)), Held::ALT);
        let new = after.items.on(VOX).find(|item| item.position == 10.0).expect("a copy").id;
        let ride = |id| {
            after
                .automation
                .on(&Target::ItemVolume(id).address())
                .map(|ride| ride.points.clone())
        };
        assert_eq!(ride(new), ride(A));
        assert!(ride(A).is_some());
    };
    let alone = song([audio(A, VOX, 0.0, 4.0), audio(B, GTR, 0.0, 4.0)]);
    copied(&alone, &[]);
    copied(&alone, &[A, B]);
}

/// Percussion on one mic, its hits found and never cut: dragged, they go
/// with it, though it's one item and one action.
#[test]
fn a_recording_dragged_before_its_first_cut_takes_its_hits_along() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Preset};
    let mut group = EditGroup::new(EditGroupId(1), "Shaker", Preset::plain());
    group.tracks = vec![GroupTrack::new(VOX, [ClassLabel::new("Shaker")])];
    group.events = vec![Event::new(EventId::new("s"), ClassLabel::new("Shaker"), 2.25)];
    let song = song([audio(A, VOX, 2.0, 1.0)])
        .apply(&EditingAction::AddEditGroup { group }.into())
        .expect("builds");
    let found = |song: &ProjectState| song.editing.group(EditGroupId(1)).unwrap().events[0].at;
    let none = selecting(&[]);
    let moved = after(&song, &none, (at(2.5, VOX), at(4.5, VOX)), Held::NONE);
    assert!((found(&moved) - 4.25).abs() < 1e-9, "{}", found(&moved));
    let copied = after(&song, &none, (at(2.5, VOX), at(4.5, VOX)), Held::ALT);
    assert_eq!(found(&copied), 2.25, "the one that stays keeps its hits");
}

/// `song` with item A's volume ridden from nothing to full over its second.
fn ridden(song: &ProjectState) -> ProjectState {
    let ride = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.0), curve::Point::new(1.0, 1.0)],
        ..automation::Envelope::new(automation::EnvelopeId(1), automation::Target::ItemVolume(A))
    };
    song.apply(&automation::AutomationAction::AddEnvelope { envelope: ride }.into())
        .expect("A is there")
}

/// How loud the item that starts at `at` on the first track is `into` it.
fn loud(song: &ProjectState, at: f64, into: f64) -> f64 {
    let there = |item: &&Item| item.track == VOX && (item.position - at).abs() < 1e-9;
    let item = song.items.all().iter().find(there).expect("an item there");
    let target = automation::Target::ItemVolume(item.id).address();
    let ride = song.automation.on(&target).expect("its ride");
    curve::value_at(&ride.points, into).expect("points")
}

#[test]
fn items_alt_dragged_and_razored_pieces_copied_keep_their_rides() {
    let song = ridden(&song([audio(A, VOX, 2.0, 1.0), audio(C, GTR, 2.0, 1.0)]));
    for selected in [&[A][..], &[A, C]] {
        let copied = after(&song, &selecting(selected), (at(2.5, VOX), at(6.5, VOX)), Held::ALT);
        assert_eq!([loud(&copied, 2.0, 0.5), loud(&copied, 6.0, 0.5)], [0.5, 0.5]);
    }
    let (copied, _) = razor_moved(&song, &[(VOX, 2.25, 2.75)], 10.0, true);
    let levels = [loud(&copied, 12.25, 0.0), loud(&copied, 12.25, 0.5)];
    assert!(
        levels.iter().zip([0.25, 0.75]).all(|(is, was)| (is - was).abs() < 1e-9),
        "{levels:?}"
    );
}

#[test]
fn ripple_drag_moves_the_tail_and_respects_the_destination_track() {
    let song = song([audio(A, VOX, 2.0, 2.0), audio(B, VOX, 7.0, 1.0), audio(C, BASS, 8.0, 1.0)]);
    let mut one = selecting(&[A]);
    one.view.ripple = timeline::Ripple::Track;
    let moved = after(&song, &one, (at(3.0, VOX), at(4.0, GTR)), Held::NONE);
    assert_eq!(moved.items.get(A).unwrap().track, GTR);
    assert_eq!(span(&moved, B), (8.0, 9.0));
    assert_eq!(span(&moved, C), (8.0, 9.0));
    one.view.ripple = timeline::Ripple::All;
    let shorter = after(&song, &one, (at(4.0, VOX), at(3.5, VOX)), Held::NONE);
    assert_eq!(span(&shorter, B), (6.5, 7.5));
    assert_eq!(span(&shorter, C), (7.5, 8.5));
}

#[test]
fn a_marquee_in_fifty_thousand_items_visits_only_its_slice() {
    let tracks = (1..=500).map(|n| Track::new(TrackId(n), "Track"));
    let items = (0..50_000).map(|i| audio(ItemId(i + 1), TrackId(i / 100 + 1), (i % 100) as f64 * 6.0, 5.0));
    let project = ProjectState::from_parts(tracks, items);
    let timeline = Timeline::default();
    let select = |project: &ProjectState, index: &mut Ranges| {
        marqueed(
            project,
            &timeline,
            at(300.0, TrackId(250)),
            at(302.0, TrackId(252)),
            Range { start: 300.0, end: 302.0 },
            index,
        )
    };
    let mut index = Ranges::default();
    let expected = [ItemId(24951), ItemId(25051), ItemId(25151)];
    assert_eq!(select(&project, &mut index), expected);
    assert_eq!(index.updated, 50_000);
    assert_eq!(select(&project, &mut index), expected);
    assert_eq!((index.updated, index.visited), (0, 3));

    let id = expected[1];
    let mut moved = project
        .apply(
            &ItemAction::MoveItem {
                id,
                track: TrackId(1),
                position: 1.0,
            }
            .into(),
        )
        .unwrap();
    moved.items.publish_changes(&project.items, vec![id]);
    assert_eq!(select(&moved, &mut index), [expected[0], expected[2]]);
    assert_eq!((index.updated, index.visited), (1, 2));
    assert_eq!(index.crossed(TrackId(1), Range { start: 5.0, end: 6.0 }).collect::<Vec<_>>(), [id]);
    assert_eq!(index.reindexed, 200, "only the two affected rows");
    // Undo uses the page diff, without a published change.
    assert_eq!(select(&project, &mut index), expected);
    assert_eq!((index.updated, index.visited), (1, 3));
}

#[test]
fn a_marquee_keeps_long_overlaps_and_forgets_deleted_rows() {
    let project = song([audio(A, VOX, 0.0, 40.0), audio(B, VOX, 2.0, 1.0), audio(C, GTR, 5.0, 2.0)]);
    let mut index = Ranges::default();
    let range = Range { start: 5.0, end: 7.0 };
    index.update(&project.items);
    assert_eq!(index.crossed(VOX, range).collect::<Vec<_>>(), [A]);
    let removed = project.items.apply(&ItemAction::RemoveItem { id: C }).expect("delete");
    index.update(&removed);
    assert_eq!(index.crossed(GTR, range).count(), 0);
    index.update(&project.items);
    assert_eq!(index.crossed(GTR, range).collect::<Vec<_>>(), [C]);
}

#[test]
fn grouped_move_draws_ripple_and_razor_followers_and_honours_local_and_locked_edits() {
    let linked = |item| Item { group: Some(8), ..item };
    let song = song([linked(audio(A, VOX, 1., 2.)), linked(audio(B, GTR, 1., 2.)), audio(C, GTR, 2., 3.)]);
    let mut view = selecting(&[A]);
    let motion = (at(1.5, VOX), at(6.5, VOX));
    let grab = Grab::Move {
        item: A,
        track: VOX,
        position: 1.,
        offset: 0.5,
        copy: false,
    };
    let draw = |song: &ProjectState, view: &Timeline| {
        land::Motion::default().preview(song, view, grab, motion.1, Held::NONE, &Bindings::default())
    };
    view.view.ripple = timeline::Ripple::Track;
    let mut places = draw(&song, &view).into_iter().map(|l| (l.item, l.start)).collect::<Vec<_>>();
    places.sort_by_key(|p| p.0);
    assert_eq!(places, [(A, 6.), (B, 6.), (C, 7.)]);
    let alone = view.apply(&TimelineAction::SetGroupFollow { on: false }).unwrap();
    assert_eq!(draw(&song, &alone).len(), 1);
    assert!(!view.view.independent);
    let locked = song.apply(&ItemAction::SetItemLock { id: B, locked: true }.into()).unwrap();
    assert!(draw(&locked, &view).is_empty());
    view.view.ripple = timeline::Ripple::Off;
    assert_eq!(after(&locked, &view, motion, Held::NONE), locked);
    let stretch = Grab::Stretch {
        item: A,
        edge: ItemEdge::End,
    };
    assert!(release(&locked, &view, stretch, motion.1, Held::NONE, &Bindings::default()).is_empty());
    view.presence.razor = vec![RazorArea {
        track: VOX,
        range: Range { start: 1.5, end: 2.5 },
    }];
    assert!(move_razor(&locked, &view, 5., false).is_empty());
    let edits = move_razor(&song, &view, 5., false);
    let moved = edits
        .iter()
        .find_map(|edit| match edit {
            Edit::Timeline(TimelineAction::SetRazor { areas, .. }) => Some(areas),
            _ => None,
        })
        .unwrap();
    assert_eq!(moved.len(), 2);
    assert!(moved.iter().all(|area| area.range.start == 6.5));
    let Edit::Together(actions) = &edits[0] else { panic!("one step") };
    let done = song.apply_all(actions).unwrap();
    assert_eq!(done.items.on(GTR).filter(|i| i.position >= 6.5).count(), 2);
}
