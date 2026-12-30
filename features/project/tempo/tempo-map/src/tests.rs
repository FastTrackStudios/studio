extern crate std;
use std::{vec, vec::Vec};

use super::{TempoAction::*, *};

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

fn point(at: f64, bpm: f64, shape: TempoShape) -> TempoPoint {
    TempoPoint {
        shape,
        ..TempoPoint::new(at, bpm)
    }
}

/// 100 bpm in 4/4, a step to 140 at 10 s, and 6/8 from 20 s.
fn song() -> TempoMap {
    TempoMap::from_points(
        100.0,
        TimeSignature::COMMON,
        [
            TempoPoint::new(10.0, 140.0),
            TempoPoint {
                signature: Some(TimeSignature::new(6, 8)),
                ..TempoPoint::new(20.0, 140.0)
            },
        ],
    )
}

fn times(map: &TempoMap) -> Vec<f64> {
    map.points().iter().map(|point| point.at).collect()
}

/// Time put in takes the tempo and meter there, what follows goes on as it
/// was, and the same time taken out again gives the map back.
#[test]
fn time_put_in_and_taken_out_moves_the_changes_after_it() {
    let map = song();
    let opened = map.opened(12.0, 3.0);
    assert_eq!(times(&opened), [10.0, 23.0]);
    assert_eq!(opened.closed(&[(12.0, 15.0)]), map);
    assert_eq!(times(&map.opened(0.0, 4.0)), [14.0, 24.0]);
    // A change taken out still holds for what came after it.
    let closed = map.closed(&[(2.0, 4.0), (9.0, 11.0)]);
    assert_eq!(times(&closed), [7.0, 16.0]);
    assert_eq!(closed.tempo_at(Seconds(8.0)), 140.0);
    assert_eq!(map.closed(&[(0.0, 10.0)]).tempo_at(Seconds(0.0)), 140.0);
    assert_eq!(
        TempoMap::constant(97.0, TimeSignature::COMMON).opened(3.3, 1.7),
        TempoMap::constant(97.0, TimeSignature::COMMON)
    );
}

/// A stretch out of a ramp leaves the time before it as it was.
#[test]
fn a_ramp_cut_into_keeps_its_beats_before_the_cut() {
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [point(0.0, 120.0, TempoShape::Linear), point(20.0, 160.0, TempoShape::Hold)],
    );
    let closed = map.closed(&[(4.0, 6.0)]);
    for at in [1.0, 2.5, 3.9] {
        assert!(close(closed.beats_at(Seconds(at)).0, map.beats_at(Seconds(at)).0, 1e-6));
    }
    let gone = map.beats_at(Seconds(6.0)).0 - map.beats_at(Seconds(4.0)).0;
    let after = closed.beats_at(Seconds(10.0)).0 + gone;
    assert!(close(after, map.beats_at(Seconds(12.0)).0, 1e-3), "{after}");
}

// ── ported: daw-proto `tempo_map/engine.rs` ─────────────────────────────

#[test]
fn integrates_linear_tempo_shape() {
    let map = TempoMap::from_points(
        60.0,
        TimeSignature::COMMON,
        [point(0.0, 60.0, TempoShape::Linear), point(10.0, 120.0, TempoShape::Hold)],
    );
    assert!(close(map.beats_at(Seconds(10.0)).0, 15.0, 1e-9));
    assert!(close(map.seconds_at(Beats(15.0)).0, 10.0, 1e-6));
}

#[test]
fn integrates_hold_tempo_shape() {
    let map = TempoMap::from_points(
        60.0,
        TimeSignature::COMMON,
        [point(0.0, 60.0, TempoShape::Hold), point(10.0, 120.0, TempoShape::Hold)],
    );
    assert!(close(map.beats_at(Seconds(10.0)).0, 10.0, 1e-9));
}

// ── ported: standalone `transport_engine/tempo_map.rs` ──────────────────

#[test]
fn build_from_time_bpm_handles_origin_point() {
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint::new(0.0, 120.0), TempoPoint::new(2.0, 60.0)],
    );
    // 2 s at 120 is 4 beats; one more at 60 is another second.
    assert!(close(map.seconds_at(Beats(4.0)).0, 2.0, 1e-12));
    assert!(close(map.seconds_at(Beats(5.0)).0, 3.0, 1e-12));
}

