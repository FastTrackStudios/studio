//! What an edit is measured against, and how it stands: the lines (swing,
//! a groove, the planner's), the timing before and after, the places
//! worth a listen, and a preview that says what applying then does.

use editing::{EditAnswer, EditQuery, Judged, Method, Origin, Previewed, SpotKind};

use super::*;

fn asked(settings: Patch) -> EditRequest {
    EditRequest::QuantizeEvents {
        group: GROUP,
        place: Where::everywhere(),
        settings: Patch {
            strength: Some(1.0),
            tolerance_ms: Some(0.5),
            ..settings
        },
        lock: None,
        plan: Vec::new(),
    }
}

fn on(target: Target) -> Patch {
    Patch {
        grid: Some(16),
        target: Some(target),
        ..Patch::default()
    }
}

fn judge(engine: &EditingEngine, song: &Song, settings: Patch) -> Judged {
    let query = EditQuery::Judge {
        group: GROUP,
        place: Where::everywhere(),
        settings,
        kinds: Vec::new(),
        limit: Some(1000),
    };
    match engine.read(song.clone(), query).unwrap() {
        EditAnswer::Judge(judged) => judged,
        other => panic!("{other:?}"),
    }
}

fn preview(engine: &EditingEngine, song: &Song, request: EditRequest) -> Previewed {
    let query = EditQuery::Preview {
        request: Box::new(request),
        items: false,
        limit: None,
        moves: Some(u32::MAX),
    };
    match engine.read(song.clone(), query).unwrap() {
        EditAnswer::Preview(previewed) => previewed,
        other => panic!("{other:?}"),
    }
}

/// Every track of the group cut by the same pieces.
fn cut_alike(song: &Song) {
    let group = group(song);
    let first = cuts(song, &group.tracks[0]);
    assert!(!first.is_empty());
    for track in &group.tracks[1..] {
        assert_eq!(cuts(song, track), first, "{:?}", track.track);
    }
}

#[test]
fn a_mic_playing_items_of_no_lane_beside_an_empty_comp_is_cut_with_the_rest() {
    use comping::{CompId, CompingAction, Lane, LaneId};
    let Kit { mut song, media, .. } = kit();
    let comping = song.lanes.entry(TrackId(3)).or_default();
    for action in [
        CompingAction::AddLane {
            lane: Lane::new(LaneId(1), "C1"),
            at: None,
        },
        CompingAction::CreateComp {
            id: CompId(1),
            name: "Comp".into(),
        },
    ] {
        *comping = comping.apply(&action).unwrap();
    }
    let engine = EditingEngine::new(media);
    let (song, ..) = run(
        &engine,
        &song,
        EditRequest::SetUpLanes {
            group: GROUP,
            reset: false,
        },
    );
    assert!(song.on_lane(TrackId(3), None).is_empty(), "nothing left to play uncut");
    let detect: EditRequest = serde_json::from_value(serde_json::json!({"action": "detect", "group": GROUP.0})).unwrap();
    let (song, ..) = run(&engine, &song, detect);
    let (edited, ..) = run(&engine, &song, asked(on(Target::Grid)));
    cut_alike(&edited);
}

#[test]
fn the_timing_is_what_was_played_and_an_edit_brings_it_in() {
    let (song, _, _, engine) = prepared();
    let before = judge(&engine, &song, on(Target::Grid));
    let average = ERRORS_MS.iter().map(|e| e.abs()).sum::<f64>() / ERRORS_MS.len() as f64;
    assert_eq!(before.timing.events, 14);
    assert!(
        (before.timing.average_ms - average).abs() < 0.5,
        "{:?} for {average}",
        before.timing
    );
    assert!((before.timing.worst_ms - 11.5).abs() < 1.0, "{:?}", before.timing);
    assert_eq!(before.classes.len(), 2);
    let (edited, ..) = run(&engine, &song, asked(on(Target::Grid)));
    let after = judge(&engine, &edited, on(Target::Grid));
    assert!(after.timing.worst_ms < 0.01, "{:?}", after.timing);
    for kind in [SpotKind::Gap, SpotKind::Lost, SpotKind::Doubled, SpotKind::Off] {
        assert_eq!(after.counts.get(&kind), None, "{kind:?}: {:?}", after.spots);
    }
}

