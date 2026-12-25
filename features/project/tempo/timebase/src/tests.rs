extern crate std;

use proptest::prelude::*;
use tempo_map::{TempoAction, TempoPoint};
use track::{Track, TrackId, Tracks};

use super::*;

const TB: [Timebase; 4] = [Timebase::Time, Timebase::Beats, Timebase::BeatsPosition, Timebase::BeatsStretch];

fn at_120() -> TempoMap {
    TempoMap::default()
}

/// An item 2 s long at 4 s (beat 8 to beat 12 at 120).
fn placed(timebase: Timebase, ruler: Ruler) -> Placed {
    Placed {
        position: 4.0,
        length: 2.0,
        offset: 0.0,
        rate: 1.0,
        fade_in: 0.0,
        fade_out: 0.0,
        timebase,
        ruler,
        beats: None,
    }
}

fn pinned(timebase: Timebase, ruler: Ruler) -> Placed {
    let item = placed(timebase, ruler);
    Placed {
        beats: item.pin(&at_120()),
        ..item
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn inheriting_goes_item_then_track_then_project() {
    assert_eq!(resolve(None, None, Timebase::Beats), Timebase::Beats);
    assert_eq!(resolve(None, Some(Timebase::Time), Timebase::Beats), Timebase::Time);
    assert_eq!(
        resolve(Some(Timebase::BeatsPosition), Some(Timebase::Time), Timebase::Beats),
        Timebase::BeatsPosition
    );
    let tracks = Tracks::from_tracks([Track::new(TrackId(1), "a"), Track::new(TrackId(2), "b")]);
    let timebases = Timebases::default()
        .apply(&tracks, &TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats })
        .unwrap()
        .apply(
            &tracks,
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(2),
                timebase: Some(Timebase::Time),
            },
        )
        .unwrap();
    assert_eq!(timebases.resolve(None, TrackId(1)), Timebase::Beats);
    assert_eq!(timebases.resolve(None, TrackId(2)), Timebase::Time);
    assert_eq!(timebases.resolve(Some(Timebase::BeatsStretch), TrackId(2)), Timebase::BeatsStretch);
}

#[test]
fn each_action_sets_its_level_and_a_track_can_go_back_to_the_project() {
    let tracks = Tracks::from_tracks([Track::new(TrackId(1), "a")]);
    let set = Timebases::default()
        .apply(
            &tracks,
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(1),
                timebase: Some(Timebase::Beats),
            },
        )
        .unwrap();
    assert_eq!(set.track(TrackId(1)), Some(Timebase::Beats));
    let back = set
        .apply(
            &tracks,
            &TimebaseAction::SetTrackTimebase {
                track: TrackId(1),
                timebase: None,
            },
        )
        .unwrap();
    assert_eq!(back.track(TrackId(1)), None);
    assert_eq!(back.without_track(TrackId(1)), Timebases::default());
    assert_eq!(set.clone().without_track(TrackId(1)).tracks().count(), 0);
}

#[test]
fn a_timebase_on_a_track_that_isnt_there_is_refused() {
    let refused = Timebases::default().apply(
        &Tracks::default(),
        &TimebaseAction::SetTrackTimebase {
            track: TrackId(9),
            timebase: Some(Timebase::Time),
        },
    );
    assert_eq!(refused, Err(TimebaseError::NoSuchTrack { track: TrackId(9) }));
    let kept = Timebases::from_parts(Timebase::Beats, [(TrackId(9), Timebase::Time)], &Tracks::default());
    assert_eq!(kept.tracks().count(), 0, "a gone track's override is dropped");
}

#[test]
fn reapers_numbers_read_and_write_back() {
    for timebase in TB {
        let (mode, stretch) = timebase.to_reaper();
        assert_eq!(Timebase::from_reaper(mode, stretch), Some(timebase));
    }
    assert_eq!(Timebase::from_reaper(-1, false), None, "-1 inherits");
    assert_eq!(Timebase::from_reaper(7, false), None);
}

