use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use audio_item::AudioItem;
use comping::{CompingAction, Lane, LaneId};
use item::{Fade, Item, ItemAction, ItemId, KindValue};
use project::{ProjectAction, ProjectState, lanes::LaneAction, lanes::Owner};
use track::{Track, TrackAction, TrackId};

use crate::{ArrangeError, ArrangeRequest as R, CopiedFrom, FOUND_GAIN, On, Outcome, gain_of, paste, pieces, plan};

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

fn joined(project: &ProjectState) -> Result<Outcome, ArrangeError> {
    let on = On {
        tracks: vec![AMP],
        ..On::default()
    };
    plan(project, &R::JoinPieces { on, across: 0.002 })
}

/// Joined, a muted cough was heard again, or the line after it went quiet.
#[test]
fn a_muted_piece_and_one_that_keeps_its_pitch_stay_apart_from_their_neighbours() {
    let muted = |item: Item| Item { muted: true, ..item };
    let coughs = with([
        piece(1, AMP, 0.0, 1.0, 0.0),
        muted(piece(2, AMP, 1.0, 1.0, 1.0)),
        piece(3, AMP, 2.0, 1.0, 2.0),
    ]);
    assert!(matches!(joined(&coughs), Err(ArrangeError::NothingToDo { .. })));
    let restore = R::RestoreItems {
        on: on(&[1, 2, 3]),
        across: 60.0,
    };
    assert!(matches!(plan(&coughs, &restore), Err(ArrangeError::NothingToDo { .. })));
    let both = with([muted(piece(1, AMP, 0.0, 1.0, 0.0)), muted(piece(2, AMP, 1.0, 1.0, 1.0))]);
    assert_eq!(joined(&both).unwrap().report.removed, 1, "both muted: one muted");

    let faster = |preserve_pitch: bool, item: Item| Item {
        rate: 2.0,
        preserve_pitch,
        ..item
    };
    let sped = |keeps: bool| {
        with([
            faster(true, piece(1, AMP, 0.0, 1.0, 0.0)),
            faster(keeps, piece(2, AMP, 1.0, 1.0, 2.0)),
        ])
    };
    assert!(matches!(joined(&sped(false)), Err(ArrangeError::NothingToDo { .. })));
    assert_eq!(joined(&sped(true)).unwrap().report.removed, 1);
}

/// `item`'s own envelope of what `target` moves, with these points.
fn ride(id: u64, target: automation::Target, points: &[(f64, f64)]) -> ProjectAction {
    use automation::{AutomationAction, Envelope, EnvelopeId};
    let mut envelope = Envelope::new(EnvelopeId(id), target);
    envelope.points = points.iter().map(|(at, value)| curve::Point::new(*at, *value)).collect();
    AutomationAction::AddEnvelope { envelope }.into()
}

#[test]
fn a_piece_with_a_ride_of_its_own_stays_apart_and_a_ride_that_was_cut_joins() {
    use automation::Target::{ItemMute, ItemVolume};
    // A ride over a whole take, cut with it: each piece has its own part.
    let whole = with([piece(1, AMP, 0.5, 4.0, 1.0)])
        .apply(&ride(1, ItemVolume(ItemId(1)), &[(0.3, 0.2), (1.7, 1.0), (3.9, 0.4)]))
        .unwrap();
    let (cut, _) = after(
        &whole,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![1.6, 2.7],
        },
    );
    assert_eq!(cut.automation.envelopes().len(), 3);
    let on = On {
        tracks: vec![AMP],
        ..On::default()
    };
    let (back, _) = after(&cut, &R::JoinPieces { on, across: 0.002 });
    assert_eq!(places(&back), places(&whole));

    // One drawn on the second piece alone, or on the first and gone on with.
    let pieces = with([piece(1, AMP, 0.0, 1.0, 0.0), piece(2, AMP, 1.0, 1.0, 1.0)]);
    for rode in [
        ride(1, ItemMute(ItemId(2)), &[(0.0, 1.0)]),
        ride(1, ItemVolume(ItemId(2)), &[(0.0, 1.0), (0.5, 0.2), (1.0, 1.0)]),
        ride(1, ItemVolume(ItemId(1)), &[(0.0, 1.0), (1.0, 0.1)]),
    ] {
        let ridden = pieces.apply(&rode).unwrap();
        assert!(matches!(joined(&ridden), Err(ArrangeError::NothingToDo { .. })), "{rode:?}");
    }
    // One that comes back to where it rests before the cut joins.
    let ridden = pieces.apply(&ride(1, ItemVolume(ItemId(1)), &[(0.0, 0.1), (0.5, 1.0)])).unwrap();
    assert_eq!(joined(&ridden).unwrap().report.removed, 1);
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

/// Time taken out of the whole song takes its tempo changes along, and time
/// put in the same: every item is where the edit put it, those that keep
/// their beats and those that are locked too.
#[test]
fn the_whole_song_s_tempo_changes_go_with_its_time() {
    use tempo_map::{TempoAction, TempoPoint};
    use timebase::Timebase;
    let on_beats = Item {
        timebase: Some(Timebase::BeatsPosition),
        ..piece(3, DI, 9.0, 2.0, 0.0)
    };
    let change = TempoAction::AddTempoPoint {
        point: TempoPoint::new(8.0, 90.0),
    };
    let project = with([piece(1, AMP, 0.0, 12.0, 0.0), piece(2, DI, 0.0, 8.0, 0.0), on_beats])
        .apply(&change.into())
        .unwrap();
    let changes = |project: &ProjectState| project.tempo.points().iter().map(|point| (point.at, point.bpm)).collect::<Vec<_>>();
    let starts = |project: &ProjectState| [1, 3].map(|id| project.items.get(ItemId(id)).map(|item| item.position));
    let was = starts(&project)[1].unwrap();
    let late = R::InsertTime {
        at: 8.5,
        seconds: 2.0,
        tracks: vec![],
    };
    let (wide, _) = after(&project, &late);
    assert_eq!(changes(&wide), [(8.0, 90.0)], "the change is before it");
    let early = R::InsertTime {
        at: 4.0,
        seconds: 2.0,
        tracks: vec![],
    };
    let (wide, _) = after(&project, &early);
    assert_eq!(changes(&wide), [(10.0, 90.0)]);
    let near = |at: Option<f64>, want: f64| at.is_some_and(|at| (at - want).abs() < 1e-9);
    assert!(near(starts(&wide)[1], was + 2.0), "{:?}", starts(&wide));
    assert_eq!(wide.items.get(ItemId(3)).unwrap().timebase, Some(Timebase::BeatsPosition));
    let (one, _) = after(
        &project,
        &R::InsertTime {
            at: 4.0,
            seconds: 2.0,
            tracks: vec![AMP],
        },
    );
    assert_eq!(changes(&one), [(8.0, 90.0)], "one track's time is its own");

    let lock = ItemAction::SetItemLock {
        id: ItemId(3),
        locked: true,
    };
    let locked = project.apply(&lock.into()).unwrap();
    let (held, _) = after(&locked, &early);
    assert!(near(starts(&held)[1], was), "{:?}", starts(&held));
    assert!(held.items.get(ItemId(3)).unwrap().locked);

    let on = On {
        tracks: vec![AMP, DI],
        from: Some(1.0),
        to: Some(3.0),
        ..On::default()
    };
    let (closed, _) = after(&project, &R::RemoveItems { on, close: true });
    assert_eq!(changes(&closed), [(6.0, 90.0)]);
    assert!(near(starts(&closed)[1], was - 2.0), "{:?}", starts(&closed));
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
    let first = |id: ItemId| cut.automation.on(&Target::ItemVolume(id).address()).unwrap().value_at(0.0);
    assert_eq!([first(made[0]), first(made[1])], [Some(0.25), Some(0.5)]);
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
fn closing_gaps_keeps_a_crossfade_and_takes_the_comp_along() {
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
    let (closed, _) = after(&comped, &close);
    assert_eq!(places(&closed), [(1, 0.0, 1.0, 0.0), (1, 1.0, 1.0, 0.0)]);
    let comping = closed.comping(Owner::Track(AMP));
    let heard = |at: f64| comping.comps()[0].areas.iter().any(|area| area.start <= at && area.end > at);
    assert!(heard(0.5) && heard(1.5), "both still play: {:?}", comping.comps()[0].areas);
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
    let ridden = |song: &ProjectState, held: &[Item]| {
        let from = CopiedFrom {
            project: &project,
            elsewhere: !song.items.all().iter().any(|item| item.id == ItemId(1)),
        };
        let outcome = paste(song, from, held, 10.0, None).unwrap();
        let made = outcome.report.made[0];
        let actions: Vec<ProjectAction> = outcome.items.into_iter().map(Into::into).chain(outcome.carried).collect();
        let pasted = song.apply_all(&actions).unwrap();
        let envelope = pasted.automation.on(&Target::ItemVolume(made).address())?;
        let points = envelope.points.iter().map(|point| (point.at, point.value));
        Some(points.collect::<Vec<(f64, f64)>>())
    };
    let ride = Some(vec![(0.0, 0.25), (1.0, 0.5)]);
    assert_eq!(ridden(&cut, &held), ride);
    // In another song it's named by its whole path.
    let named = |folder: &str| {
        let mut held = held.clone();
        held[0].data.insert("source".into(), KindValue::Text(format!("{folder}take.wav")));
        held
    };
    let another = with([]);
    assert_eq!(ridden(&another, &named("/songs/first/")), ride);
    assert_eq!(ridden(&another, &named("not ")), None, "another recording's");
}

/// Two items cut out, the later one first: each is pasted with its own ride,
/// though the first one made has the id the other had.
#[test]
fn what_was_cut_together_is_pasted_each_with_its_own_ride() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::Point;
    let ride = |id: u64, value| {
        let mut envelope = Envelope::new(EnvelopeId(id), Target::ItemVolume(ItemId(id)));
        envelope.points = vec![Point::new(0.0, value)];
        AutomationAction::AddEnvelope { envelope }.into()
    };
    let items = [piece(1, AMP, 0.0, 1.0, 0.0), piece(2, DI, 0.0, 1.0, 0.0)];
    let project = with(items.clone()).apply_all(&[ride(1, 0.25), ride(2, 0.5)]).unwrap();
    let [first, second] = items;
    let from = CopiedFrom {
        project: &project,
        elsewhere: false,
    };
    let outcome = paste(&with([]), from, &[second, first], 0.0, None).unwrap();
    assert_eq!(outcome.report.made, [ItemId(1), ItemId(2)]);
    let actions: Vec<ProjectAction> = outcome.items.into_iter().map(Into::into).chain(outcome.carried).collect();
    let pasted = with([]).apply_all(&actions).unwrap();
    let rides = [1, 2].map(|id| {
        let track = pasted.items.get(ItemId(id)).unwrap().track;
        let envelope = pasted.automation.on(&Target::ItemVolume(ItemId(id)).address()).unwrap();
        (track, envelope.points[0].value)
    });
    assert_eq!(rides, [(DI, 0.5), (AMP, 0.25)]);
}