#[test]
fn build_from_time_bpm_takes_a_step_as_the_last_point_at_its_moment() {
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [
            TempoPoint::new(0.0, 120.0),
            TempoPoint::new(0.0, 160.0),
            TempoPoint::new(3.0, 160.0),
            TempoPoint::new(3.0, 116.0),
        ],
    );
    assert_eq!(map.points().len(), 2);
    // 3 s at 160 is 8 beats; 116 more at 116 is another minute.
    assert!(close(map.seconds_at(Beats(8.0 + 116.0)).0, 63.0, 1e-9));
}

#[test]
fn static_map_roundtrip() {
    let map = TempoMap::default();
    assert_eq!(map.beats_at(Seconds(0.5)), Beats(1.0));
    assert_eq!(map.seconds_at(Beats(1.0)), Seconds(0.5));
}

// ── conversions ─────────────────────────────────────────────────────────

#[test]
fn bars_count_through_a_meter_change() {
    let map = song();
    // 10 s at 100 bpm is 16⅔ beats; 10 s at 140 is 23⅓: 40 beats, 10 bars of 4/4.
    assert!(close(map.beats_at(Seconds(20.0)).0, 40.0, 1e-9));
    let at = map.bar_at(Seconds(20.0));
    assert_eq!((at.bar, at.beat), (11, 1));
    // A 6/8 bar is 3 quarter notes of six eighth-note beats.
    let later = map.bar_at_beats(Beats(40.0 + 3.0 + 1.5));
    assert_eq!((later.bar, later.beat), (12, 4));
    assert!(close(
        map.seconds_at_bar(BarPosition {
            bar: 11,
            beat: 1,
            fraction: 0.0
        })
        .0,
        20.0,
        1e-9
    ));
}

#[test]
fn a_meter_change_part_way_through_a_bar_starts_a_new_bar() {
    let map = TempoMap::from_points(
        60.0,
        TimeSignature::COMMON,
        [TempoPoint {
            signature: Some(TimeSignature::new(3, 4)),
            ..TempoPoint::new(6.0, 60.0)
        }],
    );
    // 6 beats in: bar 2 beat 3, cut short; the 3/4 starts bar 3.
    let at = map.bar_at(Seconds(6.0));
    assert_eq!((at.bar, at.beat), (3, 1));
    assert_eq!(map.bar_at(Seconds(9.0)).bar, 4);
}

#[test]
fn tempo_at_follows_a_ramp() {
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [point(0.0, 120.0, TempoShape::Linear), point(4.0, 80.0, TempoShape::Hold)],
    );
    assert_eq!(map.tempo_at(Seconds(2.0)), 100.0);
    assert_eq!(map.tempo_at(Seconds(9.0)), 80.0);
    assert_eq!(song().tempo_at(Seconds(5.0)), 100.0, "before the first change, the song's own");
    assert_eq!(song().signature_at(Seconds(25.0)), TimeSignature::new(6, 8));
}

#[test]
fn a_bezier_ramp_lands_where_its_tempo_says() {
    for tension in [-0.6, 0.0, 0.6] {
        let map = TempoMap::from_points(
            100.0,
            TimeSignature::COMMON,
            [
                TempoPoint {
                    shape: TempoShape::Bezier,
                    tension,
                    ..TempoPoint::new(0.0, 100.0)
                },
                TempoPoint::new(8.0, 140.0),
            ],
        );
        // The beats are the tempo's integral: sum it in small steps.
        let steps = 80_000;
        let dt = 8.0 / f64::from(steps);
        let summed: f64 = (0..steps)
            .map(|n| map.tempo_at(Seconds((f64::from(n) + 0.5) * dt)) * dt / 60.0)
            .sum();
        assert!(close(map.beats_at(Seconds(8.0)).0, summed, 1e-6), "tension {tension}");
        assert!(close(map.seconds_at(map.beats_at(Seconds(3.0))).0, 3.0, 1e-9));
    }
}

/// The plan's check: a linear ramp from 120 to 90 across 8 bars, then a
/// 7/8 change; time → bars → time comes back within 1e-9 s everywhere.
#[test]
fn time_to_bars_to_time_round_trips_over_a_ramp_and_a_meter_change() {
    // 8 bars of 4/4 at a ramp averaging 105 bpm: 32 beats in 32·60/105 s.
    let ramp_end = 32.0 * 60.0 / 105.0;
    let map = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [
            point(0.0, 120.0, TempoShape::Linear),
            TempoPoint {
                signature: Some(TimeSignature::new(7, 8)),
                ..TempoPoint::new(ramp_end, 90.0)
            },
        ],
    );
    assert!(close(map.beats_at(Seconds(ramp_end)).0, 32.0, 1e-9));
    assert_eq!(map.bar_at(Seconds(ramp_end)).bar, 9);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..2_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let at = (seed % 60_000) as f64 / 1_000.0;
        let back = map.seconds_at_bar(map.bar_at(Seconds(at))).0;
        assert!(close(back, at, 1e-9), "{at} came back as {back}");
        let again = map.seconds_at(map.beats_at(Seconds(at))).0;
        assert!(close(again, at, 1e-9), "{at} via beats came back as {again}");
    }
}

