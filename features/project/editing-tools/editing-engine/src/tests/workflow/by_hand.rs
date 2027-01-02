//! What a hand did to the edit lanes, and where it put a stroke, through the
//! edits after it: a slice muted, turned down, faded or filled, a stretch
//! taken out, a place set outside what a quantize was asked for, a stroke
//! placed and then detected again.

use comping::CompingAction;
use item::ItemAction;

use super::*;

/// The kit quantized to its sixteenths: a stroke every half second from 1 s.
fn on_the_grid() -> (Song, EditingEngine) {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, quantize(16));
    (edited, engine)
}

/// The stroke on the line at `line`, s.
fn stroke(song: &Song, line: f64) -> editing::EventId {
    let g = group(song);
    // One in a stretch taken out plays nowhere.
    let near = |e: &&editing::Event| song.plays(&g, e).is_some_and(|at| (at - line).abs() < 0.03);
    g.events.iter().find(near).expect("a stroke there").id.clone()
}

/// `id` put `ms` later by hand.
fn moved(engine: &EditingEngine, song: &Song, id: &editing::EventId, ms: f64) -> Song {
    let place = EditRequest::Place {
        group: GROUP,
        ids: vec![id.clone()],
        to: editing::Shift::By { ms },
        snap: false,
    };
    let to = plays(song, id) + ms / 1000.0;
    let (placed, ..) = run(engine, song, place);
    assert!((plays(&placed, id) - to).abs() < 1e-6, "{} is where it was put", id.0);
    placed
}

/// `from..to` taken out of `tracks` (all, when none).
fn taken_out(engine: &EditingEngine, song: &Song, (from, to): (f64, f64), tracks: Vec<TrackId>) -> Song {
    let remove = EditRequest::RemoveSpan {
        group: GROUP,
        span: editing::Span { from, to },
        tracks,
    };
    run(engine, song, remove).0
}

/// The slice of `track` playing at `at`.
fn slice_at(song: &Song, track: &GroupTrack, at: f64) -> Item {
    let items = song.edit_items(track);
    items.into_iter().find(|i| i.position <= at && at < i.end()).expect("a slice there")
}

fn change(song: &mut Song, action: ItemAction) {
    song.items = song.items.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
}

/// How many of `track`'s slices sound somewhere from `from` to `to`.
fn sounding(song: &Song, track: &GroupTrack, (from, to): (f64, f64)) -> usize {
    song.edit_items(track).iter().filter(|i| i.position < to && from < i.end()).count()
}

#[test]
fn slices_changed_by_hand_outlive_a_stroke_placed_elsewhere() {
    let (mut song, engine) = on_the_grid();
    // 60 ms of ring out of every track, and the gap filled.
    song = taken_out(&engine, &song, (3.2, 3.26), Vec::new());
    let fill = EditRequest::FillGaps {
        group: GROUP,
        place: Where::everywhere(),
    };
    (song, ..) = run(&engine, &song, fill);
    let g = group(&song);
    for track in &g.tracks {
        let muted = slice_at(&song, track, 1.5).id;
        change(&mut song, ItemAction::SetItemMute { id: muted, muted: true });
        let mut turned_down = slice_at(&song, track, 2.0);
        turned_down.data.insert("gain".into(), KindValue::Number(0.5));
        change(
            &mut song,
            ItemAction::SetItemData {
                id: turned_down.id,
                data: turned_down.data,
            },
        );
        let faded = slice_at(&song, track, 2.5).id;
        change(
            &mut song,
            ItemAction::SetFades {
                id: faded,
                fade_in: 0.003,
                fade_out: 0.120,
            },
        );
    }
    let late = stroke(&song, 6.5);
    let placed = moved(&engine, &song, &late, 6.0);
    let before = |song: &Song, track: &GroupTrack| -> Vec<Item> {
        let items = song.edit_items(track).into_iter();
        items.filter(|i| i.position < 5.9).collect()
    };
    for track in &g.tracks {
        assert_eq!(before(&placed, track), before(&song, track), "track {}", track.track.0);
    }
}

#[test]
fn a_muted_stroke_stays_muted_when_it_or_the_one_beside_it_moves() {
    let (mut song, engine) = on_the_grid();
    let g = group(&song);
    for track in &g.tracks {
        let id = slice_at(&song, track, 3.0).id;
        change(&mut song, ItemAction::SetItemMute { id, muted: true });
    }
    let (muted, beside) = (stroke(&song, 3.0), stroke(&song, 3.5));
    for (id, ms) in [(&muted, 8.0), (&beside, 8.0), (&beside, -12.0)] {
        song = moved(&engine, &song, id, ms);
        for track in &g.tracks {
            assert!(slice_at(&song, track, plays(&song, &muted)).muted, "track {}", track.track.0);
            assert!(!slice_at(&song, track, plays(&song, &beside)).muted, "track {}", track.track.0);
        }
    }
}

#[test]
fn a_strokes_ring_muted_by_hand_is_all_that_is_muted_when_it_moves() {
    let (mut song, engine) = on_the_grid();
    let g = group(&song);
    // The ring of the stroke at 3 s cut off 200 ms in: muted on one mic,
    // turned down on the others.
    for (n, track) in g.tracks.iter().enumerate() {
        let id = slice_at(&song, track, 3.0).id;
        let new = ItemId(900_000 + n as u64);
        change(&mut song, ItemAction::SplitItem { id, at: 3.2, new_id: new });
        if n == 0 {
            change(&mut song, ItemAction::SetItemMute { id: new, muted: true });
        } else {
            let mut data = slice_at(&song, track, 3.3).data;
            data.insert("gain".into(), KindValue::Number(0.5));
            change(&mut song, ItemAction::SetItemData { id: new, data });
        }
    }
    let gain = |item: &Item| item.data.get("gain").cloned();
    let (cut, beside) = (stroke(&song, 3.0), stroke(&song, 3.5));
    for (id, ms) in [(&cut, 8.0), (&beside, 8.0), (&cut, -14.0), (&beside, -12.0)] {
        song = moved(&engine, &song, id, ms);
        let at = plays(&song, &cut);
        for (n, track) in g.tracks.iter().enumerate() {
            let (stroke, ring, next) = (
                slice_at(&song, track, at),
                slice_at(&song, track, at + 0.3),
                slice_at(&song, track, plays(&song, &beside)),
            );
            assert!(!stroke.muted && !next.muted, "track {}: {:?}", track.track.0, cuts(&song, track));
            assert!(
                (ring.position - at - 0.2).abs() < 0.02,
                "track {}: {:?}",
                track.track.0,
                cuts(&song, track)
            );
            assert_eq!(ring.muted, n == 0);
            if n > 0 {
                assert_eq!(gain(&ring), Some(KindValue::Number(0.5)));
                assert_ne!(gain(&stroke), gain(&ring));
                assert_ne!(gain(&next), gain(&ring));
            }
        }
    }
    // A quantize of it all keeps it too.
    let (again, ..) = run(&engine, &song, quantize(16));
    let at = plays(&again, &cut);
    assert!(!slice_at(&again, &g.tracks[0], at).muted);
    assert!(slice_at(&again, &g.tracks[0], at + 0.3).muted);
}

#[test]
fn a_stroke_put_back_leaves_the_recording_whole_again() {
    let (song, _, _, engine) = prepared();
    // The first, which the opening goes with, and one between others.
    for line in [1.0, 3.0] {
        let id = stroke(&song, line);
        let there = moved(&engine, &song, &id, 6.0);
        let back = moved(&engine, &there, &id, -6.0);
        for track in &group(&song).tracks {
            assert!(cuts(&there, track).len() > 1, "cut to move it");
            let (was, is) = (cuts(&song, track), cuts(&back, track));
            assert_eq!(is.len(), was.len(), "track {}: {is:?}", track.track.0);
            for (a, b) in was.iter().flatten().zip(is.iter().flatten()) {
                assert!((a - b).abs() < 1e-6, "track {}: {is:?} for {was:?}", track.track.0);
            }
        }
    }
}