/// A lighting item copied to another song carries its lanes, clips,
/// envelopes and what they name (a palette by its name: that song's own
/// lights it); one clip that goes with a recording goes with the copy of
/// it, or with none when only the lights were copied.
#[test]
fn a_lighting_item_copied_to_another_song_keeps_its_programming() {
    use lighting_item::{
        Clip, ClipContent, ClipId, ClipParam, Edit, Lane as LightLane, LaneId as LightLaneId, LightingItem, Pin, PresetKind,
    };
    let warm = ClipContent::Preset {
        kind: PresetKind::Colour,
        name: "Warm".into(),
        palettes: lighting_item::Palettes::default(),
    };
    let mut lights = LightingItem::default();
    lights.lanes.push(LightLane {
        target: Some(palette::Target::Role("Front".into())),
        ..LightLane::new(LightLaneId(1), "Front")
    });
    let clip = Clip::new(ClipId(1), LightLaneId(1), 0.0, 2.0, warm);
    let pin = Pin {
        item: ItemId(1),
        at: 0.0,
        length: 1.0,
    };
    for edit in [
        Edit::AddClip { clip },
        Edit::SetClipEnvelope {
            clip: ClipId(1),
            param: ClipParam::Level,
            points: vec![curve::Point::new(0.0, 0.25), curve::Point::new(2.0, 1.0)],
        },
        Edit::SetClipPin {
            clip: ClipId(1),
            pin: Some(pin),
        },
    ] {
        lights = lights.apply(&edit).unwrap();
    }
    let items = [piece(1, AMP, 0.0, 4.0, 0.0), lights.item(ItemId(2), DI, 0.0, 4.0)];
    let source = with(items.clone());
    // That song has items with those ids already.
    let there = with([piece(1, AMP, 20.0, 1.0, 0.0), piece(2, AMP, 22.0, 1.0, 0.0)]);
    let from = CopiedFrom {
        project: &source,
        elsewhere: true,
    };
    let pasted = |held: &[Item]| {
        let outcome = paste(&there, from, held, 8.0, None).unwrap();
        let after = there
            .apply_all(&outcome.items.into_iter().map(Into::into).collect::<Vec<ProjectAction>>())
            .unwrap();
        let made = after.items.on(DI).next().unwrap();
        (made.position, LightingItem::from_data(&made.data).unwrap())
    };
    let kept = |pin: Option<Pin>| {
        let mut kept = lights.clone();
        kept.clips.get_mut(&ClipId(1)).unwrap().pin = pin;
        kept
    };
    let both = pasted(&items);
    assert_eq!(both, (8.0, kept(Some(Pin { item: ItemId(3), ..pin }))), "with its recording's copy");
    assert_eq!(pasted(&items[1..]), (8.0, kept(None)), "the lights alone");
}

/// A take of another song's lane is put on the lane that plays here, not on
/// the one that has that number: that may be a kit's recording, unheard.
#[test]
fn an_item_of_another_song_is_pasted_on_the_lane_that_plays() {
    let lane = |id| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(AMP),
            action: CompingAction::AddLane {
                lane: Lane::new(LaneId(id), "Take"),
                at: None,
            },
        })
    };
    let plays = LaneAction {
        owner: Owner::Track(AMP),
        action: CompingAction::PlayLane { lane: LaneId(2) },
    };
    let here = song().apply_all(&[lane(1), lane(2), plays.into()]).unwrap();
    let held = Item {
        lane: Some(LaneId(1)),
        ..piece(1, AMP, 0.0, 1.0, 0.0)
    };
    let lands_on = |elsewhere| {
        let from = CopiedFrom { project: &here, elsewhere };
        let outcome = paste(&here, from, core::slice::from_ref(&held), 4.0, None).unwrap();
        let actions: Vec<ProjectAction> = outcome.items.into_iter().map(Into::into).chain(outcome.carried).collect();
        here.apply_all(&actions).unwrap().items.all()[0].lane
    };
    assert_eq!(lands_on(false), Some(LaneId(1)), "its own song's");
    assert_eq!(lands_on(true), Some(LaneId(2)));
}

#[test]
fn a_reversed_item_is_trimmed_no_further_than_its_content_and_only_recordings_are_reversed() {
    let project = with([Item {
        reversed: true,
        ..piece(1, AMP, 5.0, 1.0, 0.5)
    }]);
    let trimmed = |start, end| {
        let asked = R::TrimItems { on: on(&[1]), start, end };
        places(&after(&project, &asked).0)[0]
    };
    // Its recording starts at its end: half a second is left there.
    assert_eq!(trimmed(None, Some(9.0)), (1, 5.0, 1.5, 0.0));
    assert_eq!(trimmed(Some(5.25), None), (1, 5.25, 0.75, 0.5));
    let notes = with([Item::new(ItemId(1), AMP, "midi", 0.0, 1.0)]);
    let refused = plan(&notes, &R::ReverseItems { on: on(&[1]) });
    assert!(matches!(refused, Err(ArrangeError::NothingToDo { .. })), "{refused:?}");
}

#[test]
fn what_ends_where_a_stretch_starts_stays() {
    let project = with([piece(1, AMP, 0.0, 2.0005, 0.0), piece(2, AMP, 2.0005, 2.0, 5.0)]);
    let bar = On {
        tracks: vec![AMP],
        from: Some(2.0),
        to: Some(3.0),
        ..On::default()
    };
    let (cut, _) = after(&project, &R::RemoveItems { on: bar, close: true });
    assert_eq!(places(&cut), [(1, 0.0, 2.0005, 0.0), (1, 2.0, 1.0005, 5.9995)]);
}

// ── a track with a comp ─────────────────────────────────────────────────

mod comps {
    use comping::{Area, Choice, Comp, CompId, Comping};

    use super::*;

    const TAKE: LaneId = LaneId(1);
    const PUNCH: LaneId = LaneId(2);
    const COMP: CompId = CompId(1);

    fn on_lane(lane: LaneId, item: Item) -> Item {
        Item { lane: Some(lane), ..item }
    }

    /// The amp: a take from 0 to 10 with a punch over it from 4 to 6, comped.
    /// The DI has no lanes.
    fn punched() -> ProjectState {
        let mut comping = vec![TAKE, PUNCH]
            .into_iter()
            .map(|lane| CompingAction::AddLane {
                lane: Lane::new(lane, "take"),
                at: None,
            })
            .collect::<Vec<_>>();
        comping.push(CompingAction::CreateComp {
            id: COMP,
            name: "Comp".to_string(),
        });
        for area in [Area::new(-1.0, 4.0, TAKE), Area::new(4.0, 6.0, PUNCH), Area::new(6.0, 11.0, TAKE)] {
            comping.push(CompingAction::AddCompArea { comp: COMP, area });
        }
        comping.push(CompingAction::SetActiveComp { id: Some(COMP) });
        let owner = Owner::Track(AMP);
        let lanes: Vec<ProjectAction> = comping.into_iter().map(|action| LaneAction { owner, action }.into()).collect();
        let items = [
            on_lane(TAKE, piece(1, AMP, 0.0, 10.0, 0.0)),
            on_lane(PUNCH, piece(2, AMP, 4.0, 2.0, 100.0)),
        ];
        let items: Vec<ProjectAction> = items.into_iter().map(|item| ItemAction::AddItem { item }.into()).collect();
        song().apply_all(&lanes).unwrap().apply_all(&items).unwrap()
    }

    fn areas(project: &ProjectState) -> Vec<(f64, f64, u64)> {
        let comping: Comping = project.comping(Owner::Track(AMP));
        let comp: &Comp = comping.comp(COMP).unwrap();
        comp.areas.iter().map(|area| (area.start, area.end, area.lane.0)).collect()
    }

    fn all() -> On {
        On {
            tracks: vec![AMP],
            ..On::default()
        }
    }

    #[test]
    fn a_punch_nudged_or_copied_is_heard_where_it_is() {
        let (moved, _) = after(&punched(), &R::NudgeItems { on: on(&[2]), by: 1.0 });
        assert_eq!(areas(&moved), [(-1.0, 5.0, 1), (5.0, 7.0, 2), (7.0, 11.0, 1)]);
        let (moved, _) = after(&punched(), &R::NudgeItems { on: all(), by: 1.0 });
        assert_eq!(areas(&moved), [(0.0, 5.0, 1), (5.0, 7.0, 2), (7.0, 12.0, 1)]);
        let copy = R::CopyItems {
            on: on(&[2]),
            to: 20.0,
            track: None,
        };
        let (copied, _) = after(&punched(), &copy);
        assert_eq!(areas(&copied), [(-1.0, 4.0, 1), (4.0, 6.0, 2), (6.0, 11.0, 1), (20.0, 22.0, 2)]);
        let (twice, _) = after(&punched(), &R::DuplicateItems { on: all(), times: 1 });
        assert_eq!(areas(&twice)[2..], [(6.0, 14.0, 1), (14.0, 16.0, 2), (16.0, 20.0, 1)]);
    }

