use alloc::{string::ToString, vec, vec::Vec};

use audio_item::AudioItem;
use comping::{CompingAction, Lane, LaneId};
use item::{Fade, Item, ItemAction, ItemId};
use project::{ProjectAction, ProjectState, lanes::LaneAction, lanes::Owner};
use track::{Track, TrackAction, TrackId};

use crate::{ArrangeError, ArrangeRequest as R, FOUND_GAIN, On, Outcome, gain_of, paste, pieces, plan};

const AMP: TrackId = TrackId(1);
const DI: TrackId = TrackId(2);

fn song() -> ProjectState {
    let tracks = [(AMP, "Amp"), (DI, "DI")].map(|(id, name)| {
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(id, name),
        })
    });
    ProjectState::default().apply_all(&tracks).unwrap()
}

/// An item `offset` seconds into `take.wav`.
fn piece(id: u64, track: TrackId, position: f64, length: f64, offset: f64) -> Item {
    Item {
        offset,
        ..AudioItem::new("take.wav").item(ItemId(id), track, position, length)
    }
}

fn with(items: impl IntoIterator<Item = Item>) -> ProjectState {
    let add: Vec<ProjectAction> = items.into_iter().map(|item| ItemAction::AddItem { item }.into()).collect();
    song().apply_all(&add).unwrap()
}

fn after(project: &ProjectState, request: &R) -> (ProjectState, Outcome) {
    let outcome = plan(project, request).unwrap();
    let actions: Vec<ProjectAction> = outcome
        .items
        .iter()
        .cloned()
        .map(Into::into)
        .chain(outcome.carried.iter().cloned())
        .collect();
    (project.apply_all(&actions).unwrap(), outcome)
}

/// Track, position, length and offset of everything, in time order.
fn places(project: &ProjectState) -> Vec<(u64, f64, f64, f64)> {
    let round = |x: f64| (x * 1e6 + 0.5) as i64 as f64 / 1e6;
    let mut all: Vec<_> = project
        .items
        .all()
        .iter()
        .map(|item| (item.track.0, round(item.position), round(item.length), round(item.offset)))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    all
}

fn on(ids: &[u64]) -> On {
    On::items(ids.iter().copied().map(ItemId).collect())
}

#[test]
fn a_split_cuts_the_whole_group_and_the_later_pieces_are_a_group_of_their_own() {
    let grouped = |item: Item| Item { group: Some(7), ..item };
    let project = with([grouped(piece(1, AMP, 0.0, 4.0, 0.0)), grouped(piece(2, DI, 0.0, 4.0, 0.0))]);
    let (cut, outcome) = after(
        &project,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![3.0, 1.0],
        },
    );
    assert_eq!(
        places(&cut),
        [
            (1, 0.0, 1.0, 0.0),
            (1, 1.0, 2.0, 1.0),
            (1, 3.0, 1.0, 3.0),
            (2, 0.0, 1.0, 0.0),
            (2, 1.0, 2.0, 1.0),
            (2, 3.0, 1.0, 3.0)
        ]
    );
    assert_eq!(outcome.report.made.len(), 4);
    let (moved, _) = after(&cut, &R::NudgeItems { on: on(&[1]), by: 0.5 });
    assert_eq!(
        moved.items.all().iter().filter(|item| item.position == 0.5).count(),
        2,
        "only the first pieces moved, on both tracks"
    );
}

#[test]
fn a_split_inside_a_fade_shortens_the_fade() {
    let project = with([Item {
        fade_in: Fade::linear(1.0),
        ..piece(1, AMP, 0.0, 4.0, 0.0)
    }]);
    let (cut, _) = after(
        &project,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![0.5],
        },
    );
    assert_eq!(cut.items.get(ItemId(1)).unwrap().fade_in.seconds, 0.5);
}

#[test]
fn a_trim_never_goes_before_the_recording_and_shrinks_fades_to_fit() {
    let project = with([Item {
        fade_out: Fade::linear(1.0),
        ..piece(1, AMP, 2.0, 2.0, 0.5)
    }]);
    let (wide, _) = after(
        &project,
        &R::TrimItems {
            on: on(&[1]),
            start: Some(0.0),
            end: None,
        },
    );
    assert_eq!(places(&wide), [(1, 1.5, 2.5, 0.0)]);
    let (short, _) = after(
        &project,
        &R::TrimItems {
            on: on(&[1]),
            start: None,
            end: Some(2.5),
        },
    );
    assert_eq!(places(&short), [(1, 2.0, 0.5, 0.5)]);
}