// ── actions ─────────────────────────────────────────────────────────────

#[test]
fn set_tempo_changes_the_point_there_the_song_or_adds_a_step() {
    let at_point = song().apply(&SetTempoAt { at: 10.0, bpm: 90.0 }).unwrap();
    assert_eq!((at_point.points()[0].bpm, at_point.points().len()), (90.0, 2));
    let at_start = song().apply(&SetTempoAt { at: 0.0, bpm: 90.0 }).unwrap();
    assert_eq!((at_start.bpm, at_start.points().len()), (90.0, 2));
    let added = song().apply(&SetTempoAt { at: 15.0, bpm: 90.0 }).unwrap();
    assert_eq!(times(&added), [10.0, 15.0, 20.0]);
    assert_eq!(added.points()[1].shape, TempoShape::Hold);
}

#[test]
fn set_tempo_is_refused_out_of_range_or_before_the_start() {
    assert_eq!(
        song().apply(&SetTempoAt { at: 1.0, bpm: 0.5 }),
        Err(TempoError::TempoOutOfRange { bpm: 0.5 })
    );
    assert_eq!(
        song().apply(&SetTempoAt { at: 1.0, bpm: 961.0 }),
        Err(TempoError::TempoOutOfRange { bpm: 961.0 })
    );
    assert_eq!(
        song().apply(&SetTempoAt { at: -1.0, bpm: 90.0 }),
        Err(TempoError::BeforeTheStart { at: -1.0 })
    );
}

#[test]
fn add_puts_a_point_in_time_order() {
    let added = song()
        .apply(&AddTempoPoint {
            point: point(5.0, 80.0, TempoShape::Linear),
        })
        .unwrap();
    assert_eq!(times(&added), [5.0, 10.0, 20.0]);
    assert_eq!(added.points()[0].shape, TempoShape::Linear);
}

#[test]
fn add_is_refused_on_a_taken_time_or_for_a_bad_point() {
    assert_eq!(
        song().apply(&AddTempoPoint {
            point: TempoPoint::new(10.0, 80.0)
        }),
        Err(TempoError::PointExists { at: 10.0 })
    );
    let bad_meter = TempoPoint {
        signature: Some(TimeSignature::new(4, 0)),
        ..TempoPoint::new(5.0, 80.0)
    };
    assert_eq!(
        song().apply(&AddTempoPoint { point: bad_meter }),
        Err(TempoError::BadSignature {
            signature: TimeSignature::new(4, 0)
        })
    );
    let bent = TempoPoint {
        tension: 2.0,
        ..TempoPoint::new(5.0, 80.0)
    };
    assert_eq!(
        song().apply(&AddTempoPoint { point: bent }),
        Err(TempoError::TensionOutOfRange { tension: 2.0 })
    );
}

#[test]
fn remove_takes_a_point_away() {
    assert_eq!(times(&song().apply(&RemoveTempoPoint { index: 0 }).unwrap()), [20.0]);
    assert_eq!(
        song().apply(&RemoveTempoPoint { index: 2 }),
        Err(TempoError::NoSuchPoint { index: 2 })
    );
}

#[test]
fn move_puts_a_point_at_a_new_time_and_keeps_the_order() {
    let moved = song().apply(&MoveTempoPoint { index: 0, at: 25.0 }).unwrap();
    assert_eq!(times(&moved), [20.0, 25.0]);
    assert_eq!(moved.points()[1].bpm, 140.0);
    let in_place = song().apply(&MoveTempoPoint { index: 0, at: 10.0 }).unwrap();
    assert_eq!(in_place, song(), "moving a point onto its own time changes nothing");
}