    #[test]
    fn what_was_cut_and_what_comes_from_another_track_is_heard_where_its_pasted() {
        let paste = |items| R::PasteItems {
            items,
            to: 2.0,
            track: Some(AMP),
        };
        let (pasted, _) = after(&punched(), &paste(vec![piece(90, DI, 0.0, 1.0, 0.0)]));
        assert_eq!(
            areas(&pasted),
            [(-1.0, 2.0, 1), (2.0, 3.0, 1), (3.0, 4.0, 1), (4.0, 6.0, 2), (6.0, 11.0, 1)]
        );
        let cut = punched().items.get(ItemId(2)).unwrap().clone();
        let (without, _) = after(
            &punched(),
            &R::RemoveItems {
                on: on(&[2]),
                close: false,
            },
        );
        let (back, _) = after(&without, &paste(vec![cut]));
        assert_eq!(areas(&back), [(-1.0, 2.0, 1), (2.0, 4.0, 2), (4.0, 11.0, 1)]);
    }

    #[test]
    fn a_punch_deleted_brings_back_the_take_and_a_stretch_deleted_is_quiet() {
        let (gone, _) = after(
            &punched(),
            &R::RemoveItems {
                on: on(&[2]),
                close: false,
            },
        );
        assert_eq!(areas(&gone), [(-1.0, 11.0, 1)]);
        let stretch = On {
            from: Some(4.5),
            to: Some(5.5),
            ..all()
        };
        let (quiet, outcome) = after(&punched(), &R::RemoveItems { on: stretch, close: false });
        assert_eq!(areas(&quiet), areas(&punched()));
        assert_eq!(
            quiet.items.get(ItemId(1)).unwrap().length,
            10.0,
            "the take under it is whole: {outcome:?}"
        );
        assert_eq!(places(&quiet), [(1, 0.0, 10.0, 0.0), (1, 4.0, 0.5, 100.0), (1, 5.5, 0.5, 101.5)]);
    }

    #[test]
    fn a_hidden_take_closed_up_is_two_groups_either_side_of_the_cut() {
        let group = ItemAction::SetItemGroup {
            id: ItemId(1),
            group: Some(3),
        };
        let grouped = punched().apply(&group.into()).unwrap();
        let bar = On {
            from: Some(4.5),
            to: Some(5.5),
            ..all()
        };
        let (closed, _) = after(&grouped, &R::RemoveItems { on: bar, close: true });
        let on_take = |item: &&Item| item.lane == Some(TAKE);
        let groups: Vec<_> = closed.items.all().iter().filter(on_take).map(|item| item.group).collect();
        assert_eq!(groups.len(), 2);
        assert!(groups[0] != groups[1] && groups.iter().all(Option::is_some), "{groups:?}");
    }

    #[test]
    fn a_take_locked_in_place_refuses_time_and_a_hidden_piece_of_the_lane_heard_closes_up() {
        let lock = ItemAction::SetItemLock {
            id: ItemId(1),
            locked: true,
        };
        let locked = punched().apply(&lock.into()).unwrap();
        let open = R::InsertTime {
            at: 5.0,
            seconds: 2.0,
            tracks: vec![AMP],
        };
        assert!(matches!(plan(&locked, &open), Err(ArrangeError::NothingToDo { .. })));
        // The take in two pieces: the later one isn't heard where the bar is.
        let split = ItemAction::SplitItem {
            id: ItemId(1),
            at: 5.0,
            new_id: ItemId(9),
        };
        let cut = punched().apply(&split.into()).unwrap();
        let bar = On {
            from: Some(4.5),
            to: Some(5.5),
            ..all()
        };
        let (closed, _) = after(&cut, &R::RemoveItems { on: bar, close: true });
        assert_eq!(
            places(&closed)[1..],
            [(1, 4.0, 0.5, 100.0), (1, 4.5, 0.5, 101.5), (1, 4.5, 4.5, 5.5)]
        );
        assert_eq!(areas(&closed), [(-1.0, 4.0, 1), (4.0, 5.0, 2), (5.0, 10.0, 1)]);
    }

    #[test]
    fn time_goes_from_and_into_every_lane_and_the_comp_with_it() {
        let bar = On {
            from: Some(5.0),
            to: Some(7.0),
            ..all()
        };
        let (closed, _) = after(&punched(), &R::RemoveItems { on: bar, close: true });
        assert_eq!(areas(&closed), [(-1.0, 4.0, 1), (4.0, 5.0, 2), (5.0, 9.0, 1)]);
        assert_eq!(places(&closed), [(1, 0.0, 5.0, 0.0), (1, 4.0, 1.0, 100.0), (1, 5.0, 3.0, 7.0)]);
        // A punch closed up: the take after it is still that take's time.
        let (closed, _) = after(&punched(), &R::RemoveItems { on: on(&[2]), close: true });
        assert_eq!(areas(&closed), [(-1.0, 9.0, 1)]);
        assert_eq!(places(&closed), [(1, 0.0, 4.0, 0.0), (1, 4.0, 4.0, 6.0)]);
        let open = R::InsertTime {
            at: 5.0,
            seconds: 2.0,
            tracks: vec![AMP],
        };
        let (opened, _) = after(&punched(), &open);
        assert_eq!(areas(&opened), [(-1.0, 4.0, 1), (4.0, 8.0, 2), (8.0, 13.0, 1)]);
        assert_eq!(opened.comping(Owner::Track(AMP)).active(), Some(Choice::Comp(COMP)));
        assert_eq!(
            places(&opened),
            [(1, 0.0, 5.0, 0.0), (1, 4.0, 1.0, 100.0), (1, 7.0, 5.0, 5.0), (1, 7.0, 1.0, 101.0)]
        );
    }
}

// ── an edited kit ───────────────────────────────────────────────────────

mod kits {
    use editing::{
        Accepted, ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction, Event, EventId, GroupTrack, Preset, SpotKind, Zone, ZoneId,
        ZoneKind, ZoneOrigin,
    };

    use super::*;

    const SOURCE: LaneId = LaneId(1);
    const EDIT: LaneId = LaneId(2);
    const KIT: EditGroupId = EditGroupId(2);

    /// Hits recorded at these places, played on the beat: a slice starts
    /// 4 ms before its hit and fades out for 5 ms under the next.
    const RECORDED: [f64; 6] = [0.990, 2.012, 2.985, 4.020, 5.000, 6.011];

    /// The mics' recordings on their source lanes and the slices on their
    /// edit lanes; the group after one of another instrument.
    fn kit() -> ProjectState {
        let mut actions: Vec<ProjectAction> = Vec::new();
        let mut items = 0;
        for track in [AMP, DI] {
            for (lane, name) in [(SOURCE, "Source"), (EDIT, "Edit")] {
                let action = CompingAction::AddLane {
                    lane: Lane::new(lane, name),
                    at: None,
                };
                actions.push(
                    LaneAction {
                        owner: Owner::Track(track),
                        action,
                    }
                    .into(),
                );
            }
            let action = CompingAction::PlayLane { lane: EDIT };
            actions.push(
                LaneAction {
                    owner: Owner::Track(track),
                    action,
                }
                .into(),
            );
            let mut add = |lane, position: f64, length: f64, offset: f64| {
                items += 1;
                let item = Item {
                    lane: Some(lane),
                    ..piece(items, track, position, length, offset)
                };
                actions.push(ItemAction::AddItem { item }.into());
                if lane == EDIT {
                    let fades = ItemAction::SetFades {
                        id: ItemId(items),
                        fade_in: 0.005,
                        fade_out: 0.005,
                    };
                    actions.push(fades.into());
                }
            };
            add(SOURCE, 0.5, 7.5, 0.5);
            for (n, recorded) in RECORDED.iter().enumerate() {
                add(EDIT, (n + 1) as f64 - 0.004, 1.005, recorded - 0.004);
            }
        }
        let mut group = EditGroup::new(KIT, "Kit", Preset::plain());
        group.tracks = [AMP, DI]
            .map(|track| GroupTrack {
                lanes: Some(EditLanes {
                    source: SOURCE,
                    edit: EDIT,
                }),
                ..GroupTrack::new(track, [ClassLabel::new("A")])
            })
            .to_vec();
        group.events = RECORDED
            .iter()
            .enumerate()
            .map(|(n, at)| Event {
                placed: Some((n + 1) as f64),
                ..Event::new(EventId::new(alloc::format!("e{n}")), ClassLabel::new("A"), *at)
            })
            .collect();
        group.accepted = vec![Accepted {
            kind: SpotKind::Gap,
            at: 5.5,
        }];
        let other = EditGroup::new(EditGroupId(9), "Keys", Preset::plain());
        actions.extend([group, other].map(|group| EditingAction::AddEditGroup { group }.into()));
        song().apply_all(&actions).unwrap()
    }