#[test]
fn a_nudge_stops_at_the_songs_start_with_all_of_them_and_leaves_locked_items() {
    let project = with([
        piece(1, AMP, 0.2, 1.0, 0.0),
        piece(2, AMP, 2.0, 1.0, 0.0),
        Item {
            locked: true,
            ..piece(3, AMP, 5.0, 1.0, 0.0)
        },
    ]);
    let (moved, _) = after(
        &project,
        &R::NudgeItems {
            on: on(&[1, 2, 3]),
            by: -1.0,
        },
    );
    assert_eq!(places(&moved), [(1, 0.0, 1.0, 0.0), (1, 1.8, 1.0, 0.0), (1, 5.0, 1.0, 0.0)]);
}

#[test]
fn a_stretch_of_time_is_copied_cropped_and_pasted_tracks_apart_as_they_were() {
    let project = with([piece(1, AMP, 0.0, 4.0, 0.0), piece(2, DI, 0.0, 4.0, 0.0)]);
    let on = On {
        tracks: vec![AMP, DI],
        from: Some(1.0),
        to: Some(2.0),
        ..On::default()
    };
    let held = pieces(&project, &on).unwrap();
    let (pasted, outcome) = after(
        &project,
        &R::PasteItems {
            items: held,
            to: 10.0,
            track: None,
        },
    );
    assert_eq!(outcome.report.made.len(), 2);
    assert!(places(&pasted).contains(&(1, 10.0, 1.0, 1.0)) && places(&pasted).contains(&(2, 10.0, 1.0, 1.0)));
    let (twice, _) = after(&project, &R::DuplicateItems { on, times: 2 });
    assert!(places(&twice).contains(&(1, 2.0, 1.0, 1.0)) && places(&twice).contains(&(1, 3.0, 1.0, 1.0)));
}

#[test]
fn a_stretch_taken_out_closes_up_on_its_tracks_only() {
    let project = with([
        piece(1, AMP, 0.0, 4.0, 0.0),
        piece(2, AMP, 5.0, 1.0, 0.0),
        piece(3, DI, 5.0, 1.0, 0.0),
    ]);
    let on = On {
        tracks: vec![AMP],
        from: Some(1.0),
        to: Some(2.0),
        ..On::default()
    };
    let (gone, _) = after(&project, &R::RemoveItems { on, close: true });
    assert_eq!(
        places(&gone),
        [(1, 0.0, 1.0, 0.0), (1, 1.0, 2.0, 2.0), (1, 4.0, 1.0, 0.0), (2, 5.0, 1.0, 0.0)]
    );
}

#[test]
fn time_put_in_splits_whats_there_and_moves_the_rest() {
    let project = with([piece(1, AMP, 0.0, 4.0, 0.0), piece(2, DI, 5.0, 1.0, 0.0)]);
    let (wide, _) = after(
        &project,
        &R::InsertTime {
            at: 1.0,
            seconds: 2.0,
            tracks: vec![],
        },
    );
    assert_eq!(places(&wide), [(1, 0.0, 1.0, 0.0), (1, 3.0, 3.0, 1.0), (2, 7.0, 1.0, 0.0)]);
}

#[test]
fn a_crossfade_reaches_past_the_cut_both_ways() {
    let project = with([piece(1, AMP, 0.0, 1.0, 0.0), piece(2, AMP, 1.0, 1.0, 5.0)]);
    let (faded, _) = after(
        &project,
        &R::CrossfadeItems {
            on: on(&[1, 2]),
            seconds: 0.1,
            shape: item::FadeShape::EqualPower,
        },
    );
    assert_eq!(places(&faded), [(1, 0.0, 1.05, 0.0), (1, 0.95, 1.05, 4.95)]);
    let fades: Vec<_> = faded
        .items
        .all()
        .iter()
        .map(|item| (item.fade_in.seconds, item.fade_out.seconds))
        .collect();
    assert!((fades[0].1 - 0.1).abs() < 1e-9 && (fades[1].0 - 0.1).abs() < 1e-9, "{fades:?}");
    // A recording that starts at the cut has nothing earlier: all of it after.
    let project = with([piece(1, AMP, 0.0, 1.0, 0.0), piece(2, AMP, 1.0, 1.0, 0.0)]);
    let (faded, _) = after(
        &project,
        &R::CrossfadeItems {
            on: on(&[1, 2]),
            seconds: 0.1,
            shape: item::FadeShape::Linear,
        },
    );
    assert_eq!(places(&faded), [(1, 0.0, 1.1, 0.0), (1, 1.0, 1.0, 0.0)]);
}