#[test]
fn halving_the_tempo_does_what_each_timebase_says() {
    let slower = TempoMap::constant(60.0, TimeSignature::COMMON);
    let time = pinned(Timebase::Time, Ruler::Time).retime(&slower);
    assert_eq!((time.position, time.length, time.rate), (4.0, 2.0, 1.0));
    let position = pinned(Timebase::BeatsPosition, Ruler::Time).retime(&slower);
    assert_eq!((position.position, position.length, position.rate), (8.0, 2.0, 1.0));
    let beats = pinned(Timebase::Beats, Ruler::Time).retime(&slower);
    assert_eq!((beats.position, beats.length, beats.rate), (8.0, 4.0, 0.5));
    let midi = pinned(Timebase::Beats, Ruler::Project).retime(&slower);
    assert_eq!(
        (midi.position, midi.length, midi.rate),
        (8.0, 4.0, 1.0),
        "MIDI follows the beats without a rate"
    );
    let stretch = pinned(Timebase::BeatsStretch, Ruler::Time).retime(&slower);
    assert_eq!((stretch.position, stretch.length, stretch.rate), (8.0, 4.0, 0.5));
}

#[test]
fn fades_that_no_longer_fit_shrink_together() {
    let item = Placed {
        fade_in: 0.5,
        fade_out: 1.5,
        ..pinned(Timebase::Beats, Ruler::Time)
    };
    let faster = item.retime(&TempoMap::constant(240.0, TimeSignature::COMMON));
    assert_eq!(faster.length, 1.0);
    assert!(close(faster.fade_in, 0.25) && close(faster.fade_out, 0.75));
}

#[test]
fn a_time_item_has_no_beat_place_and_an_unpinned_one_is_pinned_where_it_is() {
    assert_eq!(placed(Timebase::Time, Ruler::Time).pin(&at_120()), None);
    let fresh = placed(Timebase::Beats, Ruler::Time).retime(&at_120());
    assert_eq!(
        fresh.beats,
        Some(BeatPlace {
            position: 8.0,
            length: 4.0
        })
    );
    assert_eq!((fresh.position, fresh.length), (4.0, 2.0));
}

#[test]
fn an_item_with_its_own_tempo_keeps_its_inner_beat_grid() {
    let own = Ruler::Own {
        bpm: 90.0,
        signature: TimeSignature::new(3, 4),
    };
    let item = pinned(Timebase::Time, own);
    // Quarter note 3 of its content is 2 s in at 90, whatever the song does.
    for song in [at_120(), TempoMap::constant(200.0, TimeSignature::COMMON)] {
        let item = item.retime(&song);
        assert!(close(item.time_of_content_beats(&song, Beats(3.0)).unwrap().0, 6.0));
        assert!(close(item.content_beats_at(&song, Seconds(6.0)).unwrap().0, 3.0));
    }
    let ruler = own.own_map().unwrap();
    assert_eq!(ruler.bar_at_beats(Beats(3.0)).bar, 2, "its own ruler counts 3/4 bars");
    assert_eq!(Ruler::Project.own_map(), None);
}

#[test]
fn content_in_project_beats_follows_the_song() {
    let item = pinned(Timebase::Time, Ruler::Project);
    assert!(close(item.time_of_content_beats(&at_120(), Beats(1.0)).unwrap().0, 4.5));
    let slower = TempoMap::constant(60.0, TimeSignature::COMMON);
    assert!(close(item.time_of_content_beats(&slower, Beats(1.0)).unwrap().0, 5.0));
    assert_eq!(
        placed(Timebase::Time, Ruler::Time).content_beats_at(&at_120(), Seconds(5.0)),
        None,
        "audio has no beats"
    );
}

/// Every part of an item plays at each moment what the whole plays there,
/// through a tempo change before it.
#[test]
fn a_part_plays_what_the_whole_does_there() {
    let slower = TempoAction::AddTempoPoint {
        point: TempoPoint::new(3.0, 60.0),
    };
    let song = at_120().apply(&slower).unwrap();
    let own = Ruler::Own {
        bpm: 90.0,
        signature: TimeSignature::COMMON,
    };
    for timebase in TB {
        for ruler in [Ruler::Project, Ruler::Time, own] {
            let mut whole = Placed {
                position: 1.0,
                length: 8.0,
                offset: 0.5,
                ..placed(timebase, ruler)
            };
            whole.beats = whole.pin(&song);
            let part = whole.part(&song, 5.0, 7.0);
            for at in [5.0, 6.0, 7.0].map(Seconds) {
                let (a, b) = match ruler {
                    Ruler::Time => (whole.content_seconds_at(&song, at), part.content_seconds_at(&song, at)),
                    Ruler::Project | Ruler::Own { .. } => (
                        whole.content_beats_at(&song, at).unwrap().0,
                        part.content_beats_at(&song, at).unwrap().0,
                    ),
                };
                assert!(close(a, b), "{timebase:?} {ruler:?} at {at:?}: {a} and {b}");
            }
        }
    }
}