    fn lane(project: &ProjectState, track: TrackId, lane: LaneId) -> Vec<Item> {
        let mut items: Vec<Item> = project.items.on(track).filter(|item| item.lane == Some(lane)).cloned().collect();
        items.sort_by(|a, b| a.position.total_cmp(&b.position));
        items
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// Every hit the group keeps is where its lanes have it: its place in
    /// the recording is under its event on the source lane, and at its
    /// placed time on the edit lane, on every mic; the hits, by name.
    fn hits(project: &ProjectState) -> Vec<(String, f64)> {
        let group = project.editing.group(KIT).unwrap();
        for event in &group.events {
            let n: usize = event.id.0[1..].parse().unwrap();
            for (on, at) in [(SOURCE, event.at), (EDIT, event.placed.unwrap())] {
                for track in [AMP, DI] {
                    let items = lane(project, track, on);
                    let item = items.iter().rev().find(|item| item.position <= at).unwrap();
                    assert!(at < item.end(), "nothing plays at {at}");
                    assert!(
                        close(item.content_time(at), RECORDED[n]),
                        "{n} on {on:?} at {at}: {}",
                        item.content_time(at)
                    );
                }
            }
        }
        group
            .events
            .iter()
            .map(|event| (event.id.0.clone(), event.placed.unwrap()))
            .collect()
    }

    /// Two mics found hits on and never cut, the second set up 0.2 s later
    /// and left running longer: two passes, 1 to 4 s and 6 to 9 s.
    fn uncut() -> ProjectState {
        let mut group = EditGroup::new(KIT, "Kit", Preset::plain());
        group.tracks = [AMP, DI].map(|track| GroupTrack::new(track, [ClassLabel::new("A")])).to_vec();
        let hit = |(n, at): (usize, &f64)| Event::new(EventId::new(alloc::format!("e{n}")), ClassLabel::new("A"), *at);
        group.events = [2.0, 7.0, 8.5].iter().enumerate().map(hit).collect();
        group.zones = vec![Zone {
            id: ZoneId(1),
            start: 6.5,
            end: 9.4,
            kind: ZoneKind::Protect,
            origin: ZoneOrigin::Manual,
            note: String::new(),
            grid: None,
        }];
        let items = [
            piece(1, AMP, 1.0, 3.0, 1.0),
            piece(2, DI, 1.2, 2.8, 1.2),
            piece(3, AMP, 6.0, 3.0, 6.0),
            piece(4, DI, 6.0, 3.4, 6.0),
        ];
        with(items).apply(&EditingAction::AddEditGroup { group }.into()).unwrap()
    }

    #[test]
    fn split_candidates_keep_staggered_ends_and_match_full_group_reach() {
        let song = uncut();
        let (many, _) = after(
            &song,
            &R::SplitItems {
                on: on(&[1, 3]),
                at: vec![2., 3., 7., 8.],
            },
        );
        for start in [AMP, DI] {
            let selected = On {
                tracks: vec![start],
                ..On::default()
            };
            let all = crate::reached(&many, &selected).unwrap();
            for at in [vec![1.1], vec![2.5], vec![2., 3.], vec![2.5, 6.1, 8.2], vec![9.2], vec![10.]] {
                let expected = all
                    .iter()
                    .filter(|item| at.iter().any(|t| item.position < *t && *t < item.end()))
                    .cloned()
                    .collect::<Vec<_>>();
                let actual = crate::reach::at_cuts(&many, &selected, &at).unwrap();
                assert_eq!(actual, expected, "{start:?} {at:?}");
            }
        }
    }

    /// A shut folder's clip stands for every slice of the song. Taken with a
    /// marquee, each slice looked for its mates through every lane of every
    /// other mic, and the window stood still for seconds.
    #[test]
    fn a_whole_comped_kit_goes_along_at_once() {
        extern crate std;
        const MICS: u64 = 24;
        const SLICES: u64 = 2000;
        let takes = [LaneId(1), LaneId(2)];
        let at = |n: u64| n as f64 * 0.1;
        let mut items = Vec::new();
        for (mic, lane, n) in (1..=MICS).flat_map(|mic| takes.into_iter().flat_map(move |lane| (0..SLICES).map(move |n| (mic, lane, n)))) {
            let id = items.len() as u64 + 1;
            let slice = piece(id, TrackId(mic), at(n), 0.1, at(n));
            items.push(Item { lane: Some(lane), ..slice });
        }
        // Every other slice is the second take's.
        let comp = comping::Comp {
            areas: (0..SLICES)
                .map(|n| comping::Area::new(at(n), at(n + 1), takes[n as usize % 2]))
                .collect(),
            ..comping::Comp::new(comping::CompId(1), "Comp")
        };
        let lanes = takes.map(|lane| Lane::new(lane, format!("Take {}", lane.0)));
        let playing = Some(comping::Choice::Comp(comp.id));
        let comping = comping::Comping::from_parts(lanes, None, [comp], playing);
        let mut group = EditGroup::new(KIT, "Kit", Preset::plain());
        group.tracks = (1..=MICS).map(|mic| GroupTrack::new(TrackId(mic), [])).collect();
        let song: ProjectState = project::Parts {
            tracks: (1..=MICS).map(|mic| Track::new(TrackId(mic), "Mic").into()).collect(),
            items: items.clone(),
            compings: (1..=MICS)
                .map(|mic| project::lanes::OwnedComping {
                    owner: Owner::Track(TrackId(mic)),
                    comping: comping.clone(),
                })
                .collect(),
            editing: editing::Editing::from_groups([group]),
            ..project::Parts::default()
        }
        .into();

        let all_but_one: Vec<ItemId> = items.iter().filter(|item| item.track.0 < MICS).map(|item| item.id).collect();
        let started = std::time::Instant::now();
        let reached = crate::with_followers(&song, &all_but_one);
        let took = started.elapsed().as_secs_f64();
        assert_eq!(reached.len(), items.len(), "the last mic's slices go along");
        assert!(took < 2.0, "{took:.1} s for {} slices", items.len());

        let one = crate::with_followers(&song, &[items[7].id]);
        let mut places: Vec<_> = one
            .iter()
            .filter_map(|id| song.items.get(*id))
            .map(|item| (item.lane, item.position))
            .collect();
        assert_eq!(places.len() as u64, MICS);
        places.dedup();
        assert_eq!(places, [(Some(takes[0]), at(7))]);
    }

    fn found(project: &ProjectState) -> Vec<f64> {
        let events = &project.editing.group(KIT).unwrap().events;
        events.iter().map(|event| (event.at * 1e6 + 0.5) as i64 as f64 / 1e6).collect()
    }

    #[test]
    fn hits_go_where_a_kit_not_cut_yet_is_moved() {
        let nudge = R::NudgeItems { on: on(&[3]), by: 0.5 };
        let (moved, _) = after(&uncut(), &nudge);
        assert_eq!(found(&moved), [2.0, 7.5, 9.0]);
        let slip = R::SlipItems { on: on(&[3]), by: 0.25 };
        assert_eq!(found(&after(&uncut(), &slip).0), [2.0, 6.75, 8.25]);
        let split = R::SplitItems {
            on: on(&[3]),
            at: vec![7.5],
        };
        let (cut, outcome) = after(&uncut(), &split);
        assert!(outcome.carried.is_empty(), "nothing went anywhere: {:?}", outcome.carried);
        let later = lane_none(&cut, AMP)[2].id.0;
        let (moved, _) = after(&cut, &R::NudgeItems { on: on(&[later]), by: 1.0 });
        assert_eq!(found(&moved), [2.0, 7.0, 9.5], "only what is in the piece that went");
        assert_eq!(moved.editing.groups().len(), 1);
    }

    /// Another instrument's track beside the kit, sounding throughout.
    const BASS: TrackId = TrackId(3);

    fn with_bass(kit: &ProjectState) -> ProjectState {
        let track = Track::new(BASS, "Bass");
        let item = piece(500, BASS, 0.0, 10.0, 0.0);
        kit.apply_all(&[TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()])
            .unwrap()
    }

    #[test]
    fn a_zone_that_ends_with_its_pass_goes_along() {
        let nudge = R::NudgeItems { on: on(&[3]), by: 0.5 };
        let (moved, _) = after(&uncut(), &nudge);
        let zone = &moved.editing.group(KIT).unwrap().zones[0];
        assert!(close(zone.start, 7.0) && close(zone.end, 9.9), "{zone:?}");
        // One that ends at a cut goes with the piece before it.
        let mut group = uncut().editing.group(KIT).unwrap().clone();
        group.zones[0].end = 7.5;
        let actions = [
            EditingAction::RemoveEditGroup { id: KIT }.into(),
            EditingAction::AddEditGroup { group }.into(),
        ];
        let split = R::SplitItems {
            on: on(&[3]),
            at: vec![7.5],
        };
        let (cut, _) = after(&uncut().apply_all(&actions).unwrap(), &split);
        let (moved, _) = after(&cut, &R::NudgeItems { on: on(&[3]), by: -0.5 });
        let zone = &moved.editing.group(KIT).unwrap().zones[0];
        assert!(close(zone.start, 6.0) && close(zone.end, 7.0), "{zone:?}");
    }

    #[test]
    fn hits_go_along_when_what_plays_is_on_a_lane() {
        let mut on_lanes = uncut();
        for track in [AMP, DI] {
            let actions = [
                CompingAction::AddLane {
                    lane: Lane::new(SOURCE, "Take 1"),
                    at: None,
                },
                CompingAction::PlayLane { lane: SOURCE },
            ];
            let owner = Owner::Track(track);
            let actions = actions.map(|action| LaneAction { owner, action }.into());
            on_lanes = on_lanes.apply_all(&actions).unwrap();
        }
        for item in uncut().items.all().iter().cloned() {
            let id = item.id;
            let item = Item {
                lane: Some(SOURCE),
                ..item
            };
            on_lanes = on_lanes
                .apply_all(&[ItemAction::RemoveItem { id }.into(), ItemAction::AddItem { item }.into()])
                .unwrap();
        }
        let (moved, _) = after(&on_lanes, &R::NudgeItems { on: on(&[3]), by: 0.5 });
        assert_eq!(found(&moved), [2.0, 7.5, 9.0]);
    }

    #[test]
    fn bars_a_kit_is_quiet_in_are_taken_out_of_all_of_it() {
        let quiet = |from, to| R::RemoveItems {
            on: On {
                tracks: vec![AMP, BASS],
                from: Some(from),
                to: Some(to),
                ..On::default()
            },
            close: true,
        };
        let (closed, _) = after(&with_bass(&uncut()), &quiet(4.2, 5.7));
        let later = |track| lane_none(&closed, track).last().unwrap().position;
        assert!(close(later(AMP), 4.5) && close(later(DI), 4.5));
        assert_eq!(found(&closed), [2.0, 5.5, 7.0]);
        // And one that is cut: its recording and its slices.
        let (closed, _) = after(&with_bass(&kit()), &quiet(0.0, 0.4));
        same(
            &hits(&closed),
            &[("e0", 0.6), ("e1", 1.6), ("e2", 2.6), ("e3", 3.6), ("e4", 4.6), ("e5", 5.6)],
        );
    }

    #[test]
    fn what_another_mic_has_in_time_that_goes_is_cut_out_of_it() {
        let mut group = uncut().editing.group(KIT).unwrap().clone();
        group.events.clear();
        group.zones.clear();
        let items = [
            piece(1, AMP, 1.0, 3.0, 1.0),
            piece(2, DI, 1.0, 3.0, 1.0),
            piece(3, AMP, 6.0, 1.0, 6.0),
            // Hardly over the pass before it: not edited along with it.
            piece(4, DI, 6.7, 2.3, 6.7),
        ];
        let song = with(items).apply(&EditingAction::AddEditGroup { group }.into()).unwrap();
        let (closed, _) = after(
            &song,
            &R::RemoveItems {
                on: on(&[1, 3]),
                close: true,
            },
        );
        assert_eq!(places(&closed), [(DI.0, 3.0, 2.0, 7.0)]);
    }

    fn lane_none(project: &ProjectState, track: TrackId) -> Vec<Item> {
        let mut items: Vec<Item> = project.items.on(track).cloned().collect();
        items.sort_by(|a, b| a.position.total_cmp(&b.position));
        items
    }

    #[test]
    fn a_pass_deleted_and_closed_up_takes_every_mic_as_far_and_the_hits_along() {
        let first = R::RemoveItems { on: on(&[1]), close: true };
        let (closed, _) = after(&uncut(), &first);
        assert_eq!(places(&closed), [(1, 3.0, 3.0, 6.0), (2, 3.0, 3.4, 6.0)]);
        assert_eq!(found(&closed), [4.0, 5.5], "the first went with its pass");
        let bars = On {
            tracks: vec![AMP],
            from: Some(1.5),
            to: Some(2.5),
            ..On::default()
        };
        let (closed, _) = after(&uncut(), &R::RemoveItems { on: bars, close: true });
        assert_eq!(found(&closed), [6.0, 7.5]);
        assert_eq!(lane_none(&closed, AMP)[2].position, 5.0);
        assert_eq!(lane_none(&closed, DI)[2].position, 5.0);
        let mut locked = uncut().items.get(ItemId(4)).unwrap().clone();
        locked.locked = true;
        let held = uncut()
            .apply_all(&[
                ItemAction::RemoveItem { id: ItemId(4) }.into(),
                ItemAction::AddItem { item: locked }.into(),
            ])
            .unwrap();
        assert!(plan(&held, &first).is_err(), "one mic can't stay behind");
    }

    #[test]
    fn a_kits_gaps_are_closed_as_one() {
        let close = R::CloseGaps {
            on: on(&[1, 2, 3, 4]),
            gap: 0.0,
        };
        let mut longer = uncut().items.get(ItemId(2)).unwrap().clone();
        longer.length = 3.8;
        let ringing = uncut()
            .apply_all(&[
                ItemAction::RemoveItem { id: ItemId(2) }.into(),
                ItemAction::AddItem { item: longer }.into(),
            ])
            .unwrap();
        let (closed, _) = after(&ringing, &close);
        let starts = |track| lane_none(&closed, track).iter().map(|item| item.position).collect::<Vec<_>>();
        assert_eq!((starts(AMP), starts(DI)), (vec![1.0, 5.0], vec![1.2, 5.0]));
        assert_eq!(found(&closed), [2.0, 6.0, 7.5]);
    }

    #[test]
    fn pieces_of_a_kit_join_on_every_mic_or_on_none() {
        let split = R::SplitItems {
            on: on(&[3]),
            at: vec![7.0, 8.0],
        };
        let (cut, _) = after(&uncut(), &split);
        let last = lane_none(&cut, DI)[3].id;
        let muted = cut.apply(&ItemAction::SetItemMute { id: last, muted: true }.into()).unwrap();
        let all: Vec<u64> = muted.items.all().iter().map(|item| item.id.0).collect();
        let (joined, _) = after(
            &muted,
            &R::JoinPieces {
                on: on(&all),
                across: 0.002,
            },
        );
        let spans = |track| {
            let items = lane_none(&joined, track);
            items.iter().map(|item| (item.position, item.end())).collect::<Vec<_>>()
        };
        assert_eq!(spans(AMP), [(1.0, 4.0), (6.0, 8.0), (8.0, 9.0)]);
        assert_eq!(spans(DI), [(1.2, 4.0), (6.0, 8.0), (8.0, 9.4)]);
    }

    fn named(hits: &[(&str, f64)]) -> Vec<(String, f64)> {
        hits.iter().map(|(name, at)| ((*name).into(), *at)).collect()
    }

    fn same(a: &[(String, f64)], b: &[(&str, f64)]) {
        let b = named(b);
        assert!(
            a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.0 == b.0 && close(a.1, b.1)),
            "{a:?}, not {b:?}"
        );
    }