#[test]
fn a_preview_says_what_applying_it_then_does() {
    let (song, _, _, engine) = prepared();
    let said = preview(&engine, &song, asked(on(Target::Grid)));
    assert_eq!(said.moves.len(), 14);
    let (edited, ..) = run(&engine, &song, asked(on(Target::Grid)));
    assert_eq!(said.before, judge(&engine, &song, on(Target::Grid)).timing);
    assert_eq!(said.after, judge(&engine, &edited, on(Target::Grid)).timing);
    for moved in &said.moves {
        assert!((plays(&edited, &moved.id) - moved.to.unwrap()).abs() < 1e-9, "{moved:?}");
        assert!((plays(&song, &moved.id) - moved.from.unwrap()).abs() < 1e-9, "{moved:?}");
    }

    // Asked for three, the three that go furthest.
    let three = EditQuery::Preview {
        request: Box::new(asked(on(Target::Grid))),
        items: false,
        limit: None,
        moves: Some(3),
    };
    let EditAnswer::Preview(three) = engine.read(song.clone(), three).unwrap() else {
        panic!("a preview")
    };
    let far = |m: &editing::Moved| (m.to.unwrap() - m.from.unwrap()).abs();
    let least = three.moves.iter().map(far).fold(f64::MAX, f64::min);
    assert_eq!(three.moves.len(), 3);
    assert_eq!(three.report.moved, said.report.moved, "all of them counted");
    assert!(said.moves.iter().filter(|m| !three.moves.contains(m)).all(|m| far(m) <= least));
}

#[test]
fn settling_one_hit_leaves_the_slices_it_does_not_touch() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, asked(on(Target::Grid)));
    let ids = |song: &Song| {
        song.items
            .all()
            .iter()
            .map(|item| item.id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let event = group(&edited).events[5].id.clone();
    let to = plays(&edited, &event) + 0.004;
    let (settled, ..) = run(
        &engine,
        &edited,
        EditRequest::Place {
            group: GROUP,
            ids: vec![event.clone()],
            to: editing::Shift::To { seconds: to },
            snap: false,
        },
    );
    assert!((plays(&settled, &event) - to).abs() < 1e-6, "it's where it was put");
    let (was, is) = (ids(&edited), ids(&settled));
    let mics = group(&edited).tracks.len();
    assert!(
        was.difference(&is).count() <= 3 * mics,
        "{} of {} items replaced",
        was.difference(&is).count(),
        was.len()
    );
    cut_alike(&settled);
}

#[test]
fn a_place_judged_by_a_person_is_not_listed_again() {
    let (song, _, _, engine) = prepared();
    // Asked to be tighter than any player: every stroke but the approved is off.
    let far = Patch {
        grid: Some(1),
        ..on(Target::Grid)
    };
    let listed = judge(&engine, &song, far.clone());
    let id = listed
        .spots
        .iter()
        .find_map(|s| s.event.clone())
        .expect("some stroke is off its bar line");
    let approve = EditingAction::MarkEvents {
        id: GROUP,
        ids: vec![id.clone()],
        mark: editing::EventMark {
            approve: Some(true),
            ..Default::default()
        },
    };
    let mut marked = song.clone();
    marked.editing = marked.editing.apply(&approve).unwrap();
    assert_eq!(group(&marked).event(&id).unwrap().origin, Origin::Approved);
    let left = judge(&engine, &marked, far);
    assert!(left.spots.iter().all(|s| s.event.as_ref() != Some(&id)));
}

#[test]
fn swing_moves_the_lines_between_and_leaves_the_others() {
    let song = Song::default();
    let line = |at: f64, swing: f64| crate::lines::grid_line(&song, 8, swing, at).0;
    // 120 bpm: a beat is half a second.
    assert!((line(0.24, 50.0) - 0.25).abs() < 1e-9);
    assert!((line(0.30, 200.0 / 3.0) - 1.0 / 3.0).abs() < 1e-9, "the triplet");
    assert!((line(0.52, 200.0 / 3.0) - 0.5).abs() < 1e-9);
}

#[test]
fn a_groove_is_played_with() {
    let (mut song, _, kick, engine) = prepared();
    song.tracks = song
        .tracks
        .apply(&track::TrackAction::AddTrack {
            track: Track::new(TrackId(9), "Shaker"),
        })
        .unwrap();
    song.items = song
        .items
        .apply(&item::ItemAction::AddItem {
            item: audio_item(900, 9, "shaker.wav", 9.0),
        })
        .unwrap();
    let (edited, ..) = run(
        &engine,
        &song,
        asked(Patch {
            groove: Some(TrackId(9)),
            ..on(Target::Grid)
        }),
    );
    let first = first_kick(&edited);
    let at = plays(&edited, &first.id);
    assert!(
        (at - (kick[0].0 + 0.015)).abs() < TOLERANCE,
        "played at {at}, the shaker's {}",
        kick[0].0 + 0.015
    );
}

#[test]
fn a_kit_stretched_is_on_its_lines_cut_alike_with_no_gap() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(
        &engine,
        &song,
        asked(Patch {
            method: Some(Method::Stretch),
            ..on(Target::Grid)
        }),
    );
    cut_alike(&edited);
    let after = judge(&engine, &edited, on(Target::Grid));
    assert!(after.timing.worst_ms < 0.01, "{:?}", after.timing);
    assert_eq!(after.counts.get(&SpotKind::Gap), None);
}