#[test]
fn a_muted_stroke_and_the_one_beside_it_put_back_together_are_two_still() {
    let (song, _, _, engine) = prepared();
    let g = group(&song);
    let (muted, beside) = (stroke(&song, 3.0), stroke(&song, 3.5));
    let apart = moved(&engine, &song, &muted, 6.0);
    let mut apart = moved(&engine, &apart, &beside, -6.0);
    for track in &g.tracks {
        let id = slice_at(&apart, track, plays(&apart, &muted)).id;
        change(&mut apart, ItemAction::SetItemMute { id, muted: true });
    }
    // Both where they were recorded, at once.
    let targets = [&muted, &beside].map(|id| (id.0.clone(), group(&song).event(id).unwrap().at));
    let back = EditRequest::Apply {
        group: GROUP,
        decisions: editing::request::Decisions {
            targets: targets.map(|(id, at)| (editing::EventId(id), at)).into(),
            ..Default::default()
        },
        list: None,
    };
    let (back, ..) = run(&engine, &apart, back);
    for track in &g.tracks {
        let is_muted = |id| slice_at(&back, track, plays(&back, id)).muted;
        assert!(
            is_muted(&muted) && !is_muted(&beside),
            "track {}: {:?}",
            track.track.0,
            cuts(&back, track)
        );
    }
}

#[test]
fn a_stroke_with_a_ride_of_its_own_put_back_is_a_slice_still() {
    let (song, _, _, engine) = prepared();
    let id = stroke(&song, 3.0);
    let mut there = moved(&engine, &song, &id, 6.0);
    let g = group(&song);
    let at = plays(&there, &id);
    there.ridden = g.tracks.iter().map(|track| slice_at(&there, track, at).id).collect();
    let back = moved(&engine, &there, &id, -6.0);
    for track in &g.tracks {
        let slices = cuts(&back, track);
        assert!(slices.len() > cuts(&song, track).len(), "track {}: {slices:?}", track.track.0);
        let slice = slice_at(&back, track, plays(&back, &id));
        assert!(slice.position > 2.9, "track {}: {slices:?}", track.track.0);
    }
}

/// The strokes at 3.5, 4, 4.5 and 5 s, taken out of every track.
const OUT: (f64, f64) = (3.2, 5.3);
/// Well inside it, whichever of the strokes beside it moves.
const SILENT: (f64, f64) = (3.25, 5.25);

#[test]
fn a_stretch_taken_out_stays_out_whichever_stroke_is_placed_next() {
    let (song, engine) = on_the_grid();
    let song = taken_out(&engine, &song, OUT, Vec::new());
    let g = group(&song);
    // Far from it, then the strokes either side of it, both ways.
    for (line, ms) in [(7.0, 4.0), (3.0, -20.0), (3.0, 20.0), (5.5, 20.0), (5.5, -20.0)] {
        let placed = moved(&engine, &song, &stroke(&song, line), ms);
        for track in &g.tracks {
            assert_eq!(
                sounding(&placed, track, SILENT),
                0,
                "track {}, the stroke at {line} moved {ms} ms: {:?}",
                track.track.0,
                cuts(&placed, track)
            );
        }
    }
    // And with every stroke left moved at once.
    let (song, _, _, engine) = prepared();
    let song = taken_out(&engine, &song, OUT, Vec::new());
    let (edited, outcome, _) = run(&engine, &song, quantize(16));
    assert_eq!(outcome.report.moved, 10, "{:?}", outcome.report);
    for track in &g.tracks {
        assert_eq!(sounding(&edited, track, SILENT), 0, "track {}", track.track.0);
    }
}

#[test]
fn a_stretch_taken_out_of_one_mic_stays_out_of_that_one_alone() {
    let (song, engine) = on_the_grid();
    let song = taken_out(&engine, &song, OUT, vec![TrackId(1)]);
    let g = group(&song);
    // Its kicks still sound on the others, and are placed there.
    for line in [4.0, 7.0, 3.0] {
        let id = stroke(&song, line);
        let placed = moved(&engine, &song, &id, 5.0);
        assert_eq!(sounding(&placed, &g.tracks[0], SILENT), 0, "{:?}", cuts(&placed, &g.tracks[0]));
        assert_eq!(cuts(&placed, &g.tracks[1]), cuts(&placed, &g.tracks[2]), "the others cut alike");
        let whole = placed.edit_items(&g.tracks[1]);
        let holes = slicing_dsp::seams::gaps(&[whole.as_slice()], SILENT);
        assert!(holes.is_empty(), "nothing taken out of them: {holes:?}");
    }
}

#[test]
fn a_quantize_of_a_stretch_leaves_a_place_set_outside_it() {
    let (song, _, _, engine) = prepared();
    // A double of the kick at 5 s the detector took for false: the planner
    // lets go of its marker. A hand put it later.
    let kick = group(&song)
        .events
        .iter()
        .find(|e| e.class.0 == "Kick" && (e.at - 5.0).abs() < 0.03)
        .cloned()
        .expect("a kick at 5 s");
    let mut double = kick.clone();
    double.id = editing::EventId("Kick@double".into());
    double.at += 0.060;
    double.flags.insert(editing::Flag::FalseDouble);
    let mut song = song;
    let id = double.id.clone();
    song.editing = song.editing.apply(&EditingAction::AddEvent { id: GROUP, event: double }).unwrap();
    let placed = moved(&engine, &song, &id, 10.0);
    let there = plays(&placed, &id);
    let asked = EditRequest::QuantizeEvents {
        group: GROUP,
        place: Where::span(0.9, 2.2),
        settings: Patch {
            grid: Some(16),
            target: Some(Target::Planned),
            strength: Some(1.0),
            tolerance_ms: Some(0.5),
            ..Patch::default()
        },
        lock: None,
        plan: Vec::new(),
    };
    let (edited, outcome, _) = run(&engine, &placed, asked);
    assert!(outcome.report.moved > 0, "the stretch is quantized: {:?}", outcome.report);
    let plays_now = plays(&edited, &id);
    assert!((plays_now - there).abs() < 1e-6, "put at {there}, plays at {plays_now}");
}

#[test]
fn a_placed_stroke_detected_again_is_kept_where_the_hand_put_it() {
    let (song, engine) = on_the_grid();
    let id = stroke(&song, 3.0);
    let placed = moved(&engine, &song, &id, 25.0);
    let to = plays(&placed, &id);
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (found, ..) = run(&engine, &placed, detect);
    assert_eq!(group(&found).events.len(), group(&placed).events.len(), "none found twice");
    assert!(group(&found).event(&id).and_then(|e| e.placed).is_some(), "its place is kept");
    let again = EditRequest::Requantize {
        group: GROUP,
        plan: Some(vec![editing::PlanStep {
            place: Where::everywhere(),
            settings: Patch {
                grid: Some(16),
                target: Some(Target::Grid),
                ..Patch::default()
            },
            lock: None,
        }]),
        keep_manual: true,
    };
    let (again, ..) = run(&engine, &found, again);
    let plays_now = plays(&again, &id);
    assert!((plays_now - to).abs() < 1e-6, "put at {to}, plays at {plays_now}");
}

/// How strong a hit plays is the hand's: kept when every hit is found again,
/// gone when it's asked for the measured one.
#[test]
fn a_strength_set_by_hand_is_kept_when_hits_are_detected_again() {
    let (song, engine) = on_the_grid();
    let id = stroke(&song, 3.0);
    let strength = |song: &Song| {
        let group = group(song);
        let strikes = editing::strength::strikes(&song.playing(&group), &group);
        strikes
            .iter()
            .find(|strike| (strike.at - 3.0).abs() < 0.02)
            .expect("it plays")
            .strength()
    };
    let set = |change| EditRequest::SetStrength {
        group: GROUP,
        ids: vec![id.clone()],
        place: Where::everywhere(),
        classes: Vec::new(),
        change,
    };
    let was = strength(&song);
    let (soft, ..) = run(&engine, &song, set(editing::StrengthChange::To { velocity: 33 }));
    assert_eq!(strength(&soft), 33);
    assert_eq!(soft.items, song.items, "the recording is as it was");
    for all_takes in [false, true] {
        let detect = EditRequest::Detect {
            group: GROUP,
            span: None,
            classes: Vec::new(),
            all_takes,
            settings: editing::DetectPatch::default(),
        };
        let (found, ..) = run(&engine, &soft, detect);
        assert_eq!(strength(&found), 33, "found again, all takes: {all_takes}");
    }
    let (back, ..) = run(&engine, &soft, set(editing::StrengthChange::Measured));
    assert_eq!(strength(&back), was);
}