#[test]
fn move_is_refused_onto_another_point_before_the_start_or_for_a_missing_one() {
    assert_eq!(
        song().apply(&MoveTempoPoint { index: 0, at: 20.0 }),
        Err(TempoError::PointExists { at: 20.0 })
    );
    assert_eq!(
        song().apply(&MoveTempoPoint { index: 0, at: -2.0 }),
        Err(TempoError::BeforeTheStart { at: -2.0 })
    );
    assert_eq!(
        song().apply(&MoveTempoPoint { index: 5, at: 2.0 }),
        Err(TempoError::NoSuchPoint { index: 5 })
    );
}

#[test]
fn set_point_tempo_meter_and_shape() {
    let faster = song().apply(&SetPointTempo { index: 1, bpm: 150.0 }).unwrap();
    assert_eq!(faster.points()[1].bpm, 150.0);
    let waltz = Some(TimeSignature::new(3, 4));
    let metered = song()
        .apply(&SetPointSignature {
            index: 0,
            signature: waltz,
        })
        .unwrap();
    assert_eq!(metered.points()[0].signature, waltz);
    let cleared = song().apply(&SetPointSignature { index: 1, signature: None }).unwrap();
    assert_eq!(cleared.signature_at(Seconds(30.0)), TimeSignature::COMMON);
    let bent = song()
        .apply(&SetPointShape {
            index: 0,
            shape: TempoShape::Bezier,
            tension: -0.5,
        })
        .unwrap();
    assert_eq!((bent.points()[0].shape, bent.points()[0].tension), (TempoShape::Bezier, -0.5));
}

#[test]
fn point_setters_are_refused_for_a_missing_point_or_a_bad_value() {
    assert_eq!(
        song().apply(&SetPointTempo { index: 9, bpm: 90.0 }),
        Err(TempoError::NoSuchPoint { index: 9 })
    );
    assert_eq!(
        song().apply(&SetPointTempo { index: 0, bpm: 0.0 }),
        Err(TempoError::TempoOutOfRange { bpm: 0.0 })
    );
    assert_eq!(
        song().apply(&SetPointSignature { index: 9, signature: None }),
        Err(TempoError::NoSuchPoint { index: 9 })
    );
    assert_eq!(
        song().apply(&SetPointSignature {
            index: 0,
            signature: Some(TimeSignature::new(0, 4))
        }),
        Err(TempoError::BadSignature {
            signature: TimeSignature::new(0, 4)
        })
    );
    assert_eq!(
        song().apply(&SetPointShape {
            index: 0,
            shape: TempoShape::Bezier,
            tension: 1.5
        }),
        Err(TempoError::TensionOutOfRange { tension: 1.5 })
    );
    assert_eq!(
        song().apply(&SetPointShape {
            index: 4,
            shape: TempoShape::Linear,
            tension: 0.0
        }),
        Err(TempoError::NoSuchPoint { index: 4 })
    );
}

#[test]
fn the_songs_own_tempo_and_meter() {
    assert_eq!(song().apply(&SetSongTempo { bpm: 72.0 }).unwrap().bpm, 72.0);
    assert_eq!(
        song().apply(&SetSongTempo { bpm: 2000.0 }),
        Err(TempoError::TempoOutOfRange { bpm: 2000.0 })
    );
    let waltz = TimeSignature::new(3, 4);
    assert_eq!(song().apply(&SetSongSignature { signature: waltz }).unwrap().signature, waltz);
    assert_eq!(
        song().apply(&SetSongSignature {
            signature: TimeSignature::new(3, 0)
        }),
        Err(TempoError::BadSignature {
            signature: TimeSignature::new(3, 0)
        })
    );
}

#[test]
fn replace_puts_a_whole_new_map_in_order() {
    let replaced = song()
        .apply(&ReplaceTempoMap {
            bpm: 90.0,
            signature: TimeSignature::new(3, 4),
            points: vec![TempoPoint::new(8.0, 100.0), TempoPoint::new(4.0, 95.0)],
        })
        .unwrap();
    assert_eq!((replaced.bpm, times(&replaced)), (90.0, vec![4.0, 8.0]));
}

#[test]
fn replace_is_refused_for_a_bad_point_or_two_at_one_time() {
    assert_eq!(
        song().apply(&ReplaceTempoMap {
            bpm: 90.0,
            signature: TimeSignature::COMMON,
            points: vec![TempoPoint::new(4.0, 95.0), TempoPoint::new(4.0, 100.0)],
        }),
        Err(TempoError::PointExists { at: 4.0 })
    );
    assert_eq!(
        song().apply(&ReplaceTempoMap {
            bpm: 0.0,
            signature: TimeSignature::COMMON,
            points: vec![],
        }),
        Err(TempoError::TempoOutOfRange { bpm: 0.0 })
    );
}