    #[test]
    fn time_put_in_at_a_bar_line_moves_a_kits_recording_its_slices_and_its_hits() {
        let before = kit();
        same(
            &hits(&before),
            &[("e0", 1.0), ("e1", 2.0), ("e2", 3.0), ("e3", 4.0), ("e4", 5.0), ("e5", 6.0)],
        );
        let insert = R::InsertTime {
            at: 3.0,
            seconds: 2.0,
            tracks: vec![],
        };
        let (wide, _) = after(&before, &insert);
        same(
            &hits(&wide),
            &[("e0", 1.0), ("e1", 2.0), ("e2", 5.0), ("e3", 6.0), ("e4", 7.0), ("e5", 8.0)],
        );
        // No slice was cut: the hit's own moved whole, the one before it
        // fades out where it did.
        let slices = lane(&wide, AMP, EDIT);
        assert_eq!(slices.len(), 6);
        assert!(close(slices[1].end(), 3.001) && close(slices[2].position, 4.996));
        let group = wide.editing.group(KIT).unwrap();
        assert!(close(group.accepted[0].at, 7.5));
        let order: Vec<_> = wide.editing.groups().iter().map(|group| group.id.0).collect();
        assert_eq!(order, [2, 9]);
    }

    #[test]
    fn time_put_in_on_one_mic_is_put_in_on_its_whole_kit() {
        let insert = |tracks| R::InsertTime {
            at: 3.0,
            seconds: 2.0,
            tracks,
        };
        let (one, _) = after(&kit(), &insert(vec![DI]));
        let (all, _) = after(&kit(), &insert(vec![AMP, DI]));
        assert_eq!(hits(&one), hits(&all));
    }

    /// Slices recorded early in the song played late in it: time put in
    /// there moves the recording after it, and its hits with it.
    #[test]
    fn time_put_in_where_what_plays_was_recorded_elsewhere_moves_the_hits_too() {
        let mut before = kit();
        for track in [AMP, DI] {
            for slice in lane(&before, track, EDIT).into_iter().skip(3) {
                before = before.apply(&ItemAction::RemoveItem { id: slice.id }.into()).unwrap();
            }
            let mut early = lane(&before, track, EDIT)[0].clone();
            early.id = ItemId(900 + track.0);
            early.position += 4.0;
            before = before.apply(&ItemAction::AddItem { item: early }.into()).unwrap();
        }
        let insert = R::InsertTime {
            at: 5.5,
            seconds: 2.0,
            tracks: vec![],
        };
        let (wide, _) = after(&before, &insert);
        let at = |project: &ProjectState| project.editing.group(KIT).unwrap().events[5].at;
        assert!(close(at(&wide), at(&before) + 2.0), "the last hit's recording, and its event");
        let source = lane(&wide, AMP, SOURCE);
        assert!(close(source.last().unwrap().content_time(at(&wide)), RECORDED[5]));
    }

    #[test]
    fn bars_taken_out_of_a_kit_are_gone_from_its_recording_too() {
        let bars = On {
            tracks: vec![AMP, DI],
            from: Some(2.0),
            to: Some(4.0),
            ..On::default()
        };
        let (cut, _) = after(&kit(), &R::RemoveItems { on: bars, close: true });
        same(&hits(&cut), &[("e0", 1.0), ("e3", 2.0), ("e4", 3.0), ("e5", 4.0)]);
        let slices = lane(&cut, DI, EDIT);
        assert_eq!(slices.len(), 4);
        assert!(
            close(slices[0].end(), 2.001) && close(slices[1].position, 1.996),
            "one fades into the other"
        );
        assert!(close(cut.editing.group(KIT).unwrap().accepted[0].at, 3.5));
    }

    #[test]
    fn a_slice_removed_and_closed_up_takes_its_hit_with_it() {
        let before = kit();
        let second = lane(&before, AMP, EDIT)[1].id.0;
        let (cut, _) = after(
            &before,
            &R::RemoveItems {
                on: on(&[second]),
                close: true,
            },
        );
        same(&hits(&cut), &[("e0", 1.0), ("e2", 2.0), ("e3", 3.0), ("e4", 4.0), ("e5", 5.0)]);
    }

    #[test]
    fn a_stretch_removed_and_left_open_leaves_the_recording_and_the_hits() {
        let before = kit();
        let bar = On {
            tracks: vec![AMP, DI],
            from: Some(2.0),
            to: Some(3.0),
            ..On::default()
        };
        let (cut, _) = after(&before, &R::RemoveItems { on: bar, close: false });
        assert_eq!(cut.editing, before.editing);
        assert_eq!(lane(&cut, AMP, SOURCE), lane(&before, AMP, SOURCE));
    }

    fn bars(from: f64, to: f64) -> R {
        let on = On {
            tracks: vec![AMP, DI],
            from: Some(from),
            to: Some(to),
            ..On::default()
        };
        R::RemoveItems { on, close: true }
    }

    /// `project` after `change` to its items.
    fn but(project: &ProjectState, change: &[ItemAction]) -> ProjectState {
        let change: Vec<ProjectAction> = change.iter().cloned().map(Into::into).collect();
        project.apply_all(&change).unwrap()
    }

    #[test]
    fn a_count_in_taken_off_the_front_leaves_the_first_hit_whole() {
        // The third hit is recorded 15 ms before its line: there is no room
        // for that before the song's start, and it is kept all the same.
        let (cut, _) = after(&kit(), &bars(0.0, 3.0));
        same(&hits(&cut), &[("e2", 0.0), ("e3", 1.0), ("e4", 2.0), ("e5", 3.0)]);
        assert!(close(cut.editing.group(KIT).unwrap().events[0].at, 0.004));
    }