/// Where `id` was recorded.
fn recorded(song: &Song, id: &editing::EventId) -> f64 {
    group(song).event(id).unwrap().at
}

fn edited(song: &Song, action: EditingAction) -> Song {
    Song {
        editing: song.editing.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}")),
        ..song.clone()
    }
}

fn zone(id: u64, kind: editing::ZoneKind, (start, end): (f64, f64)) -> EditingAction {
    EditingAction::AddZone {
        id: GROUP,
        zone: editing::Zone {
            id: editing::ZoneId(id),
            kind,
            start,
            end,
            grid: None,
            origin: editing::ZoneOrigin::Manual,
            note: String::new(),
        },
    }
}

/// Started again on sixteenths, hand placements kept.
fn again() -> EditRequest {
    EditRequest::Requantize {
        group: GROUP,
        plan: Some(vec![editing::PlanStep {
            place: Where::everywhere(),
            settings: Patch {
                grid: Some(16),
                target: Some(Target::Grid),
                strength: Some(1.0),
                tolerance_ms: Some(0.5),
                ..Patch::default()
            },
            lock: None,
        }]),
        keep_manual: true,
    }
}

#[test]
fn a_marker_moved_into_what_the_cut_left_out_keeps_its_stroke() {
    let (song, engine) = on_the_grid();
    // Played 11 ms early beside one 3 ms late: 14 ms of the recording before
    // its slice play nowhere.
    let id = stroke(&song, 3.0);
    let (at, line) = (recorded(&song, &id), plays(&song, &id));
    let nowhere = (0..40)
        .map(|ms| -f64::from(ms) / 1000.0)
        .find(|by| song.plays_all(&group(&song), at + by, &ClassLabel::new("Kick")).is_empty())
        .expect("some of it plays nowhere");
    let moved = edited(
        &song,
        EditingAction::MoveEvent {
            id: GROUP,
            event: id.clone(),
            to: editing::Shift::By { ms: nowhere * 1000.0 },
        },
    );
    assert!(
        (plays(&moved, &id) - (line + nowhere)).abs() < 1e-6,
        "as far before its line as it was moved"
    );
    let (once_more, ..) = run(&engine, &moved, quantize(16));
    let g = group(&once_more);
    let attack = once_more.plays_all(&g, at, &ClassLabel::new("Kick"));
    assert!(
        matches!(attack[..], [one] if (one - (line - nowhere)).abs() < 0.002),
        "its marker on the line, its attack after: {attack:?}"
    );
    for track in &g.tracks {
        assert_eq!(
            sounding(&once_more, track, (line - 0.4, line + 0.4)),
            2,
            "track {}: cut as the others are",
            track.track.0
        );
    }
}

#[test]
fn starting_again_keeps_a_place_set_by_hand_whatever_is_over_it() {
    let (song, engine) = on_the_grid();
    let id = stroke(&song, 3.0);
    let placed = moved(&engine, &song, &id, 25.0);
    let to = plays(&placed, &id);
    for kind in [editing::ZoneKind::Protect, editing::ZoneKind::Fill] {
        let held = edited(&placed, zone(1, kind, (2.9, 3.2)));
        assert!((plays(&run(&engine, &held, again()).0, &id) - to).abs() < 1e-6, "{kind:?}");
    }
    // A louder stroke of another class with it: the one placed leads.
    let mut louder = group(&placed).event(&id).unwrap().clone();
    louder.id = editing::EventId("Snare@with".into());
    louder.class = ClassLabel::new("Snare");
    louder.placed = None;
    louder.peak_db += 6.0;
    let with = edited(&placed, EditingAction::AddEvent { id: GROUP, event: louder });
    assert!((plays(&run(&engine, &with, again()).0, &id) - to).abs() < 1e-6);
}

#[test]
fn a_quantize_leaves_what_is_locked_and_what_a_hand_placed() {
    let (song, engine) = on_the_grid();
    let (locked, placed) = (stroke(&song, 3.0), stroke(&song, 5.0));
    let mut by_hand = moved(&engine, &song, &locked, 12.0);
    by_hand = moved(&engine, &by_hand, &placed, 12.0);
    by_hand = edited(
        &by_hand,
        EditingAction::MarkEvents {
            id: GROUP,
            ids: vec![locked.clone()],
            mark: editing::EventMark {
                approve: Some(true),
                ..editing::EventMark::default()
            },
        },
    );
    let there = [&locked, &placed].map(|id| plays(&by_hand, id));
    let (whole, outcome, _) = run(&engine, &by_hand, quantize(16));
    assert_eq!([&locked, &placed].map(|id| plays(&whole, id)), there);
    assert!(
        outcome.report.notes.iter().any(|note| note.starts_with("2 hits locked")),
        "{:?}",
        outcome.report.notes
    );
    // Picked out, the one placed goes to its line; the locked one never.
    let EditRequest::QuantizeEvents { group, settings, .. } = quantize(16) else {
        unreachable!()
    };
    let picked = EditRequest::QuantizeEvents {
        group,
        place: Where::span(2.0, 6.0),
        settings,
        lock: None,
        plan: Vec::new(),
    };
    let (picked, ..) = run(&engine, &by_hand, picked);
    assert!((plays(&picked, &locked) - there[0]).abs() < 1e-6);
    assert!((plays(&picked, &placed) - 5.0).abs() < 0.002);
    let g = super::group(&picked);
    assert_eq!(g.event(&placed).unwrap().placed, None, "the line's now, not the hand's");
}

#[test]
fn a_locked_stroke_does_not_give_way_to_a_louder_one_beside_it() {
    let (song, engine) = on_the_grid();
    let id = stroke(&song, 3.0);
    let moved = moved(&engine, &song, &id, 8.0);
    let there = plays(&moved, &id);
    // Played with a louder one of another class, 6 ms before.
    let mut louder = group(&moved).event(&id).unwrap().clone();
    louder.id = editing::EventId("Snare@with".into());
    louder.class = ClassLabel::new("Snare");
    louder.placed = None;
    louder.at -= 0.020;
    louder.peak_db += 6.0;
    let mut with = edited(&moved, EditingAction::AddEvent { id: GROUP, event: louder });
    with = edited(
        &with,
        EditingAction::MarkEvents {
            id: GROUP,
            ids: vec![id.clone()],
            mark: editing::EventMark {
                approve: Some(true),
                ..editing::EventMark::default()
            },
        },
    );
    let (after, ..) = run(&engine, &with, quantize(16));
    assert!(
        (plays(&after, &id) - there).abs() < 1e-6,
        "locked at {there}, plays at {}",
        plays(&after, &id)
    );
}

#[test]
fn a_deleted_stroke_whose_marker_was_moved_later_stays_deleted() {
    let (song, engine) = on_the_grid();
    let id = stroke(&song, 3.0);
    let moved = edited(
        &song,
        EditingAction::MoveEvent {
            id: GROUP,
            event: id.clone(),
            to: editing::Shift::By { ms: 12.0 },
        },
    );
    let delete = EditRequest::Delete {
        group: GROUP,
        ids: vec![id.clone()],
    };
    let (deleted, ..) = run(&engine, &moved, delete);
    let g = group(&deleted);
    assert_eq!(deleted.plays(&g, g.event(&id).unwrap()), None);
}

#[test]
fn a_protect_zone_holds_inside_a_longer_one() {
    let (song, _, _, engine) = prepared();
    let mut song = edited(&song, zone(1, editing::ZoneKind::Fill, (2.0, 5.0)));
    song = edited(&song, zone(2, editing::ZoneKind::Protect, (2.8, 3.2)));
    let inside = stroke(&song, 3.0);
    let (after, ..) = run(&engine, &song, quantize(16));
    assert!((plays(&after, &inside) - recorded(&song, &inside)).abs() < 1e-6, "left as played");
}

