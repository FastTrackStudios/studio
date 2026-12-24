//! What a hand did to the edit lanes, and where it put a stroke, through the
//! edits after it: a slice muted, turned down, faded or filled, a stretch
//! taken out, a place set outside what a quantize was asked for, a stroke
//! placed and then detected again.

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