    #[test]
    fn slices_pasted_elsewhere_are_closed_up_without_the_recording() {
        // The last two slices, put where the second and third were.
        let before = kit();
        let mut moved = Vec::new();
        for track in [AMP, DI] {
            let slices = lane(&before, track, EDIT);
            moved.extend([1, 2].map(|n| ItemAction::RemoveItem { id: slices[n].id }));
            moved.extend([4, 5].map(|n| ItemAction::MoveItem {
                id: slices[n].id,
                track,
                position: slices[n].position - 3.0,
            }));
        }
        let before = but(&before, &moved);
        let (cut, _) = after(&before, &bars(2.0, 4.0));
        assert_eq!(cut.editing, before.editing);
        assert_eq!(lane(&cut, AMP, SOURCE), lane(&before, AMP, SOURCE));
        let slices = lane(&cut, AMP, EDIT);
        assert_eq!(slices.len(), 3, "the first, the 4 ms of the next before the line, what came after");
        assert!(close(slices[0].position, 0.996) && close(slices[2].position, 2.0));
    }

    #[test]
    fn slices_closed_up_take_a_mic_with_nothing_there_along() {
        let before = kit();
        let quiet = lane(&before, DI, EDIT)[1].id;
        let before = but(&before, &[ItemAction::RemoveItem { id: quiet }]);
        let second = lane(&before, AMP, EDIT)[1].id.0;
        let request = R::RemoveItems {
            on: on(&[second]),
            close: true,
        };
        let (cut, _) = after(&before, &request);
        same(&hits(&cut), &[("e0", 1.0), ("e2", 2.0), ("e3", 3.0), ("e4", 4.0), ("e5", 5.0)]);
    }

    #[test]
    fn time_taken_from_the_last_slices_long_fade_is_taken_from_the_slice_too() {
        let mut before = kit();
        for track in [AMP, DI] {
            let last = lane(&before, track, EDIT)[5].clone();
            let end = ItemAction::TrimItem {
                id: last.id,
                start: last.position,
                end: last.position + 1.9,
            };
            let fade = ItemAction::SetFades {
                id: last.id,
                fade_in: 0.005,
                fade_out: 1.5,
            };
            before = but(&before, &[end, fade]);
        }
        let (cut, _) = after(&before, &bars(6.8, 7.2));
        let length = |project: &ProjectState| lane(project, AMP, EDIT)[5..].iter().map(|slice| slice.length).sum::<f64>();
        assert!(
            (length(&before) - length(&cut) - 0.4).abs() < 0.03,
            "{} then {}",
            length(&before),
            length(&cut)
        );
    }

    #[test]
    fn a_locked_recording_keeps_its_kits_time() {
        let before = kit();
        let id = lane(&before, AMP, SOURCE)[0].id;
        let held = but(&before, &[ItemAction::SetItemLock { id, locked: true }]);
        let insert = R::InsertTime {
            at: 3.0,
            seconds: 2.0,
            tracks: vec![],
        };
        for request in [insert, bars(2.0, 4.0)] {
            let refused = plan(&held, &request);
            assert!(
                matches!(&refused, Err(ArrangeError::NothingToDo { why }) if why.contains("Amp")),
                "{refused:?}"
            );
        }
    }
}

/// Notes from 1 to 9 s in a song at 120 that goes to 60 at 5 s: cut and
/// joined they are what they were, and a copied part starts with its own
/// first note.
#[test]
fn notes_over_a_tempo_change_are_cut_joined_and_copied_by_the_beat() {
    let mut notes = piece(1, AMP, 1.0, 8.0, 0.0);
    notes.ruler = timebase::Ruler::Project;
    let slower = tempo_map::TempoAction::SetTempoAt { at: 5.0, bpm: 60.0 };
    let whole = with([notes]).apply(&slower.into()).unwrap();
    let split = R::SplitItems {
        on: on(&[1]),
        at: vec![7.0],
    };
    let (cut, _) = after(&whole, &split);
    // Beat 10 of it, where a beat is a second.
    assert_eq!(places(&cut), [(1, 1.0, 6.0, 0.0), (1, 7.0, 2.0, 10.0)]);
    let join = R::JoinPieces {
        on: On {
            tracks: vec![AMP],
            ..On::default()
        },
        across: 0.002,
    };
    let (joined, _) = after(&cut, &join);
    assert_eq!(places(&joined), places(&whole));
    // The last two seconds copied to the start, where a beat is half one.
    let copy = R::CopyItems {
        on: On {
            from: Some(7.0),
            to: Some(9.0),
            ..on(&[1])
        },
        to: 0.0,
        track: Some(DI),
    };
    let (copied, _) = after(&whole, &copy);
    assert_eq!(places(&copied)[1], (2, 0.0, 2.0, 5.0));
    // Pulled out it stops where its notes do.
    let out = R::TrimItems {
        on: On::items(vec![ItemId(2)]),
        start: Some(0.0),
        end: None,
    };
    let (out, _) = after(&cut, &out);
    assert_eq!(places(&out)[1], (1, 1.0, 8.0, 0.0));
}
/// A song on beats: 120 in four, and from 8 s 60 in three and in D, with a
/// recording from there. Automation items from 3 to 7 s and from 9 to 10.
fn changing() -> ProjectState {
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, EnvelopeId, Pool, PoolId};
    use song_key::{Key, KeyChange, SongKeyAction};
    use tempo_map::{TempoAction, TempoPoint, TimeSignature};
    use timebase::{Timebase, TimebaseAction};
    let slower = TempoPoint {
        signature: Some(TimeSignature::new(3, 4)),
        ..TempoPoint::new(8.0, 60.0)
    };
    let key = |at: f64, root: u8| {
        let key = Key::major(root);
        ProjectAction::from(SongKeyAction::SetKeyChange {
            change: KeyChange { at, key },
        })
    };
    let pool = Pool {
        id: PoolId(1),
        length: 4.0,
        points: vec![curve::Point::new(0.0, 0.5)],
    };
    let ride = |id: u64, at: f64, length: f64| {
        let item = AutomationItem::new(AutomationItemId(id), EnvelopeId(1), PoolId(1), at, length);
        ProjectAction::from(AutomationItemAction::AddAutomationItem { item })
    };
    with([
        piece(1, AMP, 0.0, 4.0, 0.0),
        piece(2, AMP, 8.0, 4.0, 0.0),
        piece(3, DI, 0.0, 12.0, 0.0),
    ])
    .apply_all(&[
        TempoAction::AddTempoPoint { point: slower }.into(),
        TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats }.into(),
        key(0.0, 0),
        key(8.0, 2),
        volume(1, AMP, &[0.0, 12.0]),
        AutomationItemAction::AddPool { pool }.into(),
        ride(1, 3.0, 4.0),
        ride(2, 9.0, 1.0),
    ])
    .unwrap()
}

/// The tempo changes, the key changes and the automation items (start,
/// length and how far into the curve).
fn along(project: &ProjectState) -> (Vec<(f64, f64)>, Vec<(f64, u8)>, Vec<(f64, f64, f64)>) {
    let tempo = project.tempo.points().iter().map(|point| (point.at, point.bpm));
    let keys = project.key.changes().iter().map(|change| (change.at, change.key.root));
    let rides = project
        .automation_items
        .items()
        .iter()
        .map(|item| (item.at, item.length, item.offset));
    (tempo.collect(), keys.collect(), rides.collect())
}

fn whole_song(from: f64, to: f64) -> On {
    On {
        tracks: vec![AMP, DI],
        from: Some(from),
        to: Some(to),
        ..On::default()
    }
}

#[test]
fn the_tempo_the_keys_and_the_automation_items_close_up_with_the_whole_song() {
    let project = changing();
    let on = whole_song(2.0, 4.0);
    let (closed, _) = after(&project, &R::RemoveItems { on, close: true });
    let rides = vec![(2.0, 3.0, 1.0), (7.0, 1.0, 0.0)];
    assert_eq!(along(&closed), (vec![(6.0, 60.0)], vec![(0.0, 0), (6.0, 2)], rides));
    let pieces = [(1, 0.0, 2.0, 0.0), (1, 6.0, 4.0, 0.0), (2, 0.0, 2.0, 0.0), (2, 2.0, 8.0, 4.0)];
    assert_eq!(places(&closed), pieces);
    assert!(closed.items.all().iter().all(|item| item.rate == 1.0), "nothing is stretched");
    let later = closed.items.on(AMP).find(|item| item.position == 6.0).unwrap();
    assert_eq!(later.beats.unwrap().position, 12.0, "on its new beat");
    assert_eq!(closed.timebases, project.timebases);
    // One track alone leaves the song's own as they are, and its automation goes with it.
    let on = On {
        tracks: vec![AMP],
        ..whole_song(2.0, 4.0)
    };
    let (one, _) = after(&project, &R::RemoveItems { on, close: true });
    let rides = vec![(2.0, 3.0, 1.0), (7.0, 1.0, 0.0)];
    assert_eq!(along(&one), (vec![(8.0, 60.0)], vec![(0.0, 0), (8.0, 2)], rides));
}

/// What follows a stretch that held the change goes on in the tempo, the
/// meter and the key it had.
#[test]
fn a_change_in_a_stretch_taken_out_is_where_it_closes() {
    let on = whole_song(6.0, 10.0);
    let (closed, _) = after(&changing(), &R::RemoveItems { on, close: true });
    let rides = vec![(3.0, 3.0, 0.0)];
    assert_eq!(along(&closed), (vec![(6.0, 60.0)], vec![(0.0, 0), (6.0, 2)], rides));
    assert_eq!(closed.tempo.points()[0].signature, Some(tempo_map::TimeSignature::new(3, 4)));
    let pieces = [(1, 0.0, 4.0, 0.0), (1, 6.0, 2.0, 2.0), (2, 0.0, 6.0, 0.0), (2, 6.0, 2.0, 10.0)];
    assert_eq!(places(&closed), pieces);
}

