//! The markers with no hit under them, listed; and the ones that have one,
//! however soft or close to another, not.

use editing::{EditAnswer, EditQuery, Event, EventMark, NoHits, Shift};

use super::*;

fn no_hit(engine: &EditingEngine, song: &Song) -> NoHits {
    let query = EditQuery::NoHit {
        group: GROUP,
        span: None,
        limit: None,
    };
    match engine.read(song.clone(), query).unwrap() {
        EditAnswer::NoHit(found) => found,
        other => panic!("{other:?}"),
    }
}

fn with(song: &Song, action: &EditingAction) -> Song {
    Song {
        editing: song.editing.apply(action).unwrap(),
        ..song.clone()
    }
}

fn marked(song: &Song, class: &str, at: f64) -> (Song, editing::EventId) {
    let event = crate::detect::by_hand(&ClassLabel::new(class), at, "");
    let id = event.id.clone();
    (with(song, &EditingAction::AddEvent { id: GROUP, event }), id)
}

#[test]
fn what_was_detected_has_its_hits_and_a_marker_on_nothing_is_listed() {
    let (song, _, kick, engine) = prepared();
    let all = group(&song).events.len();
    let found = no_hit(&engine, &song);
    assert_eq!(found.markers, [], "every stroke detected is one");
    assert_eq!(found.heard as usize, all);

    // Halfway between two kicks, on the snare's ring in the kick mic and
    // then nothing.
    let nothing = kick[1].1 + 0.35;
    let (song, id) = marked(&song, "Kick", nothing);
    let found = no_hit(&engine, &song);
    assert_eq!(found.markers.len(), 1, "{found:?}");
    let one = &found.markers[0];
    assert_eq!((&one.event, one.track, one.nearest_ms), (&id, TrackId(1), None));
    assert!((one.at - nothing).abs() < 1e-9 && (one.plays - nothing).abs() < 0.05, "{one:?}");

    // Listened to and right: it isn't said again.
    let approve = EditingAction::MarkEvents {
        id: GROUP,
        ids: vec![id],
        mark: EventMark {
            approve: Some(true),
            ..EventMark::default()
        },
    };
    assert_eq!(no_hit(&engine, &with(&song, &approve)).markers, []);
}

#[test]
fn a_marker_beside_its_hit_says_how_far_it_is() {
    let (song, _, kick, engine) = prepared();
    for off in [-40.0, -15.0, 12.0, 35.0] {
        let id = first_kick(&song).id;
        let moved = EditingAction::MoveEvent {
            id: GROUP,
            event: id.clone(),
            to: Shift::By { ms: off },
        };
        let found = no_hit(&engine, &with(&song, &moved));
        assert_eq!(found.markers.len(), 1, "{off} ms off: {found:?}");
        let back = found.markers[0].nearest_ms.expect("its hit is near");
        assert!((back + off).abs() < 1.5, "{off} ms off, {back} ms back to {}", kick[0].1);
    }
}

/// A snare of its own: `strokes`, each when, how loud.
fn snare_of(strokes: &[(f64, f32)]) -> (Song, EditingEngine) {
    let mut close = silence(6.0, 2);
    for (n, (at, peak)) in strokes.iter().enumerate() {
        strike(&mut close, *at, 200.0, *peak, 0.20, 50 + n as u64);
    }
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")])];
    drums.events = strokes
        .iter()
        .map(|(at, _)| Event::new(crate::detect::id_of(&ClassLabel::new("Snare"), *at), ClassLabel::new("Snare"), *at))
        .collect();
    let song = Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: drums }).unwrap(),
        tracks: Tracks::from_tracks([Track::new(TrackId(2), "Snare Top")]),
        items: Items::from_items([audio_item(2, 2, "snare.wav", 6.0)]),
        ..Song::default()
    };
    (song, EditingEngine::new(Memory::with([("snare.wav", close)])))
}

