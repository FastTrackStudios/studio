use comping::{CompHoldAction, Kept};

use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn phrases_cut_each_section_into_bars_and_clip_to_the_span() {
    let sections = [
        Section {
            start: 0.0,
            end: 16.0,
            bars: 8,
        },
        Section {
            start: 16.0,
            end: 22.0,
            bars: 3,
        },
        Section {
            start: 30.0,
            end: 40.0,
            bars: 4,
        },
    ];
    let got = phrases(&sections, (2.0, 20.0), 4.0);
    assert_eq!(got, [(2.0, 8.0), (8.0, 16.0), (16.0, 20.0)], "8 bars: two phrases; 3 bars: one");
    assert_eq!(
        phrases(&sections, (0.0, 16.02), 0.0).len(),
        8,
        "a bar at least, and a sliver is nothing"
    );
}

#[test]
fn a_seam_goes_just_before_the_earliest_hit_near_it() {
    let attacks = [0.97, 1.02, 3.0];
    assert!(close(clear_seam(1.0, &attacks), 0.96));
    assert_eq!(clear_seam(2.0, &attacks), 2.0, "none near: left");
    let cleared = clear_of_hits(&[(0.0, 1.0), (1.0, 2.0), (2.5, 3.0)], &attacks);
    assert!(close(cleared[0].1, 0.96) && close(cleared[1].0, 0.96));
    assert_eq!(cleared[2], (2.5, 3.0), "phrases that don't meet keep their edges");
    assert!(
        close(clear_of_hits(&[(0.99, 1.0), (1.0, 2.0)], &attacks)[0].1, 0.991),
        "never back past the phrase's start"
    );
}

#[test]
fn the_main_take_stays_unless_an_alike_take_is_clearly_better() {
    let take = |take, score, similar| Judged { take, score, similar };
    let judged = [take("2", 0.9, 0.9), take("1", 0.7, 1.0), take("3", 0.99, 0.5)];
    assert_eq!(
        stay_or_leave(&judged, Some("1")).unwrap().take,
        "1",
        "0.2 better isn't clearly better; 3 is another part"
    );
    let better = [take("2", 0.96, 0.85), take("1", 0.7, 1.0)];
    assert_eq!(stay_or_leave(&better, Some("1")).unwrap().take, "2");
    assert_eq!(stay_or_leave(&judged, None).unwrap().take, "2", "no main take: the best");
    assert_eq!(
        stay_or_leave(&judged, Some("9")).unwrap().take,
        "2",
        "the main take silent there: the best"
    );
    assert_eq!(stay_or_leave(&[], Some("1")), None);
}

#[test]
fn seams_are_where_meeting_areas_change_lane() {
    let (a, b) = (LaneId(1), LaneId(2));
    let areas = [
        Area::new(0.0, 4.0, a),
        Area::new(4.01, 8.0, b),
        Area::new(8.0, 9.0, b),
        Area::new(10.0, 12.0, a),
    ];
    assert_eq!(
        seams(&areas, (0.0, 20.0)),
        [(4.01, a, b)],
        "a gap isn't a seam; the same lane isn't"
    );
    assert!(seams(&areas, (5.0, 20.0)).is_empty());
}

#[test]
fn a_seam_moves_within_reach_apart_from_its_neighbours_and_out_of_what_is_held() {
    let all = [10.0, 10.3, 20.0];
    let (lo, hi) = allowed(10.0, &all, &[]);
    assert!(close(lo, 9.6) && close(hi, 10.25));
    // The seam at a fill's start may go earlier, not into it.
    let (lo, hi) = allowed(20.0, &all, &[(20.05, 24.0)]);
    assert!(close(lo, 19.65) && close(hi, 20.0));
    // At its end, later, not back into it.
    let (lo, hi) = allowed(24.0, &[24.0], &[(20.0, 23.95)]);
    assert!(close(lo, 24.0) && close(hi, 24.35));
    let holds = CompHolds::default()
        .apply(&CompHoldAction::KeepCompStretch {
            start: 5.0,
            end: 6.0,
            take: "2".into(),
        })
        .unwrap();
    assert_eq!(held(&[(1.0, 2.0)], &holds), [(1.0, 2.0), (5.0, 6.0)]);
    assert_eq!(
        holds.kept()[0],
        Kept {
            start: 5.0,
            end: 6.0,
            take: "2".into()
        }
    );
}

#[test]
fn a_seam_moves_only_when_clearly_quieter_and_somewhere_else() {
    assert!(moves(1.0, 1.0, 1.2, 0.5));
    assert!(!moves(1.0, 1.0, 1.2, 0.85), "a little quieter isn't worth it");
    assert!(!moves(1.0, 1.0, 1.0005, 0.1), "less than a millisecond: it stays");
}