#[test]
fn the_tempo_the_keys_and_the_automation_items_make_room_with_the_whole_song() {
    let room = R::InsertTime {
        at: 5.0,
        seconds: 2.0,
        tracks: vec![],
    };
    let (wide, _) = after(&changing(), &room);
    let rides = vec![(3.0, 2.0, 0.0), (7.0, 2.0, 2.0), (11.0, 1.0, 0.0)];
    assert_eq!(along(&wide), (vec![(10.0, 60.0)], vec![(0.0, 0), (10.0, 2)], rides));
    assert!(wide.items.all().iter().all(|item| item.rate == 1.0), "nothing is stretched");
}

/// A tempo on its way to another waits in the room made in it.
#[test]
fn a_ramp_goes_on_after_the_room_made_in_it() {
    use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
    let ramp = |at: f64, bpm: f64| TempoPoint {
        shape: TempoShape::Linear,
        ..TempoPoint::new(at, bpm)
    };
    let map = |points: &[TempoPoint]| TempoMap::from_points(100.0, TimeSignature::COMMON, points.iter().copied());
    let rising = map(&[ramp(0.0, 100.0), TempoPoint::new(4.0, 140.0)]);
    let waits = [
        ramp(0.0, 100.0),
        TempoPoint::new(2.0, 120.0),
        ramp(3.0, 120.0),
        TempoPoint::new(5.0, 140.0),
    ];
    assert_eq!(rising.opened(2.0, 1.0), map(&waits));
}

#[test]
fn closing_a_ramp_keeps_the_tempo_before_the_cut() {
    use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
    let ramp = TempoPoint {
        shape: TempoShape::Linear,
        ..TempoPoint::new(0.0, 100.0)
    };
    let map = TempoMap::from_points(100.0, TimeSignature::COMMON, [ramp, TempoPoint::new(5.0, 150.0)]);
    let closed = map.closed(&[(2.0, 3.0)]);
    for (at, was) in [(1.0, 1.0), (2.0, 3.0), (3.0, 4.0)] {
        assert!((closed.tempo_at(time::Seconds(at)) - map.tempo_at(time::Seconds(was))).abs() < 1e-6);
    }
}

#[test]
fn an_item_copy_keeps_beat_rides_and_their_authors() {
    use automation::{Author, AutomationAction, Envelope, EnvelopeId, EnvelopeTime, PointId, Target};
    let envelope = Envelope {
        time: EnvelopeTime::Beats,
        points: vec![curve::Point::new(0.0, 0.0), curve::Point::new(8.0, 1.0)],
        point_ids: vec![PointId(1), PointId(2)],
        authors: alloc::collections::BTreeMap::from([(PointId(2), Author::Leveler)]),
        ..Envelope::new(EnvelopeId(1), Target::ItemVolume(ItemId(1)))
    };
    let song = with([piece(1, AMP, 0.0, 4.0, 0.0)])
        .apply(
            &AutomationAction::AddEnvelope {
                envelope: envelope.clone(),
            }
            .into(),
        )
        .unwrap();
    let (twice, _) = after(&song, &R::DuplicateItems { on: on(&[1]), times: 1 });
    let copy = twice.automation.on(&Target::ItemVolume(ItemId(2)).address()).expect("copy's ride");
    assert_eq!(copy.time, envelope.time);
    assert_eq!(copy.points, envelope.points);
    assert_eq!(copy.authors, envelope.authors);
    let (part, _) = after(
        &song,
        &R::CopyItems {
            on: stretch(&[AMP], 1.0, 2.0),
            to: 6.0,
            track: None,
        },
    );
    let copy = part.automation.on(&Target::ItemVolume(ItemId(2)).address()).expect("cropped ride");
    assert_eq!(copy.points[0].value, 0.25);
    assert_eq!(copy.points.last().unwrap().value, 0.5);
}

#[test]
fn an_item_copy_keeps_the_editable_automation_items_under_its_ride() {
    use automation::{
        AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, Envelope, EnvelopeId, Pool, PoolId, Target,
    };
    let envelope = Envelope::new(EnvelopeId(1), Target::ItemVolume(ItemId(1)));
    let pool = Pool {
        id: PoolId(1),
        length: 4.0,
        points: vec![curve::Point::new(0.0, 0.5)],
    };
    let mut item = AutomationItem::new(AutomationItemId(1), EnvelopeId(1), PoolId(1), 0.5, 3.0);
    item.rate = 1.5;
    let song = with([piece(1, AMP, 0.0, 4.0, 0.0)])
        .apply_all(&[
            AutomationAction::AddEnvelope { envelope }.into(),
            AutomationItemAction::AddPool { pool }.into(),
            AutomationItemAction::AddAutomationItem { item }.into(),
        ])
        .unwrap();
    let copied = |on: On| {
        let (copy, _) = after(&song, &R::CopyItems { on, to: 6.0, track: None });
        let ride = copy.automation.on(&Target::ItemVolume(ItemId(2)).address()).unwrap();
        let placed = *copy.automation_items.on(ride.id).next().expect("the copied automation item");
        assert_ne!(placed.id, item.id);
        assert_ne!(placed.pool, item.pool);
        assert_eq!(placed.rate, item.rate);
        placed
    };
    let whole = copied(on(&[1]));
    assert_eq!((whole.at, whole.length, whole.offset), (0.5, 3.0, 0.0));
    let part = copied(stretch(&[AMP], 1.0, 2.0));
    assert_eq!((part.at, part.length, part.offset), (0.0, 1.0, 0.75));
}

#[test]
fn copies_keep_the_rides_and_the_comp_of_their_takes() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use comping::{Area, CompId};
    let owner = Owner::Item(ItemId(1));
    let comp = CompId(1);
    let add = |id| CompingAction::AddLane {
        lane: Lane::new(LaneId(id), "Take"),
        at: None,
    };
    let area = |start, end, id| CompingAction::AddCompArea {
        comp,
        area: Area::new(start, end, LaneId(id)),
    };
    let mut actions: Vec<ProjectAction> = [
        add(5),
        add(6),
        CompingAction::CreateComp {
            id: comp,
            name: "Comp".into(),
        },
        area(0.0, 3.0, 5),
        area(3.0, 8.0, 6),
        CompingAction::SetActiveComp { id: Some(comp) },
    ]
    .into_iter()
    .map(|action| LaneAction { owner, action }.into())
    .collect();
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 0.0), curve::Point::new(8.0, 1.0)],
        ..Envelope::new(EnvelopeId(1), Target::ItemVolume(ItemId(1)))
    };
    actions.push(AutomationAction::AddEnvelope { envelope }.into());
    let source = with([piece(1, AMP, 2.0, 8.0, 0.0)]).apply_all(&actions).unwrap();
    let heard = |project: &ProjectState, id| {
        let ride = project.automation.on(&Target::ItemVolume(id).address()).expect("its ride");
        assert_eq!(curve::value_at(&ride.points, 2.0), Some(0.25));
        assert_eq!(project.comping(Owner::Item(id)), source.comping(owner));
    };
    let (twice, outcome) = after(&source, &R::DuplicateItems { on: on(&[1]), times: 2 });
    for id in outcome.report.made {
        heard(&twice, id);
    }
    let held = pieces(&source, &on(&[1])).unwrap();
    let destination = song();
    let from = CopiedFrom {
        project: &source,
        elsewhere: true,
    };
    let outcome = paste(&destination, from, &held, 10.0, None).unwrap();
    let actions: Vec<ProjectAction> = outcome.items.into_iter().map(Into::into).chain(outcome.carried).collect();
    heard(&destination.apply_all(&actions).unwrap(), outcome.report.made[0]);
}

#[test]
fn media_edit_pairs_follow_the_playing_cut_in_drags_and_commands() {
    use group::{Group, GroupId, Groups, Member, Role};

    let mut project = with([piece(1, AMP, 1.0, 2.0, 1.0)]);
    for n in [1, 2] {
        let lane = LaneId(n);
        project = project
            .apply(
                &LaneAction {
                    owner: Owner::Track(DI),
                    action: CompingAction::AddLane {
                        lane: Lane::new(lane, "DI"),
                        at: None,
                    },
                }
                .into(),
            )
            .unwrap();
        project = project
            .apply(
                &ItemAction::AddItem {
                    item: Item {
                        lane: Some(lane),
                        ..piece(n + 1, DI, 1.0, 2.0, 1.0)
                    },
                }
                .into(),
            )
            .unwrap();
    }
    project = project
        .apply_all(&[
            LaneAction {
                owner: Owner::Track(DI),
                action: CompingAction::PlayLane { lane: LaneId(1) },
            }
            .into(),
            ItemAction::AddItem {
                item: Item {
                    lane: Some(LaneId(1)),
                    ..piece(4, DI, 1.0, 3.0, 1.0)
                },
            }
            .into(),
        ])
        .unwrap();
    let mut group = Group::new("pair");
    group.members.insert(AMP, Member::new(Role::Lead));
    group.members.insert(DI, Member::new(Role::Follow));
    project.groups = Groups::from_parts([(GroupId(1), group)], true, &project.tracks);
    let drag = |project: &ProjectState, id| crate::with_followers(project, &[ItemId(id)]);
    let linked = |i, j| {
        crate::media_pair(
            &project,
            project.items.get(ItemId(i)).unwrap(),
            project.items.get(ItemId(j)).unwrap(),
        )
    };
    assert!(linked(2, 1));
    assert!(!linked(1, 3));
    assert!(!linked(1, 4));
    assert_eq!(drag(&project, 1), [ItemId(1), ItemId(2)]);
    assert_eq!(drag(&project, 2), [ItemId(2)]);
    let (moved, _) = after(&project, &R::NudgeItems { on: on(&[1]), by: 0.002 });
    for (id, at) in [(1, 1.002), (2, 1.002), (3, 1.0), (4, 1.0)] {
        assert_eq!(moved.items.get(ItemId(id)).unwrap().position, at);
    }
    project.groups.ganging = false;
    assert_eq!(drag(&project, 1), [ItemId(1)]);
}