#[test]
fn the_planner_s_lines_are_a_target_and_stay_where_they_are_once_edited() {
    let (song, _, _, engine) = prepared();
    let (edited, ..) = run(&engine, &song, asked(on(Target::Planned)));
    cut_alike(&edited);
    let after = judge(&engine, &edited, on(Target::Planned));
    assert!(after.timing.worst_ms < 0.6, "{:?}", after.timing);
    let again = engine.edit(edited, asked(on(Target::Planned))).unwrap();
    assert_eq!(again.report.moved, 0, "{:?}", again.report);
}

/// The kit with a snare by hand 60 ms after its first kick.
fn with_a_flam(song: &Song) -> (Song, editing::EventId) {
    let mut flam = first_kick(song);
    flam.id = editing::EventId("Snare@flam".into());
    flam.class = ClassLabel::new("Snare");
    flam.at += 0.060;
    let id = flam.id.clone();
    let mut song = song.clone();
    song.editing = song.editing.apply(&EditingAction::AddEvent { id: GROUP, event: flam }).unwrap();
    (song, id)
}

fn sent(song: &Song, to: &[(&editing::EventId, f64)]) -> (Vec<String>, Result<EditOutcome, editing::RequestError>) {
    sent_without(song, to, &[])
}

/// [`sent`], these strokes' own cuts taken out as well.
fn sent_without(
    song: &Song,
    to: &[(&editing::EventId, f64)],
    out: &[&editing::EventId],
) -> (Vec<String>, Result<EditOutcome, editing::RequestError>) {
    let group = group(song);
    let mut edit = slip_dsp::solve::Edit::default();
    for (id, at) in to {
        edit.targets.insert(id.0.clone(), *at);
    }
    edit.remove.extend(out.iter().map(|id| id.0.clone()));
    let base = crate::cut::Base::Now;
    let (settled, said) = crate::cut::settled(
        song,
        &group,
        &group.settings,
        edit,
        base,
        &std::collections::BTreeSet::new(),
        &Default::default(),
    );
    let cut = crate::cut::cut(song, &group, &group.settings, &settled, base, &mut crate::cut::Ids::of(song));
    (said, cut)
}

#[test]
fn a_loose_pair_sent_to_one_line_keeps_its_distance_and_is_said() {
    let (song, flam) = with_a_flam(&prepared().0);
    let kick = first_kick(&song);
    let (said, cut) = sent(&song, &[(&kick.id, 1.030), (&flam, 1.030)]);
    assert_eq!(said.len(), 1, "{said:?}");
    let edited = apply(&song, &cut.expect("nothing left to refuse"));
    let apart = plays(&edited, &flam) - plays(&edited, &kick.id);
    assert!((apart - 0.060).abs() < 1e-6, "{apart}");
}

#[test]
fn strokes_too_near_to_cut_between_are_never_pulled_apart() {
    // On the second kick, the first let go of: the solve's own count of
    // the strokes is not the group's.
    let (song, ..) = prepared();
    let kicks: Vec<editing::Event> = group(&song).events.into_iter().filter(|e| e.class.0 == "Kick").collect();
    let [gone, kick, ..] = kicks.as_slice() else { panic!("two kicks") };
    let mut flam = kick.clone();
    flam.id = editing::EventId("Snare@flam".into());
    flam.class = ClassLabel::new("Snare");
    flam.at += 0.015;
    let mut song = song;
    song.editing = song
        .editing
        .apply(&EditingAction::AddEvent {
            id: GROUP,
            event: flam.clone(),
        })
        .unwrap();
    let flam = flam.id;
    let (said, cut) = sent_without(&song, &[(&kick.id, kick.at), (&flam, kick.at + 0.060)], &[&gone.id]);
    assert_eq!(said.len(), 1, "{said:?}");
    let edited = apply(&song, &cut.expect("nothing to refuse"));
    let apart = plays(&edited, &flam) - plays(&edited, &kick.id);
    assert!((apart - 0.015).abs() < 1e-6, "{apart}");
}

