extern crate std;
use std::vec;

use super::{TimelineAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn range(start: f64, end: f64) -> Range {
    Range { start, end }
}

fn apply(action: TimelineAction) -> Result<Timeline, TimelineError> {
    Timeline::default().apply(&action)
}

fn after(timeline: &Timeline, action: TimelineAction) -> Timeline {
    timeline.apply(&action).expect("allowed")
}

#[test]
fn edit_cursor() {
    assert_eq!(apply(SetEditCursor { at: 12.5 }).unwrap().presence.edit_cursor, 12.5);
}

#[test]
fn edit_cursor_is_refused_off_the_timeline() {
    assert!(matches!(
        apply(SetEditCursor { at: f64::INFINITY }),
        Err(TimelineError::NotATime { .. })
    ));
}

#[test]
fn time_selection_puts_the_cursor_at_its_start_and_clears() {
    let selected = apply(SetTimeSelection {
        range: Some(range(4.0, 8.0)),
    })
    .unwrap();
    assert_eq!(
        (selected.presence.time_selection, selected.presence.edit_cursor),
        (Some(range(4.0, 8.0)), 4.0)
    );
    let cleared = after(&selected, SetTimeSelection { range: None });
    assert_eq!((cleared.presence.time_selection, cleared.presence.edit_cursor), (None, 4.0));
    assert_eq!(
        apply(SetTimeSelection {
            range: Some(range(8.0, 4.0))
        }),
        Err(TimelineError::EmptyRange { start: 8.0, end: 4.0 })
    );
}

#[test]
fn loop_range() {
    assert_eq!(
        apply(MarkLoopRange {
            range: Some(range(0.0, 2.0))
        })
        .unwrap()
        .presence
        .loop_range,
        Some(range(0.0, 2.0))
    );
    assert_eq!(
        apply(MarkLoopRange {
            range: Some(range(2.0, 2.0))
        }),
        Err(TimelineError::EmptyRange { start: 2.0, end: 2.0 })
    );
}

#[test]
fn picking_tracks_only_add_remove_and_toggle() {
    let two = apply(SelectTracks {
        tracks: vec![t(1), t(2)],
        how: Pick::Only,
    })
    .unwrap();
    let added = after(
        &two,
        SelectTracks {
            tracks: vec![t(3), t(1)],
            how: Pick::Add,
        },
    );
    assert_eq!(added.presence.tracks, [t(1), t(2), t(3)]);
    let removed = after(
        &added,
        SelectTracks {
            tracks: vec![t(2)],
            how: Pick::Remove,
        },
    );
    assert_eq!(removed.presence.tracks, [t(1), t(3)]);
    let toggled = after(
        &removed,
        SelectTracks {
            tracks: vec![t(1), t(4)],
            how: Pick::Toggle,
        },
    );
    assert_eq!(toggled.presence.tracks, [t(3), t(4)]);
    let only = after(
        &toggled,
        SelectTracks {
            tracks: vec![t(9)],
            how: Pick::Only,
        },
    );
    assert_eq!(only.presence.tracks, [t(9)]);
}

#[test]
fn items_marks_and_clearing() {
    let items = apply(SelectItems {
        items: vec![ItemId(5)],
        how: Pick::Only,
    })
    .unwrap();
    let both = after(
        &items,
        SelectMarks {
            marks: vec![MarkId(7)],
            how: Pick::Add,
        },
    );
    assert_eq!(
        (both.presence.items.clone(), both.presence.marks.clone()),
        (vec![ItemId(5)], vec![MarkId(7)])
    );
    let cleared = after(&both, ClearSelection);
    assert!(cleared.presence.items.is_empty() && cleared.presence.marks.is_empty() && cleared.presence.tracks.is_empty());
}

#[test]
fn zoom_and_zoom_around_a_point() {
    assert_eq!(apply(SetZoom { zoom: 50.0 }).unwrap().view.zoom, 50.0);
    assert_eq!(apply(SetZoom { zoom: 0.0 }), Err(TimelineError::ZoomOutOfRange { zoom: 0.0 }));
    let scrolled = apply(ScrollTo { at: 10.0 }).unwrap();
    let x = scrolled.view.x_of(14.0);
    let zoomed = after(&scrolled, ZoomAround { factor: 2.0, at: 14.0 });
    assert_eq!(
        (zoomed.view.zoom, zoomed.view.x_of(14.0)),
        (200.0, x),
        "14 s stays under the pointer"
    );
    assert_eq!(zoomed.view.time_at(x), 14.0);
    assert_eq!(
        apply(ZoomAround { factor: 1e9, at: 0.0 }),
        Err(TimelineError::ZoomOutOfRange { zoom: 1e11 })
    );
    assert!(matches!(
        apply(ZoomAround { factor: 2.0, at: f64::NAN }),
        Err(TimelineError::NotATime { .. })
    ));
}

#[test]
fn scrolling() {
    assert_eq!(apply(ScrollTo { at: -2.0 }).unwrap().view.scroll, -2.0, "into the pre-roll");
    assert!(matches!(apply(ScrollTo { at: f64::NAN }), Err(TimelineError::NotATime { .. })));
    assert_eq!(apply(ScrollTracks { top: 120.0 }).unwrap().view.top, 120.0);
    assert_eq!(apply(ScrollTracks { top: -1.0 }), Err(TimelineError::BadScroll { top: -1.0 }));
}

#[test]
fn the_rows_zoom() {
    assert_eq!(View::default().rows, 1.0, "the look's height");
    assert_eq!(apply(SetRows { rows: 2.5 }).unwrap().view.rows, 2.5);
    assert_eq!(apply(SetRows { rows: 0.1 }), Err(TimelineError::RowsOutOfRange { rows: 0.1 }));
    assert!(matches!(
        apply(SetRows { rows: f64::NAN }),
        Err(TimelineError::RowsOutOfRange { .. })
    ));
    assert!(!SetRows { rows: 2.0 }.is_presence(), "one window's view");
}

#[test]
fn fold_and_unfold() {
    let folded = apply(FoldTrack { track: t(1), folded: true }).unwrap();
    assert!(folded.view.is_folded(t(1)));
    assert!(
        !after(
            &folded,
            FoldTrack {
                track: t(1),
                folded: false
            }
        )
        .view
        .is_folded(t(1))
    );
}

#[test]
fn track_heights() {
    let tall = apply(SetTrackHeight {
        track: t(1),
        height: Some(120),
    })
    .unwrap();
    assert_eq!(tall.view.height(t(1)), Some(120));
    assert_eq!(after(&tall, SetTrackHeight { track: t(1), height: None }).view.height(t(1)), None);
    assert_eq!(
        apply(SetTrackHeight {
            track: t(1),
            height: Some(0)
        }),
        Err(TimelineError::BadHeight { height: 0 })
    );
}

#[test]
fn snap_and_follow() {
    assert!(Timeline::default().view.snap, "snap is on by default");
    assert!(!apply(SetSnap { on: false }).unwrap().view.snap);
    assert!(apply(SetFollow { on: true }).unwrap().view.follow);
    assert!(Timeline::default().view.concert, "concert pitch by default");
    assert!(!apply(SetConcertPitch { on: false }).unwrap().view.concert);
}

#[test]
fn prune_forgets_what_is_gone() {
    let mut timeline = Timeline::default();
    for action in [
        SelectTracks {
            tracks: vec![t(1), t(2)],
            how: Pick::Only,
        },
        SelectItems {
            items: vec![ItemId(5), ItemId(6)],
            how: Pick::Only,
        },
        FoldTrack { track: t(2), folded: true },
        SetTrackHeight {
            track: t(2),
            height: Some(80),
        },
    ] {
        timeline = after(&timeline, action);
    }
    let pruned = timeline.prune(|id| id == t(1), |id| id == ItemId(6), |_| true);
    assert_eq!(
        (pruned.presence.tracks.clone(), pruned.presence.items.clone()),
        (vec![t(1)], vec![ItemId(6)])
    );
    assert!(pruned.view.folded.is_empty() && pruned.view.heights.is_empty());
}

#[test]
fn json_round_trips() {
    let timeline = apply(SetTimeSelection {
        range: Some(range(1.0, 2.0)),
    })
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Timeline>(&serde_json::to_string(&timeline).unwrap()).unwrap(),
        timeline
    );
    let action: TimelineAction = serde_json::from_str(r#"{"action": "select_tracks", "tracks": [3]}"#).unwrap();
    assert_eq!(
        action,
        SelectTracks {
            tracks: vec![t(3)],
            how: Pick::Only
        }
    );
}

#[test]
fn show_and_hide_a_track_s_lanes() {
    let shown = apply(ShowLanes { track: t(1), shown: true }).unwrap();
    assert_eq!(shown.view.lanes_shown, [t(1)]);
    assert!(after(&shown, ShowLanes { track: t(1), shown: false }).view.lanes_shown.is_empty());
    assert!(
        shown.prune(|_| false, |_| true, |_| true).view.lanes_shown.is_empty(),
        "forgotten with its track"
    );
}

fn area(track: u64, start: f64, end: f64) -> crate::RazorArea {
    crate::RazorArea {
        track: track::TrackId(track),
        range: Range { start, end },
    }
}

#[test]
fn a_razor_area_replaces_the_others_and_an_added_one_joins_them() {
    let made = Timeline::default()
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(1, 1.0, 2.0)],
            how: Pick::Only,
        })
        .unwrap();
    let added = made
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(2, 3.0, 4.0)],
            how: Pick::Add,
        })
        .unwrap();
    assert_eq!(added.presence.razor, [area(1, 1.0, 2.0), area(2, 3.0, 4.0)]);
    let replaced = added
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(3, 0.0, 1.0)],
            how: Pick::Only,
        })
        .unwrap();
    assert_eq!(replaced.presence.razor, [area(3, 0.0, 1.0)]);
    assert!(replaced.apply(&TimelineAction::ClearRazor).unwrap().presence.razor.is_empty());
}

