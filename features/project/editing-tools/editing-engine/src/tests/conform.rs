//! Recordings that drift, put on the song's beats.

use audio_item::warp::Warp;
use item::{Item, ItemId, Items};
use item_editing::{ArrangeError, ArrangeQuery, ArrangeRequest, On, Outcome};
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
use time::Beats;
use track::{Track, TrackId};

use super::support::{Memory, silence, strike};
use crate::EditingEngine;

const LONG: f64 = 34.0;

/// Where a drummer who runs from 96 to 104 bpm plays each beat, from `first`.
fn played(first: f64) -> Vec<f64> {
    let mut at = first;
    let mut beats = Vec::new();
    while at < LONG - 0.5 {
        beats.push(at);
        at += 60.0 / (96.0 + 8.0 * at / LONG);
    }
    beats
}

/// Two mics of it, the second's item cut in two in the middle of a beat, on
/// a song at `tempo`.
fn song(beats: &[f64], tempo: TempoMap) -> (ProjectState, EditingEngine) {
    let struck = |hz: f64, seed: u64, late: f64| {
        let mut heard = silence(LONG, seed);
        for (n, at) in beats.iter().enumerate() {
            strike(&mut heard, at + late, hz, if n % 2 == 0 { 0.7 } else { 0.5 }, 0.2, seed + n as u64);
        }
        heard
    };
    let media = Memory::with([("close.wav", struck(80.0, 3, 0.0)), ("room.wav", struck(210.0, 9, 0.004))]);
    let item = |id: u64, track: u64, name: &str, from: f64, to: f64| Item {
        offset: from,
        group: Some(1),
        ..audio_item::AudioItem::new(name).item(ItemId(id), TrackId(track), from, to - from)
    };
    let mut song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Close"), Track::new(TrackId(2), "Room")],
        [
            item(1, 1, "close.wav", 0.0, LONG),
            item(2, 2, "room.wav", 0.0, 15.3),
            item(3, 2, "room.wav", 15.3, LONG),
        ],
    );
    song.tempo = tempo;
    (song, EditingEngine::new(media))
}

fn all() -> On {
    On {
        tracks: vec![TrackId(1), TrackId(2)],
        ..On::default()
    }
}

fn request(strength: f64) -> ArrangeRequest {
    ArrangeRequest::ConformToTempo {
        on: all(),
        near: None,
        strength,
    }
}

fn done(song: &ProjectState, outcome: &Outcome) -> ProjectState {
    let actions: Vec<ProjectAction> = outcome
        .items
        .iter()
        .cloned()
        .map(Into::into)
        .chain(outcome.carried.clone())
        .collect();
    song.apply_all(&actions).unwrap()
}

/// Where the content second `content` of `item` plays, on the timeline.
fn plays_at(item: &Item, content: f64) -> f64 {
    let warp = Warp::of(item);
    let (mut a, mut b) = (0.0, item.length);
    for _ in 0..60 {
        let mid = f64::midpoint(a, b);
        if warp.at(mid) < content { a = mid } else { b = mid }
    }
    item.position + f64::midpoint(a, b)
}

#[test]
fn a_drifting_take_lands_on_every_beat_of_the_song_and_its_mics_stay_together() {
    let ramp = TempoMap::from_points(
        100.0,
        TimeSignature::COMMON,
        [
            TempoPoint {
                shape: TempoShape::Linear,
                ..TempoPoint::new(8.0, 100.0)
            },
            TempoPoint::new(24.0, 96.0),
        ],
    );
    for tempo in [TempoMap::constant(100.0, TimeSignature::COMMON), ramp] {
        let beats = played(0.61);
        let (song, engine) = song(&beats, tempo.clone());
        let outcome = engine.arrange(&song, &request(1.0)).unwrap();
        let heard = outcome.report.tempo.unwrap();
        assert!(
            heard.slowest > 95.0 && heard.slowest < 98.0 && heard.fastest > 102.0 && heard.fastest < 105.0,
            "{heard:?}"
        );
        let after = done(&song, &outcome);
        let [close, room, later] = [1, 2, 3].map(|id| after.items.get(ItemId(id)).unwrap());
        for (n, beat) in beats.iter().enumerate() {
            let line = tempo.seconds_at(Beats(1.0 + n as f64)).0;
            let at = plays_at(close, *beat);
            // As near as a beat is heard: a frame of the detector.
            assert!((at - line).abs() < 0.006, "beat {n} is at {at}, its line at {line}");
            let other = if *beat < 15.3 { room } else { later };
            assert!((plays_at(other, *beat) - at).abs() < 1e-6, "one mic left the other at beat {n}");
        }
        // Items that met still do, playing on from one to the other.
        assert!((room.end() - later.position).abs() < 1e-6);
        assert!((Warp::of(room).at(room.length) - Warp::of(later).at(0.0)).abs() < 1e-6);
        // What's before the first beat isn't stretched.
        assert!((plays_at(close, 0.5) - plays_at(close, 0.6) + 0.1).abs() < 1e-6 || close.position == 0.0);
        // Again: it's on them already.
        let again = engine.arrange(&after, &request(1.0)).unwrap();
        assert!(again.report.tightness.unwrap().before_ms < 4.0, "{:?}", again.report.tightness);
        for beat in &beats {
            let twice = done(&after, &again);
            let twice = twice.items.get(ItemId(1)).unwrap();
            assert!((plays_at(twice, *beat) - plays_at(close, *beat)).abs() < 0.006);
        }
    }
}

#[test]
fn half_the_way_is_half_and_none_is_none_and_a_preview_changes_nothing() {
    let beats = played(0.6);
    let (song, engine) = song(&beats, TempoMap::constant(100.0, TimeSignature::COMMON));
    let report = engine
        .arrange_read(&song, &ArrangeQuery::PreviewEdit { request: request(1.0) })
        .unwrap();
    // Every beat, and at most the one after them, unsure as nothing's struck there.
    let spots = report["spots"].as_array().unwrap().len();
    assert!((beats.len()..=beats.len() + 1).contains(&spots), "{spots}");
    let whole = done(&song, &engine.arrange(&song, &request(1.0)).unwrap());
    let half = done(&song, &engine.arrange(&song, &request(0.5)).unwrap());
    let none = done(&song, &engine.arrange(&song, &request(0.0)).unwrap());
    let place = |song: &ProjectState, beat: f64| plays_at(song.items.get(ItemId(1)).unwrap(), beat);
    for beat in &beats {
        assert!((place(&none, *beat) - beat).abs() < 1e-6);
        assert!((place(&half, *beat) - f64::midpoint(*beat, place(&whole, *beat))).abs() < 1e-6);
    }
}

#[test]
fn whats_not_steady_or_plays_backwards_is_refused_and_nothing_moves() {
    let (song, engine) = song(&[], TempoMap::constant(100.0, TimeSignature::COMMON));
    assert!(matches!(
        engine.arrange(&song, &request(1.0)),
        Err(ArrangeError::NothingToDo { .. })
    ));
    let (mut song, engine) = self::song(&played(0.6), TempoMap::constant(100.0, TimeSignature::COMMON));
    let mut items = song.items.all().to_vec();
    items[0].reversed = true;
    song.items = Items::from_items(items);
    assert!(engine.arrange(&song, &request(1.0)).is_err());
}