#[test]
fn pieces_that_line_up_join_and_others_dont() {
    let whole = with([piece(1, AMP, 0.0, 4.0, 1.0)]);
    let (cut, _) = after(
        &whole,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![1.0, 2.0],
        },
    );
    let on = On {
        tracks: vec![AMP],
        ..On::default()
    };
    let (joined, _) = after(
        &cut,
        &R::JoinPieces {
            on: on.clone(),
            across: 0.002,
        },
    );
    assert_eq!(places(&joined), places(&whole));
    let moved = with([piece(1, AMP, 0.0, 1.0, 0.0), piece(2, AMP, 1.0, 1.0, 1.3)]);
    assert!(matches!(
        plan(&moved, &R::JoinPieces { on, across: 0.002 }),
        Err(ArrangeError::NothingToDo { .. })
    ));
}

#[test]
fn gaps_close_track_by_track() {
    let project = with([
        piece(1, AMP, 1.0, 1.0, 0.0),
        piece(2, AMP, 3.0, 1.0, 0.0),
        piece(3, AMP, 9.0, 1.0, 0.0),
    ]);
    let (closed, _) = after(
        &project,
        &R::CloseGaps {
            on: on(&[1, 2, 3]),
            gap: 0.0,
        },
    );
    assert_eq!(places(&closed), [(1, 1.0, 1.0, 0.0), (1, 2.0, 1.0, 0.0), (1, 3.0, 1.0, 0.0)]);
}

#[test]
fn gain_is_in_db_and_keeps_an_items_other_fields() {
    let mut item = piece(1, AMP, 0.0, 1.0, 0.0);
    item.data.insert("tune:1".to_string(), item::KindValue::Text("kept".to_string()));
    let project = with([item]);
    let (down, _) = after(&project, &R::ChangeGain { on: on(&[1]), by_db: -6.0 });
    let (down, _) = after(&down, &R::ChangeGain { on: on(&[1]), by_db: -6.0 });
    let item = down.items.get(ItemId(1)).unwrap();
    assert!((gain_of(item) - 0.251_188_6).abs() < 1e-6, "{}", gain_of(item));
    assert!(item.data.contains_key("tune:1"));
}

#[test]
fn a_found_sound_turned_down_and_a_cut_come_back_as_recorded() {
    let whole = with([piece(1, AMP, 0.0, 4.0, 0.0)]);
    let mut edited = crate::Edited::new(&whole);
    let breath = edited.split(ItemId(1), 1.0).unwrap().unwrap();
    let after_it = edited.split(breath, 2.0).unwrap().unwrap();
    edited.gain(breath, 0.1, Some("breath")).unwrap();
    let last = edited.split(after_it, 3.0).unwrap().unwrap();
    edited.make(ItemAction::RemoveItem { id: after_it }).unwrap();
    edited.crossfade(ItemId(1), breath, 1.0, 0.01, item::FadeShape::Linear).unwrap();
    assert!(edited.item(last).is_some());
    let actions: Vec<ProjectAction> = edited.outcome().items.into_iter().map(Into::into).collect();
    let cleaned = whole.apply_all(&actions).unwrap();
    let (back, _) = after(
        &cleaned,
        &R::RestoreItems {
            on: On {
                tracks: vec![AMP],
                ..On::default()
            },
            across: 60.0,
        },
    );
    assert_eq!(back.items, whole.items);
}