#[test]
fn from_points_makes_anything_valid() {
    let tidy = TempoMap::from_points(
        f64::NAN,
        TimeSignature::new(0, 4),
        [
            TempoPoint {
                tension: 9.0,
                signature: Some(TimeSignature::new(5, 0)),
                ..TempoPoint::new(-3.0, 5000.0)
            },
            TempoPoint::new(f64::INFINITY, 90.0),
        ],
    );
    assert_eq!((tidy.bpm, tidy.signature), (120.0, TimeSignature::COMMON));
    assert_eq!(tidy.points(), [TempoPoint::new(0.0, MAX_BPM)]);
}

#[test]
fn json_reads_through_from_points_and_round_trips() {
    let json = r#"{"bpm": 100, "signature": {"numerator": 4, "denominator": 4},
        "points": [{"at": 20, "bpm": 90}, {"at": 10, "bpm": 140, "shape": "linear"}]}"#;
    let map: TempoMap = serde_json::from_str(json).unwrap();
    assert_eq!(times(&map), [10.0, 20.0]);
    let again: TempoMap = serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
    assert_eq!(again, map);
    let action: TempoAction = serde_json::from_str(r#"{"action": "set_tempo_at", "at": 12.5, "bpm": 96}"#).unwrap();
    assert_eq!(action, SetTempoAt { at: 12.5, bpm: 96.0 });
}

#[test]
fn reaper_shape_numbers_map_both_ways() {
    for shape in [TempoShape::Hold, TempoShape::Linear, TempoShape::Bezier] {
        assert_eq!(TempoShape::from_reaper(Some(shape.to_reaper())), shape);
    }
    assert_eq!(TempoShape::from_reaper(None), TempoShape::Hold);
    assert_eq!(TempoShape::from_reaper(Some(2)), TempoShape::Linear);
}

mod old_transport_tempo_map;

#[test]
fn a_position_is_written_bar_beat_and_hundredths_rounded_down() {
    use std::string::ToString;
    let at = |bar, ticks, beat| BarPosition::in_bar(bar, ticks, beat).to_string();
    assert_eq!(at(4, 96, 96), "4.2.00", "on the beat");
    assert_eq!(at(4, 96 + 24, 96), "4.2.25", "its second 16th");
    assert_eq!(at(4, 96 + 48, 96), "4.2.50");
    assert_eq!(at(1, 32, 96), "1.1.33", "a triplet's second");
    assert_eq!(at(1, 64, 96), "1.1.66", "and third");
    assert_eq!(at(0, 0, 96), "0.1.00", "a pickup");
    assert_eq!(at(3, 6 * 48, 48), "3.7.00", "7/8 counts seven eighths");
    assert_eq!(at(3, 6 * 48 + 24, 48), "3.7.50");
    for hundredths in 0..100 {
        let position = BarPosition {
            bar: 1,
            beat: 1,
            fraction: f64::from(hundredths) / 100.0,
        };
        assert_eq!(position.to_string(), std::format!("1.1.{hundredths:02}"));
    }
    let nearly = BarPosition {
        bar: 1,
        beat: 4,
        fraction: 0.999_999_999,
    };
    assert_eq!(nearly.to_string(), "1.4.99", "never a hundred of them");
}

#[test]
fn a_song_s_bars_are_written_each_in_its_own_meter() {
    use std::string::ToString;
    let seven = TempoMap::from_points(120.0, TimeSignature::new(7, 8), []);
    assert_eq!(seven.bar_at_beats(Beats(3.5 + 3.25)).to_string(), "2.7.50");
    assert_eq!(seven.bar_at_beats(Beats(7.0)).to_string(), "3.1.00");
}

#[test]
fn tempo_point_identity_survives_resorting_and_expires_on_delete() {
    let original = song();
    let id = original.point_id(0).unwrap();
    let moved = original.apply(&MoveTempoPoint { index: 0, at: 25.0 }).unwrap();
    assert_eq!(moved.point_index(id), Some(1));
    let edited = moved.apply(&SetPointTempo { index: 1, bpm: 110.0 }).unwrap();
    assert_eq!(edited.point_index(id), Some(1));
    let gone = edited.apply(&RemoveTempoPoint { index: 1 }).unwrap();
    let added = gone.apply(&SetTempoAt { at: 10.0, bpm: 140.0 }).unwrap();
    assert_eq!(added.point_index(id), None);
}