#[test]
fn overlapping_razor_areas_on_a_track_become_one() {
    let one = Timeline::default()
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(1, 1.0, 3.0)],
            how: Pick::Only,
        })
        .unwrap();
    let two = one
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(1, 2.0, 5.0), area(2, 2.0, 5.0)],
            how: Pick::Add,
        })
        .unwrap();
    assert_eq!(two.presence.razor, [area(1, 1.0, 5.0), area(2, 2.0, 5.0)]);
}

#[test]
fn an_empty_razor_area_is_refused_and_a_gone_tracks_areas_go() {
    let refused = Timeline::default().apply(&TimelineAction::SetRazor {
        areas: vec![area(1, 2.0, 2.0)],
        how: Pick::Only,
    });
    assert_eq!(refused, Err(TimelineError::EmptyRange { start: 2.0, end: 2.0 }));
    let made = Timeline::default()
        .apply(&TimelineAction::SetRazor {
            areas: vec![area(1, 1.0, 2.0), area(2, 1.0, 2.0)],
            how: Pick::Only,
        })
        .unwrap();
    let pruned = made.prune(|track| track != track::TrackId(1), |_| true, |_| true);
    assert_eq!(pruned.presence.razor, [area(2, 1.0, 2.0)]);
}

/// What a presence action changes is the presence alone, and a view action
/// the view alone: what's sent to the others and what stays in the window
/// never mix.
#[test]
fn a_presence_action_changes_only_presence_and_a_view_action_only_the_view() {
    let actions = [
        SetEditCursor { at: 1.0 },
        SetTimeSelection {
            range: Some(range(1.0, 2.0)),
        },
        MarkLoopRange {
            range: Some(range(1.0, 3.0)),
        },
        SelectTracks {
            tracks: vec![t(1)],
            how: Pick::Only,
        },
        SelectItems {
            items: vec![ItemId(1)],
            how: Pick::Only,
        },
        SetRazor {
            areas: vec![RazorArea {
                track: t(1),
                range: range(1.0, 2.0),
            }],
            how: Pick::Only,
        },
        ClearRazor,
        SelectMarks {
            marks: vec![MarkId(1)],
            how: Pick::Only,
        },
        ClearSelection,
        SetZoom { zoom: 50.0 },
        ZoomAround { factor: 2.0, at: 1.0 },
        ScrollTo { at: 3.0 },
        ScrollTracks { top: 10.0 },
        FoldTrack { track: t(1), folded: true },
        SetTrackHeight {
            track: t(1),
            height: Some(80),
        },
        ShowLanes { track: t(1), shown: true },
        SplitKinds { track: t(1), split: true },
        SetSnap { on: false },
        SetFollow { on: true },
        SetConcertPitch { on: false },
    ];
    // Something to change: a selection and a razor area to clear.
    let start = Timeline::default()
        .apply(&SelectItems {
            items: vec![ItemId(2)],
            how: Pick::Only,
        })
        .and_then(|timeline| {
            timeline.apply(&SetRazor {
                areas: vec![RazorArea {
                    track: t(2),
                    range: range(0.0, 1.0),
                }],
                how: Pick::Only,
            })
        })
        .unwrap();
    for action in actions {
        let after = start.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
        if action.is_presence() {
            assert_eq!(after.view, start.view, "{action:?} leaves the view");
            assert_ne!(after.presence, start.presence, "{action:?} changes the presence");
        } else {
            assert_eq!(after.presence, start.presence, "{action:?} leaves the presence");
            assert_ne!(after.view, start.view, "{action:?} changes the view");
        }
    }
}