#[test]
fn a_flam_a_ghost_note_and_a_soft_one_are_hits() {
    // As loud twice, 40 and 25 ms apart; ghost notes 26 dB under; one in the ring of the last.
    let (song, engine) = snare_of(&[
        (0.5, 0.7),
        (0.54, 0.7),
        (1.0, 0.6),
        (1.025, 0.6),
        (1.5, 0.7),
        (2.0, 0.035),
        (2.25, 0.035),
        (2.5, 0.7),
        (2.62, 0.4),
        (3.0, 0.7),
    ]);
    assert_eq!(no_hit(&engine, &song).markers, []);
}

#[test]
fn a_marker_in_a_long_ring_has_no_hit() {
    // A floor tom's ring, half a second of it: loud, and nothing struck.
    let mut low = silence(6.0, 2);
    for (n, at) in [0.5, 2.5, 4.5].into_iter().enumerate() {
        strike(&mut low, at, 55.0, 0.8, 1.5, 70 + n as u64);
    }
    let (mut song, _) = snare_of(&[(0.5, 0.7), (2.5, 0.7), (4.5, 0.7)]);
    let engine = EditingEngine::new(Memory::with([("snare.wav", low)]));
    assert_eq!(no_hit(&engine, &song).markers, []);
    for at in [0.71, 0.8, 0.905, 2.7, 3.003] {
        song = marked(&song, "Snare", at).0;
    }
    let found = no_hit(&engine, &song);
    assert_eq!(found.markers.len(), 5, "{found:?}");
    assert!(found.markers.iter().all(|m| m.nearest_ms.is_none()), "{found:?}");
}

#[test]
fn only_the_stretch_and_the_number_asked_for_are_listed() {
    let (mut song, _, kick, engine) = prepared();
    for n in 0..3 {
        song = marked(&song, "Kick", kick[n].1 + 0.35).0;
    }
    let ask = |span, limit| match engine.read(song.clone(), EditQuery::NoHit { group: GROUP, span, limit }).unwrap() {
        EditAnswer::NoHit(found) => (found.markers.len(), found.count),
        other => panic!("{other:?}"),
    };
    assert_eq!(ask(None, None), (3, 3));
    assert_eq!(ask(None, Some(1)), (1, 3));
    let first = editing::Span { from: 0.0, to: kick[1].1 };
    assert_eq!(ask(Some(first), None), (1, 1));
}

#[test]
fn a_marker_moved_near_its_hit_lands_on_it_and_is_as_loud() {
    let (song, _, kick, engine) = prepared();
    let first = first_kick(&song);
    // It had been put on nothing, and measured there.
    let mut lost = first.clone();
    (lost.at, lost.peak_db) = (first.at + 0.150, -70.0);
    let gone = EditingAction::RemoveEditEvents {
        id: GROUP,
        ids: vec![first.id.clone()],
    };
    let song = with(&with(&song, &gone), &EditingAction::AddEvent { id: GROUP, event: lost });
    assert_eq!(no_hit(&engine, &song).markers.len(), 1);
    let to = |ms, snap| EditRequest::MoveMarker {
        group: GROUP,
        id: first.id.clone(),
        to: Shift::By { ms },
        snap,
    };
    let (moved, outcome, _) = run(&engine, &song, to(-141.0, true));
    assert!(outcome.items.is_empty(), "nothing heard moves");
    let there = group(&moved).event(&first.id).unwrap().clone();
    assert!((there.at - kick[0].1).abs() < 0.001, "{} for {}", there.at, kick[0].1);
    assert!(
        (there.peak_db - first.peak_db).abs() < 1.5,
        "{} for {}",
        there.peak_db,
        first.peak_db
    );
    assert_eq!(there.origin, editing::Origin::Manual);
    assert_eq!(no_hit(&engine, &moved).markers, []);
    // Just where it was put, when that's asked.
    let (moved, ..) = run(&engine, &song, to(-141.0, false));
    assert!((group(&moved).event(&first.id).unwrap().at - (first.at + 0.009)).abs() < 1e-6);
    // Not onto a hit that's marked already.
    let onto = kick[1].1 - first.at - 0.150;
    let refused = engine.edit(song.clone(), to(onto * 1000.0, true));
    assert!(
        matches!(
            refused,
            Err(editing::RequestError::Editing(editing::EditingError::EventExists { .. }))
        ),
        "{refused:?}"
    );
}
