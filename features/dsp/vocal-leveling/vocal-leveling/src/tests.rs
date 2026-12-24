extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{LevelerAction::*, *};

const VOX: TrackId = TrackId(3);
const LINE: ItemId = ItemId(30);

fn point(t: f64, db: f64) -> StagePoint {
    StagePoint { t, db, hold: false }
}

/// A line whose ride brings it up 6 dB from 1 s and whose gate takes the
/// room down 20 dB before it.
fn line() -> LeveledItem {
    LeveledItem {
        item: LINE,
        origin: 0.0,
        curves: Stages {
            de_ess: vec![],
            de_breath: vec![],
            ride: vec![point(0.0, 0.0), point(1.0, 6.0)],
            gate: vec![
                StagePoint {
                    t: 0.0,
                    db: -20.0,
                    hold: true,
                },
                point(0.5, 0.0),
            ],
        },
        bypass: Stages::default(),
    }
}

fn leveled() -> VocalLevelers {
    VocalLevelers::default()
        .apply(&SetLeveledItem {
            track: VOX,
            leveled: line(),
        })
        .unwrap()
}

fn gain(levelers: &VocalLevelers, t: f64) -> f64 {
    levelers.leveler(VOX).unwrap().gain_db_at(LINE, t).unwrap()
}

#[test]
fn a_curve_is_straight_between_points_and_held_after_a_hold() {
    let ride = [point(0.0, 0.0), point(1.0, 6.0)];
    assert_eq!((curve_at(&ride, -1.0), curve_at(&ride, 0.5), curve_at(&ride, 2.0)), (0.0, 3.0, 6.0));
    let gate = [
        StagePoint {
            t: 0.0,
            db: -20.0,
            hold: true,
        },
        point(0.5, 0.0),
    ];
    assert_eq!(curve_at(&gate, 0.25), -20.0);
    assert_eq!(curve_at(&[], 3.0), 0.0, "no points: flat");
}

#[test]
fn set_leveled_item_levels_the_track_with_its_dials_as_made() {
    let levelers = leveled();
    let leveler = levelers.leveler(VOX).unwrap();
    assert_eq!((leveler.dials, leveler.expanded), (Stages::<Dial>::default(), false));
    assert_eq!(gain(&levelers, 0.25), -20.0 + 1.5, "gate and ride summed");
    assert_eq!(gain(&levelers, 1.0), 6.0);
    assert_eq!(leveler.gain_db_at(ItemId(99), 0.0), None);
}

#[test]
fn set_leveled_item_is_refused_for_a_curve_out_of_order_or_not_numbers() {
    let mut backwards = line();
    backwards.curves.ride = vec![point(1.0, 0.0), point(0.0, 0.0)];
    assert_eq!(
        VocalLevelers::default().apply(&SetLeveledItem {
            track: VOX,
            leveled: backwards
        }),
        Err(LevelerError::BadCurve { stage: Some(Stage::Ride) })
    );
    let mut nan = line();
    nan.origin = f64::NAN;
    assert_eq!(
        VocalLevelers::default().apply(&SetLeveledItem { track: VOX, leveled: nan }),
        Err(LevelerError::BadCurve { stage: None })
    );
}

#[test]
fn a_slipped_item_keeps_its_curves_on_its_audio() {
    let mut slipped = line();
    slipped.origin = 1.0;
    let levelers = VocalLevelers::default()
        .apply(&SetLeveledItem {
            track: VOX,
            leveled: slipped,
        })
        .unwrap();
    assert_eq!(gain(&levelers, 0.0), 6.0, "the item now starts where the ride had reached 6 dB");
}

#[test]
fn a_bypassed_stage_is_left_out_on_that_item() {
    let mut item = line();
    item.bypass.gate = true;
    let levelers = VocalLevelers::default()
        .apply(&SetLeveledItem { track: VOX, leveled: item })
        .unwrap();
    assert_eq!(gain(&levelers, 0.25), 1.5);
}

#[test]
fn remove_leveled_item() {
    let removed = leveled().apply(&RemoveLeveledItem { track: VOX, item: LINE }).unwrap();
    assert!(removed.leveler(VOX).unwrap().items.is_empty());
    assert_eq!(
        leveled().apply(&RemoveLeveledItem {
            track: VOX,
            item: ItemId(9)
        }),
        Err(LevelerError::NoSuchLeveledItem { item: ItemId(9) })
    );
    assert_eq!(
        leveled().apply(&RemoveLeveledItem {
            track: TrackId(9),
            item: LINE
        }),
        Err(LevelerError::NotLeveled { track: TrackId(9) })
    );
}