#[test]
fn an_auto_stretched_item_moves_through_its_content_with_the_beats() {
    // A tempo change inside the item: 120 until 5 s, then 60.
    let item = pinned(Timebase::BeatsStretch, Ruler::Time);
    let map = at_120()
        .apply(&TempoAction::AddTempoPoint {
            point: TempoPoint::new(5.0, 60.0),
        })
        .unwrap();
    let item = item.retime(&map);
    // Beat 10 is at 5 s, halfway through its beats: halfway through its content.
    assert!(close(item.content_seconds_at(&map, Seconds(5.0)), 1.0));
    assert!(close(item.time_of_content_seconds(&map, 1.0).0, 5.0));
    // A plain beats item plays at one rate instead.
    let plain = pinned(Timebase::Beats, Ruler::Time).retime(&map);
    assert!(close(plain.content_seconds_at(&map, Seconds(5.0)), 1.0 * plain.rate));
}

#[test]
fn a_ruler_needs_a_tempo_and_a_meter() {
    assert!(Ruler::Time.is_valid() && Ruler::Project.is_valid());
    assert!(Ruler::from_igntempo(true, 120.0, 4, 4).is_valid());
    assert!(!Ruler::from_igntempo(true, 0.0, 4, 4).is_valid());
    assert!(!Ruler::from_igntempo(true, 120.0, 4, 3).is_valid());
    assert_eq!(Ruler::from_igntempo(false, 0.0, 0, 0), Ruler::Project);
}

#[test]
fn actions_and_rulers_read_as_json() {
    let action: TimebaseAction =
        serde_json::from_str(r#"{"action": "set_track_timebase", "track": 2, "timebase": "beats_position"}"#).unwrap();
    assert_eq!(
        action,
        TimebaseAction::SetTrackTimebase {
            track: TrackId(2),
            timebase: Some(Timebase::BeatsPosition)
        }
    );
    let ruler: Ruler = serde_json::from_str(r#"{"ruler": "own", "bpm": 90, "signature": {"numerator": 3, "denominator": 4}}"#).unwrap();
    assert_eq!(ruler, Ruler::from_igntempo(true, 90.0, 3, 4));
    assert_eq!(serde_json::to_value(action_schema()).unwrap()["oneOf"].as_array().unwrap().len(), 2);
}

fn tempo() -> impl Strategy<Value = f64> {
    40.0..300.0f64
}

proptest! {
    /// A tempo change before an item moves a beats item and not a time one.
    #[test]
    fn a_tempo_change_moves_a_beats_item_and_not_a_time_one(bpm in tempo(), at in 0.5..3.5f64) {
        let map = at_120().apply(&TempoAction::AddTempoPoint { point: TempoPoint::new(at, bpm) }).unwrap();
        for timebase in TB {
            let before = pinned(timebase, Ruler::Time);
            let after = before.retime(&map);
            if timebase == Timebase::Time {
                prop_assert_eq!(after, before);
            } else {
                // Still on beat 8.
                prop_assert!(close(map.beats_at(Seconds(after.position)).0, 8.0));
                if (bpm - 120.0).abs() > 1e-3 {
                    prop_assert!((after.position - before.position).abs() > 1e-6);
                }
            }
        }
    }

    /// Beats items keep their beats through any number of tempo edits, and
    /// come back exactly when the tempo does.
    #[test]
    fn retiming_there_and_back_is_where_it_started(bpm in tempo(), timebase in 1usize..4) {
        let item = pinned(TB[timebase], Ruler::Time);
        let away = item.retime(&TempoMap::constant(bpm, TimeSignature::COMMON));
        let back = away.retime(&at_120());
        prop_assert!(close(back.position, item.position) && close(back.length, item.length) && close(back.rate, item.rate));
        prop_assert_eq!(back.beats, item.beats);
    }

    /// Inside an item with its own tempo, content beats and project time
    /// map both ways, whatever the song's tempo.
    #[test]
    fn content_beats_and_project_time_are_inverses(bpm in tempo(), own in tempo(), inner in 0.0..8.0f64, project in any::<bool>()) {
        let ruler = if project { Ruler::Project } else { Ruler::Own { bpm: own, signature: TimeSignature::COMMON } };
        let song = TempoMap::constant(bpm, TimeSignature::COMMON);
        let item = Placed { offset: 0.25, rate: 1.5, ..pinned(Timebase::Beats, ruler) }.retime(&song);
        let at = item.time_of_content_beats(&song, Beats(inner)).unwrap();
        prop_assert!(close(item.content_beats_at(&song, at).unwrap().0, inner));
    }
}