#[test]
fn only_the_lane_that_plays_is_edited_by_track() {
    let lanes = [1, 2].map(|n| {
        LaneAction {
            owner: Owner::Track(AMP),
            action: CompingAction::AddLane {
                lane: Lane::new(LaneId(n), "take"),
                at: None,
            },
        }
        .into()
    });
    let play = LaneAction {
        owner: Owner::Track(AMP),
        action: CompingAction::PlayLane { lane: LaneId(1) },
    }
    .into();
    let take = |id, lane| -> ProjectAction {
        ItemAction::AddItem {
            item: Item {
                lane: Some(LaneId(lane)),
                ..piece(id, AMP, 1.0, 1.0, 0.0)
            },
        }
        .into()
    };
    let project = song()
        .apply_all(&lanes)
        .unwrap()
        .apply_all(&[play, take(1, 1), take(2, 2)])
        .unwrap();
    let (moved, outcome) = after(
        &project,
        &R::NudgeItems {
            on: On {
                tracks: vec![AMP],
                ..On::default()
            },
            by: 1.0,
        },
    );
    assert_eq!(outcome.report.changed, 1);
    assert_eq!(
        moved.items.get(ItemId(2)).unwrap().position,
        1.0,
        "the take that doesn't play stays"
    );
}

#[test]
fn reversing_twice_is_as_it_was_and_an_edit_that_listens_says_so() {
    let project = with([Item {
        fade_in: Fade::linear(0.3),
        ..piece(1, AMP, 0.0, 1.0, 0.0)
    }]);
    let (once, _) = after(&project, &R::ReverseItems { on: on(&[1]) });
    assert_eq!(once.items.get(ItemId(1)).unwrap().fade_out.seconds, 0.3);
    let (twice, _) = after(&once, &R::ReverseItems { on: on(&[1]) });
    assert_eq!(twice.items, project.items);
    let listens = R::SplitAtAttacks {
        on: on(&[1]),
        sensitivity: 0.5,
    };
    assert!(listens.listens() && plan(&project, &listens) == Err(ArrangeError::Listens));
}

/// A volume envelope on `track` with points at these seconds.
fn volume(id: u32, track: TrackId, at: &[f64]) -> ProjectAction {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    let mut envelope = Envelope::new(EnvelopeId(id.into()), Target::Volume(track));
    envelope.points = at.iter().map(|at| Point::new(*at, 1.0)).collect();
    AutomationAction::AddEnvelope { envelope }.into()
}

#[test]
fn automation_closes_up_with_its_track_and_markers_only_with_the_whole_song() {
    use marker::{MarkId, Marker, MarkerAction};
    let mark = MarkerAction::AddMarker {
        marker: Marker::new(MarkId(1), 6.0, "Chorus"),
    };
    let project = with([piece(1, AMP, 0.0, 8.0, 0.0), piece(2, DI, 0.0, 8.0, 0.0)])
        .apply_all(&[volume(1, AMP, &[0.0, 5.0]), volume(2, DI, &[0.0, 5.0]), mark.into()])
        .unwrap();
    let last = |project: &ProjectState, n: usize| project.automation.envelopes()[n].points.last().unwrap().at;
    let out = |tracks: Vec<TrackId>| {
        let on = On {
            tracks,
            from: Some(1.0),
            to: Some(3.0),
            ..On::default()
        };
        after(&project, &R::RemoveItems { on, close: true }).0
    };
    let one = out(vec![AMP]);
    assert_eq!((last(&one, 0), last(&one, 1), one.marks.markers()[0].at), (3.0, 5.0, 6.0));
    let all = out(vec![AMP, DI]);
    assert_eq!((last(&all, 0), last(&all, 1), all.marks.markers()[0].at), (3.0, 3.0, 4.0));
    let (wide, _) = after(
        &all,
        &R::InsertTime {
            at: 1.0,
            seconds: 2.0,
            tracks: vec![],
        },
    );
    assert_eq!((last(&wide, 0), wide.marks.markers()[0].at), (5.0, 6.0));
}

/// What plays on `tracks` from `from` to `to`.
fn stretch(tracks: &[TrackId], from: f64, to: f64) -> On {
    On {
        tracks: tracks.to_vec(),
        from: Some(from),
        to: Some(to),
        ..On::default()
    }
}

