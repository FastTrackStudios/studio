extern crate std;
use std::{format, vec, vec::Vec};

use super::*;

fn kept(start: f64, end: f64, take: &str) -> Kept {
    Kept {
        start,
        end,
        take: take.into(),
    }
}

/// Fills kept at 8–10 (take 2) and 20–22 (take 3); main take 1.
fn holds() -> CompHolds {
    CompHolds::from_parts(Some("1".into()), [kept(20.0, 22.0, "3"), kept(8.0, 10.0, "2")])
}

fn spans(holds: &CompHolds) -> Vec<(f64, f64)> {
    holds.kept().iter().map(|kept| (kept.start, kept.end)).collect()
}

#[test]
fn from_parts_orders_drops_and_lets_a_later_overlap_win() {
    let merged = CompHolds::from_parts(
        Some(" ".into()),
        [
            kept(5.0, 9.0, "a"),
            kept(1.0, 1.0, "x"),
            kept(f64::NAN, 2.0, "x"),
            kept(8.0, 12.0, "b"),
            kept(0.0, 2.0, "c"),
        ],
    );
    assert_eq!((spans(&merged), merged.main()), (vec![(0.0, 2.0), (8.0, 12.0)], None));
}

#[test]
fn keep_a_stretch_lets_go_what_it_overlaps() {
    let next = holds()
        .apply(&CompHoldAction::KeepCompStretch {
            start: 9.0,
            end: 21.0,
            take: "4".into(),
        })
        .unwrap();
    assert_eq!(next.kept(), [kept(9.0, 21.0, "4")]);
}

#[test]
fn keep_is_refused_without_length_a_time_or_a_take() {
    let keep = |start, end, take: &str| CompHoldAction::KeepCompStretch {
        start,
        end,
        take: take.into(),
    };
    assert_eq!(
        holds().apply(&keep(3.0, 3.0, "1")),
        Err(CompHoldError::EmptyStretch { start: 3.0, end: 3.0 })
    );
    assert_eq!(holds().apply(&keep(f64::INFINITY, 3.0, "1")), Err(CompHoldError::NotATime));
    assert_eq!(holds().apply(&keep(1.0, 3.0, "")), Err(CompHoldError::NoTake));
}

#[test]
fn release_lets_go_every_stretch_it_overlaps() {
    let next = holds()
        .apply(&CompHoldAction::ReleaseCompStretch { start: 9.5, end: 30.0 })
        .unwrap();
    assert!(next.kept().is_empty());
    assert_eq!(
        holds().apply(&CompHoldAction::ReleaseCompStretch { start: 10.0, end: 20.0 }),
        Err(CompHoldError::NothingKept { start: 10.0, end: 20.0 }),
        "touching isn't overlapping"
    );
}

#[test]
fn set_main_take_or_none() {
    let none = holds().apply(&CompHoldAction::SetMainTake { take: None }).unwrap();
    assert_eq!(none.main(), None);
    let two = holds().apply(&CompHoldAction::SetMainTake { take: Some("2".into()) }).unwrap();
    assert_eq!(two.main(), Some(&Take::from("2")));
    assert_eq!(
        holds().apply(&CompHoldAction::SetMainTake { take: Some(" ".into()) }),
        Err(CompHoldError::NoTake)
    );
}

#[test]
fn holding_is_the_one_sharing_more_than_half() {
    assert_eq!(holds().holding(8.5, 10.5).map(|kept| kept.take.clone()), Some("2".into()));
    assert_eq!(holds().holding(9.5, 12.0), None, "a quarter isn't enough");
}

#[test]
fn outside_cuts_the_kept_stretches_out() {
    assert_eq!(holds().outside(&[(0.0, 30.0)]), [(0.0, 8.0), (10.0, 20.0), (22.0, 30.0)]);
    assert_eq!(holds().outside(&[(8.0, 10.0 + GRAIN / 2.0)]), [], "a sliver is nothing");
}