#[test]
fn a_stroke_with_no_cut_of_its_own_still_sounds_once() {
    // A false double 28 ms after the first kick, its marker removed, and a
    // snare just after it: the kick goes earlier, the snare stays, so the
    // snare's slice reaches back for what sounds between.
    let (song, ..) = prepared();
    let kick = first_kick(&song);
    let with = |song: &mut Song, id: &str, class: &str, by: f64| {
        let mut event = kick.clone();
        event.id = editing::EventId(id.into());
        event.class = ClassLabel::new(class);
        event.at += by;
        song.editing = song
            .editing
            .apply(&EditingAction::AddEvent {
                id: GROUP,
                event: event.clone(),
            })
            .unwrap();
        event
    };
    let mut song = song;
    let double = with(&mut song, "Kick@double", "Kick", 0.028);
    let snare = with(&mut song, "Snare@after", "Snare", 0.058);
    let (_, cut) = sent_without(&song, &[(&kick.id, kick.at - 0.023), (&snare.id, snare.at)], &[&double.id]);
    let edited = apply(&song, &cut.expect("nothing to refuse"));
    let sounds = edited.plays_all(&group(&edited), double.at, &double.class);
    assert_eq!(sounds.len(), 1, "{sounds:?}");
    assert!(
        (sounds[0] - plays(&edited, &kick.id) - 0.028).abs() < 1e-6,
        "with the slice before it: {sounds:?}"
    );
}

#[test]
fn a_moment_moves_though_its_loudest_stroke_rides_a_quieter_one() {
    // A tom struck with the first kick and louder: it rides the kick, so
    // it has no line of its own to give the moment.
    let (song, _, _, engine) = prepared();
    let kick = first_kick(&song);
    let mut tom = kick.clone();
    tom.id = editing::EventId("Tom 1@with".into());
    tom.class = ClassLabel::new("Tom 1");
    tom.at += 0.002;
    tom.peak_db = kick.peak_db + 6.0;
    let mut song = song;
    song.editing = song
        .editing
        .apply(&EditingAction::AddEvent {
            id: GROUP,
            event: tom.clone(),
        })
        .unwrap();
    let off = |song: &Song| judge(&engine, song, on(Target::Planned)).timing;
    let before = off(&song);
    let (edited, ..) = run(&engine, &song, asked(on(Target::Planned)));
    let after = off(&edited);
    assert_eq!(after.on_line, after.events, "{before:?} -> {after:?}");
    assert!(
        (plays(&edited, &tom.id) - plays(&edited, &kick.id) - 0.002).abs() < 1e-6,
        "the two stay as far apart as played"
    );
}

#[test]
fn a_stroke_sent_past_one_played_well_after_it_is_refused() {
    let (song, ..) = prepared();
    let kick = first_kick(&song);
    let (said, cut) = sent(&song, &[(&kick.id, kick.at + 0.75)]);
    assert!(said.is_empty(), "{said:?}");
    assert!(matches!(cut, Err(editing::RequestError::Conflicts { .. })), "{cut:?}");
}

#[test]
fn conflicting_reference_does_not_send_one_stroke_past_another() {
    let (song, ..) = prepared();
    let kick = first_kick(&song);
    let group = group(&song);
    let mut edit = slip_dsp::solve::Edit::default();
    edit.targets.insert(kick.id.0.clone(), kick.at + 0.75);
    let fallback = [(kick.id.0.clone(), kick.at)].into();
    let (result, notes) = crate::cut::settled(
        &song,
        &group,
        &group.settings,
        edit,
        crate::cut::Base::Now,
        &Default::default(),
        &fallback,
    );
    assert_eq!(result.targets[&kick.id.0], kick.at);
    assert!(notes.iter().any(|s| s.contains("planned line")));
}