/// `project` with takes 1 and 2 on the amp's track, the first playing, and
/// `items` on them.
fn with_lanes(items: impl IntoIterator<Item = Item>) -> ProjectState {
    let lane = |action| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(AMP),
            action,
        })
    };
    let mut actions: Vec<ProjectAction> = [1, 2]
        .map(|n| {
            lane(CompingAction::AddLane {
                lane: Lane::new(LaneId(n), "take"),
                at: None,
            })
        })
        .to_vec();
    actions.push(lane(CompingAction::PlayLane { lane: LaneId(1) }));
    actions.extend(items.into_iter().map(|item| ProjectAction::from(ItemAction::AddItem { item })));
    song().apply_all(&actions).unwrap()
}

#[test]
fn a_stretch_taken_out_leaves_the_items_that_only_touch_it() {
    // The first ends a rounding past 0.9; the last starts one before 2.
    let project = with([
        piece(1, AMP, 0.3, 0.6000001, 0.0),
        piece(2, AMP, 1.0, 0.5, 0.0),
        piece(3, AMP, 1.9999999, 1.0, 0.0),
    ]);
    assert!(project.items.get(ItemId(1)).unwrap().end() > 0.9);
    let on = stretch(&[AMP], 0.9, 2.0);
    let (gone, outcome) = after(
        &project,
        &R::RemoveItems {
            on: on.clone(),
            close: false,
        },
    );
    assert_eq!(outcome.report.removed, 1);
    assert_eq!(gone.items.get(ItemId(1)), project.items.get(ItemId(1)));
    assert_eq!(gone.items.get(ItemId(3)), project.items.get(ItemId(3)));
    let (closed, _) = after(&project, &R::RemoveItems { on, close: true });
    assert_eq!(places(&closed), [(1, 0.3, 0.6, 0.0), (1, 0.9, 1.0, 0.0)]);
    let beside = with([piece(1, AMP, 0.3, 0.6000001, 0.0)]);
    let request = R::RemoveItems {
        on: stretch(&[AMP], 0.9, 2.0),
        close: false,
    };
    assert!(matches!(plan(&beside, &request), Err(ArrangeError::NothingToDo { .. })));
}

#[test]
fn time_taken_out_moves_a_track_with_nothing_in_it_and_the_takes_that_dont_play() {
    let project = with([piece(1, AMP, 0.0, 4.0, 0.0), piece(2, DI, 5.0, 1.0, 0.0)]);
    let (closed, _) = after(
        &project,
        &R::RemoveItems {
            on: stretch(&[AMP, DI], 1.0, 3.0),
            close: true,
        },
    );
    assert_eq!(places(&closed), [(1, 0.0, 1.0, 0.0), (1, 1.0, 1.0, 3.0), (2, 3.0, 1.0, 0.0)]);
    let on_lane = |id, lane| Item {
        lane: Some(LaneId(lane)),
        ..piece(id, AMP, 0.0, 4.0, 0.0)
    };
    let project = with_lanes([on_lane(1, 1), on_lane(2, 2)]);
    let (closed, _) = after(
        &project,
        &R::RemoveItems {
            on: stretch(&[AMP], 1.0, 3.0),
            close: true,
        },
    );
    let lane = |n: u64| -> Vec<(f64, f64, f64)> {
        let items = closed.items.all().iter().filter(|item| item.lane == Some(LaneId(n)));
        items.map(|item| (item.position, item.length, item.offset)).collect()
    };
    assert_eq!(lane(1), [(0.0, 1.0, 0.0), (1.0, 1.0, 3.0)]);
    assert_eq!(lane(2), lane(1), "the takes still line up");
}

#[test]
fn items_taken_out_of_two_tracks_close_each_track_by_its_own() {
    let project = with([
        piece(1, AMP, 0.0, 2.0, 0.0),
        piece(2, AMP, 2.0, 6.0, 0.0),
        piece(3, AMP, 8.0, 2.0, 0.0),
        piece(4, DI, 4.0, 2.0, 0.0),
        piece(5, DI, 6.0, 1.0, 0.0),
    ])
    .apply_all(&[volume(1, AMP, &[0.0, 8.0]), volume(2, DI, &[0.0, 8.0])])
    .unwrap();
    let (closed, _) = after(
        &project,
        &R::RemoveItems {
            on: on(&[1, 4]),
            close: true,
        },
    );
    assert_eq!(places(&closed), [(1, 0.0, 6.0, 0.0), (1, 6.0, 2.0, 0.0), (2, 4.0, 1.0, 0.0)]);
    let last = |n: usize| closed.automation.envelopes()[n].points.last().unwrap().at;
    assert_eq!((last(0), last(1)), (6.0, 6.0));
}