#[test]
fn a_stroke_that_cant_be_placed_says_so_and_is_not_marked_placed() {
    let (song, engine) = on_the_grid();
    let (leader, rider) = (stroke(&song, 3.0), stroke(&song, 3.5));
    let mut song = song;
    let mut louder = group(&song);
    louder.events.iter_mut().filter(|e| e.id == leader).for_each(|e| e.peak_db += 12.0);
    song = edited(&song, EditingAction::RemoveEditGroup { id: GROUP });
    song = edited(&song, EditingAction::AddEditGroup { group: louder });
    let riding = edited(
        &song,
        EditingAction::MarkEvents {
            id: GROUP,
            ids: vec![rider.clone()],
            mark: editing::EventMark {
                ride: Some(editing::Ride {
                    leader,
                    kind: editing::RideKind::Pair,
                }),
                ..editing::EventMark::default()
            },
        },
    );
    let place = |ids: Vec<editing::EventId>| EditRequest::Place {
        group: GROUP,
        ids,
        to: editing::Shift::By { ms: 10.0 },
        snap: false,
    };
    let refused = engine.edit(riding.clone(), place(vec![rider.clone()]));
    assert!(matches!(refused, Err(editing::RequestError::Refused { .. })), "{refused:?}");
    // By its address the same: 3.5 s is bar 2's last beat.
    let fix = EditRequest::Fix {
        group: GROUP,
        fixes: vec![editing::request::Fix::Move {
            at: "2.4".into(),
            to: editing::request::FixTo::Ms(5.0),
            class: None,
        }],
    };
    let refused = engine.edit(riding.clone(), fix);
    assert!(matches!(refused, Err(editing::RequestError::Refused { .. })), "{refused:?}");
    let gone = stroke(&riding, 5.0);
    let delete = EditRequest::Delete {
        group: GROUP,
        ids: vec![gone.clone()],
    };
    let (deleted, ..) = run(&engine, &riding, delete);
    let refused = engine.edit(deleted.clone(), place(vec![gone.clone()]));
    assert!(matches!(refused, Err(editing::RequestError::Refused { .. })), "{refused:?}");
    // With one that can be: that one goes, the others said.
    let free = stroke(&deleted, 6.0);
    let (after, outcome, _) = run(&engine, &deleted, place(vec![rider.clone(), gone.clone(), free.clone()]));
    let placed: Vec<_> = group(&after)
        .events
        .iter()
        .filter(|e| e.placed.is_some())
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(placed, [free]);
    assert_eq!(
        outcome
            .report
            .notes
            .iter()
            .filter(|note| note.contains("left") || note.contains("goes"))
            .count(),
        2
    );
}

#[test]
fn what_was_pasted_past_the_recording_outlives_the_next_quantize() {
    let (mut song, engine) = on_the_grid();
    let mut next = 10_000;
    for track in &group(&song).tracks {
        for item in song.edit_items(track).into_iter().filter(|i| i.position > 2.9 && i.end() < 5.1) {
            next += 1;
            let copy = Item {
                id: ItemId(next),
                position: item.position + 7.0,
                ..item
            };
            change(&mut song, ItemAction::AddItem { item: copy });
        }
    }
    assert!(next > 10_003, "something to paste");
    let pasted = |song: &Song| -> Vec<Item> { song.items.all().iter().filter(|i| i.position > 9.0).cloned().collect() };
    let last = stroke(&song, 7.5);
    let after = moved(&engine, &song, &last, 15.0);
    assert_eq!(pasted(&after), pasted(&song));
    assert_eq!(pasted(&run(&engine, &after, again()).0), pasted(&song), "quantized whole");
}

#[test]
fn a_mic_that_rings_on_after_the_others_keeps_its_ending() {
    let Kit { mut song, media, .. } = kit();
    let engine = EditingEngine::new(media);
    for id in [1, 2] {
        let short = ItemAction::TrimItem {
            id: ItemId(id),
            start: 0.0,
            end: 8.2,
        };
        change(&mut song, short);
    }
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (song, ..) = run(&engine, &song, detect);
    let lanes = EditRequest::SetUpLanes {
        group: GROUP,
        reset: false,
    };
    let (song, ..) = run(&engine, &song, lanes);
    let (song, ..) = run(&engine, &song, quantize(16));
    let g = group(&song);
    let heard_to = |track: &GroupTrack| {
        let last = song
            .edit_items(track)
            .into_iter()
            .max_by(|a, b| a.end().total_cmp(&b.end()))
            .unwrap();
        last.content_time(last.end())
    };
    assert!(heard_to(&g.tracks[0]) < 8.25, "the kick has no more");
    assert!(heard_to(&g.tracks[2]) > 8.95, "the overhead to its end: {}", heard_to(&g.tracks[2]));
}

#[test]
fn a_mic_joining_a_kit_is_cut_as_the_one_that_holds_the_most() {
    let (song, _, _, engine) = prepared();
    // The snare was only recorded for the first three seconds, and is first.
    let Kit { song: plain, .. } = kit();
    let mut short = Song {
        editing: song.editing.clone(),
        ..plain
    };
    change(
        &mut short,
        ItemAction::TrimItem {
            id: ItemId(2),
            start: 0.0,
            end: 3.2,
        },
    );
    let with = |tracks: Vec<GroupTrack>| EditingAction::SetGroupTracks { id: GROUP, tracks };
    let [kick, snare, overhead] = group(&short)
        .tracks
        .try_into()
        .map(|t: [GroupTrack; 3]| t.map(|t| GroupTrack { lanes: None, ..t }))
        .unwrap();
    let lanes = || EditRequest::SetUpLanes {
        group: GROUP,
        reset: false,
    };
    let two = edited(&short, with(vec![snare, kick]));
    let (two, ..) = run(&engine, &two, lanes());
    let (two, ..) = run(&engine, &two, quantize(16));
    let mut tracks = group(&two).tracks;
    tracks.push(overhead);
    let (three, ..) = run(&engine, &edited(&two, with(tracks)), lanes());
    let g = group(&three);
    let places = |track: &GroupTrack| -> Vec<(f64, f64)> { three.edit_items(track).iter().map(|i| (i.position, i.offset)).collect() };
    let (kick, joined) = (places(&g.tracks[1]), places(&g.tracks[2]));
    assert_eq!(kick.len(), joined.len());
    for (a, b) in kick.iter().zip(&joined) {
        assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6, "{a:?} {b:?}");
    }
}

#[test]
fn hits_written_again_without_the_ones_deleted() {
    let (song, engine) = on_the_grid();
    let write = |classes: Vec<ClassLabel>| EditRequest::EventsToNotes {
        group: GROUP,
        track: TrackId(4),
        classes,
    };
    let notes = |song: &Song| {
        song.items
            .on(TrackId(4))
            .map(|i| midi_item::MidiItem::of(i).unwrap().notes.len())
            .sum::<usize>()
    };
    let (written, ..) = run(&engine, &song, write(Vec::new()));
    assert_eq!(notes(&written), 14);
    let delete = EditRequest::Delete {
        group: GROUP,
        ids: vec![stroke(&written, 5.0)],
    };
    let (deleted, ..) = run(&engine, &written, delete);
    let (again, ..) = run(&engine, &deleted, write(Vec::new()));
    assert_eq!(notes(&again), 13, "the one deleted has no note");
    // Every snare hit gone: its old notes go too, the kicks stay.
    let snares = group(&again)
        .events
        .iter()
        .filter(|e| e.class.0 == "Snare")
        .map(|e| e.id.clone())
        .collect();
    let bare = edited(&again, EditingAction::RemoveEditEvents { id: GROUP, ids: snares });
    let (bare, ..) = run(&engine, &bare, write(vec![ClassLabel::new("Snare")]));
    assert_eq!(notes(&bare), 6);
}

