use alloc::{string::ToString, vec, vec::Vec};

use audio_item::AudioItem;
use comping::{CompingAction, Lane, LaneId};
use item::{Fade, Item, ItemAction, ItemId};
use project::{ProjectAction, ProjectState, lanes::LaneAction, lanes::Owner};
use track::{Track, TrackAction, TrackId};

use crate::{ArrangeError, ArrangeRequest as R, On, Outcome, gain_of, pieces, plan};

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