#[test]
fn a_stretch_taken_out_of_a_group_leaves_two_groups() {
    let grouped = |item: Item| Item { group: Some(7), ..item };
    let project = with([grouped(piece(1, AMP, 0.0, 10.0, 0.0)), grouped(piece(2, DI, 0.0, 10.0, 0.0))]);
    let (cut, _) = after(
        &project,
        &R::RemoveItems {
            on: On {
                items: vec![ItemId(1)],
                from: Some(4.0),
                to: Some(5.0),
                ..On::default()
            },
            close: false,
        },
    );
    let later = cut.items.on(AMP).find(|item| item.position == 5.0).unwrap();
    let request = R::NudgeItems {
        on: On::items(vec![later.id]),
        by: 1.0,
    };
    let (moved, _) = after(&cut, &request);
    assert_eq!(
        places(&moved),
        [(1, 0.0, 4.0, 0.0), (1, 6.0, 5.0, 5.0), (2, 0.0, 4.0, 0.0), (2, 6.0, 5.0, 5.0)]
    );
}

#[test]
fn a_piece_and_a_copy_keep_the_items_volume_ride_where_it_was() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    let mut ride = Envelope::new(EnvelopeId(5), Target::ItemVolume(ItemId(1)));
    ride.points = vec![Point::new(0.0, 0.0), Point::new(4.0, 1.0)];
    let project = with([piece(1, AMP, 1.0, 4.0, 0.0)])
        .apply_all(&[AutomationAction::AddEnvelope { envelope: ride }.into()])
        .unwrap();
    let ride_of = |project: &ProjectState, id: ItemId| -> Vec<(f64, f64)> {
        let envelope = project.automation.on(&Target::ItemVolume(id).address()).unwrap();
        envelope.points.iter().map(|point| (point.at, point.value)).collect()
    };
    let (cut, outcome) = after(
        &project,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![2.0, 3.0],
        },
    );
    let made = &outcome.report.made;
    assert_eq!(ride_of(&cut, made[0]), [(0.0, 0.25), (1.0, 0.5)]);
    assert_eq!(ride_of(&cut, made[1]), [(0.0, 0.5), (2.0, 1.0)]);
    let (copied, outcome) = after(
        &project,
        &R::CopyItems {
            on: On {
                items: vec![ItemId(1)],
                from: Some(2.0),
                to: Some(3.0),
                ..On::default()
            },
            to: 10.0,
            track: Some(DI),
        },
    );
    assert_eq!(ride_of(&copied, outcome.report.made[0]), [(0.0, 0.25), (1.0, 0.5)]);
}

#[test]
fn a_piece_has_the_items_effects_and_a_copy_its_chosen_take() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    use effect_chains::{BlockId, EffectsAction, Owner as Holds};
    use signal::{Block, BlockKind, ChainAction, MAIN};
    let block = ChainAction::AddBlock {
        layer: MAIN.into(),
        block: Block::new("7", BlockKind::Signal("eq".into())),
        at: None,
    };
    let mut turned = Envelope::new(
        EnvelopeId(1),
        Target::Parameter {
            slot: BlockId(7),
            index: 3,
        },
    );
    turned.points = vec![Point::new(0.0, 0.5)];
    let takes = Owner::Item(ItemId(1));
    let lane = |action| ProjectAction::from(LaneAction { owner: takes, action });
    let add = |n| {
        lane(CompingAction::AddLane {
            lane: Lane::new(LaneId(n), "take"),
            at: None,
        })
    };
    let project = with([Item {
        takes: vec![item::Take::new(LaneId(2), 1.0, AudioItem::new("second.wav").to_data())],
        ..piece(1, AMP, 0.0, 4.0, 0.0)
    }])
    .apply_all(&[
        EffectsAction {
            owner: Holds::Item(ItemId(1)),
            action: block,
        }
        .into(),
        AutomationAction::AddEnvelope { envelope: turned }.into(),
        add(1),
        add(2),
        lane(CompingAction::PlayLane { lane: LaneId(2) }),
    ])
    .unwrap();
    let kept = |request: &R| {
        let (state, outcome) = after(&project, request);
        let made = outcome.report.made[0];
        let chain = state.effects.chain(Holds::Item(made)).unwrap();
        assert_eq!(chain.lanes[0].blocks[0].id, "8", "an effect of its own");
        let its = Target::Parameter {
            slot: BlockId(8),
            index: 3,
        };
        assert_eq!(state.automation.on(&its.address()).unwrap().points[0].value, 0.5);
        assert_eq!(state.comping(Owner::Item(made)), project.comping(takes));
        assert!(state.effects.chain(Holds::Item(ItemId(1))).is_some());
    };
    kept(&R::SplitItems {
        on: on(&[1]),
        at: vec![2.0],
    });
    kept(&R::DuplicateItems { on: on(&[1]), times: 1 });
}