#[test]
fn a_mic_whose_recording_is_missing_is_named_and_the_rest_is_heard() {
    let (song, _, _, _) = prepared();
    let (close_kick, overhead) = (silence(9.0, 1), silence(9.0, 3));
    let engine = EditingEngine::new(Memory::with([("kick.wav", close_kick), ("overheads.wav", overhead)]));
    let detect = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (after, outcome, _) = run(&engine, &song, detect);
    let of = |song: &Song, class: &str| group(song).events.iter().filter(|e| e.class.0 == class).count();
    assert!(
        outcome.report.notes.iter().any(|note| note.starts_with("Snare Top wasn't heard")),
        "{:?}",
        outcome.report.notes
    );
    assert_eq!(
        (of(&after, "Kick"), of(&after, "Snare")),
        (0, 7),
        "the kick heard anew, the snare's hits kept"
    );
}

/// The notes on track 4: where, and at what velocity.
fn written_notes(song: &Song) -> Vec<(f64, u8, u8)> {
    let mut out: Vec<(f64, u8, u8)> = song
        .items
        .on(TrackId(4))
        .flat_map(|item| midi_item::MidiItem::of(item).unwrap().notes.into_values())
        .map(|note| {
            let beats = time::Beats(note.start as f64 / midi_item::TICKS_PER_QUARTER as f64);
            (song.tempo.seconds_at(beats).0, note.pitch, note.velocity)
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Whether a note plays on each hit where it's heard, and no other does.
fn is_in_step(song: &Song) -> bool {
    let g = group(song);
    let playing = song.playing(&g);
    let mut hits: Vec<f64> = g.events.iter().flat_map(|event| playing.heard(event)).collect();
    hits.sort_by(f64::total_cmp);
    let notes = written_notes(song);
    notes.len() == hits.len() && notes.iter().zip(&hits).all(|(note, hit)| (note.0 - hit).abs() < 0.002)
}

#[test]
fn notes_written_from_hits_go_where_the_hits_go() {
    let (song, _, _, engine) = prepared();
    let write = EditRequest::EventsToNotes {
        group: GROUP,
        track: TrackId(4),
        classes: Vec::new(),
    };
    let (mut song, ..) = run(&engine, &song, write);
    // One turned down by hand.
    let mut item = song.items.on(TrackId(4)).next().unwrap().clone();
    let mut content = midi_item::MidiItem::of(&item).unwrap();
    content.notes.values_mut().min_by_key(|note| note.start).unwrap().velocity = 11;
    item.data = content.write_into(&item.data);
    let (id, data) = (item.id, item.data);
    change(&mut song, ItemAction::SetItemData { id, data });
    let first = written_notes(&song)[0];

    let (song, ..) = run(&engine, &song, quantize(16));
    assert!(is_in_step(&song), "quantized: {:?}", written_notes(&song));
    let now = written_notes(&song)[0];
    assert_eq!(now.2, 11, "as turned by hand");
    assert!((now.0 - first.0).abs() > 0.001, "and moved");

    let song = moved(&engine, &song, &stroke(&song, 2.0), 12.0);
    assert!(is_in_step(&song), "one placed: {:?}", written_notes(&song));
    let gone = EditRequest::Delete {
        group: GROUP,
        ids: vec![stroke(&song, 3.0)],
    };
    let (song, ..) = run(&engine, &song, gone);
    assert_eq!(written_notes(&song).len(), 13);
    assert!(is_in_step(&song), "one deleted: {:?}", written_notes(&song));

    // A note taken away by hand stays away.
    let mut item = song.items.on(TrackId(4)).next().unwrap().clone();
    let mut content = midi_item::MidiItem::of(&item).unwrap();
    content.notes.pop_first();
    item.data = content.write_into(&item.data);
    let mut fewer = song.clone();
    let (id, data) = (item.id, item.data);
    change(&mut fewer, ItemAction::SetItemData { id, data });
    let fewer = moved(&engine, &fewer, &stroke(&fewer, 1.0), 15.0);
    assert_eq!(written_notes(&fewer).len(), 12);
}

#[test]
fn levels_and_key_notes_are_where_the_hits_play() {
    let (song, engine) = on_the_grid();
    let song = moved(&engine, &song, &stroke(&song, 3.0), 20.0);
    let mut tracks = group(&song).tracks;
    let mut key = GroupTrack::new(TrackId(4), [ClassLabel::new("Kick")]);
    key.key = true;
    tracks.push(key);
    let song = edited(&song, EditingAction::SetGroupTracks { id: GROUP, tracks });
    let g = group(&song);
    let kicks: Vec<f64> = {
        let playing = song.playing(&g);
        let mut at: Vec<f64> = g
            .events
            .iter()
            .filter(|e| e.class.0 == "Kick")
            .flat_map(|e| playing.heard(e))
            .collect();
        at.sort_by(f64::total_cmp);
        at
    };
    let made = EditRequest::KeyFromEvents {
        group: GROUP,
        classes: Vec::new(),
    };
    let (_, outcome, _) = run(&engine, &song, made);
    let clicks: Vec<f64> = outcome.notes.iter().map(|note| note.at).collect();
    assert_eq!(clicks, kicks);

    // Every other kick quieter, levelled in one stretch: each step is just
    // before a kick there, and the last ends with the stretch.
    let mut uneven = g.clone();
    for (n, event) in uneven.events.iter_mut().filter(|e| e.class.0 == "Kick").enumerate() {
        event.peak_db = if n % 2 == 0 { -6.0 } else { -12.0 };
    }
    let song = Song {
        editing: Editing::from_groups([uneven]),
        ..song
    };
    let (from, to) = (kicks[1] - 0.1, kicks[4] - 0.1);
    let level = EditRequest::Level {
        group: GROUP,
        place: Where {
            spans: vec![editing::Span { from, to }],
            ..Where::everywhere()
        },
        classes: vec![ClassLabel::new("Kick")],
        consistency: Some(100.0),
        range_db: 6.0,
        whole_song: true,
    };
    let (_, outcome, _) = run(&engine, &song, level);
    let steps: Vec<_> = outcome.levels.iter().filter(|level| level.at > from).collect();
    assert!(!steps.is_empty());
    for step in &steps {
        let before = |kick: &f64| (0.0039..0.016).contains(&(kick - step.at));
        assert!(kicks[1..4].iter().any(before), "{step:?} {kicks:?}");
    }
    let last = steps.last().unwrap();
    assert!((last.at + last.length - to).abs() < 1e-9, "{last:?} ends at {to}");
}

/// Bars picked by hand start and end as a section does, a hit played ahead
/// of the line among the bar's own; what is picked between the beats is
/// taken as it is.
#[test]
fn bars_picked_by_hand_are_the_bars_as_played() {
    let (song, ..) = prepared();
    let bar = |bar| {
        let line = tempo_map::BarPosition {
            bar,
            beat: 1,
            fraction: 0.0,
        };
        song.tempo.seconds_at_bar(line).0
    };
    let reached = |from: f64, to: f64| {
        let place = Where {
            spans: vec![editing::Span { from, to }],
            ..Where::everywhere()
        };
        crate::quantize::reached_by(&song, &place).unwrap()[0]
    };
    let sixteenth = (bar(3) - bar(2)) / 16.0;
    let bars = reached(bar(2), bar(3));
    assert!((bar(2) - bars.from - sixteenth * 0.375).abs() < 1e-6, "{bars:?}");
    assert!((bar(3) - bars.to - sixteenth * 0.375).abs() < 1e-6, "{bars:?}");
    let (from, to) = (bar(2) + 0.1, bar(3) - 0.05);
    // From the first picked hit to the last: one of them on a line, or
    // both a hair off one, it is that stretch and no other.
    for (from, to) in [(from, to), (bar(2) + 0.1, bar(3)), (bar(2) + 0.001, bar(3) - 0.001)] {
        let picked = reached(from, to);
        assert_eq!((picked.from, picked.to), (from, to));
    }
}

#[test]
fn written_notes_cut_in_two_are_each_played_once_after_the_next_edit() {
    let (song, _, _, engine) = prepared();
    let write = EditRequest::EventsToNotes {
        group: GROUP,
        track: TrackId(4),
        classes: Vec::new(),
    };
    let (mut song, ..) = run(&engine, &song, write);
    let whole = song.items.on(TrackId(4)).next().unwrap().id;
    let split = ItemAction::SplitItem {
        id: whole,
        at: 4.25,
        new_id: ItemId(9_000),
    };
    change(&mut song, split);
    let first = |song: &Song| {
        let item = song.items.get(whole).unwrap().clone();
        let mut notes: Vec<i64> = midi_item::MidiItem::of(&item)
            .unwrap()
            .notes
            .values()
            .map(|note| note.start)
            .collect();
        notes.sort_unstable();
        (item.end(), notes)
    };
    let (end, notes) = first(&song);
    let (song, ..) = run(&engine, &song, quantize(16));
    let (still, moved) = first(&song);
    assert_eq!(still, end, "it isn't drawn out over the other half");
    assert_eq!(moved.len(), notes.len());
    assert_ne!(moved, notes, "its own notes go with the hits");
}

/// The notes heard on track 4: where, whichever item they are on.
fn heard_notes(song: &Song) -> Vec<f64> {
    let mut out = Vec::new();
    for item in song.items.on(TrackId(4)) {
        let placed = item.placed(timebase::Timebase::Time);
        for note in midi_item::MidiItem::of(item).unwrap().notes.into_values() {
            let beats = time::Beats(note.start as f64 / midi_item::TICKS_PER_QUARTER as f64);
            let at = placed.time_of_content_beats(&song.tempo, beats).unwrap().0;
            if item.position - 1e-4 <= at && at < item.end() {
                out.push(at);
            }
        }
    }
    out.sort_by(f64::total_cmp);
    out
}

fn is_heard_in_step(song: &Song) -> bool {
    let g = group(song);
    let playing = song.playing(&g);
    let mut hits: Vec<f64> = g.events.iter().flat_map(|event| playing.heard(event)).collect();
    hits.sort_by(f64::total_cmp);
    let notes = heard_notes(song);
    notes.len() == hits.len() && notes.iter().zip(&hits).all(|(note, hit)| (note - hit).abs() < 0.002)
}

fn with_notes() -> (Song, EditingEngine) {
    let (song, engine) = on_the_grid();
    let write = EditRequest::EventsToNotes {
        group: GROUP,
        track: TrackId(4),
        classes: Vec::new(),
    };
    let (song, ..) = run(&engine, &song, write);
    assert!(is_heard_in_step(&song), "{:?}", heard_notes(&song));
    (song, engine)
}

/// `next`, `song` edited by hand, with what its written notes come to.
fn with_notes_along(song: &Song, mut next: Song) -> Song {
    for action in crate::follow::all_follow(song, &next) {
        change(&mut next, action);
    }
    next
}

#[test]
fn a_hit_deleted_or_dragged_by_hand_takes_its_note_with_it() {
    let (song, _) = with_notes();
    let all = heard_notes(&song).len();
    // Its marker taken away in the drum editor.
    let ids = vec![stroke(&song, 3.0)];
    let gone = edited(&song, EditingAction::RemoveEditEvents { id: GROUP, ids });
    let gone = with_notes_along(&song, gone);
    assert_eq!(heard_notes(&gone).len(), all - 1);
    assert!(is_heard_in_step(&gone), "{:?}", heard_notes(&gone));
    // Its slices dragged 30 ms later on every mic.
    let mut dragged = gone.clone();
    for track in &group(&gone).tracks {
        let slice = slice_at(&gone, track, 4.0);
        let position = slice.position + 0.03;
        change(
            &mut dragged,
            ItemAction::MoveItem {
                id: slice.id,
                track: track.track,
                position,
            },
        );
    }
    let dragged = with_notes_along(&gone, dragged);
    assert!(is_heard_in_step(&dragged), "{:?}", heard_notes(&dragged));
    assert!(heard_notes(&dragged).iter().any(|at| (at - 4.03).abs() < 0.002));
}

#[test]
fn bars_copied_with_their_notes_have_each_note_once() {
    let (song, _) = with_notes();
    // 2.9 to 3.9 s, the notes too, copied to where nothing is.
    let copied = |song: &Song, with_the_notes: bool| {
        let mut next = song.clone();
        let mut id = 30_000;
        let kit = group(song).tracks.into_iter().flat_map(|track| song.edit_items(&track));
        let notes = song.items.on(TrackId(4)).filter(|_| with_the_notes).cloned();
        for mut item in kit.chain(notes).filter(|item| item.position < 3.9 && item.end() > 2.9) {
            let by = if item.track == TrackId(4) {
                (2.9, 3.9)
            } else {
                (item.position.max(2.9), item.end().min(3.9))
            };
            item.cut_to(by.0, by.1);
            item.position += 9.0;
            item.id = ItemId(id);
            id += 1;
            change(&mut next, ItemAction::AddItem { item });
        }
        with_notes_along(song, next)
    };
    for with_the_notes in [true, false] {
        let next = copied(&song, with_the_notes);
        assert!(heard_notes(&next).len() > heard_notes(&song).len());
        assert!(is_heard_in_step(&next), "{with_the_notes}: {:?}", heard_notes(&next));
    }
}

#[test]
fn a_muted_hit_keeps_its_note() {
    let (song, engine) = with_notes();
    let mut muted = song.clone();
    for track in &group(&song).tracks {
        let id = slice_at(&song, track, 3.0).id;
        change(&mut muted, ItemAction::SetItemMute { id, muted: true });
    }
    let muted = with_notes_along(&song, muted);
    assert_eq!(heard_notes(&muted), heard_notes(&song), "the sample alone is heard");
    // And it goes where the hit goes.
    let there = moved(&engine, &muted, &stroke(&muted, 3.0), 20.0);
    assert_eq!(heard_notes(&there).len(), heard_notes(&song).len());
    assert!(
        heard_notes(&there).iter().any(|at| (at - 3.02).abs() < 0.003),
        "{:?}",
        heard_notes(&there)
    );
}

#[test]
fn notes_cut_where_bars_were_put_in_go_on_following_their_hits() {
    let (mut song, engine) = with_notes();
    // Two seconds put in at 4.25 s: everything split there and moved.
    let across: Vec<Item> = song.items.all().iter().filter(|item| item.end() > 4.25).cloned().collect();
    for (item, new) in across.iter().zip(20_000..) {
        let mut id = item.id;
        if item.position < 4.25 {
            id = ItemId(new);
            change(
                &mut song,
                ItemAction::SplitItem {
                    id: item.id,
                    at: 4.25,
                    new_id: id,
                },
            );
        }
        let position = song.items.get(id).unwrap().position + 2.0;
        change(
            &mut song,
            ItemAction::MoveItem {
                id,
                track: item.track,
                position,
            },
        );
    }
    // InsertTime moves the markers on the source recording too (item_editing::kits).
    let later = |at: f64| editing::Moment::At(if at >= 4.25 { at + 2.0 } else { at });
    let shifted = group(&song).retimed(later, later);
    song.editing = song
        .editing
        .apply(&EditingAction::RemoveEditGroup { id: GROUP })
        .unwrap()
        .apply(&EditingAction::AddEditGroup { group: shifted })
        .unwrap();
    assert_eq!(song.items.on(TrackId(4)).count(), 2);
    assert!(is_heard_in_step(&song), "{:?}", heard_notes(&song));
    let mut in_gap = song.clone();
    for track in &group(&song).tracks {
        let slice = slice_at(&song, track, 3.0);
        change(
            &mut in_gap,
            ItemAction::MoveItem {
                id: slice.id,
                track: track.track,
                position: slice.position + 2.0,
            },
        );
    }
    let in_gap = with_notes_along(&song, in_gap);
    assert!(is_heard_in_step(&in_gap), "in gap: {:?}", heard_notes(&in_gap));
    // One either side of it moved, one after it deleted, then all of it.
    let song = moved(&engine, &song, &stroke(&song, 2.0), 12.0);
    let song = moved(&engine, &song, &stroke(&song, 7.0), -9.0);
    assert!(is_heard_in_step(&song), "moved: {:?}", heard_notes(&song));
    let delete = EditRequest::Delete {
        group: GROUP,
        ids: vec![stroke(&song, 7.5)],
    };
    let (song, ..) = run(&engine, &song, delete);
    assert!(is_heard_in_step(&song), "deleted: {:?}", heard_notes(&song));
    // One dragged from the first stretch of them into the second.
    let mut dragged = song.clone();
    for track in &group(&song).tracks {
        let slice = slice_at(&song, track, 3.0);
        let position = slice.position + 5.25;
        change(
            &mut dragged,
            ItemAction::MoveItem {
                id: slice.id,
                track: track.track,
                position,
            },
        );
    }
    let dragged = with_notes_along(&song, dragged);
    assert_eq!(heard_notes(&dragged).len(), heard_notes(&song).len());
    assert!(is_heard_in_step(&dragged), "dragged: {:?}", heard_notes(&dragged));
}

/// `from..to` of every mic with the `by` seconds later part of its
/// recording pasted in its place, as a good fill is over a bad one.
fn pasted_over(engine: &EditingEngine, song: &Song, (from, to): (f64, f64), by: f64) -> Song {
    let mut song = taken_out(engine, song, (from, to), Vec::new());
    let g = group(&song);
    let mut next = song.items.all().iter().map(|item| item.id.0).max().unwrap() + 1;
    for track in &g.tracks {
        let mut item = Item {
            lane: track.lanes.map(|lanes| lanes.edit),
            ..song.source_items(track)[0].clone()
        };
        item.id = ItemId(next);
        item.cut_to(from + by, to + by);
        item.position = from;
        next += 1;
        change(&mut song, ItemAction::AddItem { item });
    }
    song
}

/// Bars replaced by a hand stay what they are when the strokes round them,
/// or the whole song, are moved: not the stroke before drawn on over them,
/// nor a refusal because there is too far to draw it.
#[test]
fn bars_pasted_over_others_stay_when_the_kit_is_moved_again() {
    // The second is one stroke's beat over the one after it.
    for (from, to, by) in [(2.95, 3.95, 2.5), (3.45, 3.95, -0.5), (2.95, 5.45, 2.5)] {
        let (song, _, _, engine) = prepared();
        let song = pasted_over(&engine, &song, (from, to), by);
        let (quantized, outcome, _) = run(&engine, &song, quantize(16));
        assert!(outcome.report.moved > 4, "{:?}", outcome.report);
        assert!(
            outcome.report.notes.iter().any(|note| note.starts_with("laid there by hand")),
            "{:?}",
            outcome.report.notes
        );
        let before = moved(&engine, &quantized, &stroke(&quantized, 2.5), 8.0);
        for track in &group(&song).tracks {
            for at in [from + 0.1, (from + to) / 2.0, to - 0.1] {
                let (was, now) = (slice_at(&song, track, at), slice_at(&before, track, at));
                assert_eq!(
                    (was.id, was.content_time(at)),
                    (now.id, now.content_time(at)),
                    "track {}",
                    track.track.0
                );
            }
        }
    }
}

/// A take swiped into a quantized kit: a second recording of it, its strokes
/// between the first's lines, on a lane of its own.
fn with_a_take_swiped_in((from, to): (f64, f64)) -> (Song, EditingEngine) {
    use comping::{Area, CompId, Lane, LaneId};
    let Kit { song, media, .. } = kit();
    let mut second: Vec<(&'static str, Vec<f32>)> = Vec::new();
    for (name, hz, level) in [("kick 2.wav", 60.0, 0.8), ("snare 2.wav", 200.0, 0.05), ("over 2.wav", 60.0, 0.3)] {
        let mut samples = silence(9.0, 40);
        for (n, at) in [3.26, 3.76, 4.27, 4.73].into_iter().enumerate() {
            strike(&mut samples, at, hz, level, 0.2, 70 + n as u64);
        }
        second.push((name, samples));
    }
    let names: Vec<&str> = second.iter().map(|(name, _)| *name).collect();
    let engine = EditingEngine::new(Memory::beside(&media, &["kick.wav", "snare.wav", "overheads.wav"], second));
    let find = EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let set_up = EditRequest::SetUpLanes {
        group: GROUP,
        reset: false,
    };
    let (song, ..) = run(&engine, &song, find);
    let (song, ..) = run(&engine, &song, set_up);
    let (mut song, ..) = run(&engine, &song, quantize(16));
    // A stroke of the old take approved: it is no stroke of the new one's.
    let old = stroke(&song, 3.5);
    let lock = EditingAction::MarkEvents {
        id: GROUP,
        ids: vec![old],
        mark: editing::EventMark {
            approve: Some(true),
            ..editing::EventMark::default()
        },
    };
    song.editing = song.editing.apply(&lock).unwrap();
    for (n, (track, name)) in (0_u64..).zip(group(&song).tracks.iter().zip(names)) {
        let edit = track.lanes.unwrap().edit;
        let (lane, comp) = (LaneId(50), CompId(1));
        let mut item = audio_item(900 + n, track.track.0, name, 9.0);
        item.lane = Some(lane);
        change(&mut song, ItemAction::AddItem { item });
        let comping = song.lanes.entry(track.track).or_default();
        for action in [
            CompingAction::AddLane {
                lane: Lane::new(lane, "Take 2"),
                at: None,
            },
            CompingAction::CreateComp {
                id: comp,
                name: "Comp".into(),
            },
            CompingAction::CompWholeLane {
                comp,
                lane: edit,
                start: 0.0,
                end: 9.0,
            },
            CompingAction::AddCompArea {
                comp,
                area: Area::new(from, to, lane),
            },
        ] {
            *comping = comping.apply(&action).unwrap();
        }
    }
    (song, engine)
}

/// Quantized again, the take is on the grid with the rest: its strokes are
/// found and moved, the old take's are gone from there, and every mic plays
/// its Edit lane.
#[test]
fn a_take_swiped_into_a_quantized_kit_is_quantized_with_it() {
    let (song, engine) = with_a_take_swiped_in((3.1, 4.9));
    let (quantized, outcome, _) = run(&engine, &song, quantize(16));
    let g = group(&quantized);
    let mut kicks: Vec<f64> = g
        .events
        .iter()
        .filter(|event| event.class.0 == "Kick" && (3.1..4.9).contains(&event.at))
        .map(|event| quantized.plays(&g, event).expect("plays"))
        .collect();
    kicks.sort_by(f64::total_cmp);
    let lines = [3.25, 3.75, 4.25, 4.75];
    assert_eq!(kicks.len(), lines.len(), "{kicks:?}");
    for (kick, line) in kicks.iter().zip(lines) {
        assert!((kick - line).abs() < 0.004, "{kicks:?}");
    }
    assert!(
        g.events
            .iter()
            .all(|event| event.origin != editing::Origin::Approved || !(3.1..4.9).contains(&event.at)),
        "the old take's approved stroke went with it"
    );
    for track in &g.tracks {
        let lanes = track.lanes.unwrap();
        assert_eq!(quantized.lanes[&track.track].active(), Some(comping::Choice::Lane(lanes.edit)));
        assert_eq!(
            editing::service::source_of(&slice_at(&quantized, track, 4.0)).map(|file| file.contains('2')),
            Some(true)
        );
        assert_eq!(
            editing::service::source_of(&slice_at(&quantized, track, 6.0)).map(|file| file.contains('2')),
            Some(false)
        );
        // Its own recordings are as they were.
        let take = |song: &Song| song.on_lane(track.track, Some(comping::LaneId(50)));
        assert_eq!(take(&quantized), take(&song));
    }
    assert!(outcome.report.notes.iter().any(|note| note.starts_with("comped since it was cut")));
    // The first recording was only on the lane it was cut from: whole still.
    for track in &group(&song).tracks {
        let was = track.lanes.unwrap().source;
        assert_eq!(quantized.on_lane(track.track, Some(was)), song.on_lane(track.track, Some(was)));
        assert_ne!(
            group(&quantized)
                .tracks
                .iter()
                .find(|now| now.track == track.track)
                .unwrap()
                .lanes
                .unwrap()
                .source,
            was
        );
    }
    // Deleted, the take's first stroke stays out when the kit moves again,
    // though the slice drawn on over it starts in the take before.
    // The take has a kick and snare at the same instant. They share a
    // slice, so deleting just one would cut out the other's sound too.
    let first: Vec<_> = g
        .events
        .iter()
        .filter(|event| quantized.plays(&g, event).is_some_and(|at| (at - 3.25).abs() < 0.004))
        .map(|event| event.id.clone())
        .collect();
    assert_eq!(first.len(), 2);
    let delete = |ids| EditRequest::Apply {
        group: GROUP,
        decisions: editing::request::Decisions {
            delete: ids,
            ..Default::default()
        },
        list: None,
    };
    let partial = engine.edit(quantized.clone(), delete(vec![first[0].clone()]));
    let refused = partial.unwrap_err();
    assert!(matches!(&refused, editing::RequestError::Conflicts { conflicts } if conflicts[0].starts_with("partial-delete")));
    let said = refused.to_string();
    assert!(
        said.starts_with("the hits at 3.") && said.contains(" s: a deleted hit shares its slice"),
        "{said}"
    );
    let (gone, ..) = run(&engine, &quantized, delete(first.clone()));
    let silent = |song: &Song| {
        let group = group(song);
        first.iter().all(|id| song.plays(&group, group.event(id).unwrap()).is_none())
    };
    assert!(silent(&gone));
    let (again, outcome, _) = run(&engine, &gone, quantize(16));
    assert!(
        !outcome.report.notes.iter().any(|note| note.starts_with("laid there")),
        "{:?}",
        outcome.report.notes
    );
    let again = moved(&engine, &again, &stroke(&again, 3.75), 15.0);
    assert!(silent(&again));
}

/// The strokes of the edit either side of a swiped take were recorded a
/// little apart from where they play: they are kept whole, and those the
/// take covers are gone, whichever side of the swipe they were recorded on.
#[test]
fn the_strokes_beside_a_swiped_take_keep_their_attacks() {
    // From just before one stroke's line to just before another's.
    let (song, engine) = with_a_take_swiped_in((2.99, 4.99));
    let outside = |song: &Song| -> Vec<f64> {
        let g = group(song);
        let mut played: Vec<f64> = g.events.iter().filter_map(|event| song.plays(&g, event)).collect();
        played.retain(|at| !(2.9..4.95).contains(at));
        played.sort_by(f64::total_cmp);
        played
    };
    let (quantized, ..) = run(&engine, &song, quantize(16));
    let (was, now) = (outside(&song), outside(&quantized));
    assert_eq!(was.len(), now.len(), "{was:?} {now:?}");
    let next = stroke(&quantized, 5.0);
    let recorded = group(&quantized).event(&next).unwrap().at;
    for track in &group(&quantized).tracks {
        let source = quantized.source_items(track);
        let there = source
            .iter()
            .filter(|item| item.position <= recorded && recorded < item.end())
            .last()
            .unwrap();
        assert_eq!(
            editing::service::source_of(there).map(|file| file.contains('2')),
            Some(false),
            "its attack is in the recording"
        );
    }
}

/// An older comp chosen again has nothing of the edit: the edit stays as it
/// is, and what is quantized is said not to be heard.
#[test]
fn an_older_comp_chosen_again_leaves_the_edit_alone_and_says_so() {
    let (mut song, engine) = with_a_take_swiped_in((3.1, 4.9));
    for track in &group(&song).tracks {
        let whole = CompingAction::CompWholeLane {
            comp: comping::CompId(1),
            lane: comping::LaneId(50),
            start: 0.0,
            end: 9.0,
        };
        let comping = song.lanes.get_mut(&track.track).unwrap();
        *comping = comping.apply(&whole).unwrap();
    }
    let (after, outcome, _) = run(&engine, &song, quantize(8));
    assert_eq!(after.lanes, song.lanes);
    assert!(
        outcome
            .report
            .notes
            .iter()
            .any(|note| note.contains("plays comp Comp, not its edit")),
        "{:?}",
        outcome.report.notes
    );
}

/// Hits checked on one take, then another take comped there before the kit
/// is cut: they are no strokes of what plays now, and the next find drops
/// them. Those where the first take still plays are kept.
#[test]
fn hits_checked_on_a_take_go_when_another_is_comped_there() {
    use comping::{Area, CompId, Lane, LaneId};
    let Kit { song, media, .. } = kit();
    let silent = ["kick 2.wav", "snare 2.wav", "over 2.wav"];
    let more = silent.into_iter().map(|name| (name, silence(9.0, 40)));
    let engine = EditingEngine::new(Memory::beside(&media, &["kick.wav", "snare.wav", "overheads.wav"], more));
    let find = || EditRequest::Detect {
        group: GROUP,
        span: None,
        classes: Vec::new(),
        all_takes: false,
        settings: editing::DetectPatch::default(),
    };
    let (mut song, ..) = run(&engine, &song, find());
    let all: Vec<editing::EventId> = group(&song).events.iter().map(|event| event.id.clone()).collect();
    let check = EditingAction::MarkEvents {
        id: GROUP,
        ids: all.clone(),
        mark: editing::EventMark {
            approve: Some(true),
            ..editing::EventMark::default()
        },
    };
    song.editing = song.editing.apply(&check).unwrap();
    for (n, (track, name)) in (0_u64..).zip(group(&song).tracks.iter().zip(silent)) {
        let (first, second, comp) = (LaneId(1), LaneId(2), CompId(1));
        let id = song.items.on(track.track).next().unwrap().id;
        change(&mut song, ItemAction::SetItemLane { id, lane: Some(first) });
        let mut item = audio_item(900 + n, track.track.0, name, 9.0);
        item.lane = Some(second);
        change(&mut song, ItemAction::AddItem { item });
        let lane = |id, name| CompingAction::AddLane {
            lane: Lane::new(id, name),
            at: None,
        };
        let comping = song.lanes.entry(track.track).or_default();
        for action in [
            lane(first, "Take 1"),
            lane(second, "Take 2"),
            CompingAction::CreateComp {
                id: comp,
                name: "Comp".into(),
            },
            CompingAction::CompWholeLane {
                comp,
                lane: first,
                start: 0.0,
                end: 9.0,
            },
            CompingAction::AddCompArea {
                comp,
                area: Area::new(3.2, 4.8, second),
            },
        ] {
            *comping = comping.apply(&action).unwrap();
        }
    }
    let (found, ..) = run(&engine, &song, find());
    let there = |song: &Song, from: f64, to: f64| group(song).events.iter().filter(|event| (from..to).contains(&event.at)).count();
    assert_eq!(there(&found, 3.2, 4.8), 0, "the second take is silent");
    assert_eq!(there(&found, 0.0, 3.2), there(&song, 0.0, 3.2));
    assert_eq!(there(&found, 4.8, 9.0), there(&song, 4.8, 9.0));
}

#[test]
fn writing_follows_a_tempo_change_even_when_the_audio_stays_put() {
    let (song, _) = with_notes();
    let mut next = song.clone();
    next.tempo = tempo_map::TempoMap::constant(90.0, tempo_map::TimeSignature::COMMON);
    // A beat-pinned MIDI item also changes length with the tempo.
    next.items.update(|item| {
        (item.track == TrackId(4)).then(|| Item {
            length: item.length * 4.0 / 3.0,
            ..item.clone()
        })
    });
    let next = with_notes_along(&song, next);
    assert!(is_heard_in_step(&next), "{:?}", heard_notes(&next));
}

#[test]
fn a_trigger_without_the_swiped_take_cannot_mark_its_old_strokes_on_the_new_mic() {
    let (mut song, engine) = with_a_take_swiped_in((3.1, 4.9));
    let mut drums = group(&song);
    // Turn the third mic into a key that has only its original part.
    let key = &mut drums.tracks[2];
    key.classes = vec![ClassLabel::new("Kick")];
    key.key = true;
    let playing = CompingAction::PlayLane {
        lane: key.lanes.unwrap().edit,
    };
    song.lanes.insert(key.track, song.lanes[&key.track].apply(&playing).unwrap());
    drums.detect.trust = editing::Trust::Key;
    song.editing = Editing::from_groups([drums]);
    let (edited, ..) = run(&engine, &song, quantize(16));
    let kicks = group(&edited)
        .events
        .into_iter()
        .filter(|event| event.class.0 == "Kick" && (3.1..4.9).contains(&event.at))
        .collect::<Vec<_>>();
    assert_eq!(kicks.len(), 4);
    assert!(kicks.iter().all(|event| event.heard == editing::Heard::Signal));
}