#[test]
fn set_leveler_stage_scales_one_stage_or_switches_every_one() {
    let deeper = leveled()
        .apply(&SetLevelerStage {
            track: VOX,
            stage: Some(Stage::Ride),
            on: None,
            amount_percent: Some(200.0),
        })
        .unwrap();
    assert_eq!(gain(&deeper, 1.0), 12.0);
    let off = leveled()
        .apply(&SetLevelerStage {
            track: VOX,
            stage: None,
            on: Some(false),
            amount_percent: None,
        })
        .unwrap();
    assert_eq!(gain(&off, 0.25), 0.0);
    let dials: Vec<bool> = Stage::ALL
        .iter()
        .map(|stage| off.leveler(VOX).unwrap().dials.get(*stage).on)
        .collect();
    assert_eq!(dials, [false; 4]);
}

#[test]
fn set_leveler_stage_is_refused_past_200_or_on_a_track_not_leveled() {
    assert_eq!(
        leveled().apply(&SetLevelerStage {
            track: VOX,
            stage: None,
            on: None,
            amount_percent: Some(201.0)
        }),
        Err(LevelerError::AmountOutOfRange { amount: 201.0 })
    );
    assert_eq!(
        leveled().apply(&SetLevelerStage {
            track: TrackId(9),
            stage: None,
            on: Some(true),
            amount_percent: None
        }),
        Err(LevelerError::NotLeveled { track: TrackId(9) })
    );
}

#[test]
fn set_leveler_expanded() {
    let expanded = leveled()
        .apply(&SetLevelerExpanded {
            track: VOX,
            expanded: true,
        })
        .unwrap();
    assert!(expanded.leveler(VOX).unwrap().expanded);
    assert_eq!(
        VocalLevelers::default().apply(&SetLevelerExpanded {
            track: VOX,
            expanded: true
        }),
        Err(LevelerError::NotLeveled { track: VOX })
    );
}

#[test]
fn remove_leveler() {
    assert_eq!(leveled().apply(&RemoveLeveler { track: VOX }).unwrap(), VocalLevelers::default());
    assert_eq!(
        VocalLevelers::default().apply(&RemoveLeveler { track: VOX }),
        Err(LevelerError::NotLeveled { track: VOX })
    );
}

#[test]
fn a_level_request_defaults_to_the_old_dials_and_refuses_what_isnt_one() {
    let request: LevelRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(request, LevelRequest::default());
    assert_eq!((request.consistency_percent, request.range_db), (90.0, 12.0));
    assert_eq!(request.check(), Ok(()));
    let bad = |change: fn(&mut LevelRequest)| {
        let mut request = LevelRequest::default();
        change(&mut request);
        request.check()
    };
    assert_eq!(
        bad(|r| r.consistency_percent = 120.0),
        Err(LevelRequestError::Consistency { consistency: 120.0 })
    );
    assert_eq!(bad(|r| r.range_db = 0.0), Err(LevelRequestError::Range { range: 0.0 }));
    assert_eq!(bad(|r| r.target_db = Some(3.0)), Err(LevelRequestError::Target { target: 3.0 }));
}

#[test]
fn actions_read_as_json_and_errors_say_why() {
    let action: LevelerAction =
        serde_json::from_str(r#"{"action": "set_leveler_stage", "track": 3, "stage": "ride", "amount_percent": 150}"#).unwrap();
    assert_eq!(
        action,
        SetLevelerStage {
            track: VOX,
            stage: Some(Stage::Ride),
            on: None,
            amount_percent: Some(150.0)
        }
    );
    assert!(LevelerError::NotLeveled { track: VOX }.to_string().contains("isn't leveled"));
    assert_eq!(Stage::ALL.map(Stage::name), ["De-Ess", "De-Breath", "Ride", "Gate"]);
    assert!(action_schema().as_object().is_some());
}

#[test]
fn the_parameters_keep_their_rule_and_start_where_a_request_does() {
    let all = parameters();
    assert_eq!(all.len(), PARAMETER_COUNT);
    for parameter in &all {
        assert_eq!(parameter.check(), Ok(()), "{:?}", parameter.id);
    }
    let request = LevelRequest::default();
    let default = |name| all[position(name).unwrap()].default;
    assert_eq!(default(id::CONSISTENCY) * 100.0, request.consistency_percent);
    assert_eq!(default(id::RANGE), request.range_db);
    assert_eq!(request.check(), Ok(()));
    assert_eq!(position("nope"), None);
}

#[test]
fn every_value_a_parameter_allows_is_a_request_that_can_be_done() {
    let all = parameters();
    for consistency in [all[0].min, all[0].max] {
        for range in [all[1].min, all[1].max] {
            let request = LevelRequest {
                consistency_percent: consistency * 100.0,
                range_db: range,
                ..LevelRequest::default()
            };
            assert_eq!(request.check(), Ok(()), "{consistency} {range}");
        }
    }
}