#[test]
fn closing_gaps_keeps_a_crossfade_and_leaves_a_comp_alone() {
    let project = with([
        piece(1, AMP, 0.0, 1.0, 0.0),
        piece(2, AMP, 3.0, 2.5, 0.0),
        piece(3, AMP, 5.0, 2.0, 0.0),
        piece(4, AMP, 9.0, 1.0, 0.0),
    ]);
    let close = R::CloseGaps {
        on: On {
            tracks: vec![AMP],
            ..On::default()
        },
        gap: 0.0,
    };
    let (closed, _) = after(&project, &close);
    assert_eq!(
        places(&closed),
        [(1, 0.0, 1.0, 0.0), (1, 1.0, 2.5, 0.0), (1, 3.0, 2.0, 0.0), (1, 5.0, 1.0, 0.0)]
    );
    let take = |id, position| Item {
        lane: Some(LaneId(1)),
        ..piece(id, AMP, position, 1.0, 0.0)
    };
    let comp = comping::CompId(1);
    let lane = |action| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(AMP),
            action,
        })
    };
    let comped = with_lanes([take(1, 0.0), take(2, 3.0)])
        .apply_all(&[
            lane(CompingAction::CreateComp {
                id: comp,
                name: "comp".to_string(),
            }),
            lane(CompingAction::AddCompArea {
                comp,
                area: comping::Area::new(0.0, 4.0, LaneId(1)),
            }),
        ])
        .unwrap();
    assert!(matches!(plan(&comped, &close), Err(ArrangeError::NothingToDo { .. })));
}

#[test]
fn a_muted_piece_isnt_joined_to_its_neighbours() {
    let project = with([
        piece(1, AMP, 0.0, 1.0, 0.0),
        Item {
            muted: true,
            ..piece(2, AMP, 1.0, 1.0, 1.0)
        },
        piece(3, AMP, 2.0, 1.0, 2.0),
        piece(4, AMP, 3.0, 1.0, 3.0),
    ]);
    let on = On {
        tracks: vec![AMP],
        ..On::default()
    };
    let (joined, _) = after(&project, &R::RestoreItems { on, across: 60.0 });
    assert_eq!(places(&joined), [(1, 0.0, 1.0, 0.0), (1, 1.0, 1.0, 1.0), (1, 2.0, 2.0, 2.0)]);
    let muted: Vec<bool> = joined.items.all().iter().map(|item| item.muted).collect();
    assert_eq!(muted, [false, true, false]);
}

#[test]
fn a_crossfade_leaves_an_item_that_lies_inside_another() {
    let project = with([
        piece(1, AMP, 0.0, 10.0, 0.0),
        piece(2, AMP, 3.0, 2.0, 20.0),
        piece(3, AMP, 10.0, 2.0, 30.0),
    ]);
    let (faded, outcome) = after(
        &project,
        &R::CrossfadeItems {
            on: on(&[1, 2, 3]),
            seconds: 0.1,
            shape: item::FadeShape::Linear,
        },
    );
    assert_eq!(places(&faded), [(1, 0.0, 10.05, 0.0), (1, 3.0, 2.0, 20.0), (1, 9.95, 2.05, 29.95)]);
    let left: Vec<ItemId> = outcome.report.left.iter().map(|left| left.item).collect();
    assert_eq!(left, [ItemId(2)]);
}