/// Counts how often two are compared.
#[derive(Clone, Copy, Debug)]
struct Counted(u32);

std::thread_local! {
    static COMPARED: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

impl Ord for Counted {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        COMPARED.with(|n| n.set(n.get() + 1));
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Counted {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Counted {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Counted {}

/// Everything in a big song picked, picked again and toggled off: each is
/// looked up, not held against every other.
#[test]
fn picking_a_whole_song_doesnt_compare_each_with_every_other() {
    let all: Vec<Counted> = (0..8_192).map(Counted).collect();
    let mut picked = vec![all[9]];
    for (how, left) in [
        (Pick::Only, 8_192),
        (Pick::Add, 8_192),
        (Pick::Toggle, 0),
        (Pick::Toggle, 8_192),
        (Pick::Remove, 0),
    ] {
        COMPARED.with(|n| n.set(0));
        crate::pick(&mut picked, &all, how);
        assert_eq!(picked.len(), left, "{how:?}");
        let compared = COMPARED.with(core::cell::Cell::get);
        assert!(compared < 100 * 8_192, "{how:?}: {compared} comparisons");
    }
}

#[test]
fn envelope_selection_is_local_to_one_lane() {
    use automation::{EnvelopeId, PointId, PointSet};
    let pick = |id, point, how| SelectEnvelopePoints {
        set: PointSet {
            envelope: EnvelopeId(id),
            ids: vec![PointId(point)],
        },
        how,
    };
    let mut timeline = Timeline::default();
    for action in [pick(1, 1, Pick::Only), pick(1, 2, Pick::Add), pick(1, 1, Pick::Toggle)] {
        timeline = timeline.apply(&action).unwrap();
    }
    assert_eq!(timeline.presence.envelope_points.as_ref().unwrap().ids, [PointId(2)]);
    let other = timeline.apply(&pick(2, 3, Pick::Add)).unwrap();
    assert_eq!(other.presence.envelope_points.as_ref().unwrap().ids, [PointId(3)]);
    assert!(other.apply(&ClearSelection).unwrap().presence.envelope_points.is_none());
}

#[test]
fn the_grid_refuses_zero_rates_and_unsupported_notes() {
    for grid in [Grid::Samples { hz: 0 }, Grid::Frames { fps: 0 }] {
        assert_eq!(apply(SetGrid { grid }), Err(TimelineError::ZeroGridRate));
    }
    for grid in [Grid::Dotted { value: 3 }, Grid::Swing { value: 3 }] {
        assert_eq!(apply(SetGrid { grid }), Err(TimelineError::NoSuchNote { value: 3 }));
    }
    let targets = SnapTargets {
        hits: true,
        ..Default::default()
    };
    let change = SetSnapTargets { targets };
    assert!(!change.is_presence());
    assert_eq!(apply(change).unwrap().view.targets, targets);
}

#[test]
fn ruler_rates_and_stacking() {
    use RulerMode::*;
    let rulers = Rulers::default().primary(Time).toggle(Samples);
    let changed = apply(SetRulers { rulers }).unwrap();
    assert_eq!(changed.view.rulers, rulers);
    assert_eq!(changed.presence, Presence::default());
    assert_eq!(changed.view.grid, Grid::Smart);
    assert_eq!(rulers.rows().collect::<std::vec::Vec<_>>(), vec![Time, Bars, Samples]);
    assert_eq!(rulers.toggle(Time).main, Bars);
    assert_eq!(Rulers::default().toggle(Bars), Rulers::default());
    assert_eq!(Samples.label(1.5, 44100, FrameRate::default()), "66150");
    assert_eq!(Time.label(59.9999, 48000, FrameRate::default()), "1:00.000");
    assert_eq!(Frames.label(1800.0 * 1001.0 / 30000.0, 48000, FrameRate::Drop2997), "0:01:00;02");
    assert_eq!(Frames.label(17982.0 * 1001.0 / 30000.0, 48000, FrameRate::Drop2997), "0:10:00;00");
    assert_eq!(Frames.label(1.0, 48000, FrameRate::Film23976), "0:00:00:23");
}

#[test]
fn the_big_clock_never_counts_the_same_way_twice() {
    use RulerMode::*;
    let clock = Clock::default();
    assert_eq!((clock.main, clock.second), (Bars, Time));
    // Round each line's three, the other line's passed over.
    let mains = [
        clock.next_main(),
        clock.next_main().next_main(),
        clock.next_main().next_main().next_main(),
    ];
    assert_eq!(mains.map(|clock| clock.main), [Frames, Samples, Bars]);
    let seconds = [
        clock.next_second(),
        clock.next_second().next_second(),
        clock.next_second().next_second().next_second(),
    ];
    assert_eq!(seconds.map(|clock| clock.second), [Frames, Samples, Time]);
    assert_eq!(apply(SetClock { clock: mains[1] }).unwrap().view.clock, mains[1]);
    let twice = Clock { main: Time, second: Time };
    assert_eq!(apply(SetClock { clock: twice }), Err(TimelineError::SameModeTwice { mode: Time }));
}

#[test]
fn the_overview_is_this_windows_to_show() {
    let shown = ShowOverview { on: true };
    assert!(!shown.is_presence());
    assert!(!Timeline::default().view.overview && apply(shown).unwrap().view.overview);
}

#[test]
fn a_ruler_lane_is_hidden_and_shown_in_this_window_alone() {
    let hide = |lane, shown| TimelineAction::ShowMarkLane { lane, shown };
    let hidden = Timeline::default().apply(&hide(0, false)).unwrap().apply(&hide(0, false)).unwrap();
    assert_eq!(hidden.view.mark_lanes_hidden, [0], "once");
    assert!(!hidden.view.shows_mark_on(None), "a mark with no lane is on the first");
    assert!(hidden.view.shows_mark_on(Some(1)));
    assert!(!hide(0, false).is_presence(), "the others see theirs");
    let shown = hidden.apply(&hide(0, true)).unwrap();
    assert_eq!(shown, Timeline::default());
}