#[test]
fn holds_read_and_write_as_json() {
    let json = serde_json::to_string(&holds()).unwrap();
    assert_eq!(serde_json::from_str::<CompHolds>(&json).unwrap(), holds());
    let action: CompHoldAction = serde_json::from_str(r#"{"action": "keep_comp_stretch", "start": 1, "end": 2, "take": "3"}"#).unwrap();
    assert_eq!(
        action,
        CompHoldAction::KeepCompStretch {
            start: 1.0,
            end: 2.0,
            take: "3".into()
        }
    );
    assert!(serde_json::to_string(&hold_action_schema()).unwrap().contains("set_main_take"));
}

#[test]
fn an_analysis_is_checked_before_it_is_asked() {
    let rank = |stretches: Vec<Stretch>| CompAnalysisAction::RankTakes { stretches };
    assert_eq!(rank(vec![Stretch { start: 1.0, end: 2.0 }]).check(), Ok(()));
    assert_eq!(rank(vec![]).check(), Err(CompAnalysisError::NoStretch));
    assert_eq!(
        rank(vec![Stretch { start: 2.0, end: 1.0 }]).check(),
        Err(CompAnalysisError::EmptyStretch { start: 2.0, end: 1.0 })
    );
    let survey = |start, end| CompAnalysisAction::SurveySeams { start, end };
    assert_eq!((survey(None, None).check(), survey(Some(1.0), None).check()), (Ok(()), Ok(())));
    assert_eq!(survey(Some(f64::NAN), None).check(), Err(CompAnalysisError::NotATime));
    assert_eq!(
        survey(Some(3.0), Some(3.0)).check(),
        Err(CompAnalysisError::EmptyStretch { start: 3.0, end: 3.0 })
    );
    let best: CompAnalysisAction = serde_json::from_str(r#"{"action": "propose_best_comp"}"#).unwrap();
    assert_eq!(
        best,
        CompAnalysisAction::ProposeBestComp {
            stretches: vec![],
            phrase_bars: PHRASE_BARS,
            auto: false,
            listen: Listening::default(),
        }
    );
    assert_eq!(best.check(), Ok(()));
    let short = CompAnalysisAction::ProposeBestComp {
        stretches: vec![],
        phrase_bars: 0.5,
        auto: false,
        listen: Listening::default(),
    };
    assert_eq!(short.check(), Err(CompAnalysisError::PhraseTooShort { bars: 0.5 }));
    assert!(serde_json::to_string(&analysis_action_schema()).unwrap().contains("survey_seams"));
}

#[test]
fn what_a_best_comp_listens_for_is_weighed() {
    let ask = |listen: &str| -> CompAnalysisAction {
        serde_json::from_str(&format!(r#"{{"action": "propose_best_comp", "listen": {listen}}}"#)).unwrap()
    };
    // One said, the others as they are: timing counts until it's told not to.
    assert_eq!(ask(r#"{"timing": 0, "pitch": 2}"#).check(), Ok(()));
    let nothing = Err(CompAnalysisError::NothingToListenFor);
    assert_eq!(ask(r#"{"timing": 0}"#).check(), nothing);
    assert_eq!(ask(r#"{"level": -1}"#).check(), nothing);

    let marks = Marks {
        timing: Some(0.7),
        pitch: Some(0.1),
        level: None,
        rating: Some(1.0),
    };
    let score = |timing, pitch, level, rating| {
        Listening {
            timing,
            pitch,
            level,
            rating,
        }
        .score(&marks)
    };
    assert_eq!(Listening::default().score(&marks), 0.7, "timing alone, as it is");
    assert_eq!(score(0.0, 1.0, 0.0, 0.0), 0.1);
    assert!((score(1.0, 1.0, 0.0, 0.0) - 0.4).abs() < 1e-12);
    assert!((score(3.0, 3.0, 9.0, 0.0) - 0.4).abs() < 1e-12, "no level there: the rest say");
    assert_eq!(score(0.0, 0.0, 1.0, 0.0), 0.0);
}

#[test]
fn comping_a_stretch_from_a_take_is_an_ordinary_area() {
    // What COMP_CHOOSE, COMP_CYCLE, COMP_BEST and COMP_MAIN come to on a
    // track: an area added over the stretch takes over what it covers.
    let comping = Comping::from_parts(
        [Lane::new(LaneId(1), "1"), Lane::new(LaneId(2), "2")],
        None,
        [Comp {
            areas: vec![Area::new(0.0, 30.0, LaneId(1))],
            ..Comp::new(CompId(1), "C1")
        }],
        Some(Choice::Comp(CompId(1))),
    );
    let chosen = comping
        .apply(&CompingAction::AddCompArea {
            comp: CompId(1),
            area: Area::new(8.0, 10.0, LaneId(2)),
        })
        .unwrap();
    let lanes: Vec<(f64, f64, u64)> = chosen
        .comp(CompId(1))
        .unwrap()
        .areas
        .iter()
        .map(|area| (area.start, area.end, area.lane.0))
        .collect();
    assert_eq!(lanes, [(0.0, 8.0, 1), (8.0, 10.0, 2), (10.0, 30.0, 1)]);
}