#[test]
fn healing_preserves_continuous_alternate_takes_and_rejects_a_slipped_one() {
    let mut item = piece(1, AMP, 0.0, 4.0, 1.0);
    item.takes.push(item::Take::new(LaneId(1), 2.0, item.data.clone()));
    let whole = with([item.clone()]);
    let (cut, _) = after(
        &whole,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![2.0],
        },
    );
    let heal = R::JoinPieces {
        on: on(&[1, 2]),
        across: 0.002,
    };
    let (back, _) = after(&cut, &heal);
    assert_eq!(back.items, whole.items);
    let mut later = cut.items.get(ItemId(2)).unwrap().clone();
    later.takes[0].offset += 0.2;
    let apart = with([cut.items.get(ItemId(1)).unwrap().clone(), later]);
    assert!(plan(&apart, &heal).is_err());
}

#[test]
fn automation_follows_items_through_a_group_move_copy_and_ripple() {
    use automation::{Automation, Envelope, EnvelopeId, Target};
    use curve::Point;
    let mut song = with([piece(1, AMP, 2., 2., 0.), piece(2, AMP, 4., 2., 0.)]);
    let mut ride = Envelope::new(EnvelopeId(1), Target::Volume(AMP));
    ride.points = vec![
        Point::new(2., 1.),
        Point::new(3., 0.25),
        Point::new(4., 1.),
        Point::new(5., 0.5),
        Point::new(6., 1.),
    ];
    song.automation = Automation::from_envelopes([ride]);
    let at = |song: &ProjectState, t| song.automation.get(EnvelopeId(1)).unwrap().value_at(t).unwrap();
    let nudge = R::NudgeItems { on: on(&[1, 2]), by: 2. };
    let copied = R::CopyItems {
        on: on(&[1]),
        to: 8.,
        track: None,
    };
    let (moved, _) = after(&song, &nudge);
    assert_eq!((at(&moved, 3.), at(&moved, 5.), at(&moved, 7.)), (1., 0.25, 0.5));
    let (again, _) = after(&song, &copied);
    assert_eq!((at(&again, 3.), at(&again, 9.)), (0.25, 0.25));
    let ripple = |s: &ProjectState| {
        s.apply_all(&crate::ripple_move(s, &on(&[1]), 2., &[AMP], false).unwrap().carried)
            .unwrap()
    };
    assert_eq!(at(&ripple(&song), 7.), 0.5);
    song.automation.leave_points = true;
    for out in [after(&song, &nudge).0, after(&song, &copied).0, ripple(&song)] {
        assert_eq!(out.automation, song.automation);
    }
}

#[test]
fn staggered_group_splits_use_the_same_global_cut() {
    let grouped = |item: Item| Item { group: Some(7), ..item };
    let project = with([grouped(piece(1, AMP, 0., 4., 0.)), grouped(piece(2, DI, 2., 2., 0.))]);
    let (cut, outcome) = after(
        &project,
        &R::SplitItems {
            on: on(&[1]),
            at: vec![4., 3., 0., 1., 3.],
        },
    );
    assert_eq!(outcome.report.made.len(), 3);
    let group = |track, at| cut.items.on(track).find(|i| i.position == at).unwrap().group;
    assert_ne!(group(AMP, 1.), group(DI, 3.));
    assert_eq!(group(AMP, 3.), group(DI, 3.));
}

/// A section's own level goes with the time taken out or put in once: its
/// region goes along in the same edit, and takes nothing with it a second
/// time.
#[test]
fn a_sections_own_level_closes_up_and_makes_room_once() {
    use automation::Span;
    use marker::{MarkId, MarkerAction, Region};
    use mixer::StripId;
    let amp = StripId::Track(AMP);
    let id = MarkId(1);
    let project = with([piece(1, AMP, 0.0, 12.0, 0.0), piece(2, DI, 0.0, 12.0, 0.0)])
        .apply(
            &MarkerAction::AddRegion {
                region: Region::new(id, 6.0, 10.0, "Chorus"),
            }
            .into(),
        )
        .unwrap();
    let chorus = project.set_fader_over(amp, Some(1.5), &[Span { from: 6.0, to: 10.0 }]);
    let project = project.apply(&chorus.into()).unwrap();
    let of = |project: &ProjectState| {
        let region = project.marks.region(id).unwrap();
        let trim = parameters::Address::new(parameters::Holder::Track(AMP.0), parameters::strip::TRIM_VOLUME);
        let held = project.parts_on(&trim).expect("still written in parts").held;
        assert_eq!(held.len(), 1, "{held:?}");
        assert!(
            (held[0].from - region.start).abs() < 1e-9 && (held[0].to - region.end).abs() < 1e-9,
            "{held:?} {region:?}"
        );
        (region.start, region.end)
    };
    let on = whole_song(1.0, 3.0);
    let (closed, _) = after(&project, &R::RemoveItems { on, close: true });
    assert_eq!(of(&closed), (4.0, 8.0));
    let insert = |at| R::InsertTime {
        at,
        seconds: 2.0,
        tracks: vec![],
    };
    assert_eq!(of(&after(&project, &insert(1.0)).0), (8.0, 12.0));
    assert_eq!(of(&after(&project, &insert(7.0)).0), (6.0, 12.0));
    assert_eq!(of(&after(&project, &insert(6.0)).0), (8.0, 12.0));
    assert_eq!(of(&after(&project, &insert(10.0)).0), (6.0, 12.0));
}

#[test]
fn grouped_move_refuses_to_leave_a_locked_member_behind() {
    let a = Item {
        group: Some(7),
        ..piece(1, AMP, 1., 4., 0.)
    };
    let b = Item {
        group: Some(7),
        locked: true,
        ..piece(2, DI, 1., 4., 0.)
    };
    let song = with([a, b]);
    assert!(plan(&song, &R::NudgeItems { on: on(&[1]), by: 1. }).is_err());
    assert!(
        plan(
            &song,
            &R::SplitItems {
                on: on(&[1]),
                at: vec![2.]
            }
        )
        .is_err()
    );
}

#[test]
fn grouped_move_cross_track_paste_matches_named_lanes_then_falls_back_to_the_playing_lane() {
    let lane = |track, n, name| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(track),
            action: CompingAction::AddLane {
                lane: Lane::new(LaneId(n), name),
                at: None,
            },
        })
    };
    let play = |track, n| {
        ProjectAction::from(LaneAction {
            owner: Owner::Track(track),
            action: CompingAction::PlayLane { lane: LaneId(n) },
        })
    };
    let third = TrackId(3);
    let fourth = TrackId(4);
    let song = song()
        .apply_all(&[
            TrackAction::AddTrack {
                track: Track::new(third, "Left"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(fourth, "Right"),
            }
            .into(),
            lane(AMP, 1, "Pass"),
            lane(DI, 2, "Pass"),
            lane(third, 3, "Alternate"),
            lane(third, 4, "Pass"),
            lane(fourth, 5, "Other"),
            play(third, 3),
            play(fourth, 5),
            ItemAction::AddItem {
                item: Item {
                    group: Some(6),
                    lane: Some(LaneId(1)),
                    ..piece(1, AMP, 1., 3., 0.)
                },
            }
            .into(),
            ItemAction::AddItem {
                item: Item {
                    group: Some(6),
                    lane: Some(LaneId(2)),
                    ..piece(2, DI, 1., 3., 0.)
                },
            }
            .into(),
        ])
        .unwrap();
    let (pasted, _) = after(
        &song,
        &R::CopyItems {
            on: on(&[1]),
            to: 8.,
            track: Some(third),
        },
    );
    let a = pasted.items.on(third).next().unwrap();
    let b = pasted.items.on(fourth).next().unwrap();
    assert_eq!((a.lane, b.lane), (Some(LaneId(4)), Some(LaneId(5))));
    assert!(a.group.is_some() && a.group == b.group && a.group != Some(6));
}

#[test]
fn a_stretch_marker_set_by_hand_moves_no_sound_and_goes_on_every_mic() {
    use audio_item::warp::Warp;
    let grouped = |item: Item| Item { group: Some(7), ..item };
    let turned = Item {
        reversed: true,
        ..piece(3, DI, 10.0, 4.0, 1.0)
    };
    let fast = Item {
        rate: 1.25,
        ..piece(1, AMP, 1.0, 4.0, 0.5)
    };
    let song = with([grouped(fast), grouped(piece(2, DI, 1.5, 4.0, 0.0)), turned]);
    let (pinned, _) = after(
        &song,
        &R::PinSound {
            on: on(&[1]),
            at: vec![3.0, 2.0, 3.0, 40.0],
        },
    );
    let (pinned, _) = after(
        &pinned,
        &R::PinSound {
            on: on(&[3]),
            at: vec![11.0],
        },
    );
    for id in [1, 2, 3] {
        let [was, now] = [&song, &pinned].map(|song| song.items.get(ItemId(id)).unwrap());
        for at in [0.0, 0.7, 1.3, 2.9] {
            assert!((Warp::of(was).at(at) - Warp::of(now).at(at)).abs() < 1e-9, "{id} at {at}");
        }
        let places: Vec<f64> = now.stretch_markers.iter().map(|marker| crate::pin_place(now, marker)).collect();
        let expected = if id == 3 { vec![11.0] } else { vec![2.0, 3.0] };
        assert!(
            places.len() == expected.len() && places.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-9),
            "{places:?}"
        );
    }
    // The nearest, on both; then what's left.
    let (one, _) = after(
        &pinned,
        &R::UnpinSound {
            on: on(&[2]),
            at: Some(2.2),
        },
    );
    assert_eq!(
        [1, 2, 3].map(|id| one.items.get(ItemId(id)).unwrap().stretch_markers.len()),
        [1, 1, 1]
    );
    let (none, _) = after(&one, &R::UnpinSound { on: on(&[1, 3]), at: None });
    assert_eq!(places(&none), places(&song));
    assert!(
        [1, 2, 3]
            .iter()
            .all(|id| none.items.get(ItemId(*id)).unwrap().stretch_markers.is_empty())
    );
    assert!(plan(&none, &R::UnpinSound { on: on(&[1]), at: None }).is_err());
}