#[test]
fn a_found_sound_goes_back_to_the_level_its_neighbours_have_by_then() {
    let whole = with([piece(1, AMP, 0.0, 3.0, 0.0)]);
    let mut edited = crate::Edited::new(&whole);
    let breath = edited.split(ItemId(1), 1.0).unwrap().unwrap();
    edited.split(breath, 2.0).unwrap().unwrap();
    edited.gain(breath, 0.25, Some("breath")).unwrap();
    // Found again and turned down again, it goes back to where it began.
    edited.gain(breath, 0.125, Some("breath")).unwrap();
    let actions: Vec<ProjectAction> = edited.outcome().items.into_iter().map(Into::into).collect();
    let cleaned = whole.apply_all(&actions).unwrap();
    let all = On {
        tracks: vec![AMP],
        ..On::default()
    };
    let louder = |request: &R| {
        let (louder, _) = after(&cleaned, request);
        let on = all.clone();
        let (back, _) = after(&louder, &R::RestoreItems { on, across: 0.01 });
        (louder, back)
    };
    let (up, back) = louder(&R::ChangeGain {
        on: all.clone(),
        by_db: 6.0,
    });
    let ratio = crate::from_db(6.0);
    assert_eq!(gain_of(up.items.get(breath).unwrap()), 0.125 * ratio);
    assert_eq!(places(&back), [(1, 0.0, 3.0, 0.0)], "one item again");
    assert_eq!(gain_of(&back.items.all()[0]), ratio);
    let (set, back) = louder(&R::SetGain { on: all.clone(), db: 0.0 });
    let was = set.items.get(breath).unwrap().data.get(FOUND_GAIN).cloned();
    assert_eq!(was, Some(item::KindValue::Number(1.0)));
    assert_eq!(gain_of(&back.items.all()[0]), 1.0);
}

#[test]
fn a_piece_copied_out_of_an_item_has_no_fade_where_it_was_cut() {
    let project = with([Item {
        fade_in: Fade::linear(0.5),
        fade_out: Fade::linear(0.25),
        ..piece(1, AMP, 1.0, 4.0, 0.0)
    }]);
    let fades = |from, to| {
        let held = pieces(&project, &stretch(&[AMP], from, to)).unwrap();
        (held[0].fade_in.seconds, held[0].fade_out.seconds)
    };
    assert_eq!(fades(2.0, 3.0), (0.0, 0.0));
    assert_eq!(fades(0.0, 3.0), (0.5, 0.0));
    assert_eq!(fades(2.0, 9.0), (0.0, 0.25));
}

#[test]
fn what_was_cut_is_pasted_with_its_ride_though_another_item_has_its_id_now() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    let mut ride = Envelope::new(EnvelopeId(5), Target::ItemVolume(ItemId(2)));
    ride.points = vec![Point::new(0.0, 0.0), Point::new(4.0, 1.0)];
    let project = with([piece(1, AMP, 0.0, 1.0, 0.0), piece(2, AMP, 1.0, 4.0, 0.0)])
        .apply_all(&[AutomationAction::AddEnvelope { envelope: ride }.into()])
        .unwrap();
    let middle = stretch(&[AMP], 2.0, 3.0);
    let held = pieces(&project, &middle).unwrap();
    let whole = R::RemoveItems {
        on: on(&[2]),
        close: false,
    };
    let (cut, _) = after(&project, &whole);
    let halves = R::SplitItems {
        on: on(&[1]),
        at: vec![0.5],
    };
    let (cut, _) = after(&cut, &halves);
    assert!(cut.items.get(ItemId(2)).is_some(), "the new half's");
    let outcome = paste(&cut, &project, &held, 10.0, None).unwrap();
    let made = outcome.report.made[0];
    let actions: Vec<ProjectAction> = outcome.items.into_iter().map(Into::into).chain(outcome.carried).collect();
    let pasted = cut.apply_all(&actions).unwrap();
    let envelope = pasted.automation.on(&Target::ItemVolume(made).address()).unwrap();
    let points: Vec<(f64, f64)> = envelope.points.iter().map(|point| (point.at, point.value)).collect();
    assert_eq!(points, [(0.0, 0.25), (1.0, 0.5)]);
}
